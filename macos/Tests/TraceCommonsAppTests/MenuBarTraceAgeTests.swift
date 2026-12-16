import Foundation
import TCDesign
@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The menu-bar item's graph is drawn only once traces recur over several
/// days (owner, 2026-12-01): at least three of the last seven days carry a
/// trace shared or found. The enrollment's first-trace age stands in only
/// when the history page is full.
@MainActor
final class MenuBarTraceAgeTests: XCTestCase {
    /// Long after the recorded sample's traces (late September 2026).
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    /// The recorded `normalDay` sample's last day: traces on Sep 24, 26, 28,
    /// 29 and 30 2026.
    private let sampleDay = ISO8601DateFormatter().date(from: "2026-09-30T12:00:00Z")!
    private var utc: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }

    private func days(_ offsets: [Int], from end: Date) -> [Date] {
        offsets.map { end.addingTimeInterval(-Double($0) * 86_400) }
    }

    /// An enrollment whose first trace is well before the window, so every
    /// time in it is this enrollment's.
    private var enrolled: Date { now.addingTimeInterval(-30 * 86_400) }

    func testGraphNeedsTracesOnThreeOfTheLastSevenDays() {
        func shows(_ times: [Date]) -> Bool {
            MenuPanelData.showsGraph(
                traceTimes: times, capped: false, oldestListed: nil, firstTraceAt: enrolled, now: now, calendar: utc)
        }
        XCTAssertFalse(shows([]))
        XCTAssertFalse(shows(days([0, 0, 0, 0], from: now)), "many traces on one day do not recur")
        XCTAssertFalse(shows(days([0, 1], from: now)))
        XCTAssertTrue(shows(days([0, 1, 2], from: now)))
        XCTAssertTrue(shows(days([0, 3, 6], from: now)), "the seventh day back still counts")
        XCTAssertFalse(shows(days([0, 3, 7], from: now)), "the eighth day back is out of the window")
        XCTAssertFalse(shows(days([8, 9, 10], from: now)), "old activity does not count")
        XCTAssertFalse(shows(days([-1, 0, 1], from: now)), "future timestamps do not count")
    }

    func testFirstTraceAgeAloneNeverDrawsTheGraph() {
        let old = now.addingTimeInterval(-30 * 86_400)
        XCTAssertFalse(MenuPanelData.showsGraph(
            traceTimes: days([0], from: now), capped: false, oldestListed: nil, firstTraceAt: old, now: now,
            calendar: utc))
    }

    /// History and the queue survive an account change, so only times at or
    /// after this enrollment's first trace count, and with no first trace
    /// nothing does.
    func testOnlyThisEnrollmentsTracesCount() {
        func shows(_ times: [Date], firstTraceAt: Date?) -> Bool {
            MenuPanelData.showsGraph(
                traceTimes: times, capped: false, oldestListed: nil, firstTraceAt: firstTraceAt, now: now,
                calendar: utc)
        }
        let recurring = days([0, 2, 4], from: now)
        XCTAssertTrue(shows(recurring, firstTraceAt: enrolled))
        XCTAssertFalse(shows(recurring, firstTraceAt: nil), "no first trace in this enrollment")
        XCTAssertFalse(
            shows(recurring, firstTraceAt: now.addingTimeInterval(-3 * 86_400)),
            "the day before this enrollment's first trace was another account's")
        XCTAssertTrue(
            shows(recurring, firstTraceAt: now.addingTimeInterval(-4 * 86_400)),
            "a trace at the first trace itself counts")
    }

    /// A full page that ends inside the window leaves its earlier days
    /// unknown, so the enrollment's age stands in.
    func testAFullHistoryPageEndingInTheWindowFallsBackToTheEnrollmentAge() {
        let today = days([0], from: now)
        func shows(_ firstTraceAt: Date?) -> Bool {
            MenuPanelData.showsGraph(
                traceTimes: today, capped: true, oldestListed: today[0], firstTraceAt: firstTraceAt, now: now,
                calendar: utc)
        }
        XCTAssertFalse(shows(nil))
        XCTAssertFalse(shows(now.addingTimeInterval(-259_199)))
        XCTAssertTrue(shows(now.addingTimeInterval(-259_200)))
    }

    /// A full page whose oldest row is before the window already lists every
    /// trace in it, so the day count stands: one active day draws no graph
    /// however old the enrollment.
    func testAFullHistoryPageReachingPastTheWindowKeepsTheDayCount() {
        let times = days([0], from: now) + days(Array(40..<139), from: now)
        XCTAssertFalse(MenuPanelData.showsGraph(
            traceTimes: times, capped: true, oldestListed: times.min(), firstTraceAt: now.addingTimeInterval(-200 * 86_400),
            now: now, calendar: utc))
        XCTAssertTrue(MenuPanelData.showsGraph(
            traceTimes: days([0, 1, 2], from: now) + days(Array(40..<137), from: now), capped: true,
            oldestListed: now.addingTimeInterval(-136 * 86_400), firstTraceAt: now.addingTimeInterval(-200 * 86_400),
            now: now, calendar: utc))
    }

    func testStoreDrawsTheGraphOnlyWhileTracesRecur() async {
        let transport = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        let recent = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        recent.clock = { self.sampleDay }
        await recent.load()
        XCTAssertTrue(recent.stripShowsGraph)
        let later = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        later.clock = { self.now }
        await later.load()
        XCTAssertFalse(later.stripShowsGraph, "the same traces, long ago, do not recur now")
    }

    func testItemStartsAsTheMarkAloneUntilTracesAreRead() async {
        let store = MenuPanelStore(client: LiveDaemonClient(
            transport: TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))))
        store.clock = { self.sampleDay }
        XCTAssertFalse(store.stripShowsGraph)
        await store.load()
        XCTAssertTrue(store.stripShowsGraph)
    }

    func testFailedListsDrawNoGraphWhateverTheAge() async {
        let transport = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        transport.failing = ["list_history", "list_pending"]
        let store = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        store.clock = { self.sampleDay }
        await store.load()
        XCTAssertEqual(store.firstTraceAt, sampleDay.addingTimeInterval(-30 * 86_400))
        XCTAssertFalse(store.stripShowsGraph)
        XCTAssertFalse(store.columnsCurrent)
    }

    func testMissingAndNullAgeNeverInferAgeFromAnotherRead() async {
        for includeField in [false, true] {
            let store = MenuPanelStore(client: LiveDaemonClient(
                transport: TraceAgeTransport(firstTraceAt: nil, includeField: includeField)))
            // At the sample's own day its lists recur, so only the missing
            // age keeps the graph out.
            store.clock = { self.sampleDay }
            await store.load()
            XCTAssertNil(store.firstTraceAt)
            XCTAssertFalse(store.stripShowsGraph)
        }
    }

    func testAccountChangeClearsAgeAndMarksTheListsUnread() async {
        let transport = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        let store = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        store.clock = { self.sampleDay }
        await store.load()
        XCTAssertTrue(store.stripShowsGraph)
        // Account changes can use the same daemon connection. The failed
        // lists are not current, so the strip draws unavailable: no bars,
        // so no graph (`GlassMenuBarStrip.drawsGraph`).
        transport.firstTraceAt = nil
        transport.failing = ["list_history", "list_pending"]
        await store.load()
        XCTAssertNil(store.firstTraceAt)
        XCTAssertFalse(store.columnsCurrent)
        XCTAssertFalse(store.stripShowsGraph)
    }

    /// The new account's list reads succeed and still return the previous
    /// account's rows, which survive unenrollment: they never open its graph.
    func testAccountChangeWithReadableListsKeepsThePreviousAccountsTraces() async {
        let transport = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        let store = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        store.clock = { self.sampleDay }
        await store.load()
        XCTAssertTrue(store.stripShowsGraph)
        transport.firstTraceAt = nil
        await store.load()
        XCTAssertTrue(store.columnsCurrent)
        XCTAssertFalse(store.stripShowsGraph, "no trace of the new enrollment yet")
        transport.firstTraceAt = sampleDay
        await store.load()
        XCTAssertFalse(store.stripShowsGraph, "the new enrollment's first trace is today; earlier days were not its")
    }

    func testAttachDiscardsPreviousClientDataBeforeAnyNewRead() async {
        let store = MenuPanelStore(client: LiveDaemonClient(
            transport: TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))))
        store.clock = { self.sampleDay }
        await store.load()
        XCTAssertTrue(store.stripShowsGraph)
        let fresh = TraceAgeTransport(firstTraceAt: nil)
        fresh.failing = ["list_history", "list_pending"]
        store.attach(LiveDaemonClient(transport: fresh), configDirectory: "/new-config")
        XCTAssertNil(store.firstTraceAt)
        XCTAssertNil(store.status)
        XCTAssertTrue(store.history.isEmpty)
        XCTAssertTrue(store.pending.isEmpty)
        XCTAssertFalse(store.stripShowsGraph)
        await store.load()
        XCTAssertFalse(store.stripShowsGraph)
        XCTAssertTrue(store.history.isEmpty)
        XCTAssertTrue(store.pending.isEmpty)
        store.attach(nil)
        XCTAssertNil(store.configDirectory)
        XCTAssertNil(store.firstTraceAt)
    }

    func testOldClientCannotPublishAfterAttach() async {
        let entered = expectation(description: "old status read started")
        let release = DispatchSemaphore(value: 0)
        // At the sample's day the old client's lists recur. The new client
        // has its own early enough age but no traces, so only a leak of the
        // old load's lists could open the graph.
        let old = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        old.beforeStatus = { entered.fulfill(); release.wait() }
        let store = MenuPanelStore(client: LiveDaemonClient(transport: old))
        store.clock = { self.sampleDay }
        let loading = Task { await store.load() }
        await fulfillment(of: [entered], timeout: 5)
        store.attach(LiveDaemonClient(transport: TraceAgeTransport(
            firstTraceAt: sampleDay.addingTimeInterval(-20 * 86_400), set: .empty)))
        await store.load()
        release.signal()
        await loading.value
        XCTAssertEqual(store.firstTraceAt, sampleDay.addingTimeInterval(-20 * 86_400))
        XCTAssertTrue(store.history.isEmpty)
        XCTAssertFalse(store.stripShowsGraph)
    }

    func testOlderLoadCannotRestoreAgeAfterANewerLoadOnTheSameClient() async {
        let entered = expectation(description: "old status captured")
        let release = DispatchSemaphore(value: 0)
        // At the sample's day its lists recur, so a restored age would open
        // the graph.
        let transport = TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))
        transport.beforeStatus = { entered.fulfill(); release.wait() }
        let store = MenuPanelStore(client: LiveDaemonClient(transport: transport))
        store.clock = { self.sampleDay }
        let older = Task { await store.load() }
        await fulfillment(of: [entered], timeout: 5)
        transport.firstTraceAt = nil
        await store.load()
        XCTAssertFalse(store.stripShowsGraph)
        release.signal()
        await older.value
        XCTAssertNil(store.firstTraceAt)
        XCTAssertFalse(store.stripShowsGraph)
    }

    /// Days leaving the seven-day window take the store's graph away. The
    /// menu-bar item draws none either side of it: the mark and its badge
    /// alone (Ron, 2026-12-14).
    func testClockLeavingTheWindowTakesTheGraphAndTheItemDrawsNone() async {
        let store = MenuPanelStore(client: LiveDaemonClient(
            transport: TraceAgeTransport(firstTraceAt: sampleDay.addingTimeInterval(-30 * 86_400))))
        store.clock = { self.sampleDay }
        await store.load()
        let model = AppModel()
        let before = MenuBarStripInputs.of(model: model, store: store, scale: 2)
        XCTAssertTrue(store.stripShowsGraph)
        XCTAssertFalse(before.graph)
        store.clock = { self.sampleDay.addingTimeInterval(5 * 86_400) }
        await store.loadActivity()
        let after = MenuBarStripInputs.of(model: model, store: store, scale: 2)
        XCTAssertFalse(store.stripShowsGraph)
        XCTAssertFalse(after.graph)
    }
}

private final class TraceAgeTransport: DaemonTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var age: Date?
    private var failures: Set<String> = []
    private let includeField: Bool
    private let sample: SampleDaemonClient.SampleSet
    private var statusHook: (@Sendable () -> Void)?

    var beforeStatus: (@Sendable () -> Void)? {
        get { lock.withLock { statusHook } }
        set { lock.withLock { statusHook = newValue } }
    }

    init(firstTraceAt: Date?, includeField: Bool = true, set: SampleDaemonClient.SampleSet = .normalDay) {
        age = firstTraceAt
        self.includeField = includeField
        sample = set
    }

    var firstTraceAt: Date? {
        get { lock.withLock { age } }
        set { lock.withLock { age = newValue } }
    }

    var failing: Set<String> {
        get { lock.withLock { failures } }
        set { lock.withLock { failures = newValue } }
    }

    func call(_ method: String, params paramsJSON: String) -> String {
        if failing.contains(method) {
            return #"{"id":0,"error":{"code":"unavailable","message":"read-failed"}}"#
        }
        if method == "status" {
            let date = firstTraceAt.map { "\"\(ISO8601DateFormatter().string(from: $0))\"" } ?? "null"
            let hook = lock.withLock {
                defer { statusHook = nil }
                return statusHook
            }
            hook?()
            let ageField = includeField ? ",\"first_trace_at\":\(date)" : ""
            return "{\"id\":0,\"result\":{\"logged_in\":true\(ageField)}}"
        }
        guard let reply = SampleDaemonData.reply(method, in: sample) else {
            return #"{"id":0,"error":{"code":"unknown_method","message":"unknown-method"}}"#
        }
        return #"{"id":0,"result":\#(reply)}"#
    }
}
