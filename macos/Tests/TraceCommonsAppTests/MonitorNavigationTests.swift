@testable import TCShellCore
import XCTest
import AppKit

@testable import TraceCommonsApp

@MainActor
final class MonitorNavigationTests: XCTestCase {
    static let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("Sources/TraceCommonsApp")

    static func text(_ rel: String) throws -> String {
        try String(contentsOf: root.appendingPathComponent(rel), encoding: .utf8)
    }

    /// The Chat window draws under its hidden title bar. Without
    /// `.ignoresSafeArea(.container, edges: .top)` the content starts below
    /// a clear title-bar strip, and the window's close, minimize and zoom
    /// buttons float over whatever is behind the window (the Gateway's
    /// Chat in 1.0.36). `ChatWindowView` draws it itself, so the
    /// Chat app's scene has it; the Gateway has no Chat scene.
    func test_chatWindowsDrawUnderTheHiddenTitleBar() throws {
        let window = try Self.text("Views/Chat/ChatWindowView.swift")
        XCTAssertTrue(window.contains("""
                // Under the hidden title bar, as the Monitor's panes are.
                .ignoresSafeArea(.container, edges: .top)
            }
        """), "the Chat window leaves a clear strip under its title bar")
        XCTAssertTrue(try Self.text("Suite/SuiteApps.swift").contains("ChatWindowView(navigation: navigation)"))
        XCTAssertFalse(try Self.text("TraceCommonsAppMain.swift").contains("struct ChatScene: Scene {"))
    }

    /// The Chat app's sidebar opens with its title (`chatHeader`,
    /// `SuiteAppTitle`) under the window's bar, which holds the
    /// window's buttons and the sidebar button (Ron, 2026-12-09).
    func test_chatSidebarOpensWithTheAppTitle() throws {
        let sidebar = try Self.text("Views/Chat/ChatSidebarView.swift")
        let columnStart = try XCTUnwrap(sidebar.range(of: "private var sidebarColumn: some View {"))
        let columnBody = sidebar[columnStart.lowerBound...]
        let roleRange = try XCTUnwrap(columnBody.range(of: "if AppRole.current == .chat"))
        let headerRange = try XCTUnwrap(columnBody.range(of: "chatHeader"))
        let searchRange = try XCTUnwrap(columnBody.range(of: "searchField"))
        XCTAssertLessThan(roleRange.lowerBound, headerRange.lowerBound)
        XCTAssertLessThan(headerRange.lowerBound, searchRange.lowerBound)
        XCTAssertTrue(sidebar.contains("underBar(SuiteAppTitle(name: AppsManagerWords.chatName))"))
        XCTAssertFalse(sidebar.contains("windowControlsInset"))
        XCTAssertFalse(sidebar.contains("private var headerRow"))
    }

    /// The shared Chat sidebar keeps the mini App Launcher card,
    /// which only the Gateway's chat draws (never), and the
    /// Chat app's window passes the way to the launcher.
    func test_chatSidebarShowsMiniAppsLauncher() throws {
        let chatWindow = try Self.text("Views/Chat/ChatWindowView.swift")
        XCTAssertTrue(chatWindow.contains("onOpenApps: { NearAISuite.openLauncher(openWindow) }"))

        let sidebar = try Self.text("Views/Chat/ChatSidebarView.swift")
        XCTAssertTrue(sidebar.contains("miniAppsLauncherCard"))
        XCTAssertFalse(sidebar.contains("monitorLauncherCard"))
        XCTAssertTrue(sidebar.contains("AppsManagerWords.shortName"))
        XCTAssertTrue(sidebar.contains("AppsManagerWords.open"))
        XCTAssertTrue(sidebar.contains("AppsManagerWords.gatewayName"))
        XCTAssertTrue(sidebar.contains("AppsManagerEntry.partners"))
    }

    /// The screenshot hook pins its own appearance and draws the glass
    /// screens: no legacy palette, none of the views the cutover deletes.
    func test_screenshotsForceTheAppearanceWithoutTheLegacyPalette() throws {
        let hook = try Self.text("DebugScreenshot.swift")
        XCTAssertTrue(hook.contains("\"TRACE_COMMONS_APPEARANCE\""))
        XCTAssertTrue(hook.contains(".environment(\\.colorScheme"))
        XCTAssertNil(hook.range(of: #"\bTC\."#, options: .regularExpression), "the legacy palette is read")
        for legacy in ["QueueContent(", "CreditRecordView(", "WithdrawalConfirmationCapture(", "MenuBarContent("] {
            XCTAssertFalse(hook.contains(legacy), "\(legacy) is a legacy view")
        }
    }

    /// The Monitor's three stores read the app's live client, re-attached
    /// whenever the daemon restarts; sample data is debug-only and opt-in.
    func test_theMonitorUsesTheLiveClient() throws {
        let window = try Self.text("Views/MonitorWindowView.swift")
        XCTAssertFalse(window.contains("DaemonDataWiring.sample(choice.set)"), "a store is built on sample data")
        for store in ["traces", "inference", "home"] {
            XCTAssertTrue(
                window.contains("\(store).attach(client, awaiting: attachment.awaiting)"),
                "\(store) is never attached to the live client")
        }
        // Re-attached when the client changes AND when start-up ends, so a
        // daemon that never starts is said to be down rather than awaited.
        XCTAssertTrue(window.contains(".task(id: Attachment(model)) {"))
        XCTAssertTrue(window.contains("live = model.liveData.map(ObjectIdentifier.init)"))
        XCTAssertTrue(window.contains("awaiting = MonitorWindowView.awaitingDaemon(model.startup)"))
        // The function's body: from its signature to the next declaration.
        // The window is release code since R15, so sample data is
        // debug-only inside the function: a release build returns nil.
        let sample = try XCTUnwrap(window.range(of: "static func sampleClient()"))
        let end = try XCTUnwrap(window.range(of: "static func", range: sample.upperBound ..< window.endIndex))
        let body = window[sample.lowerBound ..< end.lowerBound]
        XCTAssertTrue(body.contains("TRACE_COMMONS_SAMPLE"))
        XCTAssertTrue(body.contains("DaemonDataWiring.sample(set)"))
        XCTAssertTrue(body.contains("#if DEBUG\n"), "sample data must be debug-only")
        XCTAssertTrue(body.contains("#else\n        return nil\n        #endif"), "a release build has no sample client")
    }

    // MARK: No client: the core is down, never empty and healthy

    func test_withNoClientTheTracesStoreIsCoreDown() async {
        let store = TracesStore(client: nil)
        await store.run()
        XCTAssertEqual(store.phase, .failed(.unreachable))
        XCTAssertNil(store.decisionsOwed)
    }

    func test_withNoClientTheHomeStoreIsCoreDown() async {
        let store = HomeStore(client: nil)
        await store.run()
        XCTAssertEqual(store.failures["status"], .unreachable)
        XCTAssertNil(store.status)
        XCTAssertEqual(HomeFormat.watchingState(store), .coreDown)
        XCTAssertEqual(MissionFormat.count(store.missions), "—")
    }

    func test_withNoClientTheInferenceStoreIsCoreDown() async {
        let store = InferenceStore(client: nil)
        await store.run()
        XCTAssertEqual(store.failures["inference_calls"], .unreachable)
        XCTAssertEqual(store.failures["harness_list"], .unreachable)
        XCTAssertNil(store.calls)
    }

    // MARK: At launch, before the daemon has started: loading, not down (G26)

    /// The Monitor opened before the daemon is up is normal start-up, not a
    /// fault: each store is loading, never "the watcher isn't answering".
    func test_whileTheDaemonStartsEachStoreIsLoadingNotDown() async {
        let traces = TracesStore(client: nil)
        traces.attach(nil, awaiting: true)
        await traces.run()
        XCTAssertEqual(traces.phase, .loading, "start-up is drawn as the core being down")
        XCTAssertNil(traces.decisionsOwed)

        let home = HomeStore(client: nil)
        home.attach(nil, awaiting: true)
        await home.run()
        XCTAssertTrue(home.failures.isEmpty, "start-up is drawn as the core being down")
        XCTAssertEqual(HomeFormat.watchingState(home), .loading)

        let inference = InferenceStore(client: nil)
        inference.attach(nil, awaiting: true)
        await inference.run()
        XCTAssertTrue(inference.failures.isEmpty, "start-up is drawn as the core being down")
        XCTAssertNil(inference.calls)
    }

    /// Only a daemon still starting is awaited. One that was refused, needs
    /// its folders, or has gone is down, and says so.
    func test_onlyAStartingDaemonIsAwaited() {
        XCTAssertTrue(MonitorWindowView.awaitingDaemon(.starting))
        XCTAssertFalse(MonitorWindowView.awaitingDaemon(.running))
        XCTAssertFalse(MonitorWindowView.awaitingDaemon(.needsRoots))
        XCTAssertFalse(MonitorWindowView.awaitingDaemon(.refused("no")))
    }

    // MARK: Attaching a new client: loading again, nothing from the old one as current

    func test_attachResetsEachStoreToLoading() async {
        let traces = TracesStore(client: SampleDaemonClient(.normalDay))
        await traces.load()
        XCTAssertEqual(traces.phase, .loaded)
        XCTAssertNotNil(traces.decisionsOwed)
        XCTAssertFalse(traces.tree.allSessions.isEmpty)
        traces.attach(SampleDaemonClient(.busyQueue))
        XCTAssertEqual(traces.phase, .loading)
        XCTAssertNil(traces.decisionsOwed, "the old daemon's count is not drawn as the new one's")
        XCTAssertTrue(traces.tree.tools.isEmpty, "the old daemon's folders are not drawn or acted on")
        XCTAssertTrue(traces.tree.allSessions.isEmpty)

        let home = HomeStore(client: SampleDaemonClient(.coreDown))
        await home.load()
        XCTAssertNotNil(home.failures["status"])
        home.attach(SampleDaemonClient(.normalDay))
        XCTAssertTrue(home.failures.isEmpty)
        XCTAssertNil(home.status)
        XCTAssertEqual(HomeFormat.watchingState(home), .loading)

        let inference = InferenceStore(client: SampleDaemonClient(.normalDay))
        await inference.load()
        XCTAssertNotNil(inference.calls)
        inference.attach(nil)
        XCTAssertNil(inference.calls)
        XCTAssertTrue(inference.failures.isEmpty)
        await inference.run()
        XCTAssertEqual(inference.failures["inference_calls"], .unreachable)
    }

    // MARK: A read the old client answers after attach is dropped

    /// A daemon restart while Home is reading: the old client's answers
    /// arrive after the new one was attached, and must not be drawn as its.
    func test_theHomeStoreDropsAReadTheOldClientAnswersAfterAttach() async {
        // Six of Home's seven reads reach the daemon (the Insights glance
        // joined them, owner 2026-10-12); missions is provisional.
        let entered = expectation(description: "every read reached the old daemon")
        entered.expectedFulfillmentCount = 6
        let gate = GatedTransport(.normalDay, entered: entered)
        let store = HomeStore(client: LiveDaemonClient(transport: gate))
        let loading = Task { await store.load() }
        await fulfillment(of: [entered], timeout: 10)
        store.attach(nil)
        gate.open()
        await loading.value
        XCTAssertNil(store.status, "the old daemon's status is drawn after a restart")
        XCTAssertNil(store.destinations)
        XCTAssertNil(store.history)
        XCTAssertNil(store.rollup)
        XCTAssertNil(store.credit)
        XCTAssertTrue(store.failures.isEmpty, "an old read's outcome is recorded against the new client")
    }

    func test_theInferenceStoreDropsAReadTheOldClientAnswersAfterAttach() async {
        // Five reads reach the daemon: harnesses, calls, destinations,
        // the Private AI switch (`get_settings`), and the real inference
        // summary. Only the retained legacy per-model summary is provisional.
        let entered = expectation(description: "every read reached the old daemon")
        entered.expectedFulfillmentCount = 5
        let gate = GatedTransport(.normalDay, entered: entered)
        let store = InferenceStore(client: LiveDaemonClient(transport: gate))
        let loading = Task { await store.load() }
        await fulfillment(of: [entered], timeout: 10)
        store.attach(nil)
        gate.open()
        await loading.value
        XCTAssertNil(store.calls, "the old daemon's calls are drawn after a restart")
        XCTAssertNil(store.harnesses)
        XCTAssertNil(store.destinations)
        XCTAssertNil(store.networkSummary, "the old daemon's inference summary is drawn after a restart")
        XCTAssertNil(store.privateAI, "the old daemon's Private AI switch is drawn after a restart")
        XCTAssertTrue(store.failures.isEmpty, "an old read's outcome is recorded against the new client")
    }

    // MARK: Traces: nothing the old daemon said survives an attach

    /// After a daemon restart the old daemon's refusals, notices and undo
    /// offers are not drawn on the new one's tab, and Undo never reaches it.
    func test_attachClearsTheOldDaemonsNoticesAndUndo() async throws {
        let store = TracesStore(client: SampleDaemonClient(.normalDay))
        await store.load()
        let id = try XCTUnwrap(store.tree.allSessions.first?.entryId)
        await store.perform(.contribute, on: id)
        XCTAssertNotNil(store.lastContributed)
        // The sample core refuses the cancel, so a refusal is kept.
        await store.perform(.undoContribute, on: id)
        XCTAssertNotNil(store.actionError)
        await store.perform(.keep, on: id)
        XCTAssertEqual(store.lastKept, id)
        await store.setSource(.codex, .watch(path: ""))
        XCTAssertFalse(store.writeErrors.isEmpty)
        let folder = TracesTree.FolderNode(id: "p1", label: "docs", mode: .ask, offerableModes: [.ask, .ignore], sessions: [])
        await store.setFolderMode(folder, .ignore, promised: 3)
        XCTAssertNotNil(store.folderNotice)

        store.attach(SampleDaemonClient(.busyQueue))
        XCTAssertNil(store.lastContributed, "the old daemon's Undo would send cancel to the new one")
        XCTAssertNil(store.lastKept)
        XCTAssertNil(store.actionError)
        XCTAssertTrue(store.writeErrors.isEmpty)
        XCTAssertNil(store.folderNotice)
        XCTAssertTrue(store.acting.isEmpty)
        XCTAssertTrue(store.writing.isEmpty)
    }

    /// A gated old client, a write started on it, then a restart (attach)
    /// before the old daemon answers.
    private func staleWrite(
        _ write: @escaping @MainActor (TracesStore) async -> Void
    ) async -> TracesStore {
        let entered = expectation(description: "the write reached the old daemon")
        entered.assertForOverFulfill = false
        let gate = GatedTransport(.normalDay, entered: entered)
        let store = TracesStore(client: LiveDaemonClient(transport: gate))
        let writing = Task { await write(store) }
        await fulfillment(of: [entered], timeout: 10)
        store.attach(nil)
        gate.open()
        await writing.value
        return store
    }

    func test_aReviewActionTheOldDaemonRefusesAfterAttachIsDropped() async {
        // `cancel` is refused by the sample transport.
        let store = await staleWrite { await $0.perform(.undoContribute, on: "e1") }
        XCTAssertNil(store.actionError, "the old daemon's refusal is drawn on the new one's tab")
        XCTAssertTrue(store.acting.isEmpty)
        XCTAssertEqual(store.phase, .loading, "a stale answer moved the new client's tab")
    }

    func test_aReviewActionTheOldDaemonTakesAfterAttachIsDropped() async {
        let store = await staleWrite { await $0.perform(.keep, on: "e1") }
        XCTAssertNil(store.lastKept, "the old daemon's undo is offered against the new one")
        XCTAssertNil(store.actionError)
        XCTAssertEqual(store.phase, .loading)
    }

    func test_aSourceWriteTheOldDaemonRefusesAfterAttachIsDropped() async {
        // `set_settings` is refused by the sample transport.
        let store = await staleWrite { await $0.setSource(.codex, .off) }
        XCTAssertTrue(store.writeErrors.isEmpty, "the old daemon's refusal is drawn beside the new one's row")
        XCTAssertTrue(store.writing.isEmpty)
        XCTAssertEqual(store.phase, .loading)
    }

    func test_aFolderWriteTheOldDaemonAnswersAfterAttachIsDropped() async {
        let folder = TracesTree.FolderNode(id: "p1", label: "docs", mode: .ask, offerableModes: [.ask, .ignore], sessions: [])
        let store = await staleWrite { await $0.setFolderMode(folder, .ignore, promised: 3) }
        XCTAssertNil(store.folderNotice, "the old daemon's notice is drawn on the new one's tab")
        XCTAssertTrue(store.writeErrors.isEmpty)
        XCTAssertTrue(store.writing.isEmpty)
        XCTAssertEqual(store.phase, .loading)
    }

    // MARK: The live client's provisional methods (notAvailableYet)

    /// The live client throws `notAvailableYet` for the provisional methods
    /// (Zaki's C3). The stores draw those as absent, never as a failure
    /// that hides the rest and never as zero or healthy.
    func test_theInferenceStoreDrawsAProvisionalSummaryAsAbsent() async {
        let store = InferenceStore(client: LiveDaemonClient(transport: SampleTransport(.normalDay)))
        await store.load()
        XCTAssertNil(store.summary)
        XCTAssertNil(store.failures["inference_summary"])
        XCTAssertNotNil(store.calls, "the calls stand without the summary")
    }

    func test_theHomeStoreDrawsAProvisionalCatalogueAsAbsent() async {
        let store = HomeStore(client: LiveDaemonClient(transport: SampleTransport(.normalDay)))
        await store.load()
        XCTAssertNil(store.missions)
        XCTAssertNil(store.failures["mission_catalogue"])
        XCTAssertEqual(MissionFormat.count(store.missions), "—", "an unread catalogue is a dash, never 0")
        XCTAssertNotNil(store.status)
    }

    func test_theTracesStoreLoadsOverTheLiveClient() async {
        let store = TracesStore(client: LiveDaemonClient(transport: SampleTransport(.normalDay)))
        await store.load()
        XCTAssertEqual(store.phase, .loaded)
    }

    // MARK: Opening the Monitor from outside (Review Focus 4)

    func test_aRequestBeforeTheHandlerIsReplayedOnce() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        var opened: [MonitorDestination?] = []
        OpenMonitor.request(.traces(entryId: nil))
        OpenMonitor.request(.settings(.compute))
        XCTAssertTrue(opened.isEmpty)
        OpenMonitor.handler = { destination, _ in opened.append(destination) }
        XCTAssertEqual(opened.count, 1, "a held request replays exactly once")
        XCTAssertEqual(opened.first, .settings(.compute), "the last destination wins")
        OpenMonitor.request(nil)
        XCTAssertEqual(opened.count, 2)
        XCTAssertEqual(opened.last, .some(nil))
        // A handler installed again replays nothing: the hold was spent.
        OpenMonitor.handler = { destination, _ in opened.append(destination) }
        XCTAssertEqual(opened.count, 2, "a held request replays once, not once per handler")
    }

    /// A request with no destination (a Dock click, an invite link) is held
    /// as a request, not dropped because it carries no destination.
    func test_aRequestWithNoDestinationIsHeldToo() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        var opened: [MonitorDestination?] = []
        OpenMonitor.request()
        OpenMonitor.handler = { destination, _ in opened.append(destination) }
        XCTAssertEqual(opened.count, 1)
        XCTAssertEqual(opened.first, .some(nil))
    }

    /// A foreground launch must open its window without a second Dock click.
    /// The delegate can beat the SwiftUI launcher; the request stays queued.
    func test_theFirstActivationOpensTheWindowOnceEvenBeforeTheLauncherExists() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        let delegate: NSApplicationDelegate = AppDelegate()
        let notification = Notification(name: NSApplication.didBecomeActiveNotification)
        delegate.applicationDidBecomeActive?(notification)
        delegate.applicationDidBecomeActive?(notification)
        var activations: [Bool] = []
        OpenMonitor.handler = { _, activate in activations.append(activate) }
        XCTAssertEqual(activations, [true], "a foreground launch opens and activates the window")
        delegate.applicationDidBecomeActive?(notification)
        XCTAssertEqual(activations, [true], "switching back after closing the window must not reopen it")
    }

    func test_initialActivationPreservesAndActivatesAPendingDestination() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        let delegate: NSApplicationDelegate = AppDelegate()
        OpenMonitor.request(.traces(entryId: "entry-7"), activate: false)
        delegate.applicationDidBecomeActive?(Notification(name: NSApplication.didBecomeActiveNotification))
        var opened: [MonitorDestination?] = []
        var activations: [Bool] = []
        OpenMonitor.handler = { destination, activate in
            opened.append(destination)
            activations.append(activate)
        }
        XCTAssertEqual(opened, [.traces(entryId: "entry-7")])
        XCTAssertEqual(activations, [true], "a queued quiet request becomes a foreground one")
    }

    /// An explicit opener already raised its requested place. In particular,
    /// Settings must not acquire an unrelated Monitor window on activation.
    func test_anExplicitOpeningSatisfiesTheInitialActivation() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        let delegate: NSApplicationDelegate = AppDelegate()
        var opened: [MonitorDestination?] = []
        OpenMonitor.handler = { destination, activate in
            opened.append(destination)
            if activate {
                // Activation can reenter the delegate before the opener returns.
                delegate.applicationDidBecomeActive?(Notification(name: NSApplication.didBecomeActiveNotification))
            }
        }
        OpenMonitor.request(.settings(.compute))
        XCTAssertEqual(opened, [.settings(.compute)])
    }

    func test_aBackgroundLaunchOpensNothingUntilTheFirstActivation() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        let delegate: NSApplicationDelegate = AppDelegate()
        var activations: [Bool] = []
        OpenMonitor.handler = { _, activate in activations.append(activate) }
        XCTAssertTrue(activations.isEmpty)
        delegate.applicationDidBecomeActive?(Notification(name: NSApplication.didBecomeActiveNotification))
        XCTAssertEqual(activations, [true])
    }

    /// A held request keeps whether it activates: the launch's own request
    /// replays as quietly as it was made (R-44).
    func test_aHeldRequestKeepsWhetherItActivates() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        var activations: [Bool] = []
        OpenMonitor.request(activate: false)
        OpenMonitor.handler = { _, activate in activations.append(activate) }
        XCTAssertEqual(activations, [false])
        OpenMonitor.request(.inference)
        XCTAssertEqual(activations, [false, true], "every other opener activates as before")
    }

    /// The launch's own request (R-44, owner decision 2026-10-05): first
    /// run, activated and alone (the Monitor SwiftUI may have opened is
    /// closed); the Monitor, quietly, over a refused daemon; for an
    /// onboarded install, the Monitor in front on a launch the person
    /// started and nothing on a quiet one. `LaunchRoutingTests` covers the
    /// choice itself.
    func test_theLaunchOpensFirstRunAloneOrNothing() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("""
                OpenMonitor.handler = { destination, activate in
                    appDelegate.showAgain()
                    if activate { NSApp.activate(ignoringOtherApps: true) }
                    open(destination)
                }
        """))
        XCTAssertTrue(main.contains("""
                switch opening {
                case .firstRun:
                    dismissWindow(id: WindowID.chat)
                    dismissWindow(id: WindowID.monitor)
                    OpenMonitor.request()
                case .monitor:
                    OpenMonitor.request(activate: false)
                case .focusedMonitor:
        """), "first run must open alone, and a refused daemon's Monitor quietly")
        // The Gateway's launch opens the Monitor, which has no
        // Chat there (`NearAISuite.gatewayHasChat`; Ron, 2026-12-09).
        XCTAssertTrue(main.contains("""
                    guard !NSApp.windows.contains(where: { $0.isVisible && $0.styleMask.contains(.titled) }) else { return }
                    OpenMonitor.request()
                case .focusedChat:
        """), "a launch the person started opens the Monitor in front unless a window is up")
        XCTAssertTrue(main.contains("""
                    let replaced = dismissAutoOpenedMonitor()
                    guard !NSApp.windows.contains(where: {
                        $0.isVisible && $0.styleMask.contains(.titled)
                            && !(replaced && Self.matchesWindowID($0, id: WindowID.monitor))
                    }) else { return }
                    OpenMonitor.request()
                case .nothing:
        """), "where Chat is primary, a foreground launch opens it unless another titled window is up")
        XCTAssertTrue(main.contains("""
                    if LaunchRouting.chatPrimary, dismissAutoOpenedMonitor() {
                        OpenMonitor.request(activate: false)
                    }
                case .wait:
                    break
                }
        """), "a quiet launch opens nothing; with no Chat the Monitor macOS 14 opened stays")
        XCTAssertTrue(main.contains("""
                if #available(macOS 15, *) { return false }
        """), "only the Monitor macOS 14 opens by itself gives way to Chat")
        XCTAssertFalse(main.contains("launchActivates"), "the launch no longer opens a quiet window for an onboarded install")
    }

    /// From macOS 15 SwiftUI does not open Chat or Monitor by itself at launch;
    /// the policy is a type chosen once at entry, because `SceneBuilder`
    /// cannot branch on availability with an `else`. The floor is macOS 14,
    /// which keeps SwiftUI's own launch window.
    func test_theMonitorsOwnLaunchIsSuppressedFromMacOS15() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("""
                if #available(macOS 15, *) {
                    TraceCommonsShell<PrimaryLaunchSuppressed>.main()
                } else {
                    TraceCommonsShell<PrimaryLaunchAutomatic>.main()
                }
        """))
        XCTAssertTrue(main.contains("monitor.defaultLaunchBehavior(.suppressed)"))
        XCTAssertEqual(main.components(separatedBy: "defaultLaunchBehavior(.suppressed)").count - 1, 1,
                       "only the Monitor is suppressed; first run, Settings and About keep their modifiers")
        // macOS 14 opens the first window scene by itself: the Monitor.
        let monitorScene = try XCTUnwrap(main.range(of: "PrimaryLaunch.launchMonitor(MonitorScene("))
        let firstRunScene = try XCTUnwrap(main.range(of: "FirstRunScene(model: model"))
        XCTAssertLessThan(monitorScene.lowerBound, firstRunScene.lowerBound, "the Monitor is the first window scene")
        // The Gateway has no chat window (Ron, 2026-12-09): no scene, so
        // nothing can open one and macOS cannot restore one.
        XCTAssertFalse(main.contains("ChatWindowView("), "Chat is an app of its own (`NearAIChatShell`)")
        XCTAssertEqual(main.components(separatedBy: "Window(\"Monitor\", id: WindowID.monitor)").count - 1, 1,
                       "one Monitor scene, inside the policy's reach")
        XCTAssertEqual(main.components(separatedBy: "@main").count - 1, 1)
        // New Chat and Chat are in MonitorCommands only where the Gateway
        // has Chat, which it never does (Ron, 2026-12-09).
        XCTAssertTrue(main.contains("""
                if NearAISuite.gatewayHasChat {
                    CommandGroup(replacing: .newItem) {
                        Button(ChatWords.newChat) {
        """))
    }

    /// The Launcher holds a request made before the core has said, and
    /// opens its window when the core answers or the deadline passes.
    func test_theLauncherHoldsARequestUntilTheCoreAnswers() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("""
                if LaunchRouting.holdsForCore(destination, onboardingKnown: model.onboardingKnown) {
                    recordDestination(destination)
                    heldDestination = destination
                    holdForCore()
                    return
                }
        """), "a request before the core answers must wait, keeping its destination")
        XCTAssertTrue(main.contains("""
                    .onChange(of: snap.onboardingKnown) { _, known in
                        if known { releaseHeldRequest() }
                    }
        """), "the core's answer must release a held request")
        XCTAssertTrue(main.contains("""
                    try? await Task.sleep(for: LaunchRouting.coreAnswerDeadline)
                    guard heldForCore else { return }
                    let destination = heldDestination
                    heldForCore = false
                    heldDestination = nil
                    let openChat = LaunchRouting.chatPrimary && (destination == nil || destination?.isChat == true)
                    openWindow(id: openChat ? WindowID.chat : WindowID.monitor)
        """), "a slow core must still put a window on screen")
    }

    /// Before the core has said whether onboarding is required, the routing
    /// answer is the Monitor (the Gateway has no Chat:
    /// `LaunchRouting.chatPrimary`), which waits on the core and then applies
    /// its own gate; it is never routed from the placeholder status, which
    /// reads as onboarding required. The Launcher holds most of these
    /// requests first (`LaunchRouting.holdsForCore`).
    func test_aRequestBeforeTheCoreAnswersOpensTheMonitor() {
        XCTAssertFalse(LaunchRouting.chatPrimary)
        for destination: MonitorDestination? in [nil, .traces(entryId: nil), .traces(entryId: "entry-7"),
                                                  .home(.history), .inference, .settings(.compute)] {
            let opening = LaunchRouting.opening(destination, startup: .running, requiresOnboarding: true, onboardingKnown: false)
            XCTAssertEqual(opening.window, destination?.settingsSection == nil ? .monitor : nil, String(describing: destination))
            XCTAssertEqual(opening.settings, destination?.settingsSection, String(describing: destination))
        }
    }

    /// Finishing first run hands off to the destination an earlier opener
    /// left waiting, and to Home only when none did (the Gateway has no
    /// Chat).
    func test_theFirstRunHandOffKeepsAPendingDestination() {
        XCTAssertEqual(LaunchRouting.handOff(pending: .traces(entryId: "entry-7")), .traces(entryId: "entry-7"))
        XCTAssertEqual(LaunchRouting.handOff(pending: .inference), .inference)
        XCTAssertEqual(LaunchRouting.handOff(pending: nil), .home(.overview))
    }

    /// With no request before it, installing the handler opens nothing.
    func test_noRequestNoReplay() {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        var opened = 0
        OpenMonitor.handler = { _, _ in opened += 1 }
        XCTAssertEqual(opened, 0)
    }

    /// First run wins while onboarding is required, for every destination
    /// but Inference: Private AI sign-in is reachable before Commons
    /// enrollment, as the legacy window allowed (R-38). Home, Traces and a
    /// plain request still open first run; a Settings destination opens
    /// Settings alone (`LaunchRoutingTests`).
    func test_firstRunWinsWhileOnboardingIsRequiredExceptForInference() {
        let table: [(MonitorDestination?, LaunchRouting.Window)] = [
            (nil, .firstRun),
            (.inference, .monitor),
            (.home(.overview), .firstRun),
            (.home(.history), .firstRun),
            (.insights, .firstRun),
            (.traces(entryId: nil), .firstRun),
            (.traces(entryId: "entry-7"), .firstRun),
        ]
        for (destination, window) in table {
            XCTAssertEqual(LaunchRouting.window(for: destination, startup: .running, requiresOnboarding: true, onboardingKnown: true), window,
                           String(describing: destination))
            XCTAssertEqual(LaunchRouting.opening(destination, startup: .running, requiresOnboarding: true, onboardingKnown: true).window, window,
                           String(describing: destination))
            XCTAssertEqual(LaunchRouting.window(for: destination, startup: .running, requiresOnboarding: false, onboardingKnown: true), .monitor,
                           String(describing: destination))
        }
    }

    /// While onboarding is required the Monitor shows the Inference tab
    /// and nothing else, whatever tab was restored.
    func test_onlyInferenceIsShownWhileOnboardingIsRequired() {
        XCTAssertEqual(MonitorWindowView.Tab.shown(requiresOnboarding: true), [.inference])
        XCTAssertEqual(MonitorWindowView.Tab.shown(requiresOnboarding: false), MonitorWindowView.Tab.allCases)
        for tab in MonitorWindowView.Tab.allCases {
            XCTAssertEqual(MonitorWindowView.shownTab(tab, requiresOnboarding: true), .inference)
            XCTAssertEqual(MonitorWindowView.shownTab(tab, requiresOnboarding: false), tab)
        }
    }

    /// A quit refusal lands on Compute whatever onboarding says, in Settings
    /// alone: no Monitor or first run behind it (M3 of #1242's review).
    func test_aQuitRefusalOpensComputeWhateverOnboardingSays() {
        for requires in [true, false] {
            let opening = LaunchRouting.opening(.settings(.compute), startup: .running, requiresOnboarding: requires, onboardingKnown: true)
            XCTAssertEqual(opening.settings, .compute, "requiresOnboarding \(requires)")
            XCTAssertNil(opening.window, "requiresOnboarding \(requires)")
        }
        for destination: MonitorDestination? in [nil, .inference, .traces(entryId: nil), .home(.history)] {
            XCTAssertNil(LaunchRouting.opening(destination, startup: .running, requiresOnboarding: false, onboardingKnown: true).settings,
                         "\(String(describing: destination)) opens Settings")
        }
    }

    /// The launcher opens Settings from the opening's section after (outside)
    /// the window switch, so no window choice can skip it; the request's
    /// destination is left through `navigation.leave`, which keeps one
    /// already waiting.
    func test_theLauncherOpensSettingsOutsideTheWindowSwitch() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("""
                recordDestination(destination)
                let opening = LaunchRouting.opening(
                    destination, startup: model.startup, requiresOnboarding: model.requiresOnboarding,
                    onboardingKnown: model.onboardingKnown)
                switch opening.window {
                case .firstRun: openWindow(id: WindowID.firstRun)
                case .chat: openWindow(id: WindowID.chat)
                case .monitor: openWindow(id: WindowID.monitor)
                case nil: break
                }
                // A Settings destination opens the Settings window at the section
                // (owner, 2026-10-08: Settings is its own window).
                if let section = opening.settings {
                    navigation.requestSettings(at: section)
                    openWindow(id: WindowID.settings)
                }
            }
        """), "Settings must open from the opening, outside the window switch")
    }

    /// Each destination lands on its tab; Inference reveals the inspector,
    /// where the Private AI switch and sign-in are; a session's id selects
    /// it and shows its review.
    func test_eachDestinationLandsOnItsTab() {
        var tab = MonitorWindowView.Tab.home
        var page = HomeTabView.Page.overview
        var session: MonitorSelection?
        var inspector = false
        var missions = false
        func land(_ destination: MonitorDestination) {
            MonitorWindowView.land(destination, tab: &tab, homePage: &page,
                                   selection: &session, showsInspector: &inspector,
                                   missionsEnabled: missions)
        }

        // Missions are hidden by default (owner, 2026-10-16): a mission page
        // lands on the overview. The shown case is below.
        land(.home(.missions))
        XCTAssertEqual(tab, .home)
        XCTAssertEqual(page, .overview)
        land(.home(.missionDrafts))
        XCTAssertEqual(page, .overview)
        missions = true

        land(.inference)
        XCTAssertEqual(tab, .inference)
        XCTAssertFalse(inspector, "the inspector stays closed on Inference (owner, 2026-10-09)")

        inspector = false
        land(.traces(entryId: nil))
        XCTAssertEqual(tab, .traces)
        XCTAssertNil(session, "no id selects nothing")
        XCTAssertFalse(inspector)

        land(.traces(entryId: "entry-7"))
        XCTAssertEqual(session, .session(entryID: "entry-7"))
        XCTAssertTrue(inspector)

        // History lives on Traces (owner, 2026-10-12).
        land(.home(.history))
        XCTAssertEqual(tab, .traces)
        XCTAssertNotEqual(page, .history)

        land(.home(.missions))
        XCTAssertEqual(tab, .home)
        XCTAssertEqual(page, .missions)

        // Settings is the Monitor's modal: the tabs stay as they were.
        land(.settings(.compute))
        XCTAssertEqual(tab, .home)
        XCTAssertEqual(page, .missions)
    }

    func test_onlySettingsDestinationsNameASettingsSection() {
        XCTAssertEqual(MonitorDestination.settings(.compute).settingsSection, .compute)
        XCTAssertEqual(MonitorDestination.settings(.watchedFolders).settingsSection, .watchedFolders)
        for destination: MonitorDestination in [.inference, .traces(entryId: nil), .traces(entryId: "x"),
                                                .home(.overview), .home(.history)] {
            XCTAssertNil(destination.settingsSection, "\(destination) opens Settings")
        }
    }

    /// The glass strip and panel are the only menu-bar item; the AppKit
    /// menu, its label and the env flag that chose between them are gone,
    /// and the pause words are all `MenuBarView.swift` keeps (D-12).
    func test_theGlassMenuBarIsTheOnlyMenuBarItem() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertFalse(main.contains("TRACE_COMMONS_GLASS_MENU"))
        XCTAssertFalse(main.contains("MenuBarContent("))
        XCTAssertFalse(main.contains("MenuBarLabel("))
        // The one item takes no arguments: no `isInserted:` to swap it out.
        XCTAssertEqual(main.components(separatedBy: "MenuBarExtra {").count - 1, 1, "exactly one menu-bar item")
        XCTAssertFalse(main.contains("MenuBarExtra("))
        XCTAssertTrue(main.contains(".menuBarExtraStyle(.window)"))
        XCTAssertTrue(main.contains("MenuBarGlassPanel(navigation: navigation, store: menuPanel)"))
        XCTAssertTrue(main.contains("MenuBarStripLabel(model: model, store: menuPanel)"))
        // R15: a release build draws the same panel and strip; no branch
        // of its own stands in for them (ruling R-35's transitional
        // `#else` is gone).
        XCTAssertFalse(main.contains("Transitional (ruling R-35)"))
        XCTAssertFalse(main.contains("GlassMenuBarStrip(columns: [], condition: .unavailable, badge: nil)"))
        let menu = try Self.text("Views/MenuBarView.swift")
        XCTAssertFalse(menu.contains("struct MenuBarContent"))
        XCTAssertFalse(menu.contains("struct MenuBarLabel"))
        XCTAssertFalse(menu.contains("struct MenuBarGlyph"))
        XCTAssertFalse(menu.contains("enum Format"))
        XCTAssertTrue(menu.contains("enum MenuBarWords"))
        let panel = try Self.text("Views/Monitor/MenuBarGlassPanel.swift")
        XCTAssertFalse(panel.contains("MenuBarContent."))
        // The panel holds the navigation only to ask for the Settings modal
        // (#1241 Task 10); every window it opens goes through OpenMonitor.
        XCTAssertFalse(panel.contains("navigation.section"), "the panel opens through OpenMonitor")
        XCTAssertTrue(panel.contains("navigation.requestSettings()"))
        // No Private AI pill (owner, 2026-10-19), so no tray write.
        XCTAssertFalse(panel.contains("PrivateInferenceTray.perform("))
        XCTAssertTrue(panel.contains("MenuBarWords.pauseUntil(index)"))
    }

    /// The tray may turn Private AI off and may not turn it on: off writes
    /// and opens the destination, on only opens it.
    func test_theTrayTurnsItOffAndOpensToTurnOn() {
        var turnedOff = 0, opened = 0
        PrivateInferenceTray.perform(on: false, turnOff: { turnedOff += 1 }, open: { opened += 1 })
        XCTAssertEqual(turnedOff, 0)
        XCTAssertEqual(opened, 1)
        PrivateInferenceTray.perform(on: true, turnOff: { turnedOff += 1 }, open: { opened += 1 })
        XCTAssertEqual(turnedOff, 1)
        XCTAssertEqual(opened, 2)
    }

    /// Every outside opener goes through OpenMonitor; nothing names the
    /// deleted main window's opener. (`LegacyShellRetiredTests` pins that
    /// `WindowID.main` left with the legacy window.)
    func test_everyOpenerUsesOpenMonitor() throws {
        let delegate = try Self.text("AppDelegate.swift")
        XCTAssertTrue(delegate.contains("OpenMonitor.request(.settings(.compute))"), "quit refusal must land on Compute")
        XCTAssertTrue(delegate.contains("if !hasVisibleWindows { OpenMonitor.request() }"), "Dock reopen")
        XCTAssertTrue(delegate.contains("NSApp.activate(ignoringOtherApps: true)\n            OpenMonitor.request()\n"),
                      "an invite link opens the Monitor")
        XCTAssertTrue(delegate.contains("D-14"), "the invite-link comment must say a deep link only opens the Monitor")
        XCTAssertFalse(delegate.contains("OpenMainWindow"))
        XCTAssertFalse(delegate.contains("navigation?.section"))
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("Notifier.shared.onReview = { OpenMonitor.request(.traces(entryId: nil)) }"))
        XCTAssertTrue(main.contains("TRACE_COMMONS_SHOW_WINDOW"))
        XCTAssertTrue(main.contains("OpenMonitor.handler = { destination, activate in"))
        XCTAssertTrue(main.contains("destination, startup: model.startup, requiresOnboarding: model.requiresOnboarding,"))
        XCTAssertTrue(main.contains("MonitorWindowView(navigation: navigation, insightsStoreSelection: insightsStoreSelection, missionDrafts: missionDrafts)"))
        XCTAssertFalse(main.contains("OpenMainWindow"))
        let panel = try Self.text("Views/Monitor/MenuBarGlassPanel.swift")
        XCTAssertFalse(panel.contains("MainWindowView.Section"))
        XCTAssertFalse(panel.contains("openMain("))
        XCTAssertTrue(panel.contains("OpenMonitor.request(destination)"))
        // Recent activity (History) and Manage rules are gone (owner,
        // 2026-10-19); a tool opens the Private AI tab at its dialog.
        for needle in ["open(.inference)", "open(.traces(entryId: nil))", "model.pendingManagedLaunch = tool"] {
            XCTAssertTrue(panel.contains(needle), "the menu panel never opens \(needle)")
        }
        for gone in ["open(.home(.history))", "MenuWords.manageRules"] {
            XCTAssertFalse(panel.contains(gone), "the menu panel opens \(gone) again")
        }
        // Settings' Private AI section holds the switch and the tools now
        // (owner, 2026-10-10): no pointer back to the Monitor.
        let pointer = try Self.text("Views/Settings/PrivateAISection.swift")
        XCTAssertFalse(pointer.contains("OpenMonitor.request(.inference)"))
        // The Monitor consumes the destination on an always-present
        // container, initially too, per request rather than per value, and
        // lands Inference on its inspector.
        let window = try Self.text("Views/MonitorWindowView.swift")
        XCTAssertTrue(window.contains(".glassWindow()\n        .onAppear { model.refreshAll() }\n"
            + "        // The app's own reads (settings, the tools, the credential, the\n"
            + "        // change log) refresh when someone looks, on this always-present\n"
            + "        // container, as the legacy window did.\n"
            + "        .onChange(of: navigation.requests, initial: true) { _, _ in"))
        XCTAssertFalse(window.contains(".onChange(of: navigation.pending"),
                       "an open Monitor never sees a request for the destination already waiting")
        XCTAssertTrue(window.contains("""
                guard let destination = navigation.pending,
                      LaunchRouting.monitorConsumes(destination, requiresOnboarding: model.requiresOnboarding,
                                                    onboardingKnown: model.onboardingKnown)
                else { return }
        """), "the Monitor must leave a destination it cannot show for first run")
        // From `land`, not the file's first `case .inference:` (the tab's
        // title switch comes first).
        let land = try XCTUnwrap(window.range(of: "static func land("))
        let inference = try XCTUnwrap(window.range(of: "case .inference:", range: land.upperBound ..< window.endIndex))
        XCTAssertFalse(window[inference.upperBound...].prefix(200).contains("showsInspector = true"),
                       "the inspector stays closed on Inference (owner, 2026-10-09)")
        // Settings is the Monitor's modal (#1241 Task 10): a request while
        // it is open is a new request, and the modal scrolls to it.
        let modal = try Self.text("Views/Monitor/SettingsModal.swift")
        XCTAssertTrue(modal.contains(".onChange(of: request) { _, new in Self.scroll(to: new.section, proxy) }"),
                      "Settings already open must still move to the asked-for section")
    }

    /// While onboarding is required the Monitor draws the notices, the
    /// signed-out notice (whose button routes to first run; a popover notice
    /// over the tab since 2026-10-19) and a tab strip of Inference alone
    /// (R-38): Home and Traces act on consent that has
    /// not been given. Every tab switch and the inspector draw the shown
    /// tab, so a restored Home or Traces never reaches the screen; the
    /// inspector admits the Private AI one alone. Before the core has said
    /// whether onboarding is required, the placeholder status is not read
    /// as "signed out": the pane waits and the inspector draws nothing.
    func test_onlyInferenceIsDrawnWhileOnboardingIsRequired() throws {
        let window = try Self.text("Views/MonitorWindowView.swift")
        let notices = try Self.text("Views/Monitor/MonitorNotices.swift")
        XCTAssertTrue(notices.contains("""
                case .signedOut:
                    items.append(GlassPopoverItem(id: "signed-out") {
                        GlassPopoverNotice(title: MonitorWords.signedOut) {
        """), "onboarding owed is a notice over the tab")
        XCTAssertTrue(notices.contains("Button(MonitorWindowView.openFirstRun) { OpenMonitor.request() }"))
        XCTAssertTrue(notices.contains("""
                switch MonitorGate.of(
                    startup: model.startup, onboardingKnown: model.onboardingKnown,
                    requiresOnboarding: model.requiresOnboarding)
        """), "the notices read the window's gate")
        XCTAssertTrue(window.contains("""
            private var gate: MonitorGate {
                MonitorGate.of(
                    startup: model.startup, onboardingKnown: model.onboardingKnown,
                    requiresOnboarding: model.requiresOnboarding)
            }
        """), "the gate is the core's startup and onboarding state")
        XCTAssertFalse(window.contains("ShellNotices()"), "the notices push the tabs down again")
        XCTAssertTrue(window.contains("""
                            if gate != .awaiting {
                                GlassRuleTabs(
                                    MonitorWords.table?.shell.tabsLabel ?? "",
                                    selection: Binding(
                                        get: { MonitorWindowView.shownTab(tab, requiresOnboarding: model.requiresOnboarding) },
                                        set: { tab = $0 }),
                                    segments: MonitorWindowView.Tab.shown(
                                        requiresOnboarding: model.requiresOnboarding, order: tabOrder).map { item in
        """), "the strip must show the onboarding-filtered tabs, under the notices")
        XCTAssertTrue(window.contains("""
                        if gate == .awaiting {
                            SettingsAwaiting()
                                .frame(maxWidth: .infinity, maxHeight: .infinity)
        """), "before the core says, the pane waits")
        let pane = try XCTUnwrap(window.range(of: "private struct MonitorMainPane"))
        let map = try XCTUnwrap(window.range(of: "private struct MonitorMapPane"))
        XCTAssertEqual(window[pane.lowerBound ..< map.lowerBound].components(separatedBy: "GlassRuleTabs(").count - 1, 1,
                       "a second tab strip in the main pane would escape the gate")
        // The main pane's content switches on the shown tab, never the
        // restored one, and the inspector reads the shown tab too.
        XCTAssertEqual(window.components(separatedBy: "switch Self.shownTab(tab, requiresOnboarding: model.requiresOnboarding) {").count - 1, 1)
        XCTAssertFalse(window.contains("switch tab {"), "a switch on the restored tab would draw Home or Traces during onboarding")
        XCTAssertTrue(window.contains("ScrollView {\n                    inspectorContent\n"),
                      "the inspector pane draws the inspector column")
        // The inspector draws nothing until onboarding is known, and
        // nothing where it may not open: while onboarding is required only
        // Inference is shown, and its inspector stays closed.
        XCTAssertTrue(window.contains("if !model.onboardingKnown || !inspectorAvailable {\n            Color.clear\n"),
                      "the inspector must draw nothing until onboarding is known")
        XCTAssertTrue(window.contains("Self.inspectorAvailable(shownTab, homePage: homePage, insightsDetail:"))
    }

    /// Finishing first run closes it and hands off to the Monitor's Home,
    /// straight away or from the NEAR AI Ready that a first run finished in
    /// this window ends on once (`SuiteFirstRunGate.showsAfterGatewayFirstRun`).
    func test_finishingFirstRunOpensTheMonitor() throws {
        let firstRun = try Self.text("Views/Monitor/FirstRunViews.swift")
        XCTAssertTrue(firstRun.contains("""
                .onChange(of: model.requiresOnboarding, initial: true) { _, requires in
                    guard !requires else { return }
        """), "the hand-off must follow requiresOnboarding turning false, on the always-present container")
        XCTAssertTrue(firstRun.contains("""
                    if SuiteFirstRunGate.showsAfterGatewayFirstRun(
                        entered: entered, needed: SuiteFirstRunGate.needed,
                        chatInstalled: CompanionInstallModel.chat.isInstalled)
                    {
                        showsSuiteReady = true
                    } else {
                        leave()
                    }
        """), "an onboarded person, or a Ready already shown, hands off at once")
        XCTAssertTrue(firstRun.contains("SuiteFirstRunView(host: .gateway) { leave() }"),
                      "Ready hands off the same way when it ends")
        XCTAssertTrue(firstRun.contains("""
            private func leave() {
                dismissWindow(id: WindowID.firstRun)
                OpenMonitor.request(LaunchRouting.handOff(pending: navigation.pending))
            }
        """))
    }

    /// The first run is bounded by the window: the stage takes the
    /// window's size rather than its step's, scaled down to fit a smaller
    /// one (`FirstRunStageFit`), and the window keeps a floor it lays out
    /// in.
    func test_aTallFirstRunStepStaysInsideTheWindow() throws {
        let firstRun = try Self.text("Views/Monitor/FirstRunViews.swift")
        XCTAssertFalse(firstRun.contains("fixedSize("), "a vertical fixedSize grows the stage past the window")
        XCTAssertTrue(firstRun.contains(
            ".frame(minWidth: FirstRunProgress.minimumSize.width, minHeight: FirstRunProgress.minimumSize.height)"))
        XCTAssertTrue(try Self.text("Views/OnboardingCoordinatorView.swift").contains("FirstRunStageFit {"))
    }

    /// Whether onboarding is required is known only once the core has said
    /// enough: never from the placeholder status of a running daemon. A
    /// daemon that needs its folders, or refused, has no status to wait for.
    func test_onboardingIsKnownOnlyOnceTheCoreAnswers() {
        XCTAssertFalse(LaunchRouting.onboardingKnown(startup: .starting, statusAnswered: false, statusFailed: false))
        XCTAssertFalse(LaunchRouting.onboardingKnown(startup: .starting, statusAnswered: true, statusFailed: false))
        XCTAssertFalse(LaunchRouting.onboardingKnown(startup: .running, statusAnswered: false, statusFailed: false))
        XCTAssertTrue(LaunchRouting.onboardingKnown(startup: .running, statusAnswered: true, statusFailed: false))
        XCTAssertTrue(LaunchRouting.onboardingKnown(startup: .needsRoots, statusAnswered: false, statusFailed: false))
        XCTAssertTrue(LaunchRouting.onboardingKnown(startup: .refused("no"), statusAnswered: false, statusFailed: false))
    }

    /// A first status read that fails is an answer for the gates (every
    /// write surface stays closed), and a request still routes to first
    /// run on it, but the launch waits for a status that answers rather
    /// than sending an onboarded install to Welcome (`LaunchRoutingTests`).
    func test_aFailedStatusReadKeepsTheGatesClosed() {
        XCTAssertTrue(LaunchRouting.onboardingKnown(startup: .running, statusAnswered: false, statusFailed: true))
        XCTAssertFalse(LaunchRouting.onboardingKnown(startup: .starting, statusAnswered: false, statusFailed: true),
                       "a daemon still starting has not been asked")
        let model = AppModel()
        XCTAssertFalse(model.statusReadFailed)
        XCTAssertTrue(model.requiresOnboarding, "the placeholder status requires onboarding")
        XCTAssertEqual(LaunchRouting.opening(nil, startup: .running, requiresOnboarding: model.requiresOnboarding, onboardingKnown: true).window, .firstRun)
    }

    /// The Monitor's Settings button opens Settings before onboarding too
    /// (M1 of #1242's review): Settings gates each section itself (R-43),
    /// so the sections available before onboarding are reachable from the
    /// gear as they are from Cmd-, and a writing section draws the notice.
    func test_theSettingsButtonOpensSettingsBeforeOnboarding() throws {
        let window = try Self.text("Views/MonitorWindowView.swift")
        let button = """
                    GlassRoundButton(MonitorWords.table?.settingsTitle ?? "", icon: .glyph(.gear), action: onSettings)
        """
        XCTAssertTrue(window.contains(button))
        XCTAssertFalse(window.contains(button + "\n            .disabled("), "the gear is dead before onboarding")
        // The sections are gated in Ron's Settings modal (#1241 Task 10).
        let modal = try Self.text("Views/Monitor/SettingsModal.swift")
        XCTAssertTrue(modal.contains("""
                ).forSettings(availableBeforeOnboarding: item.availableBeforeOnboarding)
        """), "a writing section is gated on onboarding (M2)")
        XCTAssertTrue(modal.contains("""
                switch gate(for: item) {
                case .awaiting:
                    SettingsAwaiting()
        """), "a writing section waits for the core, then gates (M2)")
        XCTAssertTrue(modal.contains("""
                case .down(let sentence):
                    StartupRefusedBanner(sentence: sentence)
                        .padding(.horizontal, Self.bodyInset)
        """), "a writing section says a refused daemon as a refusal (B1)")
    }

    /// The placeholder status is not an answer; the first reply is. (The
    /// input `onboardingKnown` is given by the launch and the Monitor.)
    func test_statusIsAnsweredOnlyByAReply() {
        let model = AppModel()
        XCTAssertFalse(model.status.answered)
        model.setStatusForTesting(DaemonStatus(
            schemaVersion: "1.1", loggedIn: false, tenantID: nil, consentScopes: [], paused: false,
            queueDepth: 0, nextDigestAt: nil, health: DaemonHealth(lastErrorLabel: nil, since: nil)))
        XCTAssertTrue(model.status.answered)
    }

    /// The launch request is made once, from the always-present label. It
    /// is made even when an earlier opener (a notification's Review on a
    /// cold start) left a destination: the plain request no longer clears
    /// it (`MainWindowNavigation.leave`), and skipping the request would
    /// leave a fresh install on the gated Monitor with no first run.
    func test_theLaunchOpensOnceWithoutOverridingAnEarlierRequest() throws {
        let main = try Self.text("TraceCommonsAppMain.swift")
        XCTAssertTrue(main.contains("""
                MenuBarStripLabel(model: model, store: menuPanel)
                    .task { launch() }
                    .onChange(of: snap.launchOpening, initial: true) { _, opening in
                        openAtLaunch(opening)
                    }
        """), "the launch request must hang off the always-present label")
        XCTAssertTrue(main.contains("""
                guard opening != .wait, !openedAtLaunch else { return }
                openedAtLaunch = true
                switch opening {
        """), "the launch must open once")
        XCTAssertFalse(main.contains("guard navigation.pending == nil else { return }"),
                       "a waiting destination must not stop first run from opening at launch")
    }

    /// Home reads the core's Insights copy once (M4 of #1242's review):
    /// it is a C ABI call and a JSON decode, and `body` runs often.
    func test_homeReadsTheInsightsCopyOnce() throws {
        let home = try Self.text("Views/Monitor/HomeViews.swift")
        XCTAssertEqual(home.components(separatedBy: "TCInsights.copy()").count - 1, 1)
        XCTAssertNotNil(home.range(of: #"\bstatic\s+(?:nonisolated\s+)?let\s+insightsCopy\s*=\s*TCInsights\.copy\(\)"#,
                                  options: .regularExpression))
    }

    /// First run, the Monitor and Settings draw a refused daemon with one
    /// view, so the three cannot drift apart (B1 of #1242's review).
    func test_aRefusalIsDrawnByOneView() throws {
        let firstRun = try Self.text("Views/Monitor/FirstRunViews.swift")
        let window = try Self.text("Views/MonitorWindowView.swift")
        XCTAssertTrue(firstRun.contains("struct StartupRefusedBanner: View"))
        XCTAssertEqual(firstRun.components(separatedBy: "StartupRefusedBanner(sentence: sentence)").count - 1, 1)
        // The Monitor's notices over its tab (owner, 2026-10-19), and
        // Settings (Ron's modal over it, #1241 Task 10).
        let modal = try Self.text("Views/Monitor/SettingsModal.swift")
        let notices = try Self.text("Views/Monitor/MonitorNotices.swift")
        XCTAssertEqual(window.components(separatedBy: "StartupRefusedBanner(").count - 1, 0)
        XCTAssertEqual(notices.components(separatedBy: "StartupRefusedBanner(sentence: sentence, popover: true)").count - 1, 1)
        XCTAssertEqual(modal.components(separatedBy: "StartupRefusedBanner(sentence: sentence)").count - 1, 1)
        XCTAssertEqual((firstRun + window).components(separatedBy: "GlassHealthBanner(").count - 1, 1)
    }

    /// D-11: services no longer wait for the main window to leave Insights;
    /// the first request starts them, once.
    func test_servicesStartOnTheFirstRequestWhateverTheSection() {
        let navigation = MainWindowNavigation()
        var starts = 0
        navigation.activateServicesIfNeeded { starts += 1 }
        navigation.activateServicesIfNeeded { starts += 1 }
        navigation.activateServicesForWindow()
        XCTAssertEqual(starts, 1)
        XCTAssertNil(navigation.pending)
        XCTAssertNil(navigation.settingsRequest)
    }
}

/// Answers `tc_call` from a sample set's daemon-shaped replies, as the
/// daemon would, so a store reads through the real `LiveDaemonClient`.
private final class SampleTransport: DaemonTransport, @unchecked Sendable {
    let set: SampleDaemonClient.SampleSet

    init(_ set: SampleDaemonClient.SampleSet) {
        self.set = set
    }

    func call(_ method: String, params paramsJSON: String) -> String {
        SampleDaemonData.reply(method, in: set).map { #"{"id":0,"result":\#($0)}"# }
            ?? #"{"id":0,"error":{"code":"bad_params","message":"unknown-method"}}"#
    }
}

/// A `SampleTransport` whose every call blocks (on the live client's work
/// queue, not the main actor) until `open()`, so a test can attach a new
/// client while the old one's reads are still outstanding.
private final class GatedTransport: DaemonTransport, @unchecked Sendable {
    private let inner: SampleTransport
    private let entered: XCTestExpectation
    private let gate = DispatchSemaphore(value: 0)

    init(_ set: SampleDaemonClient.SampleSet, entered: XCTestExpectation) {
        inner = SampleTransport(set)
        self.entered = entered
    }

    /// Lets every waiting call, and every later one, through.
    func open() {
        gate.signal()
    }

    func call(_ method: String, params paramsJSON: String) -> String {
        entered.fulfill()
        gate.wait()
        // Pass the opening on to the next waiting call.
        gate.signal()
        return inner.call(method, params: paramsJSON)
    }
}
