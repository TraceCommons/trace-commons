import Foundation
@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The promises Chat makes about which chat an action reaches and which
/// messages stay (docs/flows/gateway-chat, promises 1 and 6).
@MainActor
final class ChatStorePromisesTests: XCTestCase {
    /// Answers each method from a script, and can hold one method's answer
    /// back until it is let go.
    private final class ScriptedDaemon: DaemonTransport, @unchecked Sendable {
        private let lock = NSLock()
        private var held: Set<String> = []
        private var gates: [String: DispatchSemaphore] = [:]
        private var recorded: [(method: String, params: [String: Any])] = []
        private var answers: [String: @Sendable ([String: Any]) -> String] = [:]

        func on(_ method: String, _ answer: @escaping @Sendable ([String: Any]) -> String) {
            lock.withLock { answers[method] = answer }
        }

        func hold(_ method: String) {
            lock.withLock {
                held.insert(method)
                gates[method] = DispatchSemaphore(value: 0)
            }
        }

        func release(_ method: String) {
            let gate = lock.withLock {
                held.remove(method)
                return gates[method]
            }
            gate?.signal()
        }

        func calls(_ method: String) -> [[String: Any]] {
            lock.withLock { recorded.filter { $0.method == method }.map(\.params) }
        }

        func call(_ method: String, params: String) -> String {
            let object = (try? JSONSerialization.jsonObject(with: Data(params.utf8))) as? [String: Any] ?? [:]
            let (gate, answer) = lock.withLock {
                recorded.append((method, object))
                return (held.remove(method) != nil ? gates[method] : nil, answers[method])
            }
            gate?.wait()
            return answer?(object) ?? #"{"error":{"code":"unknown_method","message":"unknown-method"}}"#
        }
    }

    private nonisolated static func thread(_ id: String, collect: Bool = false, tools: [String] = []) -> String {
        let groups = tools.map { "\"\($0)\"" }.joined(separator: ",")
        return """
            {"id":"\(id)","title":"\(id)","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":\(collect),
             "temporary":false,"message_count":2,"created_at":"2026-12-05T00:00:00Z",
             "updated_at":"2026-12-05T00:00:00Z","last_proof":null,"enabled_tools":[\(groups)]}
            """
    }

    private nonisolated static func message(
        _ id: String, _ seq: Int, _ role: String, _ text: String, status: String = "complete"
    ) -> String {
        """
        {"id":"\(id)","seq":\(seq),"role":"\(role)","content":"\(text)","model_id":null,"tier":null,
         "status":"\(status)","error_label":null,"created_at":"2026-12-05T00:00:00Z","attachments":[],
         "receipt_summary":null}
        """
    }

    private nonisolated static func opened(_ id: String, _ messages: [String], versions: String = "[]") -> String {
        """
        {"result":{"thread":\(thread(id)),"messages":[\(messages.joined(separator: ","))],"versions":\(versions)}}
        """
    }

    private nonisolated static let ack = """
        {"result":{"thread_id":"t-1","user_message_id":"u-new","assistant_message_id":"a-new","stream_id":"s-1",
         "model_id":"m","tier":"near_ai"}}
        """

    private func store(_ daemon: ScriptedDaemon) -> ChatStore {
        let suite = "chat-promises-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        return ChatStore(client: LiveDaemonClient(transport: daemon), defaults: defaults)
    }

    private func waitUntil(_ condition: () -> Bool, _ message: String = "", line: UInt = #line) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while !condition(), ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
        }
        XCTAssertTrue(condition(), message, line: line)
    }

    private func done(
        stream: String, thread: String = "t-1", message: String, status: DaemonData.ChatMessageStatus = .complete,
        restored: Bool? = nil
    ) -> DaemonDataEvent {
        .chatStreamDone(DaemonData.ChatStreamDone(
            streamId: stream, threadId: thread, messageId: message, status: status, modelId: "m", tier: "near_ai",
            proof: "pending", restored: restored))
    }

    // MARK: 1. Only the chat I am looking at

    func test_aLateCollectReplyDoesNotTurnItOnInANewChat() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", []) }
        daemon.on("chat_update_thread") { _ in #"{"result":{"thread":\#(Self.thread("t-1", collect: true))}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        daemon.hold("chat_update_thread")
        let toggling = Task { await store.setCollectTrace(true) }
        try await waitUntil { daemon.calls("chat_update_thread").count == 1 }
        store.startNewChat()
        daemon.release("chat_update_thread")
        await toggling.value
        XCTAssertFalse(store.collectTrace)
        XCTAssertFalse(store.isCollectTraceOn)
        XCTAssertEqual(store.threads.first { $0.id == "t-1" }?.collectTrace, true, "the chat's own row is current")
    }

    func test_aLateCollectFailureChangesNeitherTheFlagNorTheErrorOfAnotherChat() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { params in
            let id = params["thread_id"] as? String ?? ""
            return #"{"result":{"thread":\#(Self.thread(id, collect: id == "t-1")),"messages":[]}}"#
        }
        daemon.on("chat_update_thread") { _ in #"{"error":{"code":"unavailable","message":"chat-storage-unavailable"}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        XCTAssertTrue(store.collectTrace)
        daemon.hold("chat_update_thread")
        let toggling = Task { await store.setCollectTrace(false) }
        try await waitUntil { daemon.calls("chat_update_thread").count == 1 }
        await store.openThread("t-2")
        daemon.release("chat_update_thread")
        await toggling.value
        XCTAssertFalse(store.collectTrace, "t-1's old value came back in t-2")
        XCTAssertNil(store.inlineErrorLabel)
    }

    func test_aLateToolReplyUpdatesOnlyTheChatItWasPressedIn() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_list_threads") { _ in
            #"{"result":{"threads":[\#(Self.thread("t-1")),\#(Self.thread("t-2"))],"next_cursor":null}}"#
        }
        daemon.on("chat_get_thread") { Self.opened($0["thread_id"] as? String ?? "", []) }
        daemon.on("chat_set_tool_enabled") { _ in
            #"{"result":{"thread_id":"t-1","enabled_tools":["files"],"group":"files","enabled":true}}"#
        }
        let store = store(daemon)
        await store.loadThreads()
        await store.openThread("t-1")
        daemon.hold("chat_set_tool_enabled")
        let toggling = Task { await store.setToolEnabled(group: "files", enabled: true) }
        try await waitUntil { daemon.calls("chat_set_tool_enabled").count == 1 }
        await store.openThread("t-2")
        daemon.release("chat_set_tool_enabled")
        await toggling.value
        XCTAssertEqual(store.activeThread?.id, "t-2")
        XCTAssertEqual(store.activeEnabledTools, [])
        XCTAssertEqual(store.threads.first { $0.id == "t-1" }?.enabledTools, ["files"])
    }

    func test_aQuestionFromTheMenuBarIsSentAloneAndTheDraftStaysParked() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).txt")
        try Data("private".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        // The unsent new chat may be on screen, or left behind for another.
        for onScreen in [true, false] {
            let daemon = ScriptedDaemon()
            daemon.on("chat_get_thread") { Self.opened($0["thread_id"] as? String ?? "", []) }
            daemon.on("chat_send_message") { _ in Self.ack }
            let store = store(daemon)
            store.draftText = "Unsent draft"
            store.addAttachment(from: file)
            if !onScreen { await store.openThread("t-2") }
            await store.askInNewChat("From the menu bar")
            let sent = try XCTUnwrap(daemon.calls("chat_send_message").first)
            XCTAssertEqual(sent["content"] as? String, "From the menu bar")
            XCTAssertTrue((sent["attachments"] as? [Any] ?? []).isEmpty, "an unseen file was sent")
            XCTAssertNil(sent["thread_id"])
            XCTAssertEqual(store.activeThread?.id, "t-1")
            XCTAssertEqual(store.draftText, "")
            store.startNewChat()
            XCTAssertEqual(store.draftText, "Unsent draft")
            XCTAssertEqual(store.pendingAttachments.map(\.displayName), [file.lastPathComponent])
        }
    }

    func test_aMenuBarQuestionThatIsNotSentGivesTheDraftBack() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_send_message") { _ in #"{"error":{"code":"unavailable","message":"chat-model-unavailable"}}"# }
        let store = store(daemon)
        store.draftText = "Unsent draft"
        await store.askInNewChat("From the menu bar")
        XCTAssertEqual(store.draftText, "Unsent draft")
        XCTAssertEqual(store.inlineErrorLabel, "chat-model-unavailable")
    }

    func test_aQueuedSendDoesNotPickUpTheRestoredComposersFile() async throws {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).txt")
        try Data("private".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", []) }
        let store = store(daemon)
        store.addAttachment(from: file)
        await store.openThread("t-1")
        store.draftText = "Send this"
        let queued = store.inCurrentComposer { await $0.send() }
        store.startNewChat()
        await queued.value
        XCTAssertTrue(daemon.calls("chat_send_message").isEmpty)
        XCTAssertEqual(store.pendingAttachments.map(\.displayName), [file.lastPathComponent])
    }

    func test_switchingDraftsClearsToolPermissionsInBothDirections() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_send_message") { _ in Self.ack }
        let store = store(daemon)
        store.draftText = "Saved draft"
        await store.setToolEnabled(group: "files", enabled: true)
        XCTAssertEqual(store.activeEnabledTools, ["files"])
        store.setTemporaryChat(true)
        XCTAssertTrue(store.activeEnabledTools.isEmpty)
        await store.setToolEnabled(group: "web", enabled: true)
        XCTAssertEqual(store.activeEnabledTools, ["web"])
        store.setTemporaryChat(false)
        XCTAssertTrue(store.activeEnabledTools.isEmpty)
        XCTAssertEqual(store.draftText, "Saved draft")
        await store.send()
        let sent = try XCTUnwrap(daemon.calls("chat_send_message").first)
        XCTAssertNil(sent["enabled_tools"])
    }

    func test_onlyTheSwitchChangesCollectionInASavedChat() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", []) }
        daemon.on("chat_update_thread") { _ in #"{"result":{"thread":\#(Self.thread("t-1", collect: true))}}"# }
        daemon.on("chat_send_message") { _ in Self.ack }
        let store = store(daemon)
        await store.openThread("t-1")
        daemon.hold("chat_update_thread")
        let toggle = Task { await store.setCollectTrace(true) }
        try await waitUntil { daemon.calls("chat_update_thread").count == 1 }
        store.draftText = "Wait for the switch"
        await store.send()
        XCTAssertTrue(daemon.calls("chat_send_message").isEmpty)
        daemon.release("chat_update_thread")
        await toggle.value
        XCTAssertTrue(store.isCollectTraceOn)
        await store.send()
        let sent = try XCTUnwrap(daemon.calls("chat_send_message").first)
        XCTAssertNil(sent["collect_trace"], "A send cannot reverse a newer choice made in another window")

        let fresh = self.store(daemon)
        await fresh.setCollectTrace(true)
        await fresh.send(promptOverride: "New chat")
        XCTAssertEqual(daemon.calls("chat_send_message").last?["collect_trace"] as? Bool, true)
    }

    // MARK: 6. A saved chat never loses or hides messages

    private nonisolated static let before = [
        message("u-1", 1, "user", "Q"), message("a-1", 2, "assistant", "Old"), message("u-2", 3, "user", "Later"),
        message("a-2", 4, "assistant", "Later reply"),
    ]

    func test_aRegenerateThatDoesNotCompleteBringsTheOldMessagesBack() async throws {
        let events: [DaemonDataEvent] = [
            done(stream: "s-1", message: "a-new", status: .cancelled, restored: true),
            .chatStreamError(DaemonData.ChatStreamError(
                streamId: "s-1", threadId: "t-1", messageId: "a-new", errorLabel: "chat-upstream-failed", restored: true)),
        ]
        for event in events {
            let daemon = ScriptedDaemon()
            daemon.on("chat_get_thread") { _ in Self.opened("t-1", Self.before) }
            daemon.on("chat_send_message") { _ in Self.ack }
            let store = store(daemon)
            await store.openThread("t-1")
            await store.regenerate(messageId: "a-1")
            XCTAssertEqual(store.messages.map(\.id), ["u-1", "a-new"])
            await store.handleEvent(event)
            XCTAssertFalse(store.isStreaming)
            try await waitUntil { store.messages.map(\.id) == ["u-1", "a-1", "u-2", "a-2"] }
            if case .chatStreamError = event {
                XCTAssertEqual(store.inlineErrorLabel, "chat-upstream-failed", "the error stays said")
            }
        }
    }

    func test_aFinishedRegenerateShowsItsVersionsAndTheEarlierOneCanBeShown() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", Self.before) }
        daemon.on("chat_send_message") { _ in Self.ack }
        daemon.on("chat_select_version") { _ in #"{"result":{"selected":true}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        XCTAssertTrue(store.versions.isEmpty)
        await store.regenerate(messageId: "a-1")
        XCTAssertFalse(store.canSelectVersion, "not while a reply is written")
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("u-1", 1, "user", "Q"), Self.message("a-new", 2, "assistant", "New")],
                        versions: #"[{"message_id":"a-new","index":2,"count":2}]"#)
        }
        await store.handleEvent(done(stream: "s-1", message: "a-new"))
        try await waitUntil { !store.versions.isEmpty }
        XCTAssertEqual(store.versions, [.init(messageId: "a-new", index: 2, count: 2)])
        XCTAssertTrue(store.canSelectVersion)

        // Nothing to show past either end.
        await store.selectVersion(messageId: "a-new", index: 3)
        await store.selectVersion(messageId: "a-new", index: 0)
        XCTAssertTrue(daemon.calls("chat_select_version").isEmpty)

        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", Self.before, versions: #"[{"message_id":"a-1","index":1,"count":2}]"#)
        }
        await store.selectVersion(messageId: "a-new", index: 1)
        XCTAssertEqual(daemon.calls("chat_select_version").first?["index"] as? Int, 1)
        XCTAssertEqual(store.messages.map(\.id), ["u-1", "a-1", "u-2", "a-2"])
        XCTAssertEqual(store.versions, [.init(messageId: "a-1", index: 1, count: 2)])
        XCTAssertFalse(store.isSelectingVersion)
    }

    func test_aStopThatLosesItsEventStillBringsTheOldReplyBack() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", Self.before) }
        daemon.on("chat_send_message") { _ in Self.ack }
        // No stream any more: the daemon already put the old reply back.
        daemon.on("chat_cancel_stream") { _ in #"{"result":{"cancelled":false}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        await store.regenerate(messageId: "a-1")
        await store.stopStreaming()
        XCTAssertFalse(store.isStreaming)
        XCTAssertEqual(store.messages.map(\.id), ["u-1", "a-1", "u-2", "a-2"])
    }

    func test_aReplyThisWindowDidNotFollowIsReadWhenItFinishes() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("u-1", 1, "user", "Q"),
                                Self.message("a-1", 2, "assistant", "", status: "streaming")])
        }
        let store = store(daemon)
        await store.openThread("t-1")
        XCTAssertFalse(store.isStreaming)
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("u-1", 1, "user", "Q"), Self.message("a-1", 2, "assistant", "Whole")])
        }
        await store.handleEvent(done(stream: "s-other", message: "a-1"))
        try await waitUntil { store.messages.last?.content == "Whole" }
        // One that is not in the list at all is read too; another chat's is not.
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", Self.before) }
        await store.handleEvent(done(stream: "s-other", message: "a-2"))
        try await waitUntil { store.messages.count == 4 }
        let reads = daemon.calls("chat_get_thread").count
        await store.handleEvent(done(stream: "s-other", thread: "t-9", message: "a-9"))
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(daemon.calls("chat_get_thread").count, reads)
    }

    func test_aReplyEndingDuringTheOpeningReadCannotStayBlank() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("a-1", 2, "assistant", "", status: "streaming")])
        }
        daemon.hold("chat_get_thread")
        let store = store(daemon)
        let opening = Task { await store.openThread("t-1") }
        try await waitUntil { daemon.calls("chat_get_thread").count == 1 }
        daemon.on("chat_get_thread") { _ in Self.opened("t-1", Self.before) }
        await store.handleEvent(done(stream: "s-other", message: "a-1"))
        daemon.release("chat_get_thread")
        await opening.value
        XCTAssertEqual(store.messages.map(\.content), ["Q", "Old", "Later", "Later reply"])
    }

    func test_aReplyWithNoDeltasComesFromTheSavedChat() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_send_message") { _ in Self.ack }
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("u-new", 1, "user", "Question"), Self.message("a-new", 2, "assistant", "Whole")])
        }
        let store = store(daemon)
        await store.send(promptOverride: "Question")
        await store.handleEvent(done(stream: "s-1", message: "a-new"))
        try await waitUntil { store.messages.last?.content == "Whole" }
        XCTAssertEqual(store.messages.last?.status, .complete)
    }

    func test_aLateResyncCannotUndoTheSelectedVersion() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", Self.before, versions: #"[{"message_id":"a-1","index":1,"count":2}]"#)
        }
        daemon.on("chat_select_version") { _ in #"{"result":{"selected":true}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        daemon.hold("chat_get_thread")
        let resync = Task { await store.handleEvent(.resyncRequired) }
        try await waitUntil { daemon.calls("chat_get_thread").count == 2 }
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("a-new", 2, "assistant", "New")],
                        versions: #"[{"message_id":"a-new","index":2,"count":2}]"#)
        }
        await store.selectVersion(messageId: "a-1", index: 2)
        daemon.release("chat_get_thread")
        await resync.value
        XCTAssertEqual(store.messages.map(\.id), ["a-new"])
        XCTAssertEqual(store.versions.first?.index, 2)
    }

    func test_anUnreadSelectionCannotTakeAFollowUpForTheWrongVersion() async throws {
        let daemon = ScriptedDaemon()
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", Self.before, versions: #"[{"message_id":"a-1","index":1,"count":2}]"#)
        }
        daemon.on("chat_select_version") { _ in #"{"result":{"selected":true}}"# }
        let store = store(daemon)
        await store.openThread("t-1")
        daemon.on("chat_get_thread") { _ in #"{"error":{"code":"unavailable","message":"chat-storage-unavailable"}}"# }
        await store.selectVersion(messageId: "a-1", index: 2)
        XCTAssertTrue(store.versionNeedsRefresh)
        store.draftText = "About the old reply"
        await store.send()
        await store.regenerate(messageId: "a-1")
        XCTAssertTrue(daemon.calls("chat_send_message").isEmpty)
        XCTAssertEqual(store.draftText, "About the old reply")
        daemon.on("chat_get_thread") { _ in
            Self.opened("t-1", [Self.message("a-new", 2, "assistant", "New")],
                        versions: #"[{"message_id":"a-new","index":2,"count":2}]"#)
        }
        await store.selectVersion(messageId: "a-1", index: 2)
        XCTAssertFalse(store.versionNeedsRefresh)
        XCTAssertEqual(store.messages.map(\.id), ["a-new"])
        XCTAssertEqual(daemon.calls("chat_select_version").count, 1)
    }

    #if DEBUG
    /// The sample core keeps versions as the daemon does.
    func test_theSampleCoreKeepsTheReplacedReplyAsAVersion() async throws {
        let client = SampleDaemonClient(.normalDay) { _ in }
        let id = SampleDaemonData.sampleChatThreadTeeId
        let before = try await client.chatGetThread(threadId: id)
        let old = try XCTUnwrap(before.messages.last)
        XCTAssertTrue(before.versions.isEmpty)
        let ack = try await client.chatSendMessage(
            threadId: id, modelId: nil, temporary: nil, collectTrace: nil, content: "", attachments: [],
            regenerateMessageId: old.id)
        var now = try await client.chatGetThread(threadId: id)
        let deadline = ContinuousClock.now + .seconds(5)
        while now.messages.last?.status != .complete, ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
            now = try await client.chatGetThread(threadId: id)
        }
        XCTAssertEqual(now.versions, [.init(messageId: ack.assistantMessageId, index: 2, count: 2)])
        _ = try await client.chatSelectVersion(threadId: id, messageId: ack.assistantMessageId, index: 1)
        now = try await client.chatGetThread(threadId: id)
        XCTAssertEqual(now.messages, before.messages)
        XCTAssertEqual(now.versions, [.init(messageId: old.id, index: 1, count: 2)])
    }

    func test_theSampleCorePutsTheReplyBackWhenARegenerateIsStopped() async throws {
        let gate = AsyncStream<Void>.makeStream()
        let client = SampleDaemonClient(.normalDay) { previous in
            if previous == 1 { for await _ in gate.stream {} }
        }
        let id = SampleDaemonData.sampleChatThreadTeeId
        let before = try await client.chatGetThread(threadId: id)
        let ack = try await client.chatSendMessage(
            threadId: id, modelId: nil, temporary: nil, collectTrace: nil, content: "", attachments: [],
            regenerateMessageId: try XCTUnwrap(before.messages.last?.id))
        _ = try await client.chatCancelStream(streamId: ack.streamId)
        gate.continuation.finish()
        var now = try await client.chatGetThread(threadId: id)
        let deadline = ContinuousClock.now + .seconds(5)
        while now.messages != before.messages, ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
            now = try await client.chatGetThread(threadId: id)
        }
        XCTAssertEqual(now.messages, before.messages)
        XCTAssertTrue(now.versions.isEmpty)
    }
    #endif
}
