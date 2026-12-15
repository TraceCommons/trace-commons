import AppKit
import Foundation
import SwiftUI
import TCDesign
@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

@MainActor
final class ChatStoreTests: XCTestCase {
    private func isolatedDefaults() -> UserDefaults {
        let suite = "chat-store-tests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        addTeardownBlock {
            defaults.removePersistentDomain(forName: suite)
        }
        return defaults
    }

    func test_reconcileModelSelectionNeverDowngradesToIncognitoWhileTEEExists() {
        let catalog = DaemonData.ChatModelCatalog(
            models: [
                .init(id: "openai/gpt-6-sol", name: "GPT-6 Sol", tier: "incognito"),
                .init(id: "Qwen/Qwen3.8-27B", name: "Qwen 3.8 27B", tier: "near_ai"),
                .init(id: "moonshotai/kimi-k3", name: "Kimi K3", tier: "external"),
            ],
            defaultModelId: nil,
            tierOrder: ["near_ai", "external", "incognito"])

        // Absent stored TEE model picks NEAR AI TEE, never Incognito.
        XCTAssertEqual(
            ChatStore.reconcileModelSelection(stored: "removed/model", catalog: catalog),
            "Qwen/Qwen3.8-27B")

        // Stored model present in catalog is preserved.
        XCTAssertEqual(
            ChatStore.reconcileModelSelection(stored: "moonshotai/kimi-k3", catalog: catalog),
            "moonshotai/kimi-k3")
    }

    func test_collectTraceDefaultsFalseAndTemporaryDisablesCollectTrace() async {
        let store = ChatStore(client: nil, defaults: isolatedDefaults())
        XCTAssertFalse(store.collectTrace)
        XCTAssertFalse(store.temporaryChat)

        await store.setCollectTrace(true)
        XCTAssertTrue(store.collectTrace)

        store.setTemporaryChat(true)
        XCTAssertTrue(store.temporaryChat)
        XCTAssertFalse(store.collectTrace, "enabling temporary must force collectTrace off")

        await store.setCollectTrace(true)
        XCTAssertFalse(store.collectTrace)
        XCTAssertEqual(store.inlineErrorLabel, "chat-temporary-cannot-collect")
    }

    func test_attachAwaitingStaysLoadingWhileNilWithoutAwaitingIsCoreDown() {
        let store = ChatStore(client: nil, defaults: isolatedDefaults())
        store.attach(nil, awaiting: true)
        XCTAssertEqual(store.phase, .loading)
        XCTAssertTrue(store.awaiting)
        XCTAssertFalse(store.isCoreDown)

        store.attach(nil, awaiting: false)
        XCTAssertEqual(store.phase, .failed(.unreachable))
        XCTAssertFalse(store.awaiting)
        XCTAssertTrue(store.isCoreDown)
    }

    func test_chatTierToneSeparatesTiersAndNeverUpgradesUnverifiedProof() {
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai"), .on)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "external"), .accent)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "incognito"), .ask)

        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .verified), .on)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "external", proof: .verified), .accent)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .pending), .neutral)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .gatewayOnly), .ask)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .failed), .failed)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "incognito", proof: .verified), .ask)
    }

    func test_transcriptFollowsGrowthUntilReaderScrollsAway() {
        var follow = ChatScrollFollow()
        func scroll(top: CGFloat, height: CGFloat, viewport: CGFloat = 400) {
            follow.update(frame: CGRect(x: 0, y: top, width: 600, height: height), viewportHeight: viewport)
        }
        scroll(top: -100, height: 500)
        scroll(top: -100, height: 580)
        XCTAssertTrue(follow.isFollowing)

        scroll(top: -55, height: 580)
        XCTAssertFalse(follow.isFollowing)
        scroll(top: -55, height: 650)
        scroll(top: -55, height: 650, viewport: 570)
        XCTAssertFalse(follow.isFollowing)

        scroll(top: -71, height: 650, viewport: 570)
        XCTAssertTrue(follow.isFollowing)
    }

    #if DEBUG
    func test_composerDraftsAndAttachmentsStayWithTheirConversation() async throws {
        let client = SampleDaemonClient(.normalDay)
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.load()
        let thread = try XCTUnwrap(store.threads.first)
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID()).txt")
        try Data("draft attachment".utf8).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }

        store.draftText = "New chat draft"
        let newComposerID = store.composerID
        await store.openThread(thread.id)
        XCTAssertNotEqual(store.composerID, newComposerID)
        XCTAssertTrue(store.draftText.isEmpty)
        store.draftText = "Saved conversation draft"
        store.addAttachment(from: file)
        XCTAssertEqual(store.pendingAttachments.count, 1)

        store.startNewChat()
        XCTAssertEqual(store.draftText, "New chat draft")
        XCTAssertTrue(store.pendingAttachments.isEmpty)
        let regularComposerID = store.composerID
        store.setTemporaryChat(true)
        XCTAssertNotEqual(store.composerID, regularComposerID)
        XCTAssertTrue(store.draftText.isEmpty)
        store.draftText = "Temporary draft"
        store.addAttachment(from: file)

        await store.openThread(thread.id)
        XCTAssertEqual(store.draftText, "Saved conversation draft")
        XCTAssertEqual(store.pendingAttachments.map(\.displayName), [file.lastPathComponent])
        store.startNewChat(temporary: true)
        XCTAssertTrue(store.draftText.isEmpty)
        XCTAssertTrue(store.pendingAttachments.isEmpty)
    }

    func test_sampleStreamingLifecycleAndReceiptSettlement() async throws {
        let defaults = isolatedDefaults()
        let client = SampleDaemonClient(.normalDay)
        let store = ChatStore(client: client, defaults: defaults)
        store.attach(client)

        let runner = Task { await store.run() }
        defer { runner.cancel() }

        let loadDeadline = Date().addingTimeInterval(3)
        while store.phase != .loaded, Date() < loadDeadline {
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertEqual(store.phase, .loaded)
        XCTAssertNotNil(store.catalog)
        XCTAssertFalse(store.threads.isEmpty)

        store.startNewChat()
        store.draftText = "Hello private TEE"
        await store.send()
        XCTAssertEqual(store.draftText, "")
        XCTAssertNotNil(store.activeThread)

        let streamDeadline = Date().addingTimeInterval(5)
        while store.latestAssistantMessage?.receiptSummary?.proof != "verified",
              Date() < streamDeadline
        {
            try await Task.sleep(for: .milliseconds(25))
        }
        let assistant = try XCTUnwrap(store.latestAssistantMessage)
        XCTAssertEqual(assistant.status, .complete)
        XCTAssertTrue(assistant.content.contains("Verified TEE"))
        XCTAssertEqual(assistant.receiptSummary?.proofLabel, .verified)

        await store.inspectReceipt(for: assistant.id)
        let receipt = try XCTUnwrap(store.inspectedReceipt)
        XCTAssertTrue(receipt.isVerifiedTEE)
        XCTAssertNotNil(receipt.verifiedQuoteSha256)
        XCTAssertNotNil(receipt.verifiedMrtd)

        // Never persist search queries or drafts in UserDefaults.
        store.searchQuery = "secret search"
        store.draftText = "unsent prompt"
        let persistedKeys = Set(defaults.dictionaryRepresentation().keys)
        XCTAssertTrue(persistedKeys.contains(ChatStore.selectedModelKey))
        XCTAssertFalse(persistedKeys.contains { $0.localizedCaseInsensitiveContains("search") })
        XCTAssertFalse(persistedKeys.contains { $0.localizedCaseInsensitiveContains("draft") })
    }

    func test_stopStreamingCancelsActiveTurn() async throws {
        let gate = AsyncStream<Void>.makeStream()
        defer { gate.continuation.finish() }
        let client = SampleDaemonClient(.normalDay) { previousChunks in
            if previousChunks == 1 {
                for await _ in gate.stream {}
            }
        }
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)
        let runner = Task { await store.run() }
        defer { runner.cancel() }
        try await waitForChat { store.phase == .loaded }

        let window = hostChatWindow(store)
        defer { window.close() }
        try submitThroughComposer("Cancel me", in: window)
        try await waitForChat { !(store.latestAssistantMessage?.content.isEmpty ?? true) }
        XCTAssertTrue(store.isStreaming)
        await store.stopStreaming()
        gate.continuation.finish()
        try await waitForChat { !store.isStreaming }
        XCTAssertEqual(store.latestAssistantMessage?.status, .cancelled)
        XCTAssertFalse(try XCTUnwrap(store.latestAssistantMessage).content.isEmpty)

        try submitThroughComposer("Follow up", in: window)
        try await waitForChat { store.latestAssistantMessage?.status == .complete }
        XCTAssertTrue(store.messages.contains { $0.content == "Follow up" })
    }

    func test_temporaryTurnStaysOutOfReopenedChatHistory() async throws {
        let client = SampleDaemonClient(.normalDay)
        let defaults = isolatedDefaults()
        let store = ChatStore(client: client, defaults: defaults)
        let runner = Task { await store.run() }
        defer { runner.cancel() }
        try await waitForChat { store.phase == .loaded }

        store.setTemporaryChat(true)
        let window = hostChatWindow(store)
        try submitThroughComposer("Temporary turn", in: window)
        try await waitForChat { store.latestAssistantMessage?.status == .complete }
        let temporaryID = try XCTUnwrap(store.activeThread?.id)
        store.draftText = "Temporary unsent text"
        window.contentView = nil
        window.close()
        try await waitForChat { !store.isTemporaryActive }
        XCTAssertTrue(store.draftText.isEmpty)

        await store.load()
        let reopenedWindow = hostChatWindow(store)
        defer { reopenedWindow.close() }
        XCTAssertNil(store.activeThread)
        XCTAssertTrue(store.messages.isEmpty)
        XCTAssertFalse(store.threads.contains { $0.id == temporaryID })
    }

    func test_stopRecoversWhenCompletionEventWasMissed() async throws {
        let client = SampleDaemonClient(.normalDay) { _ in }
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.load()
        await store.send(promptOverride: "Complete while disconnected from events")
        let threadID = try XCTUnwrap(store.activeThread?.id)
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(5)
        while clock.now < deadline {
            let thread = try await client.chatGetThread(threadId: threadID)
            if thread.messages.last?.status == .complete { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertTrue(store.isStreaming)
        await store.stopStreaming()
        XCTAssertFalse(store.isStreaming)
        XCTAssertFalse(store.isStopping)
        XCTAssertEqual(store.latestAssistantMessage?.status, .complete)
    }

    /// Leaving a temporary chat deletes it from the daemon, whose RAM-only
    /// store would otherwise keep its prompt and reply until the daemon exits.
    func test_leavingATemporaryChatDeletesItFromTheDaemon() async throws {
        let client = SampleDaemonClient(.normalDay) { _ in }
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.load()
        store.setTemporaryChat(true)
        await store.send(promptOverride: "Temporary prompt")
        let temporaryID = try XCTUnwrap(store.activeThread?.id)
        _ = try await client.chatGetThread(threadId: temporaryID)

        store.startNewChat()

        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(5)
        var deleted = false
        while !deleted, clock.now < deadline {
            do {
                _ = try await client.chatGetThread(threadId: temporaryID)
                try await Task.sleep(for: .milliseconds(10))
            } catch {
                deleted = true
            }
        }
        XCTAssertTrue(deleted, "the temporary thread must be deleted from the daemon")
    }

    /// Opening a thread shows its model for that thread only: a new chat
    /// goes back to the default, never to the Incognito model just viewed.
    func test_openingAnIncognitoThreadLeavesTheNewChatDefault() async throws {
        let client = SampleDaemonClient(.normalDay)
        let defaults = isolatedDefaults()
        let store = ChatStore(client: client, defaults: defaults)
        await store.load()
        XCTAssertEqual(store.activeModelId, "Qwen/Qwen3.8-27B")

        await store.openThread(SampleDaemonData.sampleChatThreadIncognitoId)
        XCTAssertEqual(store.activeModelId, "openai/gpt-6-sol")

        store.startNewChat()
        XCTAssertEqual(store.activeModelId, "Qwen/Qwen3.8-27B")
        XCTAssertEqual(defaults.string(forKey: ChatStore.selectedModelKey), "Qwen/Qwen3.8-27B")
    }

    /// A resync takes the reply the daemon finished while events were lost,
    /// and a delta from a stream the store no longer owns is not appended.
    func test_resyncRefetchesTheTurnAndStaleDeltasAreDropped() async throws {
        let client = SampleDaemonClient(.normalDay) { _ in }
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.load()
        // No `run()`: every stream event is lost.
        await store.send(promptOverride: "Finish while events are dropped")
        let threadID = try XCTUnwrap(store.activeThread?.id)
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(5)
        var finished: DaemonData.ChatMessage?
        while finished == nil, clock.now < deadline {
            let thread = try await client.chatGetThread(threadId: threadID)
            if let last = thread.messages.last, last.status == .complete { finished = last }
            else { try await Task.sleep(for: .milliseconds(10)) }
        }
        let reply = try XCTUnwrap(finished)
        XCTAssertTrue(store.isStreaming)

        await store.handleEvent(.resyncRequired)
        XCTAssertFalse(store.isStreaming)
        XCTAssertEqual(store.latestAssistantMessage?.id, reply.id)
        XCTAssertEqual(store.latestAssistantMessage?.content, reply.content)
        XCTAssertEqual(store.latestAssistantMessage?.status, .complete)

        await store.handleEvent(.chatStreamDelta(DaemonData.ChatStreamDelta(
            streamId: "abandoned-stream", threadId: threadID, messageId: reply.id, seq: 99, delta: " again")))
        XCTAssertEqual(store.latestAssistantMessage?.content, reply.content)
    }

    /// A cancel the daemon accepted whose `done` never arrives does not
    /// leave the turn stopping forever.
    func test_stopSettlesWhenTheDoneEventNeverArrives() async throws {
        let gate = AsyncStream<Void>.makeStream()
        defer { gate.continuation.finish() }
        let client = SampleDaemonClient(.normalDay) { previousChunks in
            if previousChunks == 1 {
                for await _ in gate.stream {}
            }
        }
        let store = ChatStore(client: client, defaults: isolatedDefaults(), stopTimeout: .milliseconds(100))
        await store.load()
        // No `run()`: the `done` event never reaches the store.
        await store.send(promptOverride: "Never reports done")
        XCTAssertTrue(store.isStreaming)
        let streamId = try XCTUnwrap(store.activeStreamId)
        let threadId = try XCTUnwrap(store.activeThread?.id)
        await store.handleEvent(.chatToolCallStarted(DaemonData.ChatToolCallStarted(
            streamId: streamId, threadId: threadId, messageId: "m-x", callId: "c-stale",
            tool: "edit_file", group: "files", class: "write_confirmable", target: "f0/a.rs")))
        await store.handleEvent(.chatToolApprovalRequested(DaemonData.ChatToolApprovalRequest(
            streamId: streamId, threadId: threadId, callId: "c-stale", tool: "edit_file",
            action: "edit_file", class: "write_confirmable", target: "f0/a.rs",
            offerAllowForChat: false, preview: .unsupported(kind: "x"))))
        XCTAssertFalse(store.activeRunningToolCalls.isEmpty)
        XCTAssertNotNil(store.pendingApprovalsByThread[threadId])
        await store.stopStreaming()
        XCTAssertTrue(store.isStopping)

        try await waitForChat { !store.isStopping }
        XCTAssertFalse(store.isStreaming)
        XCTAssertTrue(store.activeRunningToolCalls.isEmpty)
        XCTAssertNil(store.pendingApprovalsByThread[threadId])
        XCTAssertNotEqual(store.latestAssistantMessage?.status, .streaming)
    }

    /// Every failed action shows a label: the daemon's own, or the generic
    /// one for a failure without one.
    func test_everyFailedActionShowsAnErrorLabel() {
        XCTAssertEqual(
            ChatStore.extractChatErrorLabel(DaemonDataError.daemon(code: "busy", message: "chat-stream-already-active")),
            "chat-stream-already-active")
        let unlabelled: [Error] = [
            DaemonDataError.unreachable,
            DaemonDataError.daemon(code: "internal", message: ""),
            DaemonDataError.undecodable(method: "chat_send_message"),
            CancellationError(),
        ]
        for error in unlabelled {
            XCTAssertEqual(ChatStore.extractChatErrorLabel(error), ChatStore.genericErrorLabel, "\(error)")
        }
        XCTAssertNil(ChatStore.extractChatErrorLabel(DaemonDataError.notAvailableYet(method: "chat_list_models")))
    }

    private func hostChatWindow(_ store: ChatStore) -> NSWindow {
        _ = NSApplication.shared
        let model = AppModel()
        model.setStartupForTesting(.running)
        let bounds = NSRect(x: 0, y: 0, width: 1000, height: 720)
        let view = ChatWindowView(capture: .init(store: store), navigation: MainWindowNavigation())
            .environmentObject(model)
            .frame(width: bounds.width, height: bounds.height)
        let window = NSWindow(contentRect: bounds, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let hosting = NSHostingView(rootView: view)
        window.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        return window
    }

    private func submitThroughComposer(_ text: String, in window: NSWindow) throws {
        let content = try XCTUnwrap(window.contentView)
        content.layoutSubtreeIfNeeded()
        let editor = try XCTUnwrap(editableTextView(in: content))
        editor.insertText(text, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
        let enter = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: "\r",
            charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36))
        editor.keyDown(with: enter)
    }

    private func editableTextView(in view: NSView) -> NSTextView? {
        if let editor = view as? NSTextView, editor.isEditable { return editor }
        return view.subviews.lazy.compactMap { self.editableTextView(in: $0) }.first
    }

    private func waitForChat(_ condition: () -> Bool) async throws {
        let clock = ContinuousClock()
        let deadline = clock.now + .seconds(5)
        while !condition(), clock.now < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertTrue(condition(), "Chat did not reach the expected state")
    }

    func test_pendingSendAcknowledgementBlocksConcurrentSend() async throws {
        final class BlockingSendTransport: DaemonTransport, @unchecked Sendable {
            private let lock = NSLock()
            private var _sendCalls = 0
            private let gate = DispatchSemaphore(value: 0)

            var sendCalls: Int {
                lock.withLock { _sendCalls }
            }

            func release() {
                gate.signal()
            }

            func call(_ method: String, params _: String) -> String {
                if method == "chat_send_message" {
                    lock.withLock { _sendCalls += 1 }
                    gate.wait()
                    return #"{"ok":true,"result":{"thread_id":"t-1","user_message_id":"u-1","assistant_message_id":"a-1","stream_id":"s-1","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai"}}"#
                }
                return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
            }
        }

        let transport = BlockingSendTransport()
        let client = LiveDaemonClient(transport: transport)
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)

        let firstSend = Task { await store.send(promptOverride: "First prompt") }
        let deadline = Date().addingTimeInterval(2)
        while transport.sendCalls == 0, Date() < deadline {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(transport.sendCalls, 1)
        XCTAssertTrue(store.isStreaming, "pending send ack must count as streaming")
        store.startNewChat()
        XCTAssertTrue(store.isStreaming)

        await store.send(promptOverride: "Second concurrent prompt")
        XCTAssertEqual(transport.sendCalls, 1, "concurrent send while awaiting ack must be rejected")
        XCTAssertEqual(store.inlineErrorLabel, "chat-stream-already-active")

        transport.release()
        await firstSend.value
        XCTAssertEqual(store.activeThread?.id, "t-1")
    }

    func test_loadThreadsFollowsPaginationCursor() async {
        final class PagedThreadsTransport: DaemonTransport, @unchecked Sendable {
            func call(_ method: String, params paramsJSON: String) -> String {
                guard method == "chat_list_threads" else {
                    return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
                }
                if paramsJSON.contains("cursor-2") {
                    return #"{"ok":true,"result":{"threads":[{"id":"t-page-2","title":"Page 2","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T00:00:00Z","last_proof":"verified"}],"next_cursor":null}}"#
                }
                return #"{"ok":true,"result":{"threads":[{"id":"t-page-1","title":"Page 1","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T00:00:00Z","last_proof":"verified"}],"next_cursor":"cursor-2"}}"#
            }
        }

        let client = LiveDaemonClient(transport: PagedThreadsTransport())
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)
        await store.loadThreads()
        XCTAssertEqual(store.threads.map(\.id), ["t-page-1", "t-page-2"])
    }

    func test_chatUsesInferenceKeyEvenWithoutBillingSession() {
        let store = ChatStore(client: nil, defaults: isolatedDefaults())
        for session in ["absent", "expired", "present", ""] {
            XCTAssertFalse(store.needsSignIn(credential: CredentialStatus(state: "present", sessionState: session)))
        }
        XCTAssertFalse(store.needsSignIn(credential: .unreported))
        XCTAssertFalse(store.needsSignIn(credential: CredentialStatus(state: "storage_unavailable")))
        XCTAssertTrue(store.needsSignIn(credential: CredentialStatus(state: "absent", sessionState: "present")))
    }

    func test_addToolFolderRetriesAndRefreshesWithoutEnablingFiles() async {
        final class FolderTransport: DaemonTransport, Sendable {
            func call(_ method: String, params: String) -> String {
                switch method {
                case "set_settings":
                    let patch = try? JSONDecoder().decode([String: [String: [String: String]]].self, from: Data(params.utf8))
                    guard patch == ["chat_tool_folders": ["add": ["path": "/tmp/project"]]],
                          let settings = SampleDaemonData.reply("get_settings", in: .normalDay) else {
                        return #"{"ok":false,"error":{"code":"bad_params","message":"chat-folder-root-refused"}}"#
                    }
                    return #"{"ok":true,"result":\#(settings)}"#
                case "chat_list_tools":
                    return """
                    {"ok":true,"result":{"model_supports_tools":true,"folders":[],
                     "groups":[{"group":"files","ready":true,"enabled":false,"tools":["read_file"]}]}}
                    """
                default:
                    return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
                }
            }
        }

        let client = LiveDaemonClient(transport: FolderTransport())
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.addToolFolder("/")
        XCTAssertEqual(store.inlineErrorLabel, "chat-folder-root-refused")
        XCTAssertNil(store.toolList)
        await store.addToolFolder("/tmp/project")
        XCTAssertNil(store.inlineErrorLabel)
        XCTAssertEqual(store.toolList?.groups.first?.ready, true)
        XCTAssertFalse(store.activeEnabledTools.contains("files"))
    }

    func test_clearSignInRequiredErrorOnlyClearsAuthError() async {
        final class AuthFailTransport: DaemonTransport, @unchecked Sendable {
            func call(_ method: String, params _: String) -> String {
                if method == "chat_send_message" {
                    return #"{"ok":false,"error":{"code":"auth_required","message":"chat-near-ai-sign-in-required"}}"#
                }
                return #"{"ok":false,"error":{"code":"unknown_method","message":"unknown"}}"#
            }
        }

        let client = LiveDaemonClient(transport: AuthFailTransport())
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)
        await store.send(promptOverride: "Hello")
        XCTAssertTrue(store.isSignInRequiredError)
        XCTAssertTrue(store.needsSignIn(credential: CredentialStatus(state: "present")))
        store.clearSignInRequiredError()
        XCTAssertFalse(store.needsSignIn(credential: CredentialStatus(state: "present")))
        XCTAssertFalse(store.isSignInRequiredError)
        XCTAssertNil(store.inlineErrorLabel)
    }

    /// A failed resolve keeps the card and shows the error; a successful
    /// retry takes the card down and clears that error.
    func test_resolveToolCallFailureKeepsCardAndRetryClearsTheError() async {
        final class FailResolve: DaemonTransport, @unchecked Sendable {
            var fail = true
            func call(_ method: String, params _: String) -> String {
                fail
                    ? #"{"ok":false,"error":{"code":"unreachable","message":"chat-daemon-unreachable"}}"#
                    : #"{"ok":true,"result":{"resolved":true}}"#
            }
        }
        let transport = FailResolve()
        let client = LiveDaemonClient(transport: transport)
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)
        let approval = DaemonData.ChatToolApprovalRequest(
            streamId: "s-1", threadId: "t-1", callId: "c-1", tool: "edit_file",
            action: "edit_file", class: "write_confirmable", target: "f0/a.rs",
            offerAllowForChat: false, preview: .unsupported(kind: "x"))
        await store.handleEvent(.chatToolApprovalRequested(approval))
        await store.resolveToolCall(callId: "c-1", decision: .allow)
        XCTAssertEqual(store.pendingApprovalsByThread["t-1"]?.map(\.callId), ["c-1"])
        XCTAssertNotNil(store.inlineErrorLabel)

        transport.fail = false
        await store.resolveToolCall(callId: "c-1", decision: .allow)
        XCTAssertEqual(store.pendingApprovalsByThread["t-1"]?.map(\.callId) ?? [], [])
        XCTAssertNil(store.inlineErrorLabel)
    }

    /// The tool line follows the daemon's `ToolOutcome` values (`ran`,
    /// `declined`, `error`, `cancelled`); an unknown or missing outcome
    /// never reads as success.
    func test_toolLineFollowsTheDaemonsOutcomes() {
        let done = ChatWords.toolLineText(tool: "read_file", outcome: "ran")
        let declined = ChatWords.toolLineText(tool: "read_file", outcome: "declined")
        let failed = ChatWords.toolLineText(tool: "read_file", outcome: "error")
        XCTAssertFalse(done.isEmpty)
        XCTAssertNotEqual(done, failed)
        XCTAssertNotEqual(declined, failed)
        XCTAssertEqual(ChatWords.toolLineText(tool: "read_file", outcome: "cancelled"), declined)
        for unknown in ["", "ok", "something-new"] {
            XCTAssertEqual(ChatWords.toolLineText(tool: "read_file", outcome: unknown), failed, unknown)
        }
    }

    func test_approvalLifecycleFollowsEvents() async throws {
        let client = SampleDaemonClient(.normalDay)
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        await store.load()
        let thread = try XCTUnwrap(store.threads.first)
        await store.openThread(thread.id)

        let started = DaemonData.ChatToolCallStarted(
            streamId: "s-1",
            threadId: thread.id,
            messageId: "m-1",
            callId: "c-1",
            tool: "edit_file",
            group: "files",
            class: "write_confirmable",
            target: "f0/a.rs")
        await store.handleEvent(.chatToolCallStarted(started))
        XCTAssertEqual(store.activeRunningToolCalls.map(\.callId), ["c-1"])

        let approval = DaemonData.ChatToolApprovalRequest(
            streamId: "s-1",
            threadId: thread.id,
            callId: "c-1",
            tool: "edit_file",
            action: "edit_file",
            class: "write_confirmable",
            target: "f0/a.rs",
            offerAllowForChat: true,
            preview: .fileDiff(path: "a.rs", diff: "--- a.rs\n+++ a.rs\n@@ -1 +1 @@\n-x\n+y\n"))
        await store.handleEvent(.chatToolApprovalRequested(approval))
        XCTAssertEqual(store.activePendingApprovals.map(\.callId), ["c-1"])

        await store.resolveToolCall(callId: "c-1", decision: .allow)
        XCTAssertTrue(store.activePendingApprovals.isEmpty)

        let finished = DaemonData.ChatToolCallFinished(
            streamId: "s-1",
            threadId: thread.id,
            callId: "c-1",
            tool: "edit_file",
            outcome: "ran",
            toolMessageId: "m-tool-1")
        await store.handleEvent(.chatToolCallFinished(finished))
        XCTAssertTrue(store.activeRunningToolCalls.isEmpty)
    }
    #endif
}
