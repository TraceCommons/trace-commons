import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Primary Near AI Gateway Chat window (Phase 1 of chat-main-experience).
///
/// Floating `.glassWindow()` layout: collapsible 256pt sidebar + `paneGap` +
/// main Chat `GlassPane` + 340pt trailing `AttestationReceiptDrawer`, with
/// `.glassModalHost()` and `.modifier(TermsHoldPresenter())`. In the Chat
/// app the sidebar has no gap and no pane of its own: it comes out from
/// under the chat pane (`ChatWindowBacking`).
struct ChatWindowView: View {
    let navigation: MainWindowNavigation

    @EnvironmentObject private var model: AppModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @AppStorage("chat.showsSidebar") private var showsSidebar = true
    @State private var store = ChatStore(client: nil)
    @State private var threadPendingDelete: DaemonData.ChatThreadSummary?
    @State private var threadPendingRename: DaemonData.ChatThreadSummary?
    @State private var renameDraft = ""

    #if DEBUG
    /// Snapshot hook for deterministic capture renders (`DebugScreenshot`).
    struct Capture {
        let store: ChatStore
        let showsSidebar: Bool

        init(store: ChatStore, showsSidebar: Bool = true) {
            self.store = store
            self.showsSidebar = showsSidebar
        }
    }

    let capture: Capture?

    init(capture: Capture, navigation: MainWindowNavigation) {
        self.navigation = navigation
        self.capture = capture
        _showsSidebar = AppStorage(wrappedValue: capture.showsSidebar, "chat.showsSidebar")
        _store = State(initialValue: capture.store)
    }
    #endif

    init(navigation: MainWindowNavigation) {
        self.navigation = navigation
        #if DEBUG
        self.capture = nil
        #endif
    }

    private var isCoreLoading: Bool {
        model.startup == .starting || store.awaiting
    }

    private var isCoreUnavailable: Bool {
        if case .refused = model.startup { return true }
        return isCoreLoading || store.isCoreDown
    }

    private var coreDownBanner: TracesHealth.Banner? {
        guard store.isCoreDown else { return nil }
        if let down = TracesHealth.coreDownLine {
            return TracesHealth.Banner(title: down.title, detail: down.detail, tone: .outside)
        }
        if let fallback = MonitorWords.table?.requestFailed, !fallback.isEmpty {
            return TracesHealth.Banner(title: fallback, detail: nil, tone: .outside)
        }
        if let unknown = TracesHealth.unknownWord, !unknown.isEmpty {
            return TracesHealth.Banner(title: unknown, detail: nil, tone: .outside)
        }
        return nil
    }

    private var inspectedFallbackSummary: DaemonData.ChatReceiptSummary? {
        guard let messageId = store.inspectedReceiptMessageId else { return nil }
        return store.messages.first(where: { $0.id == messageId })?.receiptSummary
    }

    var body: some View {
        HStack(spacing: 0) {
            if showsSidebar {
                ChatSidebarView(
                    store: store,
                    isCoreLoading: isCoreLoading,
                    onCollapse: { toggleSidebar(false) },
                    onSelectThread: { threadId in
                        Task { await store.openThread(threadId) }
                    },
                    onNewChat: { store.startNewChat() },
                    onRequestRename: { thread in
                        renameDraft = thread.title
                        threadPendingRename = thread
                    },
                    onRequestDelete: { thread in
                        threadPendingDelete = thread
                    },
                    onOpenMonitor: { destination in
                        OpenMonitor.request(destination)
                    },
                    onOpenSettings: openSettingsWindow,
                    onOpenApps: model.nearAiAppsSuiteEnabled
                        ? { NearAISuite.openLauncher(openWindow) }
                        : nil)
                    // The Chat app's sidebar meets the chat pane and runs
                    // under it (Ron, 2026-12-08); the Gateway's floats
                    // beside it with the pane gap.
                    .padding(.trailing, AppRole.current == .chat ? 0 : GlassTokens.Space.paneGap)
                    .transition(reduceMotion ? .opacity : .move(edge: .leading).combined(with: .opacity))
            }

            // Drawn after the sidebar, so it lies over the sidebar's backing.
            // In the Chat app the pane stands in from the window's edge
            // (Ron, 2026-12-08), and from its leading edge too when no
            // sidebar is beside it.
            mainChatPane
                .padding([.top, .trailing, .bottom], chatPaneInset)
                .padding(.leading, showsSidebar ? 0 : chatPaneInset)

            if store.inspectedReceiptMessageId != nil {
                AttestationReceiptDrawer(
                    receipt: store.inspectedReceipt,
                    earlierRounds: store.inspectedEarlierRounds,
                    fallbackSummary: inspectedFallbackSummary,
                    isLoading: store.receiptLoading,
                    onClose: { closeReceiptDrawer() },
                    onVerifyAgain: { Task { await store.verifyInspectedReceiptAgain() } },
                    onOpenLedger: { OpenMonitor.request(.inference) },
                    showsProofSeal: model.chatProofSealEnabled)
                    .padding(.leading, GlassTokens.Space.paneGap)
                    .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
            }
        }
        .background {
            if AppRole.current == .chat {
                ChatWindowBacking(
                    paneLeading: showsSidebar ? GlassTokens.Size.chatSidebarWidth : chatPaneInset,
                    inset: chatPaneInset,
                    besidePane: store.inspectedReceiptMessageId != nil
                        ? chatPaneInset + GlassTokens.Space.paneGap + GlassTokens.Size.chatReceiptDrawerWidth : nil)
            }
        }
        .animation(GlassMotion.standard(reduceMotion), value: store.inspectedReceiptMessageId != nil)
        .frame(
            minWidth: GlassTokens.Size.chatWindowMinWidth,
            minHeight: GlassTokens.Size.chatWindowMinHeight)
        .glassWindow()
        .modifier(TermsHoldPresenter())
        .glassModalHost()
        .environment(\.glassModalCloseLabel, MonitorWords.table?.close ?? "")
        .glassModal(item: $threadPendingDelete) { thread in
            GlassModal(
                title: ChatWords.deleteConfirmTitle,
                width: .narrow,
                actions: [
                    .cancel(ChatWords.deleteConfirmCancel) {
                        threadPendingDelete = nil
                    },
                    .destructive(ChatWords.deleteConfirmAction) {
                        let id = thread.id
                        threadPendingDelete = nil
                        Task { await store.deleteThread(id) }
                    },
                ],
                onCancel: { threadPendingDelete = nil }
            ) {
                Text(thread.temporary ? ChatWords.deleteConfirmTemporaryBody : ChatWords.deleteConfirmBody)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .glassModal(item: $threadPendingRename) { thread in
            GlassModal(
                title: ChatWords.rename,
                width: .narrow,
                actions: [
                    .cancel(ChatWords.deleteConfirmCancel) {
                        threadPendingRename = nil
                    },
                    GlassModalAction(
                        ChatWords.rename,
                        isDefault: true,
                        isEnabled: !renameDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    ) {
                        let updatedTitle = renameDraft
                        threadPendingRename = nil
                        Task { await store.renameThread(thread, title: updatedTitle) }
                    },
                ],
                onCancel: { threadPendingRename = nil }
            ) {
                GlassTextField(
                    ChatWords.rename,
                    text: $renameDraft,
                    showsLabel: false)
            }
        }
        .onAppear { model.refreshAll() }
        .onDisappear { store.discardTemporaryChatOnClose() }
        .onChange(of: navigation.chatRequests, initial: true) { _, _ in
            consumePendingChatThread()
        }
        .onChange(of: navigation.newChatRequests) { _, _ in
            store.startNewChat()
        }
        .task(id: MonitorWindowView.Attachment(model)) {
            #if DEBUG
            if capture != nil { return }
            #endif
            let attachment = MonitorWindowView.Attachment(model)
            let client = MonitorWindowView.sampleClient() ?? model.daemonData
            store.attach(client, awaiting: attachment.awaiting)
            await store.run()
        }
    }

    // MARK: Main chat pane

    /// The chat pane's edge. In the Chat app (Ron, 2026-12-08) the pane is
    /// sunk into the surface the sidebar is part of: the sidebar stays flat
    /// up to the seam and the edge drops away into the pane, so the pane
    /// casts no shadow, only the sunken edge. The Gateway's is the plain
    /// pane edge.
    private var chatPaneEdge: [GlassShadow]? {
        AppRole.current == .chat ? GlassTokens.Shadow.chatPaneRidge : nil
    }

    /// How far the Chat app's pane stands in from the window's edge.
    private var chatPaneInset: CGFloat {
        AppRole.current == .chat ? GlassTokens.Space.s4 : 0
    }

    private var mainChatPane: some View {
        GlassPane(padding: 0, edge: chatPaneEdge) {
            VStack(spacing: 0) {
                ChatTopBarView(
                    showsSidebar: showsSidebar,
                    catalog: store.catalog,
                    selectedModelId: store.activeModelId,
                    activeModelName: store.activeModelDisplayName,
                    activeTier: store.activeTier,
                    latestReply: store.latestAssistantMessage,
                    isTemporary: store.isTemporaryActive,
                    canToggleTemporary: store.canToggleTemporary,
                    isStreaming: store.isStreaming,
                    isReceiptOpen: store.inspectedReceiptMessageId != nil,
                    decisionsOwed: model.decisionsOwed,
                    isCoreLoading: isCoreLoading,
                    onExpandSidebar: { toggleSidebar(true) },
                    onSelectModel: { store.selectModel($0) },
                    onOpenModelPicker: { Task { await store.loadModels(cacheOnly: true) } },
                    onInspectReceipt: inspectTopBarReceipt,
                    onToggleTemporary: { store.setTemporaryChat(!store.isTemporaryActive) },
                    onOpenMonitor: { OpenMonitor.request(.home(.overview)) },
                    threadTitle: store.activeThread?.title,
                    showsProofSeal: model.chatProofSealEnabled)

                statusBannerLayer

                Group {
                    if isCoreLoading && store.messages.isEmpty && store.activeThread == nil {
                        VStack {
                            Spacer(minLength: 0)
                            SettingsAwaiting()
                            Spacer(minLength: 0)
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if store.messages.isEmpty && store.activeThread == nil {
                        ChatEmptyStateView(
                            activeModelName: store.activeModelDisplayName,
                            activeTier: store.activeTier,
                            isTemporary: store.isTemporaryActive,
                            disabled: isCoreUnavailable,
                            onSelectPrompt: { prompt in
                                Task { await store.send(promptOverride: prompt) }
                            })
                    } else {
                        ChatThreadView(
                            messages: store.messages,
                            isStreaming: store.isStreaming,
                            inspectedMessageId: store.inspectedReceiptMessageId,
                            runningToolCalls: store.activeRunningToolCalls,
                            pendingApprovals: store.activePendingApprovals,
                            onRegenerate: { messageId in
                                Task { await store.regenerate(messageId: messageId) }
                            },
                            onInspectReceipt: { messageId in
                                inspectReceipt(messageId)
                            },
                            showsProofSeal: model.chatProofSealEnabled,
                            onResolveToolCall: { callId, decision in
                                Task { await store.resolveToolCall(callId: callId, decision: decision) }
                            })
                        .id(store.activeThread?.id)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                ChatComposerView(
                    store: store,
                    isDisabledByCore: isCoreUnavailable,
                    onOpenSettings: openSettingsWindow)
            }
            // A new chat in the Chat app glows from the base of the pane,
            // behind the composer (Private Chat reference; fork).
            .background(alignment: .bottom) {
                if AppRole.current == .chat, store.messages.isEmpty, store.activeThread == nil {
                    GlassComposerGlow()
                }
            }
        }
    }

    @ViewBuilder
    private var statusBannerLayer: some View {
        if case .refused(let sentence) = model.startup {
            StartupRefusedBanner(sentence: sentence)
                .padding(.horizontal, GlassTokens.Space.s8)
                .padding(.top, GlassTokens.Space.s4)
        } else if let banner = coreDownBanner {
            GlassHealthBanner(banner: banner)
                .padding(.horizontal, GlassTokens.Space.s8)
                .padding(.top, GlassTokens.Space.s4)
        }
    }

    // MARK: Actions

    private func toggleSidebar(_ show: Bool) {
        if reduceMotion {
            showsSidebar = show
        } else {
            withAnimation(GlassMotion.standard(reduceMotion)) {
                showsSidebar = show
            }
        }
    }

    private func inspectTopBarReceipt() {
        if store.inspectedReceiptMessageId != nil {
            closeReceiptDrawer()
            return
        }
        guard let latest = store.latestAssistantMessage else { return }
        inspectReceipt(latest.id)
    }

    private func inspectReceipt(_ messageId: String) {
        Task { await store.inspectReceipt(for: messageId) }
    }

    private func closeReceiptDrawer() {
        if reduceMotion {
            store.closeReceiptDrawer()
        } else {
            withAnimation(GlassMotion.standard(reduceMotion)) {
                store.closeReceiptDrawer()
            }
        }
    }

    private func openSettingsWindow() {
        navigation.requestSettings(at: .privateAI)
        openWindow(id: WindowID.settings)
    }

    private func consumePendingChatThread() {
        guard let threadId = navigation.pendingChatThreadId, !threadId.isEmpty else { return }
        navigation.pendingChatThreadId = nil
        Task { await store.openThread(threadId) }
    }
}
