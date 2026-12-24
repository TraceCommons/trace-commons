import SwiftUI
import TCDesign
import TCBridge
import TCShellCore

struct InsightsView: View {
    @State private var model: InsightsModel
    @State private var overviewModel: InsightsOverviewModel
    @State private var patternsModel: InsightsPatternsModel
    @State private var comparisonsModel: InsightsComparisonsModel
    @State private var benchmarksModel: InsightsBenchmarksModel
    @State private var skillsModel: InsightsSkillsModel
    /// The authoritative AppModel feature snapshot, passed by the window.
    /// Missing/older-daemon decisions default off at the caller boundary.
    private let isSkillsEnabled: Bool
    /// Home's figures, for Overview's credit tile; `nil` hides the tile.
    private let home: HomeStore?
    @State private var fallbackSubscriptionModel: SubscriptionUsageModel
    private let sharedSubscriptionModel: SubscriptionUsageModel?
    private var subscriptionModel: SubscriptionUsageModel { sharedSubscriptionModel ?? fallbackSubscriptionModel }
    @State private var tab: InsightsTab
    /// "Turn off" on the weekly summary card: the daemon's setting, its only
    /// switch. `nil` without a daemon.
    private let turnOffRecapCard: (@Sendable () async throws -> Void)?
    private let storeSelection: InsightsStoreSelection
    private let storeCopy: [String: String]
    /// Details' drill-down view; a usage card's "By project" opens it on
    /// By project (product owner, 2026-10-28).
    @State private var detailsView: InsightsCreditWords.Dimension = .folder
    /// The NEAR AI payout rail's streams, for the NEAR AI card's own-traces
    /// and referrals rows (referral spec section 6); `nil` without a daemon.
    private let payoutStreams: (@Sendable () async -> [PayoutStreamStatus]?)?
    @State private var earnings: [NearAiEarningsSplit.Row] = []
    /// The Monitor window's inspector, which shows Breakdown's details
    /// while Breakdown is on screen (owner, 2026-10-29).
    private let inspector: InsightsBreakdownInspector
    /// The get-started card's one action: Traces, on its folder list.
    /// `nil` draws no link.
    private let openTraces: (() -> Void)?
    private let openSkillsSettings: (() -> Void)?
    /// Reports an anonymous usage count (#1920); `nil` reports nothing
    /// (previews, renders in tests).
    private let recordUsage: ((UsageEvent) -> Void)?
    /// The sample under the get-started card, built the first time it is
    /// drawn (`InsightsSampleModels`); never the person's own models.
    @State private var sample: InsightsSampleModels?

    /// `daemon` is the app's live client, for the week from the daemon's
    /// counter pass (feed T); without one the window shows saved imports.
    @MainActor init(storeSelection: InsightsStoreSelection = .standard,
                    storeCopy: [String: String]? = TCInsights.copy(),
                    daemon: (any DaemonDataClient)? = nil,
                    subscriptions: SubscriptionUsageModel? = nil,
                    inspector: InsightsBreakdownInspector? = nil,
                    home: HomeStore? = nil,
                    payoutStreams: (@Sendable () async -> [PayoutStreamStatus]?)? = nil,
                    openTraces: (() -> Void)? = nil,
                    openSkillsSettings: (() -> Void)? = nil,
                    skills: InsightsSkillsModel? = nil,
                    isSkillsEnabled: Bool = false,
                    recordUsage: ((UsageEvent) -> Void)? = nil) {
        let router = InsightsServiceRouter(selection: storeSelection)
        var subscriptionReader: SubscriptionUsageModel.Reader? = daemon.map { client in
            { @Sendable refresh, interactive, provider, login in
                try await client.subscriptionUsage(refresh: refresh, interactive: interactive, provider: provider, login: login)
            }
        }
        var subscriptionWriter: SubscriptionUsageModel.Writer? = daemon.map { client in
            { @Sendable provider, on in try await client.setSubscriptionUsage(provider: provider, on: on) }
        }
        var subscriptions = subscriptions
        var service: InsightsModel.Service = { request in try await router.call(request) }
        var weekReader: InsightsModel.WeekReader? = daemon.map { client in
            { @Sendable isoWeek in try await client.insightsWeek(isoWeek: isoWeek) }
        }
        #if DEBUG
        // A design review's sample week, in place of the daemon's week and
        // the store's answers (`InsightsSampleWeek`).
        if InsightsSampleWeek.enabled {
            service = InsightsSampleWeek.service(fallback: service)
            weekReader = nil
            subscriptionReader = nil
            subscriptionWriter = nil
            subscriptions = nil
        }
        #endif
        var benchmarks: InsightsBenchmarksModel.Reader? = daemon.map { client in
            { @Sendable weeks, population in try await client.insightsBenchmarks(weeks: weeks, population: population) }
        }
        #if DEBUG
        if InsightsSampleWeek.enabled { benchmarks = nil }
        #endif
        let turnOff: (@Sendable () async throws -> Void)? = daemon.map { client in
            { @Sendable in _ = try await client.setInsightsRecapCard(false) }
        }
        self.init(storeSelection: storeSelection, storeCopy: storeCopy,
                  model: InsightsModel(service: service, weekReader: weekReader),
                  turnOffRecapCard: turnOff,
                  subscriptionModel: subscriptions,
                  subscriptionFallback: SubscriptionUsageModel(reader: subscriptionReader, writer: subscriptionWriter),
                  benchmarks: InsightsBenchmarksModel(reader: benchmarks),
                  inspector: inspector,
                  home: home,
                  payoutStreams: payoutStreams, openTraces: openTraces, openSkillsSettings: openSkillsSettings,
                  skills: skills ?? InsightsSkillsModel(
                    reader: daemon.map { client in { @Sendable refresh in try await client.insightsSkills(refresh: refresh) } },
                    writer: daemon.map { client in { @Sendable publisher, followed in
                        try await client.setSkillsFollow(publisherID: publisher, followed: followed)
                    } },
                    definitionReader: daemon.map { client in { @Sendable id in try await client.skillDefinition(skillID: id) } },
                    evidenceReader: daemon.map { client in { @Sendable reference in try await client.skillEvidence(sessionRef: reference) } },
                    copy: storeCopy ?? [:]), isSkillsEnabled: isSkillsEnabled, recordUsage: recordUsage)
    }

    /// The same view over models the caller built, so a caller that renders
    /// it can wait for the models it shows to be populated rather than for a
    /// timer. The models must be routed to `storeSelection`.
    @MainActor init(storeSelection: InsightsStoreSelection,
                    storeCopy: [String: String]?,
                    model: InsightsModel,
                    overviewModel: InsightsOverviewModel? = nil,
                    initialTab: InsightsTab = .overview,
                    turnOffRecapCard: (@Sendable () async throws -> Void)? = nil,
                    subscriptionModel: SubscriptionUsageModel? = nil,
                    subscriptionFallback: SubscriptionUsageModel? = nil,
                    benchmarks: InsightsBenchmarksModel? = nil,
                    inspector: InsightsBreakdownInspector? = nil,
                    home: HomeStore? = nil,
                    payoutStreams: (@Sendable () async -> [PayoutStreamStatus]?)? = nil,
                    openTraces: (() -> Void)? = nil,
                    openSkillsSettings: (() -> Void)? = nil,
                    skills: InsightsSkillsModel? = nil,
                    isSkillsEnabled: Bool = false,
                    recordUsage: ((UsageEvent) -> Void)? = nil) {
        self.isSkillsEnabled = isSkillsEnabled
        self.recordUsage = recordUsage
        self.inspector = inspector ?? InsightsBreakdownInspector()
        self.openTraces = openTraces
        self.openSkillsSettings = openSkillsSettings
        self.storeSelection = storeSelection
        self.storeCopy = storeCopy ?? [:]
        _model = State(initialValue: model)
        _overviewModel = State(initialValue: overviewModel ?? InsightsOverviewModel(service: model.service))
        _patternsModel = State(initialValue: InsightsPatternsModel(service: model.service))
        _comparisonsModel = State(initialValue: InsightsComparisonsModel(service: model.service))
        _benchmarksModel = State(initialValue: benchmarks ?? InsightsBenchmarksModel(reader: nil))
        _skillsModel = State(initialValue: skills ?? InsightsSkillsModel(copy: storeCopy ?? [:]))
        self.home = home
        self.sharedSubscriptionModel = subscriptionModel
        _fallbackSubscriptionModel = State(initialValue: subscriptionFallback ?? SubscriptionUsageModel())
        _tab = State(initialValue: initialTab)
        self.turnOffRecapCard = turnOffRecapCard
        self.payoutStreams = payoutStreams
    }

    /// The NEAR AI card's split, read each time Overview opens. A failed or
    /// absent read draws no rows: the split adds to the card and is never
    /// in place of it.
    private func loadEarnings() async {
        guard let payoutStreams,
              let copy = TCConsentCopy.referralCopyJSON().flatMap(ReferralCopy.decode(fromJSON:))
        else { return }
        let streams = await payoutStreams()
        earnings = NearAiEarningsSplit.rows(streams, copy: copy, money: ReferralMoney.format)
    }

    /// Older/missing snapshots show only the established Insights tabs.
    nonisolated static let shownTabs: [InsightsTab] = [.overview, .patterns, .benchmarks]

    nonisolated static func enabledShownTabs(isSkillsEnabled: Bool) -> [InsightsTab] {
        isSkillsEnabled ? shownTabs + [.skills] : shownTabs
    }

    private var visibleTab: InsightsTab {
        tab == .skills && !isSkillsEnabled ? .overview : tab
    }

    private var tabSelection: Binding<InsightsTab> {
        Binding(get: { visibleTab }, set: { tab = $0 })
    }

    /// Home's credit tile, the same figure and word as Home's.
    private var creditTile: (value: String, detail: String)? {
        guard let home, home.rollup != nil || home.credit != nil else { return nil }
        return HomeFormat.creditTile(final: home.rollup?.creditFinal, pending: home.rollup?.creditPending,
                                     accepted: home.rollup?.allTime?.accepted,
                                     submitted: home.rollup?.allTime?.submitted, credit: home.credit)
    }

    /// Whether the week's first answers are in: the daemon's week (or no
    /// daemon to ask) and the store's week.
    private var weekSettled: Bool {
        model.weekSettled && !overviewModel.busy && (overviewModel.shown != nil || overviewModel.failed)
    }

    /// Overview and Breakdown have no trace of the person's own to show
    /// (product owner, 2026-10-29): the week on screen and every kept week
    /// are empty.
    private var weekEmpty: Bool {
        weekSettled && !InsightsEmptyState.weekHasData(overviewModel.shown, history: model.counterWeek?.coreHistory)
    }

    /// Benchmarks has no kind of work with a trace in it.
    private var benchmarksEmpty: Bool {
        benchmarksModel.settled && !InsightsEmptyState.benchmarksHaveData(benchmarksModel.answer)
    }

    /// Whether the tab on screen draws the get-started card and the sample.
    private var showsSample: Bool {
        switch visibleTab {
        case .overview, .patterns: weekEmpty
        case .benchmarks: benchmarksEmpty
        case .skills: false
        }
    }

    private var getStarted: InsightsGetStarted {
        InsightsGetStarted(copy: model.copy, openTraces: openTraces)
    }

    @ViewBuilder
    var body: some View {
        if let refusal = storeSelection.refusal {
            GlassNotice(tone: .outside, title: storeCopy["insights_store_unavailable"] ?? "") {
                Text(refusalMessage(refusal))
            }
            .padding(GlassTokens.Space.s10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        } else {
            tabs
        }
    }

    /// The tab container. No Spend tab: a tab that cannot be used is
    /// hidden, not drawn greyed. Insights may show money (product owner,
    /// 2026-10-28, over owner decision D5): NEAR AI spend on Overview and
    /// Details, from the NEAR AI ledger's own charge. The NEAR AI balance
    /// stays on the Private AI tab. The models open and
    /// close with the container, not with a tab.
    private var tabs: some View {
        // The page is in the main pane, whose insets it shares: no inset of
        // its own across, so its cards get the pane's whole 408pt.
        VStack(alignment: .leading, spacing: 0) {
            // Overview, Breakdown and Benchmarks (product owner,
            // 2026-10-29). Breakdown's details are the inspector's.
            GlassSegmentedTabs(model.text("title"), selection: tabSelection,
                               segments: Self.enabledShownTabs(isSkillsEnabled: isSkillsEnabled).map {
                GlassSegment($0 == .skills ? skillsModel.text("skills_title") : model.text($0.copyKey), value: $0)
            })
            // A failed copy or snapshot read, on every tab.
            if let error = model.error { Text(error).foregroundStyle(GlassStatus.outside.textColor) }
            // No top inset of its own: the main pane's `contentTop` is the
            // gap under the tab bar on every tab (owner, 2026-10-19).
            switch visibleTab {
            case .overview where showsSample:
                if let sample {
                    InsightsOverviewTab(
                        model: sample.overview, comparisons: sample.comparisons, copy: model.copy, snapshots: [],
                        subscriptions: sample.subscriptions, usageByDay: sample.week?.usageByDay,
                        work: sample.week?.work, weekChanges: sample.week?.changeVsLastWeek,
                        getStarted: getStarted)
                    .task { await sample.load() }
                }
            case .patterns where showsSample:
                if let sample {
                    InsightsPatternsTab(model: sample.patterns, comparisons: sample.comparisons, copy: model.copy,
                                        week: sample.week, overview: sample.overview, inspector: inspector,
                                        getStarted: getStarted)
                }
            case .benchmarks where showsSample:
                if let sample {
                    InsightsBenchmarksTab(model: sample.benchmarks, copy: model.copy, getStarted: getStarted)
                }
            case .overview:
                InsightsOverviewTab(
                    model: overviewModel, comparisons: comparisonsModel, copy: model.copy,
                    snapshots: model.snapshots,
                    notice: model.counterPassNoticeKey.map(model.text),
                    subscriptions: subscriptionModel,
                    nearAiCredit: model.counterWeek?.nearAiCredit,
                    usageByDay: model.counterWeek?.usageByDay,
                    earnings: earnings,
                    showProjects: { detailsView = .folder; tab = .patterns },
                    work: model.counterWeek?.work,
                    weekChanges: model.counterWeek?.changeVsLastWeek,
                    creditTile: creditTile,
                    showBenchmarks: { tab = .benchmarks },
                    selectWeek: selectWeek,
                    openRecap: { if let week = comparisonsModel.openRecap() { selectWeek(week) } },
                    turnOffRecap: turnOffRecapCard.map { turnOff in
                        { Task { try? await turnOff(); await model.loadWeek() } }
                    })
                .task(id: ObjectIdentifier(subscriptionModel)) { await subscriptionModel.observe(readOnOpen: true) }
                .task { await loadEarnings() }
            case .patterns:
                InsightsPatternsTab(model: patternsModel, comparisons: comparisonsModel, copy: model.copy,
                                    selectWeek: selectWeek,
                                    week: model.counterWeek, detailsView: $detailsView,
                                    overview: overviewModel, inspector: inspector)
            case .benchmarks:
                InsightsBenchmarksTab(model: benchmarksModel, copy: model.copy)
            case .skills:
                InsightsSkillsTab(model: skillsModel, reviewSettings: openSkillsSettings)
            }
        }
        .onAppear { model.open() }
        .onAppear { overviewModel.open() }
        .onAppear { patternsModel.open() }
        .onAppear { showSampleWeekIfAsked() }
        // Breakdown's details are the inspector's while Breakdown is shown.
        .onChange(of: visibleTab, initial: true) { _, shown in showBreakdownDetail(shown) }
        // The sub-view on screen counts as opened (#1920): the one Insights
        // opens on, each time Insights comes on screen (`initial`), and each
        // one picked after. `visibleTab`, not `tab`: the Skills fallback
        // moves `tab` without changing what is drawn, and a redraw changes
        // neither. Skills has no count.
        .onChange(of: visibleTab, initial: true) { _, shown in
            if let event = Self.usageEvent(for: shown) { recordUsage?(event) }
        }
        .onChange(of: isSkillsEnabled, initial: true) { _, enabled in
            if !enabled, tab == .skills { tab = .overview }
        }
        // The sample is built only when it is first needed, and while it
        // shows, Insights asks again each minute, so the card and the
        // sample go as soon as the first trace is counted.
        .onChange(of: showsSample, initial: true) { _, shows in
            if shows, sample == nil { sample = InsightsSampleModels() }
            // The inspector reads the sample's days while the sample shows.
            showBreakdownDetail(visibleTab)
        }
        .task(id: showsSample) {
            guard showsSample else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(60))
                guard !Task.isCancelled else { return }
                await model.loadWeek()
                overviewModel.reload()
                await benchmarksModel.load()
            }
        }
        .onChange(of: model.snapshots.map(\.id)) { _, _ in
            overviewModel.reload()
            patternsModel.reload()
        }
        .onChange(of: model.counterWeek) { _, week in showCounterWeek(week) }
        // Snapshots saved while the app was in the background; a changed
        // list reloads Overview and Breakdown through the onChange above.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            model.reloadSnapshots()
        }
        .onDisappear {
            model.close(); overviewModel.close(); patternsModel.close(); comparisonsModel.clear()
            inspector.clear()
        }
    }

    /// Hands the inspector Breakdown's details while Breakdown is `shown`,
    /// and takes them back on any other tab.
    private func showBreakdownDetail(_ shown: InsightsTab) {
        guard shown == .patterns else { inspector.clear(); return }
        // The sample's Breakdown picks its own days, read from its own
        // Overview model, never the person's.
        let sampled = showsSample ? sample : nil
        inspector.show { [inspector, overviewModel, model] in
            InsightsBreakdownDetail(inspector: inspector, overview: sampled?.overview ?? overviewModel,
                                    copy: model.copy, snapshots: sampled == nil ? model.snapshots : [])
        }
    }

    /// Debug builds: the sample week as the daemon's week (feed T), when
    /// `TRACE_COMMONS_INSIGHTS_SAMPLE=1`, with its counted sessions behind
    /// Overview's Sessions breakdown.
    private func showSampleWeekIfAsked() {
        #if DEBUG
        guard InsightsSampleWeek.enabled,
              let overview = try? InsightsSampleWeek.weekOverview,
              let patterns = try? InsightsSampleWeek.weekPatterns else { return }
        overviewModel.showCounter(overview, sessions: try? InsightsSampleWeek.counterSessions)
        patternsModel.showCounter(patterns)
        comparisonsModel.load(counterWeeks: [], weekStart: InsightsSampleWeek.weekStart, recapCardEnabled: true)
        #endif
    }

    /// Put a week on screen in the feed showing: the daemon's for feed T,
    /// the saved snapshots' for feed S. Never both.
    private func selectWeek(_ weekStart: String) {
        if model.weekFeed == .counterPass, let iso = InsightsOverviewWords.isoWeek(weekStart) {
            Task { await model.loadWeek(isoWeek: iso) }
        } else {
            overviewModel.selectWeek(weekStart); patternsModel.selectWeek(weekStart)
        }
    }

    /// Feed T's week replaces the saved week in both tabs, its counted
    /// sessions back the Sessions card's drill-down, and its weekly figures
    /// go to the core for the lever and the summary card; `nil` (feed S)
    /// takes all of it away.
    private func showCounterWeek(_ week: DaemonData.InsightsWeek?) {
        overviewModel.showCounter(week?.coreOverview, sessions: week.flatMap(InsightsCounterSessions.init(week:)))
        patternsModel.showCounter(week?.corePatterns)
        comparisonsModel.load(counterWeeks: week?.coreHistory, weekStart: week?.weekStart,
                              recapCardEnabled: week?.recapCardEnabled ?? false)
    }

    private func refusalMessage(_ refusal: InsightsStoreSelection.Refusal) -> String {
        switch refusal {
        case .duplicateOption: return storeCopy["insights_store_duplicate"] ?? ""
        case .missingPath: return storeCopy["insights_store_missing_path"] ?? ""
        case .relativePath: return storeCopy["insights_store_relative_path"] ?? ""
        case .pathMissing: return storeCopy["insights_store_path_missing"] ?? ""
        case .notADirectory: return storeCopy["insights_store_not_directory"] ?? ""
        }
    }
}

extension InsightsView {
    /// The anonymous usage count for an Insights sub-view coming on screen
    /// (#1920). Breakdown is `patterns`. Skills is on no list, so it counts
    /// nothing. This app has no Sessions or Analyze tab, so
    /// `insights_sessions_opened` and `insights_analyze_opened` are not sent
    /// from here (a day's sessions open in Breakdown's inspector, which is
    /// not a sub-view of its own).
    nonisolated static func usageEvent(for tab: InsightsTab) -> UsageEvent? {
        switch tab {
        case .overview: .insightsOverviewOpened
        case .patterns: .insightsBreakdownOpened
        case .benchmarks: .insightsBenchmarksOpened
        case .skills: nil
        }
    }
}

/// The Insights window's tabs: Overview, Breakdown (`patterns`),
/// Benchmarks and Skills.
enum InsightsTab: Hashable {
    case overview, patterns, benchmarks, skills

    /// The copy key of the tab's name.
    var copyKey: String {
        switch self {
        case .overview: "analytics_tab_overview"
        case .patterns: "analytics_tab_patterns"
        case .benchmarks: "analytics_tab_benchmarks"
        case .skills: "analytics_tab_skills"
        }
    }
}
