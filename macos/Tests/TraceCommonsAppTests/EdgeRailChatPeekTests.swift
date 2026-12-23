import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The edge rail's Chat peek (owner, 2026-12-06), which only
/// the Apps Manager's rail has (Ron, 2026-12-09), listing up to five saved
/// chats in the Chat sidebar's order, each opening its thread; New chat as
/// Cmd-N; and a failed read shown as unknown, never as an empty list.
@MainActor
final class EdgeRailChatPeekTests: XCTestCase {
    // MARK: The peek

    /// The Gateway has no chat window (Ron, 2026-12-09), so
    /// its rail keeps the peeks it had: no Chat peek. (Tests run as the
    /// Gateway.)
    func test_theGatewayRailHasNoChatPeek() {
        XCTAssertEqual(AppRole.current, .gateway)
        XCTAssertFalse(NearAISuite.gatewayHasChat)
        XCTAssertEqual(EdgeRailPeek.shown, [.privateAI, .traces, .insights])
    }

    /// The apps that draw a chat take its live events, or a reply never
    /// appears; the Gateway never takes them.
    func test_theAppsWithAChatTakeItsLiveEvents() {
        XCTAssertEqual(AppModel.chatEvents(for: .chat), DaemonDataEvent.chatOptInEvents)
        XCTAssertEqual(AppModel.chatEvents(for: .appsManager), DaemonDataEvent.chatOptInEvents)
        XCTAssertEqual(AppModel.chatEvents(for: .gateway), [])
    }

    /// Where the rail has Chat (the Apps Manager's), its tile is named with
    /// its peek's title.
    func test_theChatPeekIsNamedByItsTitle() {
        XCTAssertEqual(EdgeRailPeek.chat.name(nav: nil, shell: nil), ChatWords.railChat)
        XCTAssertFalse(ChatWords.railChat.isEmpty, "the tile's label is the core's")
    }

    // MARK: The list

    private static func thread(
        _ id: String, updated: Date, pinned: Bool = false, temporary: Bool = false
    ) -> DaemonData.ChatThreadSummary {
        DaemonData.ChatThreadSummary(
            id: id, title: "Title \(id)", modelId: "m", tier: "near_ai",
            pinned: pinned, temporary: temporary, createdAt: updated, updatedAt: updated)
    }

    /// Temporary chats never show; the five most recently updated saved
    /// chats, newest first, a pinned one with no precedence; each with its
    /// recency word, never Pinned.
    func test_theListDropsTemporaryChatsAndKeepsTheFiveMostRecent() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        let hour: TimeInterval = 3600
        let threads = [
            Self.thread("old", updated: now - 30 * 24 * hour),
            Self.thread("temp-newest", updated: now - 60, temporary: true),
            Self.thread("today-1", updated: now - 1 * hour),
            Self.thread("pinned-old", updated: now - 40 * 24 * hour, pinned: true),
            Self.thread("today-2", updated: now - 2 * hour),
            Self.thread("yesterday", updated: now - 26 * hour),
            Self.thread("week", updated: now - 4 * 24 * hour),
            Self.thread("temp-pinned", updated: now - 60, pinned: true, temporary: true),
            Self.thread("pinned-week", updated: now - 5 * 24 * hour, pinned: true),
        ]
        let rows = EdgeRailChatList.recent(threads, now: now, calendar: calendar)
        XCTAssertEqual(rows.map(\.thread.id), ["today-1", "today-2", "yesterday", "week", "pinned-week"])
        XCTAssertEqual(rows.map(\.bucket), [.today, .today, .yesterday, .previous7Days, .previous7Days])
        XCTAssertFalse(rows.contains { $0.thread.temporary })
    }

    /// Every page is read before choosing the five: the newest chat, on the
    /// last page, still leads.
    func test_theListReadsEveryPage() async {
        final class Paged: DaemonTransport, @unchecked Sendable {
            func call(_ method: String, params: String) -> String {
                guard method == "chat_list_threads" else {
                    return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
                }
                if params.contains("cursor-2") {
                    return #"{"ok":true,"result":{"threads":[{"id":"newest","title":"Newest","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":1,"created_at":"2026-12-06T00:00:00Z","updated_at":"2026-12-06T00:00:00Z"}],"next_cursor":null}}"#
                }
                return #"{"ok":true,"result":{"threads":[{"id":"recent","title":"Recent","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":1,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T00:00:00Z"},{"id":"temp","title":"Temp","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":true,"message_count":1,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T00:00:00Z"}],"next_cursor":"cursor-2"}}"#
            }
        }
        let list = EdgeRailChatList()
        list.attach(LiveDaemonClient(transport: Paged()))
        await list.load()
        guard case .loaded(let rows) = list.phase else { return XCTFail("not loaded: \(list.phase)") }
        XCTAssertEqual(rows.map(\.thread.id), ["newest", "recent"])
    }

    /// The rail's search looks through every saved chat, not only the five
    /// listed, and lists at most five (Ron, 2026-12-22). A blank search
    /// lists the recent ones, and a temporary chat is never found.
    func test_theSearchLooksThroughEverySavedChat() async {
        final class Seven: DaemonTransport, @unchecked Sendable {
            func call(_ method: String, params: String) -> String {
                guard method == "chat_list_threads" else {
                    return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
                }
                let threads = (1...7).map { day in
                    let title = day == 1 ? "Rust lifetimes" : "Plan \(day)"
                    return #"{"id":"t\#(day)","title":"\#(title)","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":\#(day == 7),"message_count":1,"created_at":"2026-12-0\#(day)T00:00:00Z","updated_at":"2026-12-0\#(day)T00:00:00Z"}"#
                }
                return #"{"ok":true,"result":{"threads":[\#(threads.joined(separator: ","))],"next_cursor":null}}"#
            }
        }
        let list = EdgeRailChatList()
        XCTAssertTrue(list.rows(matching: "rust").isEmpty, "nothing read yet")
        list.attach(LiveDaemonClient(transport: Seven()))
        await list.load()
        XCTAssertEqual(list.rows(matching: "  ").map(\.thread.id), ["t6", "t5", "t4", "t3", "t2"])
        XCTAssertEqual(list.rows(matching: "rust").map(\.thread.id), ["t1"])
        XCTAssertEqual(list.rows(matching: "plan").map(\.thread.id), ["t6", "t5", "t4", "t3", "t2"])
        XCTAssertTrue(list.rows(matching: "Plan 7").isEmpty, "a temporary chat")
        XCTAssertTrue(list.rows(matching: "nothing like it").isEmpty)
    }

    /// A failed read, or a daemon with no Chat, is unknown: never an empty
    /// list that would say there are no chats.
    func test_aFailedReadIsUnknownNotEmpty() async {
        final class Failing: DaemonTransport, @unchecked Sendable {
            let code: String
            init(_ code: String) { self.code = code }
            func call(_ method: String, params _: String) -> String {
                #"{"ok":false,"error":{"code":"\#(code)","message":"chat_list_threads failed"}}"#
            }
        }
        for code in ["internal", "unknown_method"] {
            let list = EdgeRailChatList()
            list.attach(LiveDaemonClient(transport: Failing(code)))
            await list.load()
            XCTAssertEqual(list.phase, .unknown, code)
        }
        // No client and nothing awaited: unknown too.
        let none = EdgeRailChatList()
        none.attach(nil)
        XCTAssertEqual(none.phase, .unknown)
        // A daemon still starting is awaited, not unknown or empty.
        let starting = EdgeRailChatList()
        starting.attach(nil, awaiting: true)
        XCTAssertEqual(starting.phase, .awaiting)
    }

    /// An empty list is shown only from a read that answered.
    func test_anAnsweredEmptyReadIsEmpty() async {
        final class Empty: DaemonTransport, @unchecked Sendable {
            func call(_ method: String, params _: String) -> String {
                #"{"ok":true,"result":{"threads":[],"next_cursor":null}}"#
            }
        }
        let list = EdgeRailChatList()
        list.attach(LiveDaemonClient(transport: Empty()))
        await list.load()
        XCTAssertEqual(list.phase, .loaded([]))
    }

    // MARK: Where the actions go

    private func record() -> (opened: () -> [MonitorDestination?], navigation: MainWindowNavigation) {
        OpenMonitor.reset()
        addTeardownBlock { @MainActor in OpenMonitor.reset() }
        var opened: [MonitorDestination?] = []
        OpenMonitor.handler = { destination, _ in opened.append(destination) }
        return ({ opened }, MainWindowNavigation())
    }

    /// A row closes the rail and opens its thread in the Chat window,
    /// without asking for a new chat.
    func test_aRowOpensItsThread() {
        let (opened, navigation) = record()
        var closed = 0
        EdgeRailChatRoute.thread("t-42").perform(navigation: navigation) { closed += 1 }
        XCTAssertEqual(closed, 1)
        XCTAssertEqual(opened(), [.chat(threadId: "t-42")])
        XCTAssertEqual(navigation.newChatRequests, 0)
    }

    /// New chat closes the rail and does what Cmd-N does: a new draft,
    /// then the Chat window.
    func test_newChatStartsANewDraftAndOpensChat() {
        let (opened, navigation) = record()
        navigation.pendingChatThreadId = "stale"
        var closed = 0
        EdgeRailChatRoute.newChat.perform(navigation: navigation) { closed += 1 }
        XCTAssertEqual(closed, 1)
        XCTAssertEqual(navigation.newChatRequests, 1)
        XCTAssertNil(navigation.pendingChatThreadId)
        XCTAssertEqual(opened(), [.chat(threadId: nil)])
    }

    /// Open Chat closes the rail and opens the Chat window as it was.
    func test_openChatOpensTheChatWindow() {
        let (opened, navigation) = record()
        var closed = 0
        EdgeRailChatRoute.openChat.perform(navigation: navigation) { closed += 1 }
        XCTAssertEqual(closed, 1)
        XCTAssertEqual(opened(), [.chat(threadId: nil)])
        XCTAssertEqual(navigation.newChatRequests, 0)
    }
}
