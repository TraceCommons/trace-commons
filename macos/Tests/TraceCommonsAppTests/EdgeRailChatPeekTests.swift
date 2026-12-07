import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The edge rail's Chat peek (owner, 2026-12-06): an extra peek only with
/// `chat_main_experience` on, listing up to five saved chats in the Chat
/// sidebar's order, each opening its thread; New chat as Cmd-N; and a
/// failed read shown as unknown, never as an empty list.
@MainActor
final class EdgeRailChatPeekTests: XCTestCase {
    // MARK: The flag

    private func model(chat: Bool?) throws -> AppModel {
        let profile = try JSONDecoder().decode(BuildFeatureProfile.self,
            from: Data(try XCTUnwrap(TCFeatureFlags.buildProfileJSON()).utf8))
        var flags: [String: Any] = [:]
        if let chat {
            flags["chat_main_experience"] = [
                "enabled": chat, "pending": chat, "capability_blocked": false, "timing": "live",
            ]
        }
        let object: [String: Any] = [
            "schema_version": 1, "environment": profile.environment, "profile_digest": profile.profileDigest,
            "instance_id": "5b0f2f7c-0a43-4b52-9a8f-3c1d2e4f5a6b", "generation": 1,
            "sampled_at": ISO8601DateFormatter().string(from: Date()), "source": "remote", "revision": 1,
            "fresh": true, "flags": flags,
        ]
        let app = AppModel()
        app.featureFlags = try JSONDecoder().decode(FeatureFlagSnapshot.self,
            from: JSONSerialization.data(withJSONObject: object))
        return app
    }

    /// Off (or never read), the rail has exactly the peeks it had, and a
    /// Chat peek selected before the flag went off draws Private AI's.
    func test_flagOffTheRailHasOnlyItsExistingPeeks() throws {
        for chat in [false, nil] as [Bool?] {
            let app = try model(chat: chat)
            XCTAssertFalse(app.chatMainExperienceEnabled)
            XCTAssertEqual(EdgeRailPeek.shown(chat: app.chatMainExperienceEnabled), [.privateAI, .traces, .insights])
            XCTAssertEqual(EdgeRailPeek.resolved(.chat, chat: app.chatMainExperienceEnabled), .privateAI)
            XCTAssertEqual(EdgeRailPeek.resolved(.traces, chat: app.chatMainExperienceEnabled), .traces)
        }
    }

    /// On, Chat is the last peek, its tile named with its peek's title.
    func test_flagOnTheRailShowsTheChatPeek() throws {
        let app = try model(chat: true)
        XCTAssertTrue(app.chatMainExperienceEnabled)
        XCTAssertEqual(EdgeRailPeek.shown(chat: app.chatMainExperienceEnabled), [.privateAI, .traces, .insights, .chat])
        XCTAssertEqual(EdgeRailPeek.resolved(.chat, chat: true), .chat)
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
