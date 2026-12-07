import AppKit
import SwiftUI
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The rail's panel is sized by its controller alone. Its hosting view
/// sized it to the rail's SwiftUI content inside the window's own layout,
/// one resize per pass, until AppKit threw and the app aborted: in 0.16.0
/// from `_postWindowNeedsUpdateConstraints` (#1402), and through 0.20.5
/// from `_postWindowNeedsLayout`, every time the rail opened in the app as
/// built against the macOS 26 SDK (#1517).
@MainActor
final class EdgeRailControllerTests: XCTestCase {
    func test_theHostingViewTakesNoSizingOptionsOrSafeArea() {
        let hosting = EdgeRailController.hostingView(Color.clear)
        XCTAssertEqual(hosting.sizingOptions, [])
        XCTAssertEqual(hosting.safeAreaRegions, [])
    }

    // MARK: The panel's frame

    /// Only `place(_:)` moves or sizes the panel. SwiftUI's
    /// `updateAnimatedWindowSize` reached the panel through
    /// `setFrame(_:display:)` even with empty sizing options; it and the
    /// panel's other resizers now change nothing.
    func test_thePanelKeepsOnlyTheFramesItIsPlacedAt() {
        let panel = EdgeRailPanel()
        let open = CGRect(x: 1316, y: 225, width: 484, height: 680)
        panel.place(open)
        XCTAssertEqual(panel.frame, open)

        panel.setFrame(CGRect(x: 1316, y: 225, width: 464, height: 282), display: true)
        panel.setFrame(CGRect(x: 1316, y: 225, width: 4, height: 240), display: true, animate: false)
        panel.setContentSize(NSSize(width: 152, height: 0))
        XCTAssertEqual(panel.frame, open, "a frame not from place(_:) was taken")

        let closed = CGRect(x: 1796, y: 445, width: 4, height: 240)
        panel.place(closed)
        XCTAssertEqual(panel.frame, closed)
    }

    // MARK: Opening and closing

    private enum Step: Equatable {
        case place(open: Bool)
        case rail(open: Bool)
    }

    /// An `EdgeRailOpening` whose run-loop turns and animation completions
    /// run only when the test says, recording each step in order.
    @MainActor
    private final class Recorder {
        let state = EdgeRailState()
        var steps: [Step] = []
        var turns: [@MainActor () -> Void] = []
        var completions: [@MainActor () -> Void] = []
        lazy var opening = EdgeRailOpening(
            state: state,
            nextTurn: { [unowned self] in turns.append($0) },
            animate: { [unowned self] _, body, completion in
                body()
                steps.append(.rail(open: state.open))
                completions.append(completion)
            },
            place: { [unowned self] in steps.append(.place(open: $0)) })

        func runTurns() {
            while !turns.isEmpty { turns.removeFirst()() }
        }

        func finishAnimations() {
            let done = completions
            completions.removeAll()
            done.forEach { $0() }
        }
    }

    /// Opening grows the panel before the rail draws open, both on the
    /// next turn: never inside the SwiftUI update that asked.
    func test_openingGrowsThePanelBeforeTheRailDrawsOpen() {
        let rail = Recorder()
        rail.opening.set(true, animation: nil)
        XCTAssertEqual(rail.steps, [], "moved inside the caller's update")
        XCTAssertFalse(rail.state.open)

        rail.runTurns()
        XCTAssertEqual(rail.steps, [.place(open: true), .rail(open: true)])
        XCTAssertTrue(rail.state.open)
    }

    /// Closing slides the rail out at once and shrinks the panel only once
    /// it has gone, on the turn after.
    func test_closingShrinksThePanelOnlyAfterTheRailHasGone() {
        let rail = Recorder()
        rail.opening.set(true, animation: nil)
        rail.runTurns()
        rail.steps.removeAll()

        rail.opening.set(false, animation: nil)
        XCTAssertEqual(rail.steps, [.rail(open: false)])
        rail.runTurns()
        XCTAssertEqual(rail.steps, [.rail(open: false)], "shrank under the rail while it was going")

        rail.finishAnimations()
        rail.runTurns()
        XCTAssertEqual(rail.steps, [.rail(open: false), .place(open: false)])
    }

    /// The pointer back on the rail while it slides out: it opens again,
    /// and the close's late completion leaves the panel open.
    func test_reopeningWhileClosingKeepsThePanelOpen() {
        let rail = Recorder()
        rail.opening.set(true, animation: nil)
        rail.runTurns()
        rail.opening.set(false, animation: nil)
        rail.steps.removeAll()

        rail.opening.set(true, animation: nil)
        rail.runTurns()
        rail.finishAnimations()
        rail.runTurns()
        XCTAssertEqual(rail.steps, [.place(open: true), .rail(open: true)])
        XCTAssertTrue(rail.state.open)
    }

    /// Open and then closed before the open's turn comes: nothing moves.
    func test_closingBeforeTheOpenTurnLeavesTheRailClosed() {
        let rail = Recorder()
        rail.opening.set(true, animation: nil)
        rail.opening.set(false, animation: nil)
        rail.runTurns()
        rail.finishAnimations()
        rail.runTurns()
        XCTAssertEqual(rail.steps, [])
        XCTAssertFalse(rail.state.open)
    }

    /// Asked to open twice, the rail opens once.
    func test_openingAnOpenRailDoesNothing() {
        let rail = Recorder()
        rail.opening.set(true, animation: nil)
        rail.runTurns()
        rail.opening.set(true, animation: nil)
        rail.runTurns()
        XCTAssertEqual(rail.steps, [.place(open: true), .rail(open: true)])
    }

    // MARK: Insights / Subscription Usage peek

    func test_insightsPeekRoutesToInsightsSettingsAndUsesInsightsHeading() {
        XCTAssertEqual(EdgeRailSettings.section(.privateAI), .privateAI)
        XCTAssertEqual(EdgeRailSettings.section(.traces), .general)
        XCTAssertEqual(EdgeRailSettings.section(.insights), .insights)
        XCTAssertEqual(
            EdgeRailPeek.insights.name(nav: nil, shell: nil),
            HomeTabView.insightsHeading ?? ""
        )
    }

    func test_edgeRailDataObservesSubscriptionUsageSilentlyOnOpenAndCancelsCleanly() async {
        let transport = EdgeRailUsageTransport()
        let client = LiveDaemonClient(transport: transport)
        let data = EdgeRailData()
        let task = Task { await data.run(client, awaiting: false) }
        let readSilently = await transport.waitForSilentRefresh()
        XCTAssertTrue(readSilently)
        XCTAssertNotNil(data.subscriptions)
        task.cancel()
        await task.value
    }

    func test_edgeRailUsagePeekRendersClaudeCodexAndGeminiProviders() async {
        let now = Date()
        let snapshot = DaemonData.SubscriptionUsage(providers: [
            .init(provider: "claude", enabled: true, logins: [
                .init(id: "claude-default", label: "Claude", defaultLogin: true, state: "observed", windows: [
                    .init(lane: "session", usedPermille: 200, remainingText: "80%", resetsAt: now.addingTimeInterval(3_600), durationMins: 300),
                    .init(lane: "weekly", usedPermille: 400, remainingText: "60%", resetsAt: now.addingTimeInterval(86_400), durationMins: 10_080),
                ]),
            ]),
            .init(provider: "codex", enabled: true, logins: [
                .init(id: "codex-default", label: "Codex", defaultLogin: true, state: "observed", windows: [
                    .init(lane: "weekly", usedPermille: 300, remainingText: "70%", resetsAt: now.addingTimeInterval(86_400), durationMins: 10_080),
                ], bankedResets: 2),
            ]),
            .init(provider: "gemini", enabled: true, logins: [
                .init(id: "gemini-default", label: "Gemini", defaultLogin: true, state: "observed", windows: [
                    .init(lane: "model", label: "Pro", usedPermille: 500, remainingText: "50%", resetsAt: now.addingTimeInterval(36_000), durationMins: 1_440),
                    .init(lane: "model", label: "Flash", usedPermille: 100, remainingText: "90%", resetsAt: now.addingTimeInterval(36_000), durationMins: 1_440),
                ]),
            ]),
        ])
        let model = SubscriptionUsageModel(reader: { _, _, _, _ in snapshot }, writer: { _, _ in })
        await model.load()
        let state = EdgeRailState()
        state.open = true
        state.peek = .insights
        let data = EdgeRailData(subscriptions: model)
        let view = EdgeRailView(state: state, data: data, request: { _, _ in })
            .environmentObject(AppModel())
        let panelHosting = EdgeRailController.hostingView(view)
        panelHosting.frame = NSRect(x: 0, y: 0, width: 484, height: 680)
        panelHosting.layoutSubtreeIfNeeded()
        let peekHosting = NSHostingView(rootView: EdgeRailUsagePeek(subscriptions: model).frame(width: 380))
        peekHosting.layoutSubtreeIfNeeded()
        XCTAssertGreaterThan(peekHosting.fittingSize.height, 0)
    }
}

private final class EdgeRailUsageTransport: DaemonTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var calls: [(Bool, Bool, String?, String?)] = []

    func call(_ method: String, params paramsJSON: String) -> String {
        guard method == "subscription_usage" else {
            return #"{"id":1,"error":{"code":"unknown_method","message":"unknown-method"}}"#
        }
        if let data = paramsJSON.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            let refresh = obj["refresh"] as? Bool ?? false
            let interactive = obj["interactive"] as? Bool ?? false
            let provider = obj["provider"] as? String
            let login = obj["login"] as? String
            lock.lock()
            calls.append((refresh, interactive, provider, login))
            lock.unlock()
        }
        return #"{"id":1,"result":{"schema_version":"trace_commons.subscription_usage.v1","providers":[{"provider":"codex","enabled":true,"refreshing":false,"logins":[{"id":"codex-default","label":"Codex","default_login":true,"state":"unknown","reason":"not_checked","stale":false,"windows":[]}]}]}}"#
    }

    private func hasSilentRefresh() -> Bool {
        lock.withLock {
            calls.contains { $0.0 == true && $0.1 == false && $0.2 == "codex" }
        }
    }

    func waitForSilentRefresh() async -> Bool {
        for _ in 0..<200 {
            if hasSilentRefresh() { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return false
    }
}
