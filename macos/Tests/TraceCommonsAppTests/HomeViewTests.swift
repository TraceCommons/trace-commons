#if DEBUG
import XCTest
@testable import TCShellCore
@testable import TraceCommonsApp

/// Home in Ron's #1146 shape (Task 8 of the #1241 port): the status card
/// with its link to Traces, the stat cards with pending credit under D6,
/// Missions, and History with two recent rows.
final class HomeViewTests: XCTestCase {
    static func flat(_ rel: String) throws -> String {
        try HistoryParityTests.text(rel).split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    func testCampaignKeepsNativeCardAndOpensItsValidatedURL() throws {
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        let start = try XCTUnwrap(home.range(of: "    private var campaign: some View {"))
        let end = try XCTUnwrap(home.range(of: "\n    var body: some View {", range: start.upperBound..<home.endIndex))
        let campaign = home[start.lowerBound..<end.lowerBound]
        XCTAssertTrue(home.contains("@State private var campaignStore = PrivateAICampaignStore()"))
        XCTAssertTrue(home.contains(".task { await campaignStore.refresh() }"))
        XCTAssertTrue(campaign.contains("GlassHeroCard("))
        XCTAssertTrue(campaign.contains("openURL(campaign.actionURL)"))
        XCTAssertFalse(campaign.contains("action: openPrivateAI"))
        XCTAssertFalse(campaign.contains("words.campaignTitle"))
    }

    /// Ron's "Open Traces": the status card links to the Traces tab, in the
    /// core's words (Ron's status card, which has no waiting line of its
    /// own since the merge of Ron's glass rebuilds), and the window
    /// switches the tab.
    func test_homeLinksToTraces() throws {
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        for needle in [
            // The Watching card is gone (owner, 2026-10-12); the Waiting
            // tile opens Traces.
            "static var openTracesWord: String { MonitorWords.table?.openTraces ?? \"\" }",
            "store: store, traces: traces, statusLabel: statusLabel, openTraces: openTraces, ",
            // Ron's Missions is the drafts; the catalogue and Insights sit
            // after his cards.
            // History lives on Traces (owner, 2026-10-12); Home's way in is
            // the Contributed tile.
            "openHistory: openHistory, openMissionDrafts: { page = .missionDrafts }, ",
            "openInsights: openInsights, openMissions: { page = .missions }, openSettings: openSettings,",
        ] {
            XCTAssertTrue(home.contains(needle), "HomeViews.swift lacks \(needle)")
        }
        XCTAssertFalse(home.contains("Button(action: openTraces) { GlassCard(interactive: true) {"),
                       "the Watching card is back on Home")
        let window = try Self.flat("Views/MonitorWindowView.swift")
        XCTAssertTrue(window.contains("openTraces: { tab = .traces },"))
    }

    /// P1: #1146's status card puts the dot beside both lines, so the
    /// waiting line starts under the status words, never under the dot.
    /// Every status word sets the shared guide, and so does the waiting
    /// line; each history row keeps its own bottom rule (L14).
    func test_theStatusLinesShareALeftEdgeAfterTheDot() throws {
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        // The status line is its own view, shared with the edge rail.
        let status = try XCTUnwrap(home.range(of: "struct HomeStatusLine: View {"))
        let statusEnd = try XCTUnwrap(home.range(of: "/// Rows inside a Home card", range: status.upperBound..<home.endIndex))
        let body = String(home[status.upperBound..<statusEnd.lowerBound])
        let texts = body.components(separatedBy: "\n").filter { $0.trimmingCharacters(in: .whitespaces).hasPrefix("Text(") }
        XCTAssertEqual(texts.count, 6)
        XCTAssertEqual(body.components(separatedBy: ".alignmentGuide(.homeStatusText) { $0[.leading] }").count - 1,
                       texts.count, "a status line starts at the dot")
        XCTAssertTrue(home.contains(".overlay(alignment: .bottom) {\n            GlassHairline(GlassColor.hairline)"),
                      "a history row lost its rule")
    }

    /// One waiting number on Home: the stat tile reads the Traces store,
    /// the count the Traces badge shows.
    func test_homeReadsWaitingFromOneStore() throws {
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        XCTAssertTrue(home.contains(
            "HomeStatTile(label: MonitorWords.waiting, value: HomeFormat.count(traces.decisionsOwed), "
                + "loading: traces.phase == .loading, action: openTraces)"))
        XCTAssertFalse(home.contains("store.status?.decisionsOwed"), "Home reads waiting from a second store")
    }

    /// Ron's three stat cards; pending credit is a figure only beside the
    /// commons' statement of what it waits on (D6), a dash otherwise. Each
    /// opens where its number lives (owner, 2026-10-12).
    func test_homeStatCardsKeepD6() throws {
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        // Received and pending side by side (owner, 2026-10-29), both
        // History's figures; pending under the D6 gate.
        XCTAssertTrue(home.contains(
            "let tiles = HomeFormat.creditTiles(final: freshRollup?.creditFinal, "
                + "pending: freshRollup?.creditPending, credit: freshCredit)"))
        // No sign-in line under it (owner, 2026-11-02): the heading's.
        XCTAssertTrue(home.contains(
            "HomeStatTile(label: HomeFormat.creditReceivedWord, value: tiles.received, "
                + "detail: creditDetail, "
                + "loading: store.isLoading(\"history_rollup\"), action: openPrivateAI)"))
        XCTAssertTrue(home.contains(
            "HomeStatTile(label: HomeFormat.creditPendingTitleWord, value: tiles.pending, "
                + "loading: store.isLoading(\"history_rollup\", \"commons_credit_summary\"), action: openPrivateAI)"))
        // What is not contributed is an upsell across both columns, under
        // Waiting and Contributed, while it has a call to share (owner,
        // 2026-10-19), else a third tile on their line (Ron, 2026-11-05); and
        // the NEAR AI balance sits beside Credit.
        XCTAssertTrue(home.contains(
            "if showsUncontributed, uncontributed.detail(words) != nil, "
                + "let title = HomeFormat.cardHeading(words?.uncontributed) { "
                + "GridRow { notContributed(uncontributed, title: title) .gridCellColumns(2) } }"))
        XCTAssertTrue(home.contains(
            "if showsUncontributed, uncontributed.detail(words) == nil, "
                + "let title = HomeFormat.cardHeading(words?.uncontributed) { "
                + "notContributed(uncontributed, title: title) }"))
        // Slim, on the standard card fill under a solid accent border
        // (owner, 2026-10-20: it had no fill and a turning glow edge).
        XCTAssertTrue(home.contains("detail: uncontributed.detail(words), action: openTraces)"))
        XCTAssertTrue(home.contains(".glassTier(.card, hover: GlassTokens.Color.cardHover)"))
        // No border and no shimmer (owner, 2026-11-02; light glanced across
        // it from 2026-10-27, a duller shimmer crossed it from 2026-10-20,
        // and a light turned round its edge from 2026-10-22).
        XCTAssertFalse(home.contains(".glassCardShimmer()"), "the shimmer is back")
        XCTAssertFalse(home.contains("glassCardBeacon"), "the beacon is back")
        XCTAssertFalse(home.contains("strokeBorder(Self.border"), "the border is back")
        XCTAssertFalse(home.contains(".overlay(GlassGlowEdge("), "the glow edge is back")
        // No icon, as the tiles have none (Ron, 2026-11-05).
        XCTAssertFalse(home.contains(".glassCardWatermark("))
        let card = try XCTUnwrap(home.range(of: "private struct HomeNotContributedCard: View {"))
        XCTAssertFalse(home[card.upperBound...].prefix(2500).contains("Gradient.heroMissions"), "the dark gradient is back")
        // The figure counts while credit arrives (`BalanceArrivalFlourish`),
        // and the 24-hour change sits under it in its ink (owner,
        // 2026-10-23), with no second line of what was received (owner,
        // 2026-10-27), and nothing beside the dash (owner, 2026-11-02).
        XCTAssertTrue(home.contains(
            "HomeStatTile(label: copy.balanceTitle, value: counting ?? balance.value, "
                + "detail: balance.detail, detailInk: balance.detailInk, action: openPrivateAI)"))
        let waiting = try XCTUnwrap(home.range(of: "HomeStatTile(label: MonitorWords.waiting"))
        let upsell = try XCTUnwrap(home.range(of: "notContributed(uncontributed, title: title)"))
        let credit = try XCTUnwrap(home.range(of: "HomeStatTile(label: HomeFormat.creditPendingWord"))
        XCTAssertLessThan(waiting.lowerBound, upsell.lowerBound)
        XCTAssertLessThan(upsell.lowerBound, credit.lowerBound, "Not contributed sits under Waiting and Contributed")
        XCTAssertTrue(home.contains(
            "HomeStatTile(label: MonitorWords.contributed, value: HomeFormat.contributed(freshRollup), "
                + "loading: store.isLoading(\"history_rollup\"), "
                + "action: openHistory)"))
        // The credit summary after a failed read is no summary (D6 then
        // shows a dash). The condition gates the figure but is not drawn
        // (owner, 2026-10-13).
        XCTAssertTrue(home.contains("SummaryFacts.fresh(store.credit, unless: store.failures[\"commons_credit_summary\"])"))
        XCTAssertTrue(home.contains("SummaryFacts.fresh(store.rollup, unless: store.failures[\"history_rollup\"])"))
        XCTAssertFalse(home.contains("Text(condition)"))
        XCTAssertEqual(HomeFormat.pendingFigure(3, credit: nil), "—")
        XCTAssertEqual(HomeFormat.pendingFigure(nil, credit: nil), "—")
        let reply = try XCTUnwrap(SampleDaemonData.reply("commons_credit_summary", in: .normalDay))
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any])
        object["posture_state"] = "known"
        object["commons_settlement"] = "pending_review"
        object["commons_settlement_explanation"] = "Scored when the commons reviews it."
        let known = try DaemonDataDecoding.decoder().decode(
            DaemonData.CommonsCreditSummary.self, from: JSONSerialization.data(withJSONObject: object))
        XCTAssertEqual(HomeFormat.pendingFigure(3, credit: known), HomeFormat.points(3))
        XCTAssertEqual(HomeFormat.pendingFigure(nil, credit: known), "—")
    }

    /// Once #1703 reports decided credit as final, Home shows History's
    /// Final figure, with what is still pending under it (owner,
    /// 2026-10-28: Home and History must not disagree). Before anything is
    /// decided it stays the pending figure, marked Pending, under D6.
    func test_homeCreditTileShowsFinalOnceDecided() throws {
        let reply = try XCTUnwrap(SampleDaemonData.reply("commons_credit_summary", in: .normalDay))
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any])
        object["posture_state"] = "known"
        object["commons_settlement"] = "pending_review"
        object["commons_settlement_explanation"] = "Scored when the commons reviews it."
        let known = try DaemonDataDecoding.decoder().decode(
            DaemonData.CommonsCreditSummary.self, from: JSONSerialization.data(withJSONObject: object))

        let undecided = HomeFormat.creditTile(final: 0, pending: 50.35, accepted: 3, submitted: 0, credit: known)
        XCTAssertEqual(undecided.value, HomeFormat.points(50.35))
        XCTAssertEqual(undecided.detail, MonitorWords.pending)
        XCTAssertEqual(HomeFormat.creditTile(final: nil, pending: 50.35, accepted: nil, submitted: 0, credit: nil).value, "—")

        let decided = HomeFormat.creditTile(final: 48, pending: 2.35, accepted: 3, submitted: 0, credit: known)
        XCTAssertEqual(decided.value, HomeFormat.points(48))
        XCTAssertEqual(decided.detail, HomeFormat.creditPendingAccessory(2.35, condition: HomeFormat.pendingCondition(known)))
        XCTAssertNotEqual(decided.detail, MonitorWords.pending)

        let settled = HomeFormat.creditTile(final: 48, pending: 0, accepted: 3, submitted: 0, credit: known)
        XCTAssertEqual(settled.value, HomeFormat.points(48))
        XCTAssertEqual(settled.detail, MonitorWords.final)
        // Every accepted trace decided with no award (#1703: 0 final, 0
        // pending) reads Final 0, never Pending.
        let nothingEarned = HomeFormat.creditTile(final: 0, pending: 0, accepted: 22, submitted: 0, credit: known)
        XCTAssertEqual(nothingEarned.value, HomeFormat.points(0))
        XCTAssertEqual(nothingEarned.detail, MonitorWords.final)
        // With nothing accepted yet it is still the pending figure.
        XCTAssertEqual(HomeFormat.creditTile(final: 0, pending: 0, accepted: 0, submitted: 0, credit: known).detail,
                       MonitorWords.pending)
        // Without the commons' statement, pending is not shown as a figure.
        XCTAssertEqual(HomeFormat.creditTile(final: 48, pending: 2.35, accepted: 3, submitted: 0, credit: nil).detail, MonitorWords.final)

        // A contributed trace still waiting to be scored, with no pending
        // figure from the server yet, is not decided: never Final beside a
        // Contributed count that includes it.
        let waiting = HomeFormat.creditTile(final: 48, pending: 0, accepted: 56, submitted: 1, credit: known)
        XCTAssertEqual(waiting.value, HomeFormat.points(48))
        XCTAssertEqual(waiting.detail, MonitorWords.pending)
        XCTAssertEqual(HomeFormat.creditTile(final: 0, pending: 0, accepted: 22, submitted: 1, credit: known).detail,
                       MonitorWords.pending)
        // An unknown waiting count is not zero.
        XCTAssertEqual(HomeFormat.creditTile(final: 0, pending: 0, accepted: 22, submitted: nil, credit: known).detail,
                       MonitorWords.pending)
        // The decided figure needs only the rollup; the pending one needs
        // the commons' statement too, so History's tile waits on that read
        // only then.
        XCTAssertTrue(HomeFormat.showsFinalFigure(final: 48, pending: 0, accepted: 3, submitted: 0))
        XCTAssertTrue(HomeFormat.showsFinalFigure(final: 48, pending: 2, accepted: 3, submitted: 1))
        XCTAssertTrue(HomeFormat.showsFinalFigure(final: 0, pending: 0, accepted: 22, submitted: 0))
        XCTAssertFalse(HomeFormat.showsFinalFigure(final: 0, pending: 3, accepted: 22, submitted: 0))
        XCTAssertFalse(HomeFormat.showsFinalFigure(final: nil, pending: nil, accepted: nil, submitted: nil))
    }

    private func creditSummary(reason: String?, pointsState: String = "unknown") throws -> DaemonData.CommonsCreditSummary {
        let reply = try XCTUnwrap(SampleDaemonData.reply("commons_credit_summary", in: .normalDay))
        var object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any])
        object["points_state"] = pointsState
        object["points_unknown_reason"] = reason as Any? ?? NSNull()
        return try DaemonDataDecoding.decoder().decode(
            DaemonData.CommonsCreditSummary.self, from: JSONSerialization.data(withJSONObject: object))
    }

    /// The Account heading asks for a sign-in (owner, 2026-11-02) when the
    /// commons' points are unknown for want of an account session, or when
    /// the NEAR AI balance would offer one: signed out, expired, a renewal
    /// that needs a NEAR AI sign-in, or a sign-in that failed. A read that
    /// failed while signed in, any other unknown, and a known balance ask
    /// for nothing.
    func test_theAccountHeadingAsksForASignInOnlyWhenOneIsMissing() throws {
        let needs = HomeFormat.accountNeedsSignIn
        XCTAssertTrue(needs(try creditSummary(reason: "account-session-required"), "known", nil, false))
        XCTAssertFalse(needs(try creditSummary(reason: nil), "known", nil, false))
        XCTAssertFalse(needs(try creditSummary(reason: "something-else"), "known", nil, false))
        XCTAssertFalse(needs(
            try creditSummary(reason: "account-session-required", pointsState: "known"), "known", nil, false))
        XCTAssertFalse(needs(nil, "known", nil, false))
        for state in ["no_session", "session_expired"] {
            XCTAssertTrue(needs(nil, state, nil, false), state)
        }
        XCTAssertTrue(needs(nil, "known", "near_ai_sign_in_required", false))
        XCTAssertTrue(needs(nil, "known", nil, true), "a failed sign-in is offered again")
        XCTAssertFalse(needs(nil, "unavailable", nil, false), "a failed read is not fixed by signing in")
        XCTAssertFalse(needs(nil, "", nil, false))
    }

    /// The heading's Sign in signs in to what is missing (#1888 review):
    /// the account session, by the account's own path, when the Credit
    /// figures wait on it; NEAR AI otherwise. A non-NEAR AI account whose
    /// session lapsed is never sent to NEAR AI's sign-in, which would not
    /// bring that session back.
    func test_theAccountHeadingSignsInToWhatIsMissing() throws {
        let route = HomeFormat.accountSignInRoute
        XCTAssertEqual(route(try creditSummary(reason: "account-session-required")), .account)
        XCTAssertEqual(route(try creditSummary(reason: nil)), .nearAi)
        XCTAssertEqual(route(nil), .nearAi)
        let home = try String(
            contentsOf: GlassSurfaceRulesTests.root.appendingPathComponent("Views/Monitor/HomeViews.swift"), encoding: .utf8)
        XCTAssertTrue(home.contains("case .account: Task { await model.signInToAccount() }"))
        XCTAssertTrue(home.contains("busy: model.credentialBusy || (model.accountSigningIn && !model.canRetryAccountSignIn)"))
    }

    /// The heading's words: the core's "No data", a dash, then the managed
    /// copy's "Sign in" as a link that begins the same NEAR AI sign-in as
    /// the Private AI section's button (the browser lists the logins,
    /// #1835); the heading draws it just after its title.
    func test_theAccountHeadingSaysNoDataAndLinksTheSignIn() throws {
        XCTAssertEqual(try XCTUnwrap(MonitorWords.table).homeHistory.accountNoData, "No data")
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        XCTAssertTrue(home.contains("HomeSection(words?.sectionAccount, accessory: accountSignIn) {"))
        XCTAssertTrue(home.contains("guard needsYou == .accountSignIn, "
            + "let noData = HomeFormat.cardHeading(words?.accountNoData), "
            + "let signIn = HomeFormat.cardHeading(model.managedText(\"sign_in_near_ai\"))"))
        XCTAssertTrue(home.contains("NearAiSignIn.begin(model, openURL: openURL)"))
        XCTAssertFalse(home.contains("NearAiSignInChoice"), "no login menu on Home (#1835)")
        XCTAssertTrue(home.contains("style: GlassButtonStyle(.link), start: start)"))
        XCTAssertTrue(home.contains("HStack(alignment: .firstTextBaseline, spacing: GlassTokens.Space.s5) { "
            + "Text(title) .glassType(Self.titleType) .foregroundStyle(GlassColor.textPrimary) "
            + ".accessibilityAddTraits(.isHeader) if let accessory { accessory } }"))
        // Only the Account section has one.
        XCTAssertEqual(home.components(separatedBy: "accessory: accountSignIn").count - 1, 1)
    }

    /// One needs-you item at a time (owner request 2026-12-21), in the order
    /// Home asks: the account sign-in, then the no-credit line, then traces
    /// waiting to be shared, then the Private AI sign-in. Each is drawn in
    /// its own place only while it is the one picked; the sent-traces line
    /// only while none is.
    func test_homeAsksForOneThingAtATime() throws {
        XCTAssertEqual(HomeNeedsYou.allCases, [.accountSignIn, .creditUseOff, .notContributed, .privateAISignIn])
        XCTAssertNil(HomeNeedsYou.pick([]))
        XCTAssertEqual(HomeNeedsYou.pick(Set(HomeNeedsYou.allCases)), .accountSignIn)
        XCTAssertEqual(HomeNeedsYou.pick([.privateAISignIn, .notContributed, .creditUseOff]), .creditUseOff)
        XCTAssertEqual(HomeNeedsYou.pick([.privateAISignIn, .notContributed]), .notContributed)
        XCTAssertEqual(HomeNeedsYou.pick([.privateAISignIn]), .privateAISignIn)
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        for needle in ["guard needsYou == .accountSignIn,", "if let words, needsYou == .creditUseOff {",
                       "let showsUncontributed = needsYou == .notContributed",
                       "signedIn || needsYou == .privateAISignIn {",
                       "history: store.history, shown: needsYou == nil)",
                       "return HomeNeedsYou.pick(present)"] {
            XCTAssertTrue(home.contains(needle), "HomeViews.swift lacks \(needle)")
        }
    }

    /// Home's summary line (owner request 2026-12-21): the traces shared,
    /// with "still being scored" while credit waits, never a bare
    /// "pending" (D6); nothing before the count is known or with none.
    func test_theSummaryLineSaysWhatWasShared() throws {
        let words = try XCTUnwrap(MonitorWords.table?.homeHistory)
        XCTAssertNil(words.summary(shared: nil, pending: true))
        XCTAssertNil(words.summary(shared: 0, pending: false))
        XCTAssertEqual(words.summary(shared: 1, pending: false), "1 trace shared")
        XCTAssertEqual(words.summary(shared: 12, pending: true), "12 traces shared, credit still being scored")
        XCTAssertEqual(words.summary(shared: 1234, pending: false), "\(1234.formatted()) traces shared")
        let home = try Self.flat("Views/Monitor/HomeViews.swift")
        XCTAssertTrue(home.contains("summary // Over the cards below"), "the summary line does not lead Home")
    }

    /// The tile reads the line from the core's payout-link export, not a
    /// string of this shell's.
    /// Received is History's Final (0 once History answered with nothing
    /// decided); pending keeps the D6 dash without the commons' statement.
    func test_creditTilesShowReceivedAndPending() {
        let decided = HomeFormat.creditTiles(final: 12.5, pending: 3, credit: nil)
        XCTAssertEqual(decided.received, HomeFormat.points(12.5))
        XCTAssertEqual(decided.pending, "—")
        XCTAssertEqual(HomeFormat.creditTiles(final: nil, pending: 3, credit: nil).received, HomeFormat.points(0))
        XCTAssertEqual(HomeFormat.creditTiles(final: nil, pending: nil, credit: nil).received, "—")
    }

    func test_creditSignInLineIsThePayoutLinkConstant() throws {
        XCTAssertEqual(HomeFormat.creditSignInLine, "Sign in again")
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        // The tile no longer draws it (owner, 2026-11-02), and no string of
        // this shell's stands in for it.
        XCTAssertFalse(home.contains("detail: signIn"))
        XCTAssertFalse(home.contains("creditSignIn("))
        XCTAssertFalse(home.contains("\"Sign in again\""))
    }
}
#endif
