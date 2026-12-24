import Foundation
import Observation
import os
import TCShellCore

/// Gateway Chat screen state and streaming lifecycle coordinator.
///
/// Mirrors `InferenceStore` and `TracesStore`: generation-guarded `attach(_:awaiting:)`
/// drops replies from a prior daemon instance, `client == nil && !awaiting` fails
/// closed as `.failed(.unreachable)`, and the default model (`defaultModelId`) is the
/// only preference persisted to `UserDefaults` (never drafts, search queries, or
/// file paths). `selectedModelId` is the model shown for the open thread, which
/// opening a thread changes without touching the persisted default.
@MainActor
@Observable
final class ChatStore {
    enum Phase: Equatable {
        case loading
        case loaded
        case failed(DaemonDataError)
    }

    /// Local file staged for the next outbound turn (kept in memory only).
    struct PendingAttachment: Identifiable, Equatable, Sendable {
        let id: UUID
        let displayName: String
        let mediaType: String
        let contentText: String?
        let path: String?
        let byteLen: Int64

        init(
            id: UUID = UUID(),
            displayName: String,
            mediaType: String,
            contentText: String? = nil,
            path: String? = nil,
            byteLen: Int64 = 0
        ) {
            self.id = id
            self.displayName = displayName
            self.mediaType = mediaType
            self.contentText = contentText
            self.path = path
            self.byteLen = byteLen
        }

        var wireInput: DaemonData.ChatAttachmentInput {
            DaemonData.ChatAttachmentInput(
                displayName: displayName,
                mediaType: mediaType,
                contentText: contentText,
                path: path)
        }
    }

    static let selectedModelKey = "chat.selectedModelId"
    /// A client-side failure with no daemon `chat-*` label. Not in the core's
    /// error table, so `ChatWords.errorMessage` shows the core's generic line.
    static let genericErrorLabel = "chat-client-failed"
    /// How long a stop whose `done` event never arrives may hold the turn in
    /// the stopping state before the store settles it from the daemon.
    static let defaultStopTimeout: Duration = .seconds(5)
    /// Fixed-label log lines only: no thread ids, content or error text.
    private static let logger = Logger(
        subsystem: Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName,
        category: "chat")
    static let maxAttachmentBytes: Int64 = 256 * 1024
    static let maxAttachmentsPerTurn = 8
    static let maxTurnAttachmentBytes: Int64 = 1024 * 1024

    private(set) var phase: Phase = .loading
    private(set) var catalog: DaemonData.ChatModelCatalog?
    private(set) var threads: [DaemonData.ChatThreadSummary] = []
    private(set) var activeThread: DaemonData.ChatThreadSummary?
    private(set) var messages: [DaemonData.ChatMessage] = []
    /// The open thread's regenerated parts that have more than one version.
    private(set) var versions: [DaemonData.ChatMessageVersion] = []
    /// A selection can still be in flight in a chat we just left.
    private var selectingVersions: Set<String> = []
    /// Changing the saved branch succeeded but reading it has not. The
    /// previous branch must not accept a follow-up intended for it.
    private(set) var versionNeedsRefresh = false
    /// The model shown for the open thread, or the default for a new chat.
    private(set) var selectedModelId: String?
    /// The persisted default for new chats: the person's own pick in the
    /// picker, reconciled against the catalog. Never an opened thread's model.
    private(set) var defaultModelId: String?

    /// Ephemeral RAM-only chat toggle for a new thread; forces `collectTrace = false`.
    private(set) var temporaryChat = false
    /// Opt-in trace collection toggle; ALWAYS false by default.
    private(set) var collectTrace = false
    private var changingCollection: Set<String> = []

    /// Ephemeral UI state (never persisted to UserDefaults).
    var searchQuery = ""
    var draftText = ""
    private(set) var pendingAttachments: [PendingAttachment] = []
    private(set) var composerID = UUID()
    private struct ComposerDraft {
        var text = ""
        var attachments: [PendingAttachment] = []
        var isEmpty: Bool { text.isEmpty && attachments.isEmpty }
    }
    // A nil key is the regular new-chat composer. Temporary drafts are never parked.
    @ObservationIgnored private var savedDrafts: [String?: ComposerDraft] = [:]
    @ObservationIgnored private var threadLoadID = UUID()
    @ObservationIgnored private var openingThreadID: String?
    @ObservationIgnored private var openingNeedsReread = false
    @ObservationIgnored private var refreshID = UUID()

    /// Active streaming state.
    private(set) var activeStreamId: String?
    private(set) var activeStreamMessageId: String?
    private(set) var isStopping = false
    /// The last delta sequence applied to the owned stream, so a replayed or
    /// stale delta is never appended twice.
    @ObservationIgnored private var lastAppliedDeltaSeq: UInt64?
    /// Set when deltas of the owned stream were lost (a resync, or a gap in
    /// sequence numbers): the finished turn is refetched from the daemon.
    @ObservationIgnored private var streamMissedDeltas = false
    /// The owned stream replaces a reply. The daemon keeps the old one as a
    /// version and may put it back, so the thread is read again at the end.
    @ObservationIgnored private var beforeRegeneration: [DaemonData.ChatMessage]?
    private var streamRegenerates: Bool { beforeRegeneration != nil }
    /// A re-read was due while a send awaited its ack: it runs after that turn.
    @ObservationIgnored private var rereadPending = false
    @ObservationIgnored private var stopTimeoutTask: Task<Void, Never>?
    @ObservationIgnored private let stopTimeout: Duration

    /// Fixed daemon `chat-*` error label shown inline above the composer.
    private(set) var inlineErrorLabel: String?

    /// Slide-over Attestation Receipt drawer state.
    private(set) var inspectedReceiptMessageId: String?
    private(set) var inspectedReceipt: DaemonData.ChatReceipt?
    private(set) var inspectedEarlierRounds: [DaemonData.ChatReceipt] = []
    private(set) var receiptLoading = false

    /// Chat tools state.
    private(set) var toolList: DaemonData.ChatToolList?
    private(set) var pendingEnabledTools: Set<String> = []
    /// Calls whose approval decision is awaiting the daemon: a second tap is ignored.
    private var resolvingCallIds: Set<String> = []
    /// The error label a failed resolve set, so a later successful resolve
    /// clears that error and no other.
    private var resolveErrorLabel: String?
    private(set) var runningToolCalls: [DaemonData.ChatToolCallStarted] = []
    private(set) var pendingApprovalsByThread: [String: [DaemonData.ChatToolApprovalRequest]] = [:]

    /// Per-method daemon failures; cleared when the method next succeeds.
    private(set) var failures: [String: DaemonDataError] = [:]

    private(set) var client: (any DaemonDataClient)?
    private(set) var awaiting = false
    private var generation = 0
    @ObservationIgnored private let defaults: UserDefaults

    /// Buffers streaming events that may race ahead of `chat_send_message`'s ack.
    @ObservationIgnored private var bufferedDeltas: [String: [DaemonData.ChatStreamDelta]] = [:]
    @ObservationIgnored private var bufferedDone: [String: DaemonData.ChatStreamDone] = [:]
    @ObservationIgnored private var bufferedError: [String: DaemonData.ChatStreamError] = [:]
    @ObservationIgnored private var bufferedReceipts: [String: DaemonData.ChatReceiptUpdated] = [:]

    init(
        client: (any DaemonDataClient)?,
        defaults: UserDefaults = .standard,
        stopTimeout: Duration = ChatStore.defaultStopTimeout
    ) {
        self.client = client
        self.defaults = defaults
        self.stopTimeout = stopTimeout
        let stored = defaults.string(forKey: Self.selectedModelKey)
        self.defaultModelId = stored
        self.selectedModelId = stored
    }

    // MARK: Derived state

    var isStreaming: Bool { activeStreamId != nil || activeStreamMessageId != nil }

    var activeModel: DaemonData.ChatModel? {
        guard let models = catalog?.models else { return nil }
        if let selectedModelId, let matched = models.first(where: { $0.id == selectedModelId }) {
            return matched
        }
        if let defaultId = catalog?.defaultModelId, let matched = models.first(where: { $0.id == defaultId }) {
            return matched
        }
        return models.first
    }

    var activeModelId: String? {
        activeModel?.id ?? selectedModelId ?? catalog?.defaultModelId
    }

    var activeModelDisplayName: String {
        activeModel?.displayName ?? activeModelId ?? ChatWords.unknownValue
    }

    var activeTier: String {
        activeModel?.tierLabel ?? activeThread?.tier ?? "unknown"
    }

    var isTemporaryActive: Bool {
        activeThread?.temporary ?? temporaryChat
    }

    var activeEnabledTools: Set<String> {
        if let thread = activeThread {
            return Set(thread.enabledTools)
        }
        return pendingEnabledTools
    }

    var activePendingApprovals: [DaemonData.ChatToolApprovalRequest] {
        guard let threadId = activeThread?.id else { return [] }
        return pendingApprovalsByThread[threadId] ?? []
    }

    var activeRunningToolCalls: [DaemonData.ChatToolCallStarted] {
        guard let threadId = activeThread?.id else { return [] }
        return runningToolCalls.filter { $0.threadId == threadId }
    }

    var isCollectTraceOn: Bool {
        isTemporaryActive ? false : (activeThread?.collectTrace ?? collectTrace)
    }

    var isSelectingVersion: Bool {
        guard let id = activeThread?.id else { return false }
        return selectingVersions.contains(id)
    }

    /// Versions change only while nothing is being written in the open chat.
    var canSelectVersion: Bool {
        !isStreaming && !isSelectingVersion && !messages.contains { $0.status == .streaming }
    }

    var canToggleTemporary: Bool {
        activeThread == nil && !isStreaming
    }

    private var changingCollectionHere: Bool {
        guard let id = activeThread?.id else { return false }
        return changingCollection.contains(id)
    }

    var canToggleCollectTrace: Bool {
        !isTemporaryActive && !changingCollectionHere && !isAwaitingStreamAcknowledgement
    }

    var waitingForChatChange: Bool {
        isSelectingVersion || versionNeedsRefresh || changingCollectionHere
    }

    var isBalanceTooLow: Bool {
        inlineErrorLabel == "chat-near-ai-balance-too-low"
    }

    var isSignInRequiredError: Bool {
        inlineErrorLabel == "chat-near-ai-sign-in-required"
    }

    /// Chat sends with the inference key. Billing and Commons renewal use
    /// separate sessions and can require sign-in while that key still works.
    func needsSignIn(credential: CredentialStatus) -> Bool {
        if isSignInRequiredError { return true }
        switch credential.state {
        case "absent", "cancelled", "failed", "obtaining": return true
        default: return false
        }
    }

    var latestAssistantMessage: DaemonData.ChatMessage? {
        messages.last(where: { $0.role == "assistant" })
    }

    var groupedThreads: [ChatThreadGrouping.Section] {
        ChatThreadGrouping.group(threads, query: searchQuery)
    }

    var isCoreDown: Bool {
        if case .failed(.unreachable) = phase { return true }
        return false
    }

    // MARK: Model reconciliation (never silently downgrades to Incognito)

    /// Reconcile a persisted model choice against the daemon's live catalog.
    /// Keeps the stored selection if still listed; otherwise chooses the daemon's
    /// default (or most-private available TEE tier) and never downgrades to
    /// Incognito while a TEE model exists.
    static func reconcileModelSelection(
        stored: String?,
        catalog: DaemonData.ChatModelCatalog
    ) -> String? {
        if let stored, catalog.models.contains(where: { $0.id == stored }) {
            return stored
        }
        if let defaultId = catalog.defaultModelId,
           catalog.models.contains(where: { $0.id == defaultId })
        {
            return defaultId
        }
        if let nearAi = catalog.models.first(where: { $0.tier == "near_ai" }) {
            return nearAi.id
        }
        if let external = catalog.models.first(where: { $0.tier == "external" }) {
            return external.id
        }
        return catalog.defaultModelId ?? catalog.models.first?.id
    }

    // MARK: Lifecycle & events

    /// Attach a new daemon client (or `nil`). Drops any in-flight work from an
    /// earlier client generation.
    func attach(_ client: (any DaemonDataClient)?, awaiting: Bool = false) {
        markActiveStreamAborted()
        self.client = client
        self.awaiting = awaiting && client == nil
        generation += 1
        selectingVersions = []
        changingCollection = []
        failures = [:]
        inlineErrorLabel = nil
        bufferedDeltas = [:]
        bufferedDone = [:]
        bufferedError = [:]
        bufferedReceipts = [:]
        if client == nil {
            phase = self.awaiting ? .loading : .failed(.unreachable)
            if !self.awaiting {
                failures["chat_list_threads"] = .unreachable
            }
        } else {
            phase = .loading
        }
    }

    /// Initial load followed by live opt-in chat events until the task cancels
    /// or the stream ends.
    func run() async {
        guard !awaiting else { return }
        await load()
        guard let client else { return }
        let mine = generation
        for await event in client.events() {
            if Task.isCancelled || mine != generation { break }
            await handleEvent(event)
        }
        guard !Task.isCancelled, mine == generation else { return }
        markActiveStreamAborted()
        failures["events"] = .unreachable
        phase = .failed(.unreachable)
    }

    func load() async {
        guard !awaiting else { return }
        guard client != nil else {
            phase = .failed(.unreachable)
            failures["chat_list_threads"] = .unreachable
            return
        }
        async let modelsTask: Void = loadModels(cacheOnly: false)
        async let threadsTask: Void = loadThreads()
        async let toolsTask: Void = loadTools()
        _ = await (modelsTask, threadsTask, toolsTask)
        if failures["chat_list_threads"] == .unreachable && failures["chat_list_models"] == .unreachable {
            phase = .failed(.unreachable)
        } else if let error = failures["chat_list_threads"], threads.isEmpty && catalog == nil {
            phase = .failed(error)
        } else {
            phase = .loaded
        }
    }

    func loadModels(cacheOnly: Bool = false) async {
        guard let client else {
            failures["chat_list_models"] = .unreachable
            return
        }
        let mine = generation
        do {
            let loaded = try await client.chatListModels(cacheOnly: cacheOnly)
            guard mine == generation else { return }
            failures["chat_list_models"] = nil
            catalog = loaded
            let reconciled = Self.reconcileModelSelection(stored: defaultModelId, catalog: loaded)
            if let reconciled, reconciled != defaultModelId {
                defaultModelId = reconciled
                defaults.set(reconciled, forKey: Self.selectedModelKey)
            }
            // An open thread keeps showing its own model; a new chat shows the default.
            if activeThread == nil {
                selectedModelId = defaultModelId
            }
        } catch let error as DaemonDataError {
            guard mine == generation else { return }
            if case .notAvailableYet = error { return }
            failures["chat_list_models"] = error
        } catch {
            guard mine == generation else { return }
            failures["chat_list_models"] = .undecodable(method: "chat_list_models")
        }
    }

    func loadThreads() async {
        guard let client else {
            failures["chat_list_threads"] = .unreachable
            return
        }
        let mine = generation
        do {
            var allThreads: [DaemonData.ChatThreadSummary] = []
            var seenIds: Set<String> = []
            var nextCursor: String?
            for _ in 0..<100 {
                let list = try await client.chatListThreads(query: nil, limit: nil, cursor: nextCursor)
                guard mine == generation else { return }
                for thread in list.threads where seenIds.insert(thread.id).inserted {
                    allThreads.append(thread)
                }
                guard let cursor = list.nextCursor, !cursor.isEmpty, cursor != nextCursor else {
                    break
                }
                nextCursor = cursor
            }
            failures["chat_list_threads"] = nil
            threads = allThreads
            if let currentId = activeThread?.id,
               let updated = allThreads.first(where: { $0.id == currentId })
            {
                activeThread = updated
                if !updated.temporary {
                    collectTrace = updated.collectTrace
                }
            }
            if phase == .loading {
                phase = .loaded
            }
        } catch let error as DaemonDataError {
            guard mine == generation else { return }
            if case .notAvailableYet = error {
                phase = .loaded
                return
            }
            failures["chat_list_threads"] = error
            if case .unreachable = error {
                phase = .failed(.unreachable)
            }
        } catch {
            guard mine == generation else { return }
            failures["chat_list_threads"] = .undecodable(method: "chat_list_threads")
        }
    }

    func loadTools() async {
        guard let client else { return }
        let mine = generation
        let threadID = activeThread?.id
        do {
            let loaded = try await client.chatListTools(
                threadId: threadID,
                modelId: activeModelId)
            guard mine == generation else { return }
            // Another chat was opened meanwhile: read its own list instead.
            guard activeThread?.id == threadID else { return await loadTools() }
            toolList = loaded
        } catch {
            // Older daemons without chat_list_tools leave toolList nil.
        }
    }

    /// Adding an allowed folder leaves the per-thread Files toggle unchanged.
    func addToolFolder(_ path: String) async {
        guard let client else { return }
        let mine = generation
        do {
            _ = try await client.setChatToolFolders(add: [path], remove: [])
            guard mine == generation else { return }
            if inlineErrorLabel?.hasPrefix("chat-folder-") == true {
                inlineErrorLabel = nil
            }
            await loadTools()
        } catch {
            guard mine == generation else { return }
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func setToolEnabled(group: String, enabled: Bool) async {
        guard let client else { return }
        if let thread = activeThread {
            let mine = generation
            do {
                let res = try await client.chatSetToolEnabled(
                    threadId: thread.id, group: group, enabled: enabled)
                guard mine == generation else { return }
                if let idx = threads.firstIndex(where: { $0.id == thread.id }) {
                    threads[idx].enabledTools = res.enabledTools
                }
                // The reply is about `thread`, which may no longer be open.
                guard activeThread?.id == thread.id else { return }
                activeThread?.enabledTools = res.enabledTools
                await loadTools()
            } catch {
                guard mine == generation, activeThread?.id == thread.id else { return }
                inlineErrorLabel = Self.extractChatErrorLabel(error)
            }
        } else {
            if enabled {
                pendingEnabledTools.insert(group)
            } else {
                pendingEnabledTools.remove(group)
            }
            if let current = toolList {
                let updatedGroups = current.groups.map { g in
                    g.group == group
                        ? DaemonData.ChatToolGroupStatus(
                            group: g.group, enabled: enabled, ready: g.ready, needs: g.needs, tools: g.tools)
                        : g
                }
                toolList = DaemonData.ChatToolList(
                    groups: updatedGroups,
                    modelSupportsTools: current.modelSupportsTools,
                    folders: current.folders)
            }
        }
    }

    func resolveToolCall(callId: String, decision: DaemonData.ChatToolDecision) async {
        guard let client, resolvingCallIds.insert(callId).inserted else { return }
        defer { resolvingCallIds.remove(callId) }
        do {
            _ = try await client.chatResolveToolCall(callId: callId, decision: decision)
            removePendingApproval(callId: callId)
            if let label = resolveErrorLabel, inlineErrorLabel == label {
                inlineErrorLabel = nil
            }
            resolveErrorLabel = nil
        } catch {
            let label = Self.extractChatErrorLabel(error)
            inlineErrorLabel = label
            resolveErrorLabel = label
        }
    }

    // MARK: User actions

    func selectModel(_ modelId: String) {
        selectedModelId = modelId
        defaultModelId = modelId
        defaults.set(modelId, forKey: Self.selectedModelKey)
        if inlineErrorLabel == "chat-model-unavailable" || inlineErrorLabel == "chat-model-no-tools" {
            inlineErrorLabel = nil
        }
        Task { [weak self] in await self?.loadTools() }
        guard let thread = activeThread, let client else { return }
        let mine = generation
        Task { [weak self] in
            guard let self else { return }
            do {
                let updated = try await client.chatUpdateThread(
                    threadId: thread.id, title: nil, modelId: modelId, pinned: nil, collectTrace: nil)
                guard mine == self.generation else { return }
                self.applyUpdatedThread(updated)
            } catch {
                guard mine == self.generation else { return }
                self.inlineErrorLabel = Self.extractChatErrorLabel(error)
            }
        }
    }

    /// The model new chats start on, from Settings. An open chat keeps its
    /// own; a new chat not yet sent takes it at once.
    func setDefaultModel(_ modelId: String) {
        guard activeThread != nil else { return selectModel(modelId) }
        defaultModelId = modelId
        defaults.set(modelId, forKey: Self.selectedModelKey)
    }

    func startNewChat(temporary: Bool? = nil) {
        guard !isAwaitingStreamAcknowledgement else { return }
        threadLoadID = UUID()
        leaveActiveThread()
        if activeThread != nil || isTemporaryActive {
            switchDraft(to: nil, temporary: temporary ?? false)
        } else {
            draftText = ""
            pendingAttachments = []
            composerID = UUID()
        }
        activeThread = nil
        messages = []
        versions = []
        versionNeedsRefresh = false
        inspectedReceiptMessageId = nil
        inspectedReceipt = nil
        receiptLoading = false
        inlineErrorLabel = nil
        collectTrace = false
        pendingEnabledTools = []
        Task { [weak self] in await self?.loadTools() }
        if let temporary {
            temporaryChat = temporary
        } else {
            temporaryChat = false
        }
        // A new chat starts on the person's default, never on the model of the
        // thread just left (an Incognito thread must not carry over).
        if let catalog {
            selectedModelId = Self.reconcileModelSelection(stored: defaultModelId, catalog: catalog)
        } else {
            selectedModelId = defaultModelId
        }
    }

    /// Starts a new chat with a question asked outside this window, and sends
    /// the question alone. An unsent new-chat draft, with its files, is not
    /// part of it: it stays parked for the next new chat.
    func askInNewChat(_ question: String) async {
        guard !isAwaitingStreamAcknowledgement else {
            inlineErrorLabel = "chat-stream-already-active"
            return
        }
        let newChat: String? = nil
        let unsent = activeThread == nil && !temporaryChat
            ? ComposerDraft(text: draftText, attachments: pendingAttachments)
            : savedDrafts[newChat]
        startNewChat()
        draftText = ""
        pendingAttachments = []
        if let unsent, !unsent.isEmpty { savedDrafts[newChat] = unsent }
        await send(promptOverride: question)
        // Not sent: this is still the new chat, so its draft comes back.
        if activeThread == nil, !temporaryChat, !isStreaming, draftText.isEmpty, pendingAttachments.isEmpty,
           let draft = savedDrafts.removeValue(forKey: newChat)
        {
            draftText = draft.text
            pendingAttachments = draft.attachments
            composerID = UUID()
        }
    }

    func setTemporaryChat(_ on: Bool) {
        guard activeThread == nil, !isStreaming, on != temporaryChat else { return }
        threadLoadID = UUID()
        switchDraft(to: nil, temporary: on)
        // A temporary and a regular draft never share tool permissions.
        pendingEnabledTools = []
        temporaryChat = on
        if on {
            collectTrace = false
        }
        if inlineErrorLabel == "chat-temporary-cannot-collect" {
            inlineErrorLabel = nil
        }
    }

    /// Closing the window ends a temporary chat: its stream is cancelled and
    /// the daemon's RAM-only copy is deleted (`leaveActiveThread`). A turn still
    /// waiting for its acknowledgement is abandoned here; `send` deletes the
    /// temporary thread its late ack names.
    func discardTemporaryChatOnClose() {
        guard isTemporaryActive else { return }
        if isAwaitingStreamAcknowledgement {
            markActiveStreamAborted()
        }
        startNewChat()
    }

    func setCollectTrace(_ on: Bool) async {
        if isTemporaryActive {
            collectTrace = false
            if on {
                inlineErrorLabel = "chat-temporary-cannot-collect"
            }
            return
        }
        guard canToggleCollectTrace else { return }
        let previous = collectTrace
        collectTrace = on
        if inlineErrorLabel == "chat-temporary-cannot-collect" {
            inlineErrorLabel = nil
        }
        guard let thread = activeThread, let client else { return }
        let mine = generation
        changingCollection.insert(thread.id)
        defer { if mine == generation { changingCollection.remove(thread.id) } }
        do {
            let updated = try await client.chatUpdateThread(
                threadId: thread.id, title: nil, modelId: nil, pinned: nil, collectTrace: on)
            guard mine == generation else { return }
            applyUpdatedThread(updated)
            // The composer may show another chat by now, with its own flag.
            guard activeThread?.id == thread.id else { return }
            collectTrace = updated.collectTrace
        } catch {
            guard mine == generation, activeThread?.id == thread.id else { return }
            collectTrace = previous
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func openThread(_ threadId: String) async {
        guard !isAwaitingStreamAcknowledgement, !(activeThread?.id == threadId && isStreaming) else { return }
        guard let client else {
            phase = .failed(.unreachable)
            return
        }
        let requestID = UUID()
        threadLoadID = requestID
        openingThreadID = threadId
        defer { if requestID == threadLoadID { openingThreadID = nil } }
        let mine = generation
        do {
            // The reply can finish while the first read is in flight, before
            // the chat is active here to receive its terminal event.
            var loaded: DaemonData.ChatThread
            repeat {
                openingNeedsReread = false
                loaded = try await client.chatGetThread(threadId: threadId)
                guard mine == generation, requestID == threadLoadID, !isAwaitingStreamAcknowledgement else { return }
            } while openingNeedsReread
            openingThreadID = nil
            refreshID = UUID()
            if activeThread?.id != loaded.thread.id {
                leaveActiveThread()
                switchDraft(to: loaded.thread.id, temporary: loaded.thread.temporary)
            } else if isStreaming {
                return
            }
            failures["chat_get_thread"] = nil
            activeThread = loaded.thread
            messages = loaded.messages
            versions = loaded.versions
            versionNeedsRefresh = false
            temporaryChat = loaded.thread.temporary
            collectTrace = loaded.thread.temporary ? false : loaded.thread.collectTrace
            // Shown for this thread only; the persisted default is unchanged.
            selectedModelId = loaded.thread.modelId
            inspectedReceiptMessageId = nil
            inspectedReceipt = nil
            receiptLoading = false
            inlineErrorLabel = nil
            await loadTools()
        } catch let error as DaemonDataError {
            guard mine == generation, requestID == threadLoadID else { return }
            failures["chat_get_thread"] = error
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        } catch {
            guard mine == generation, requestID == threadLoadID else { return }
            failures["chat_get_thread"] = .undecodable(method: "chat_get_thread")
        }
    }

    /// Capture the composer at the click, before another queued main-actor
    /// action can open a different chat and restore its draft and files.
    @discardableResult
    func inCurrentComposer(_ action: @escaping @MainActor (ChatStore) async -> Void) -> Task<Void, Never> {
        let id = composerID
        return Task { @MainActor in
            guard composerID == id else { return }
            await action(self)
        }
    }

    func send(promptOverride: String? = nil) async {
        let rawText = promptOverride ?? draftText
        let trimmed = rawText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !pendingAttachments.isEmpty else { return }
        guard !waitingForChatChange else { return }
        guard !isStreaming else {
            inlineErrorLabel = "chat-stream-already-active"
            return
        }
        guard let client else {
            phase = .failed(.unreachable)
            return
        }

        let mine = generation
        let attachmentsToSend = pendingAttachments
        let savedDraft = draftText
        if promptOverride == nil {
            draftText = ""
        }
        pendingAttachments = []
        inlineErrorLabel = nil

        let modelIdToSend = activeModelId
        let tierGuess = activeTier
        let existingThreadId = activeThread?.id
        let tempFlag = existingThreadId == nil ? temporaryChat : activeThread?.temporary
        let collectFlag = (tempFlag == true) ? false : collectTrace

        let provisionalUserId = "pending-user-\(UUID().uuidString.lowercased())"
        let provisionalAssistantId = "pending-assistant-\(UUID().uuidString.lowercased())"
        let nextSeq = (messages.last?.seq ?? 0) + 1
        let now = Date()

        let optimisticAttachments = attachmentsToSend.map { item in
            DaemonData.ChatAttachment(
                id: item.id.uuidString.lowercased(),
                displayName: item.displayName,
                mediaType: item.mediaType,
                byteLen: item.byteLen,
                contentSha256: nil)
        }
        let optimisticUser = DaemonData.ChatMessage(
            id: provisionalUserId,
            seq: nextSeq,
            role: "user",
            content: trimmed,
            modelId: nil,
            tier: nil,
            status: .complete,
            errorLabel: nil,
            createdAt: now,
            attachments: optimisticAttachments,
            receiptSummary: nil)
        let optimisticAssistant = DaemonData.ChatMessage(
            id: provisionalAssistantId,
            seq: nextSeq + 1,
            role: "assistant",
            content: "",
            modelId: modelIdToSend,
            tier: tierGuess,
            status: .streaming,
            errorLabel: nil,
            createdAt: now,
            attachments: [],
            receiptSummary: nil)

        messages.append(optimisticUser)
        messages.append(optimisticAssistant)
        activeStreamMessageId = provisionalAssistantId

        do {
            let initialTools: [String]? = existingThreadId == nil && !pendingEnabledTools.isEmpty
                ? Array(pendingEnabledTools).sorted()
                : nil
            let ack = try await client.chatSendMessage(
                threadId: existingThreadId,
                modelId: modelIdToSend,
                temporary: tempFlag,
                // In a saved chat only the switch changes collection. A
                // stale summary must never undo a newer choice on send.
                collectTrace: existingThreadId == nil ? collectFlag : nil,
                enabledTools: initialTools,
                content: trimmed,
                attachments: attachmentsToSend.map(\.wireInput),
                regenerateMessageId: nil)
            guard mine == generation, activeStreamMessageId == provisionalAssistantId else {
                await discardUnownedTurn(ack, temporary: tempFlag == true, client: client)
                return
            }

            reconcileAck(
                ack,
                provisionalUserId: provisionalUserId,
                provisionalAssistantId: provisionalAssistantId,
                fallbackTitle: trimmed,
                temporary: tempFlag ?? false,
                collectTrace: collectFlag)
        } catch {
            guard mine == generation, activeStreamMessageId == provisionalAssistantId else { return }
            messages.removeAll { $0.id == provisionalUserId || $0.id == provisionalAssistantId }
            clearStreamState()
            if promptOverride == nil {
                draftText = savedDraft
            }
            pendingAttachments = attachmentsToSend
            defer { runPendingReread() }
            if let daemonError = error as? DaemonDataError, case .unreachable = daemonError {
                phase = .failed(.unreachable)
            } else {
                inlineErrorLabel = Self.extractChatErrorLabel(error)
            }
        }
    }

    func regenerate(messageId: String) async {
        guard let thread = activeThread, !isStreaming, !waitingForChatChange, let client else { return }
        guard let targetIndex = messages.firstIndex(where: { $0.id == messageId }) else { return }

        let mine = generation
        let previousMessages = messages
        inlineErrorLabel = nil

        let provisionalAssistantId = "pending-regen-\(UUID().uuidString.lowercased())"
        let seq = messages[targetIndex].seq
        let modelIdToSend = activeModelId ?? thread.modelId
        let tierGuess = activeTier

        messages.removeSubrange(targetIndex...)
        messages.append(DaemonData.ChatMessage(
            id: provisionalAssistantId,
            seq: seq,
            role: "assistant",
            content: "",
            modelId: modelIdToSend,
            tier: tierGuess,
            status: .streaming,
            errorLabel: nil,
            createdAt: Date(),
            attachments: [],
            receiptSummary: nil))
        activeStreamMessageId = provisionalAssistantId
        beforeRegeneration = previousMessages

        do {
            let ack = try await client.chatSendMessage(
                threadId: thread.id,
                modelId: modelIdToSend,
                temporary: thread.temporary,
                collectTrace: nil,
                content: "",
                attachments: [],
                regenerateMessageId: messageId)
            guard mine == generation, activeStreamMessageId == provisionalAssistantId else {
                await discardUnownedTurn(ack, temporary: thread.temporary, client: client)
                return
            }

            reconcileAck(
                ack,
                provisionalUserId: nil,
                provisionalAssistantId: provisionalAssistantId,
                fallbackTitle: thread.title,
                temporary: thread.temporary,
                collectTrace: thread.collectTrace)
        } catch {
            guard mine == generation, activeStreamMessageId == provisionalAssistantId else { return }
            messages = previousMessages
            clearStreamState()
            defer { runPendingReread() }
            if let daemonError = error as? DaemonDataError, case .unreachable = daemonError {
                phase = .failed(.unreachable)
            } else {
                inlineErrorLabel = Self.extractChatErrorLabel(error)
            }
        }
    }

    /// Shows another version (1-based) of the part that starts at
    /// `messageId`, with everything that followed it.
    func selectVersion(messageId: String, index: Int) async {
        guard let thread = activeThread, canSelectVersion, let client,
              let shown = versions.first(where: { $0.messageId == messageId }),
              index != shown.index, (1...max(1, shown.count)).contains(index)
        else { return }
        let mine = generation
        selectingVersions.insert(thread.id)
        defer { if mine == generation { selectingVersions.remove(thread.id) } }
        inlineErrorLabel = nil
        do {
            // If a previous selection succeeded but its read failed, retry
            // the read instead of changing the branch a second time.
            if !versionNeedsRefresh {
                let selection = try await client.chatSelectVersion(threadId: thread.id, messageId: messageId, index: index)
                guard mine == generation else { return }
                guard selection.selected else {
                    if activeThread?.id == thread.id { inlineErrorLabel = Self.genericErrorLabel }
                    return
                }
                historyChanged(in: thread.id)
                guard activeThread?.id == thread.id else { return }
                versionNeedsRefresh = true
            }
            if await !refetchActiveThread(), mine == generation, activeThread?.id == thread.id, versionNeedsRefresh {
                inlineErrorLabel = Self.genericErrorLabel
            }
        } catch {
            guard mine == generation, activeThread?.id == thread.id else { return }
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func stopStreaming() async {
        guard isStreaming, !isStopping else { return }
        isStopping = true
        armStopTimeout()
        if let streamId = activeStreamId, let client {
            await requestStop(streamId, client: client)
        }
    }

    private func requestStop(_ streamId: String, client: any DaemonDataClient) async {
        do {
            let result = try await client.chatCancelStream(streamId: streamId)
            if !result.cancelled {
                await reconcileStoppedStream(streamId, client: client)
            }
        } catch {
            guard activeStreamId == streamId else { return }
            isStopping = false
            cancelStopTimeout()
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    private func reconcileStoppedStream(_ streamId: String, client: any DaemonDataClient) async {
        guard activeStreamId == streamId, let threadID = activeThread?.id,
              let messageID = activeStreamMessageId else { return }
        let mine = generation
        do {
            let loaded = try await client.chatGetThread(threadId: threadID)
            guard mine == generation, activeStreamId == streamId else { return }
            if adoptEndedRegeneration(loaded, messageID: messageID) { return }
            guard let message = loaded.messages.first(where: { $0.id == messageID }),
                  message.status != .streaming,
                  let index = messages.firstIndex(where: { $0.id == messageID }) else { return }
            messages[index] = message
            clearStreamState()
        } catch {
            guard mine == generation, activeStreamId == streamId else { return }
            isStopping = false
            cancelStopTimeout()
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    /// Bounds the stopping state: a cancel the daemon accepted whose `done`
    /// event never arrives would otherwise leave the turn stopping forever.
    private func armStopTimeout() {
        stopTimeoutTask?.cancel()
        let mine = generation
        let timeout = stopTimeout
        stopTimeoutTask = Task { [weak self] in
            try? await Task.sleep(for: timeout)
            guard !Task.isCancelled, let self, mine == self.generation, self.isStopping else { return }
            await self.settleStopAfterTimeout()
        }
    }

    private func cancelStopTimeout() {
        stopTimeoutTask?.cancel()
        stopTimeoutTask = nil
    }

    /// Takes the stopped turn from the daemon if it has finished there, and
    /// always leaves the stopping state, whether or not the read succeeds.
    private func settleStopAfterTimeout() async {
        let messageID = activeStreamMessageId
        let mine = generation
        if let messageID, let threadID = activeThread?.id, let client,
           let loaded = try? await client.chatGetThread(threadId: threadID),
           mine == generation, isStopping, activeStreamMessageId == messageID
        {
            if adoptEndedRegeneration(loaded, messageID: messageID) { return }
            if let message = loaded.messages.first(where: { $0.id == messageID }),
               message.status != .streaming,
               let index = messages.firstIndex(where: { $0.id == messageID })
            {
                messages[index] = message
            }
        }
        guard mine == generation, isStopping, activeStreamMessageId == messageID else { return }
        Self.logger.notice("stop settled after timeout")
        markActiveStreamAborted()
    }

    /// A regenerate the daemon no longer has streaming: it finished, or the
    /// earlier version is back and its reply is gone. The thread as the
    /// daemon holds it replaces the messages either way.
    private func adoptEndedRegeneration(_ loaded: DaemonData.ChatThread, messageID: String) -> Bool {
        guard streamRegenerates,
              loaded.messages.first(where: { $0.id == messageID })?.status != .streaming
        else { return false }
        clearStreamState()
        messages = loaded.messages
        versions = loaded.versions
        activeThread = loaded.thread
        return true
    }

    private func abandonStream() {
        let streamId = activeStreamId
        markActiveStreamAborted()
        if let streamId, let client {
            Task {
                _ = try? await client.chatCancelStream(streamId: streamId)
            }
        }
    }

    /// Leaves the open thread: its stream, if any, is cancelled, and a
    /// temporary thread is deleted from the daemon, whose RAM-only store would
    /// otherwise keep its prompts and replies until the daemon exits. Cancel
    /// runs before delete, in one task. Failures are ignored and logged by
    /// label only.
    private func leaveActiveThread() {
        let leaving = activeThread
        let streamId = activeStreamId
        markActiveStreamAborted()
        let temporaryId = leaving?.temporary == true ? leaving?.id : nil
        guard let client, streamId != nil || temporaryId != nil else { return }
        Task {
            if let streamId {
                _ = try? await client.chatCancelStream(streamId: streamId)
            }
            if let temporaryId {
                await Self.deleteTemporaryThread(temporaryId, client: client)
            }
        }
    }

    /// A send or regenerate whose turn the store gave up on before its ack
    /// arrived (the chat was left or closed): the stream is cancelled, and a
    /// temporary thread the store is not showing is deleted, since nothing
    /// else would ever delete it.
    private func discardUnownedTurn(
        _ ack: DaemonData.ChatSendAck, temporary: Bool, client: any DaemonDataClient
    ) async {
        _ = try? await client.chatCancelStream(streamId: ack.streamId)
        if temporary, activeThread?.id != ack.threadId {
            await Self.deleteTemporaryThread(ack.threadId, client: client)
        }
    }

    private static func deleteTemporaryThread(_ threadId: String, client: any DaemonDataClient) async {
        do {
            _ = try await client.chatDeleteThread(threadId: threadId)
        } catch {
            logger.notice("temporary chat delete failed: \(String(describing: type(of: error)), privacy: .public)")
        }
    }

    func togglePin(_ thread: DaemonData.ChatThreadSummary) async {
        guard let client else { return }
        let mine = generation
        do {
            let updated = try await client.chatUpdateThread(
                threadId: thread.id, title: nil, modelId: nil, pinned: !thread.pinned, collectTrace: nil)
            guard mine == generation else { return }
            applyUpdatedThread(updated)
        } catch {
            guard mine == generation else { return }
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func renameThread(_ thread: DaemonData.ChatThreadSummary, title: String) async {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, let client else { return }
        let mine = generation
        do {
            let updated = try await client.chatUpdateThread(
                threadId: thread.id, title: trimmed, modelId: nil, pinned: nil, collectTrace: nil)
            guard mine == generation else { return }
            applyUpdatedThread(updated)
        } catch {
            guard mine == generation else { return }
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func deleteThread(_ threadId: String) async {
        guard let client else { return }
        guard activeThread?.id != threadId || !isAwaitingStreamAcknowledgement else { return }
        let mine = generation
        if activeThread?.id == threadId {
            startNewChat()
        }
        do {
            _ = try await client.chatDeleteThread(threadId: threadId)
            guard mine == generation else { return }
            threads.removeAll { $0.id == threadId }
            savedDrafts.removeValue(forKey: threadId)
        } catch {
            guard mine == generation else { return }
            inlineErrorLabel = Self.extractChatErrorLabel(error)
        }
    }

    func inspectReceipt(for messageId: String) async {
        inspectedReceiptMessageId = messageId
        receiptLoading = true
        guard let client else {
            receiptLoading = false
            return
        }
        let mine = generation
        do {
            let lookup = try await client.chatGetReceipt(messageId: messageId)
            guard mine == generation, inspectedReceiptMessageId == messageId else { return }
            inspectedReceipt = lookup.found ? lookup.receipt : nil
            inspectedEarlierRounds = lookup.found ? (lookup.earlierRounds ?? []) : []
            receiptLoading = false
        } catch {
            guard mine == generation, inspectedReceiptMessageId == messageId else { return }
            inspectedReceipt = nil
            inspectedEarlierRounds = []
            receiptLoading = false
        }
    }

    func verifyInspectedReceiptAgain() async {
        guard let messageId = inspectedReceiptMessageId else { return }
        await inspectReceipt(for: messageId)
    }

    func closeReceiptDrawer() {
        inspectedReceiptMessageId = nil
        inspectedReceipt = nil
        inspectedEarlierRounds = []
        receiptLoading = false
    }

    // MARK: Attachments (memory-only, UTF-8 bounded)

    func addAttachment(from url: URL) {
        guard pendingAttachments.count < Self.maxAttachmentsPerTurn else {
            inlineErrorLabel = "chat-attachment-too-large"
            return
        }
        guard url.isFileURL else {
            inlineErrorLabel = "chat-attachment-invalid"
            return
        }
        do {
            let values = try url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey])
            guard values.isSymbolicLink != true, values.isRegularFile == true else {
                inlineErrorLabel = "chat-attachment-invalid"
                return
            }
            let size = Int64(values.fileSize ?? 0)
            let currentTotal = pendingAttachments.reduce(Int64(0)) { $0 + $1.byteLen }
            guard size <= Self.maxAttachmentBytes, currentTotal + size <= Self.maxTurnAttachmentBytes else {
                inlineErrorLabel = "chat-attachment-too-large"
                return
            }
            let data = try Data(contentsOf: url)
            guard Int64(data.count) <= Self.maxAttachmentBytes,
                  let text = String(data: data, encoding: .utf8)
            else {
                inlineErrorLabel = Int64(data.count) > Self.maxAttachmentBytes
                    ? "chat-attachment-too-large" : "chat-attachment-invalid"
                return
            }
            let mediaType = Self.mediaType(for: url.pathExtension)
            let item = PendingAttachment(
                displayName: url.lastPathComponent,
                mediaType: mediaType,
                contentText: text,
                path: nil,
                byteLen: Int64(data.count))
            pendingAttachments.append(item)
            if inlineErrorLabel == "chat-attachment-too-large" || inlineErrorLabel == "chat-attachment-invalid" {
                inlineErrorLabel = nil
            }
        } catch {
            inlineErrorLabel = "chat-attachment-invalid"
        }
    }

    func removeAttachment(id: UUID) {
        pendingAttachments.removeAll { $0.id == id }
    }

    func clearInlineError() {
        inlineErrorLabel = nil
    }

    func clearSignInRequiredError() {
        if isSignInRequiredError {
            inlineErrorLabel = nil
        }
    }

    // MARK: Event application

    func handleEvent(_ event: DaemonDataEvent) async {
        switch event {
        case .chatStreamDelta(let delta):
            applyStreamDelta(delta)
        case .chatStreamDone(let done):
            applyStreamDone(done)
        case .chatStreamError(let err):
            applyStreamError(err)
        case .chatReceiptUpdated(let updated):
            await applyReceiptUpdated(updated)
        case .chatThreadsChanged(let changed):
            if changed.reason == "deleted" {
                if activeThread?.id == changed.threadId {
                    abandonStream()
                    startNewChat()
                }
                savedDrafts.removeValue(forKey: changed.threadId)
                pendingApprovalsByThread.removeValue(forKey: changed.threadId)
            }
            await loadThreads()
        case .chatToolCallStarted(let started):
            runningToolCalls.removeAll { $0.callId == started.callId }
            runningToolCalls.append(started)
        case .chatToolApprovalRequested(let req):
            var list = pendingApprovalsByThread[req.threadId] ?? []
            list.removeAll { $0.callId == req.callId }
            list.append(req)
            pendingApprovalsByThread[req.threadId] = list
        case .chatToolCallFinished(let finished):
            runningToolCalls.removeAll { $0.callId == finished.callId }
            removePendingApproval(callId: finished.callId)
            if activeThread?.id == finished.threadId {
                await refetchActiveThread()
            }
        case .snapshot, .resyncRequired:
            // Events may have been dropped: the active stream's deltas are
            // taken from the daemon once the turn finishes.
            if isStreaming { streamMissedDeltas = true }
            await load()
            await refetchActiveThread()
            if isStopping, let streamId = activeStreamId, let client {
                await reconcileStoppedStream(streamId, client: client)
            }
        case .queueChanged, .statusChanged, .digestDue, .reengageDue, .previewReady,
             .inferenceCallAdded, .usageChanged, .unknown:
            break
        }
    }

    // MARK: Private helpers

    private var isAwaitingStreamAcknowledgement: Bool {
        activeStreamMessageId != nil && activeStreamId == nil
    }

    private func switchDraft(to threadID: String?, temporary: Bool) {
        if !isTemporaryActive {
            let key = activeThread?.id
            if draftText.isEmpty && pendingAttachments.isEmpty {
                savedDrafts.removeValue(forKey: key)
            } else {
                savedDrafts[key] = ComposerDraft(text: draftText, attachments: pendingAttachments)
            }
        }
        let next = temporary ? ComposerDraft() : savedDrafts.removeValue(forKey: threadID) ?? ComposerDraft()
        draftText = next.text
        pendingAttachments = next.attachments
        composerID = UUID()
    }

    private func reconcileAck(
        _ ack: DaemonData.ChatSendAck,
        provisionalUserId: String?,
        provisionalAssistantId: String,
        fallbackTitle: String,
        temporary: Bool,
        collectTrace: Bool
    ) {
        if let provisionalUserId, let uIdx = messages.firstIndex(where: { $0.id == provisionalUserId }) {
            let old = messages[uIdx]
            messages[uIdx] = DaemonData.ChatMessage(
                id: ack.userMessageId,
                seq: old.seq,
                role: old.role,
                content: old.content,
                modelId: old.modelId,
                tier: old.tier,
                status: old.status,
                errorLabel: old.errorLabel,
                createdAt: old.createdAt,
                attachments: old.attachments,
                receiptSummary: old.receiptSummary)
        }

        if let aIdx = messages.firstIndex(where: { $0.id == provisionalAssistantId }) {
            let old = messages[aIdx]
            messages[aIdx] = DaemonData.ChatMessage(
                id: ack.assistantMessageId,
                seq: old.seq,
                role: "assistant",
                content: old.content,
                modelId: ack.modelId,
                tier: ack.tier,
                status: .streaming,
                errorLabel: nil,
                createdAt: old.createdAt,
                attachments: [],
                receiptSummary: nil)
        }

        activeStreamId = ack.streamId
        activeStreamMessageId = ack.assistantMessageId
        lastAppliedDeltaSeq = nil
        streamMissedDeltas = rereadPending
        rereadPending = false

        if activeThread == nil {
            let firstLine = fallbackTitle.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
            let title = String(firstLine.prefix(120))
            let now = Date()
            let summary = DaemonData.ChatThreadSummary(
                id: ack.threadId,
                title: title,
                modelId: ack.modelId,
                tier: ack.tier,
                pinned: false,
                collectTrace: temporary ? false : collectTrace,
                temporary: temporary,
                messageCount: messages.count,
                createdAt: now,
                updatedAt: now,
                lastProof: nil)
            activeThread = summary
            if !temporary {
                applyUpdatedThread(summary)
            }
        }

        // Drain any events that arrived before `chat_send_message` returned its ack.
        if let deltas = bufferedDeltas.removeValue(forKey: ack.assistantMessageId) {
            for delta in deltas { applyStreamDelta(delta) }
        }
        if let done = bufferedDone.removeValue(forKey: ack.assistantMessageId) {
            applyStreamDone(done)
        }
        if let err = bufferedError.removeValue(forKey: ack.assistantMessageId) {
            applyStreamError(err)
        }
        if let receipt = bufferedReceipts.removeValue(forKey: ack.assistantMessageId) {
            Task { [weak self] in
                await self?.applyReceiptUpdated(receipt)
            }
        }
        if isStopping, activeStreamId == ack.streamId, let client {
            Task { await requestStop(ack.streamId, client: client) }
        }
    }

    private func applyStreamDelta(_ delta: DaemonData.ChatStreamDelta) {
        if let idx = messages.firstIndex(where: { $0.id == delta.messageId }) {
            // Only the stream this store owns appends: a delta from a stream it
            // abandoned (the thread was left and reopened) or one already
            // applied would duplicate text.
            guard delta.streamId == activeStreamId, delta.messageId == activeStreamMessageId else { return }
            if let last = lastAppliedDeltaSeq {
                guard delta.seq > last else { return }
                if delta.seq > last &+ 1 { streamMissedDeltas = true }
            }
            lastAppliedDeltaSeq = delta.seq
            messages[idx].content += delta.delta
        } else if delta.streamId == activeStreamId, activeStreamId != nil {
            // Multi-round tool turn: a follow-up assistant message began streaming.
            let nextSeq = (messages.last?.seq ?? 0) + 1
            messages.append(DaemonData.ChatMessage(
                id: delta.messageId,
                seq: nextSeq,
                role: "assistant",
                content: delta.delta,
                modelId: activeModelId,
                tier: activeTier,
                status: .streaming,
                errorLabel: nil,
                createdAt: Date(),
                attachments: [],
                receiptSummary: nil))
            activeStreamMessageId = delta.messageId
            lastAppliedDeltaSeq = delta.seq
        } else if activeStreamMessageId?.hasPrefix("pending-") == true {
            bufferedDeltas[delta.messageId, default: []].append(delta)
        }
    }

    /// Invalidate reads started before this change, even if the chat
    /// hasn't yet appeared or a slower refresh finishes after a newer one.
    private func historyChanged(in threadID: String) {
        if openingThreadID == threadID { openingNeedsReread = true }
        if activeThread?.id == threadID { refreshID = UUID() }
    }

    private func applyStreamDone(_ done: DaemonData.ChatStreamDone) {
        historyChanged(in: done.threadId)
        runningToolCalls.removeAll { $0.streamId == done.streamId }
        clearPendingApprovals(streamId: done.streamId)
        guard let idx = messages.firstIndex(where: { $0.id == done.messageId }) else {
            if activeStreamMessageId?.hasPrefix("pending-") == true {
                bufferedDone[done.messageId] = done
            } else if activeStreamId == done.streamId {
                clearStreamState()
                rereadThread()
            } else if activeThread?.id == done.threadId {
                rereadThread()
            }
            return
        }
        let ours = activeStreamId == done.streamId || activeStreamMessageId == done.messageId
        // A reopened window missed the deltas. Never mark an empty
        // placeholder complete while its text is still being fetched.
        guard ours else {
            rereadThread()
            return
        }
        let missingText = done.status == .complete && messages[idx].content.isEmpty
        if !missingText { messages[idx].status = done.status }
        if done.status == .complete {
            messages[idx].receiptSummary = DaemonData.ChatReceiptSummary(
                proof: done.proof,
                modelId: done.modelId,
                tier: done.tier,
                pricedMicros: done.pricedMicros,
                inputTokens: done.inputTokens,
                outputTokens: done.outputTokens)
        }
        // The stream can end without this window receiving any deltas.
        let reread = streamMissedDeltas || streamRegenerates || done.restored == true || missingText
        if done.restored == true, let beforeRegeneration { messages = beforeRegeneration }
        clearStreamState()
        if reread { rereadThread() }
        if activeThread?.id == done.threadId {
            activeThread?.lastProof = done.proof
            activeThread?.updatedAt = Date()
        }
        if let tIdx = threads.firstIndex(where: { $0.id == done.threadId }) {
            threads[tIdx].lastProof = done.proof
            threads[tIdx].updatedAt = Date()
        }
    }

    private func applyStreamError(_ err: DaemonData.ChatStreamError) {
        historyChanged(in: err.threadId)
        runningToolCalls.removeAll { $0.streamId == err.streamId }
        clearPendingApprovals(streamId: err.streamId)
        if err.errorLabel == "chat-model-no-tools" {
            Task { [weak self] in await self?.loadTools() }
        }
        guard let idx = messages.firstIndex(where: { $0.id == err.messageId }) else {
            if activeStreamMessageId?.hasPrefix("pending-") == true {
                bufferedError[err.messageId] = err
            } else if activeStreamId == err.streamId {
                inlineErrorLabel = err.errorLabel
                clearStreamState()
                rereadThread()
            } else if activeThread?.id == err.threadId {
                rereadThread()
            }
            return
        }
        messages[idx].status = .error
        messages[idx].errorLabel = err.errorLabel
        inlineErrorLabel = err.errorLabel
        if activeStreamId == err.streamId || activeStreamMessageId == err.messageId {
            let reread = streamMissedDeltas || streamRegenerates || err.restored == true
            if err.restored == true, let beforeRegeneration { messages = beforeRegeneration }
            clearStreamState()
            if reread { rereadThread() }
        } else {
            rereadThread()
        }
    }

    private func rereadThread() {
        guard let id = activeThread?.id else { return }
        Task { [weak self] in
            guard let self, self.activeThread?.id == id else { return }
            await self.refetchActiveThread()
        }
    }

    /// Runs a re-read that a send put off, when that send failed.
    private func runPendingReread() {
        guard rereadPending else { return }
        rereadPending = false
        rereadThread()
    }

    private func removePendingApproval(callId: String) {
        for (threadId, list) in pendingApprovalsByThread {
            let filtered = list.filter { $0.callId != callId }
            if filtered.isEmpty {
                pendingApprovalsByThread.removeValue(forKey: threadId)
            } else if filtered.count != list.count {
                pendingApprovalsByThread[threadId] = filtered
            }
        }
    }

    private func clearPendingApprovals(streamId: String) {
        for (threadId, list) in pendingApprovalsByThread {
            let filtered = list.filter { $0.streamId != streamId }
            if filtered.isEmpty {
                pendingApprovalsByThread.removeValue(forKey: threadId)
            } else if filtered.count != list.count {
                pendingApprovalsByThread[threadId] = filtered
            }
        }
    }

    private func applyReceiptUpdated(_ updated: DaemonData.ChatReceiptUpdated) async {
        guard let idx = messages.firstIndex(where: { $0.id == updated.messageId }) else {
            if activeStreamMessageId?.hasPrefix("pending-") == true {
                bufferedReceipts[updated.messageId] = updated
            }
            return
        }
        let existing = messages[idx].receiptSummary
        messages[idx].receiptSummary = DaemonData.ChatReceiptSummary(
            proof: updated.proof,
            modelId: updated.modelId,
            tier: updated.tier,
            pricedMicros: existing?.pricedMicros,
            inputTokens: existing?.inputTokens,
            outputTokens: existing?.outputTokens)
        if activeThread?.id == updated.threadId {
            activeThread?.lastProof = updated.proof
        }
        if let tIdx = threads.firstIndex(where: { $0.id == updated.threadId }) {
            threads[tIdx].lastProof = updated.proof
        }
        if inspectedReceiptMessageId == updated.messageId {
            await inspectReceipt(for: updated.messageId)
        }
    }

    private func applyUpdatedThread(_ updated: DaemonData.ChatThreadSummary) {
        if activeThread?.id == updated.id {
            activeThread = updated
        }
        guard !updated.temporary else { return }
        if let idx = threads.firstIndex(where: { $0.id == updated.id }) {
            threads[idx] = updated
        } else {
            threads.insert(updated, at: 0)
        }
    }

    private func markActiveStreamAborted() {
        if let messageId = activeStreamMessageId,
           let idx = messages.firstIndex(where: { $0.id == messageId }),
           messages[idx].status == .streaming
        {
            messages[idx].status = .cancelled
        }
        clearStreamState()
    }

    /// Forgets the owned stream: no stream, not stopping, no stop timer.
    private func clearStreamState() {
        if let streamId = activeStreamId {
            runningToolCalls.removeAll { $0.streamId == streamId }
            clearPendingApprovals(streamId: streamId)
        }
        activeStreamId = nil
        activeStreamMessageId = nil
        isStopping = false
        lastAppliedDeltaSeq = nil
        streamMissedDeltas = false
        beforeRegeneration = nil
        cancelStopTimeout()
    }

    /// Re-reads the open thread after events may have been lost, replacing its
    /// messages. A turn still streaming keeps the text it has (the daemon
    /// writes a reply only when it finishes); a turn the daemon has finished
    /// ends the stream here. Skipped while a send awaits its ack (messages
    /// still hold provisional ids) and done after that turn instead. A failed
    /// read changes nothing. Whether the thread was read.
    @discardableResult
    private func refetchActiveThread() async -> Bool {
        guard let threadID = activeThread?.id, let client else { return false }
        guard !isAwaitingStreamAcknowledgement else {
            rereadPending = true
            return false
        }
        let mine = generation
        let requestID = threadLoadID
        let refresh = UUID()
        refreshID = refresh
        let streamAtRead = activeStreamId
        guard let loaded = try? await client.chatGetThread(threadId: threadID),
              mine == generation, requestID == threadLoadID, refreshID == refresh, activeThread?.id == threadID
        else { return false }
        if activeStreamId != nil, activeStreamId != streamAtRead {
            // The read predates this turn and cannot describe its messages.
            streamMissedDeltas = true
            return false
        }
        guard !isAwaitingStreamAcknowledgement else {
            rereadPending = true
            return false
        }
        var refreshed = loaded.messages
        if let streamingID = activeStreamMessageId, !adoptEndedRegeneration(loaded, messageID: streamingID) {
            if let index = refreshed.firstIndex(where: { $0.id == streamingID }),
               refreshed[index].status != .streaming
            {
                clearStreamState()
            } else if let local = messages.first(where: { $0.id == streamingID }) {
                if let index = refreshed.firstIndex(where: { $0.id == streamingID }) {
                    refreshed[index] = local
                } else {
                    refreshed.append(local)
                }
            }
        }
        messages = refreshed
        versions = loaded.versions
        versionNeedsRefresh = false
        if let id = inspectedReceiptMessageId, !refreshed.contains(where: { $0.id == id }) {
            closeReceiptDrawer()
        }
        activeThread = loaded.thread
        collectTrace = !loaded.thread.temporary && loaded.thread.collectTrace
        return true
    }

    /// The label shown above the composer for a failed action: the daemon's
    /// fixed `chat-*` label, or the generic one for any other failure, so a
    /// failure never passes silently.
    static func extractChatErrorLabel(_ error: Error) -> String? {
        guard let daemonError = error as? DaemonDataError else { return genericErrorLabel }
        switch daemonError {
        case .daemon(_, let message):
            return message.isEmpty ? genericErrorLabel : message
        case .notAvailableYet:
            return nil
        default:
            return genericErrorLabel
        }
    }

    private static func mediaType(for pathExtension: String) -> String {
        switch pathExtension.lowercased() {
        case "json": return "application/json"
        case "md", "markdown": return "text/markdown"
        case "rs", "swift", "py", "ts", "tsx", "js", "jsx", "c", "h", "cpp", "go", "sh", "toml", "yaml", "yml":
            return "text/plain"
        default:
            return "text/plain"
        }
    }
}
