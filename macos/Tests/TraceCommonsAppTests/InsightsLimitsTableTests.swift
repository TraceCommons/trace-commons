import XCTest

@testable import TCShellCore
@testable import TraceCommonsApp

/// Limits at a glance: the cells and the pace, from the provider rows.
final class InsightsLimitsTableTests: XCTestCase {
    private typealias Window = DaemonData.SubscriptionUsageWindow
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let copy = [
        "analytics_unavailable": "—", "analytics_subscriptions_provider_codex": "Codex",
        "analytics_subscriptions_provider_claude": "Claude", "analytics_limits_on_pace": "On pace",
        "analytics_limits_runs_out": "Runs out in {time}",
        "analytics_subscriptions_default_login": "Default login",
    ]

    private func weekly(used: Int, hoursLeft: Double) -> Window {
        Window(lane: "weekly", usedPermille: used, resetsAt: now.addingTimeInterval(hoursLeft * 3_600), durationMins: 10_080)
    }

    /// Half the week gone, a quarter used: lasts until the reset.
    func testUsingLessThanTheTimePassedIsOnPace() {
        XCTAssertEqual(InsightsLimitsRows.pace(weekly(used: 250, hoursLeft: 84), now: now), .onPace)
    }

    /// A quarter of the week gone, half used: runs out a quarter-week from
    /// now, well before the reset.
    func testUsingFasterThanTheTimePassedRunsOutBeforeTheReset() {
        let pace = InsightsLimitsRows.pace(weekly(used: 500, hoursLeft: 126), now: now)
        XCTAssertEqual(pace, .runsOut(now.addingTimeInterval(42 * 3_600)))
    }

    /// Too early in the window, or a window without a length, says nothing.
    func testNoPaceWithoutEnoughOfTheWindow() {
        XCTAssertNil(InsightsLimitsRows.pace(weekly(used: 100, hoursLeft: 167), now: now))
        XCTAssertNil(InsightsLimitsRows.pace(Window(lane: "weekly", usedPermille: 500), now: now))
        XCTAssertEqual(InsightsLimitsRows.pace(weekly(used: 1_000, hoursLeft: 10), now: now), .runsOut(now))
    }

    /// One row per login found (owner, 2026-10-28): an unmeasured login
    /// keeps its row with every figure the dash; unmeasured lanes are the
    /// dash too.
    func testRowsFillOnlyMeasuredCells() {
        let codex = DaemonData.SubscriptionUsageProvider(provider: "codex", enabled: true, logins: [
            .init(id: "a", label: "me@example.com", defaultLogin: true, state: "observed", windows: [
                Window(lane: "session", usedPermille: 400, resetsAt: now.addingTimeInterval(3_600), durationMins: 300),
                weekly(used: 250, hoursLeft: 84),
            ]),
            .init(id: "b", label: "other", state: "unavailable", reason: "auth_expired"),
        ])
        let claude = DaemonData.SubscriptionUsageProvider(provider: "claude", enabled: true, logins: [
            .init(id: "c", label: "c", state: "observed", windows: [weekly(used: 500, hoursLeft: 126)]),
        ])
        let all = InsightsLimitsRows.rows([codex, claude], now: now, copy: copy)
        XCTAssertEqual(all.map(\.account), ["Codex · Default login", "Codex · other", "Claude"])
        let unmeasured = all[1]
        XCTAssertFalse(unmeasured.measured)
        XCTAssertEqual([unmeasured.session, unmeasured.weekly, unmeasured.pace], ["—", "—", "—"])
        XCTAssertNil(unmeasured.sessionReset, "no reset row for a login not measured")
        XCTAssertNil(unmeasured.weeklyReset)
        XCTAssertFalse(unmeasured.paceWarns)
        XCTAssertEqual(unmeasured.loginId, "b")
        XCTAssertTrue(all[0].measured)
        let rows = [all[0], all[2]]
        XCTAssertEqual(rows[0].session, "60%")
        XCTAssertEqual(rows[0].weekly, "75%")
        XCTAssertEqual(rows[0].pace, "On pace")
        XCTAssertFalse(rows[0].paceWarns)
        // Claude here reports no session window: no session rows at all.
        XCTAssertNil(rows[1].session)
        XCTAssertNil(rows[1].sessionReset)
        XCTAssertEqual(rows[1].weekly, "50%")
        XCTAssertNotNil(rows[1].weeklyReset)
        XCTAssertTrue(rows[1].pace.hasPrefix("Runs out in "))
        XCTAssertTrue(rows[1].paceWarns)
    }

    func testMultipleLoginsNameTheDefaultAndPreserveRefreshTargets() {
        for provider in ["claude", "codex"] {
            let name = copy["analytics_subscriptions_provider_" + provider]!
            let logins: [DaemonData.SubscriptionUsageLogin] = [
                .init(id: "default", label: name, defaultLogin: true, state: "unknown"),
                .init(id: "personal-id", label: "Personal", state: "unknown"),
            ]
            let rows = InsightsLimitsRows.rows([
                .init(provider: provider, enabled: true, logins: logins),
            ], now: now, copy: copy)
            XCTAssertEqual(rows.map(\.account), ["\(name) · Default login", "\(name) · Personal"])
            XCTAssertEqual(rows.map(\.loginId), ["default", "personal-id"])
            XCTAssertEqual(rows.map(\.loginLabel), ["Default login", "Personal"])
            XCTAssertEqual(rows.map(\.provider), [provider, provider])
            XCTAssertEqual(Set(rows.map(\.id)).count, 2)
        }
    }

    func testSingleLoginUsesProviderTitleWithoutLosingRefreshTarget() {
        for provider in ["claude", "codex"] {
            let name = copy["analytics_subscriptions_provider_" + provider]!
            for isDefault in [true, false] {
                let login = DaemonData.SubscriptionUsageLogin(
                    id: isDefault ? "default" : "personal-id", label: "Personal",
                    defaultLogin: isDefault, state: "unknown")
                let rows = InsightsLimitsRows.rows([
                    .init(provider: provider, enabled: true, logins: [login]),
                ], now: now, copy: copy)
                XCTAssertEqual(rows.map(\.account), [name])
                XCTAssertEqual(rows.map(\.loginId), [login.id])
                XCTAssertEqual(rows.map(\.loginLabel), [isDefault ? "Default login" : "Personal"])
            }
        }
    }

    /// Owner, 2026-10-28: a login with both windows shows each window's
    /// reset on its own row; banked resets show only when known.
    func testEachWindowHasItsOwnResetAndBankedResetsShowOnlyWhenKnown() {
        let both = DaemonData.SubscriptionUsageProvider(provider: "claude", enabled: true, logins: [
            .init(id: "c", label: "c", state: "observed", windows: [
                Window(lane: "session", usedPermille: 400, resetsAt: now.addingTimeInterval(2 * 3_600), durationMins: 300),
                weekly(used: 250, hoursLeft: 84),
            ]),
        ])
        let row = InsightsLimitsRows.rows([both], now: now, copy: copy)[0]
        XCTAssertEqual(row.sessionReset, InsightsLimitsRows.duration(from: now, to: now.addingTimeInterval(2 * 3_600)))
        XCTAssertEqual(row.weeklyReset, InsightsLimitsRows.duration(from: now, to: now.addingTimeInterval(84 * 3_600)))
        XCTAssertNotEqual(row.sessionReset, row.weeklyReset)
        XCTAssertNil(row.banked)
        let codex = DaemonData.SubscriptionUsageProvider(provider: "codex", enabled: true, logins: [
            .init(id: "x", label: "x", state: "observed", windows: [weekly(used: 100, hoursLeft: 100)], bankedResets: 2),
        ])
        let codexRow = InsightsLimitsRows.rows([codex], now: now, copy: copy)[0]
        XCTAssertEqual(codexRow.banked, "2")
        XCTAssertNil(codexRow.session)
    }

    func testGeminiModelWindowsAndUnmeasuredGeminiOmitsFakeSessionWeeklyDashes() {
        var geminiCopy = copy
        geminiCopy["analytics_subscriptions_provider_gemini"] = "Gemini"
        geminiCopy["analytics_subscriptions_model"] = "Model limit"
        let gemini = DaemonData.SubscriptionUsageProvider(provider: "gemini", enabled: true, logins: [
            .init(id: "gemini-default", label: "Gemini", defaultLogin: true, state: "observed", windows: [
                Window(lane: "model", label: "Pro", usedPermille: 500, resetsAt: now.addingTimeInterval(12 * 3_600), durationMins: 1_440),
                Window(lane: "model", label: "Flash", usedPermille: 100, resetsAt: now.addingTimeInterval(12 * 3_600), durationMins: 1_440),
            ]),
            .init(id: "gemini-other", label: "Other", state: "unknown", reason: "not_checked"),
        ])
        let rows = InsightsLimitsRows.rows([gemini], now: now, copy: geminiCopy)
        XCTAssertEqual(rows.count, 2)
        let measured = rows[0]
        XCTAssertEqual(measured.account, "Gemini · Default login")
        XCTAssertNil(measured.session)
        XCTAssertNil(measured.weekly)
        XCTAssertEqual(measured.modelWindows.map(\.label), ["Pro", "Flash"])
        XCTAssertEqual(measured.modelWindows.map(\.remaining), ["50%", "90%"])
        XCTAssertEqual(measured.modelWindows.map(\.remainingPermille), [500, 900])
        XCTAssertNotNil(measured.modelWindows[0].reset)
        XCTAssertFalse(measured.paceWarns)
        XCTAssertEqual(measured.pace, "On pace")

        let fast = DaemonData.SubscriptionUsageProvider(provider: "gemini", enabled: true, logins: [
            .init(id: "gemini-fast", label: "Gemini", defaultLogin: true, state: "observed", windows: [
                Window(lane: "model", label: "Pro", usedPermille: 750, resetsAt: now.addingTimeInterval(12 * 3_600), durationMins: 1_440),
            ]),
        ])
        let fastRow = InsightsLimitsRows.rows([fast], now: now, copy: geminiCopy)[0]
        XCTAssertTrue(fastRow.paceWarns)
        XCTAssertTrue(fastRow.pace.hasPrefix("Runs out in "))

        let unmeasured = rows[1]
        XCTAssertFalse(unmeasured.measured)
        XCTAssertNil(unmeasured.session)
        XCTAssertNil(unmeasured.weekly)
        XCTAssertTrue(unmeasured.modelWindows.isEmpty)
    }
}
