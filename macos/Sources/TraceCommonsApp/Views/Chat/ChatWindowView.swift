import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Primary Near AI Gateway Chat window (Phase 1 of chat-main-experience).
///
/// Floating `.glassWindow()` layout: collapsible 256pt sidebar + `paneGap` +
/// main Chat `GlassPane` + 340pt trailing `AttestationReceiptDrawer`, with
/// `.glassModalHost()` and `.modifier(TermsHoldPresenter())`.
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
        HStack(spacing: GlassTokens.Space.paneGap) {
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
                    onOpenSettings: openSettingsWindow)
                    .transition(reduceMotion ? .opacity : .move(edge: .leading).combined(with: .opacity))
            }

            mainChatPane

            if store.inspectedReceiptMessageId != nil {
                AttestationReceiptDrawer(
                    receipt: store.inspectedReceipt,
                    fallbackSummary: inspectedFallbackSummary,
                    isLoading: store.receiptLoading,
                    onClose: { closeReceiptDrawer() },
                    onOpenLedger: { OpenMonitor.request(.inference) })
                    .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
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

    private var mainChatPane: some View {
        GlassPane(padding: 0) {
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
                    onSplitView: tileWithMonitor)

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
                            },
                            onLaunchTool: launchTool)
                    } else {
                        ChatThreadView(
                            messages: store.messages,
                            isStreaming: store.isStreaming,
                            inspectedMessageId: store.inspectedReceiptMessageId,
                            onRegenerate: { messageId in
                                Task { await store.regenerate(messageId: messageId) }
                            },
                            onInspectReceipt: { messageId in
                                inspectReceipt(messageId)
                            })
                        .id(store.activeThread?.id)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                ChatComposerView(
                    store: store,
                    isDisabledByCore: isCoreUnavailable,
                    onLaunchTool: launchTool)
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

    private func launchTool(_ slug: String) {
        model.pendingManagedLaunch = slug
        OpenMonitor.request(.inference)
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

    private func tileWithMonitor() {
        OpenMonitor.request(.home(.overview))
        GlassWindowFrame.onNextTurn {
            guard let screen = NSScreen.main?.visibleFrame else { return }
            let gap = GlassTokens.Space.paneGap
            let halfWidth = floor((screen.width - gap) / 2)
            let chatFrame = NSRect(x: screen.minX, y: screen.minY, width: halfWidth, height: screen.height)
            let monitorFrame = NSRect(x: screen.minX + halfWidth + gap, y: screen.minY, width: halfWidth, height: screen.height)
            for window in NSApp.windows {
                guard let id = window.identifier?.rawValue else { continue }
                if id == WindowID.chat || id.hasPrefix("\(WindowID.chat)-") {
                    window.setFrame(chatFrame, display: true)
                } else if id == WindowID.monitor || id.hasPrefix("\(WindowID.monitor)-") {
                    window.setFrame(monitorFrame, display: true)
                }
            }
        }
    }
}
