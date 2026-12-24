import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Primary NEAR AI Gateway Chat window (Phase 1 of chat-main-experience).
///
/// One window frame (`GlassFramedWindow`): the bar across the top, the
/// collapsible sidebar on the backing, and the chat pane set into it, with
/// the 340pt `AttestationReceiptDrawer` as a second pane when it is open
/// (`ChatReceiptRoom`). With `.glassModalHost()` and
/// `.modifier(TermsHoldPresenter())`.
struct ChatWindowView: View {
    let navigation: MainWindowNavigation

    @EnvironmentObject private var model: AppModel
    @Environment(\.openWindow) private var openWindow
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    @AppStorage("chat.showsSidebar") private var showsSidebar = true
    /// The sidebar's width, as its divider was last left.
    @AppStorage("chat.sidebarWidth") private var keptSidebarWidth = Double(GlassTokens.Size.chatSidebarWidth)
    /// The width while the divider is dragged; nil between drags.
    @State private var draggedSidebarWidth: CGFloat?
    @State private var store = ChatStore(client: nil)
    @State private var threadPendingDelete: DaemonData.ChatThreadSummary?
    @State private var threadPendingRename: DaemonData.ChatThreadSummary?
    @State private var renameDraft = ""
    @State private var receiptRoom = ChatReceiptRoom()
    @State private var closingReceipt: DaemonData.ChatReceipt?
    /// Whether the chat pane shows Explore, the Apps Manager's list, in
    /// place of the chat (Ron, 2026-12-14).
    @State private var showsExplore = false
    /// A question the menu-bar panel handed over (`ChatHandoff`), held until
    /// the chat can send it.
    @State private var handedPrompt: String?
    /// The one-time offer to install the Gateway (`GatewayOffer`).
    @State private var offersGateway = false
    private let gatewayInstall = CompanionInstallModel.gateway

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
        GeometryReader { proxy in
            let room = receiptRoom.room(at: proxy.size.width)
            panes(receiptRoom: room)
                .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
                .background {
                    GlassWindowBacking(panes: ChatPanesOutline(
                        paneLeading: showsSidebar ? sidebarWidth : GlassFramedWindow.inset, receiptRoom: room))
                }
                .overlay(alignment: .topLeading) {
                    ChatWindowBar(
                        title: showsExplore ? AppsManagerWords.explore : (store.activeThread?.title ?? ChatWords.newChat),
                        showsSidebar: showsSidebar,
                        sidebarWidth: sidebarWidth,
                        onToggleSidebar: { toggleSidebar(!showsSidebar) })
                        // Clear of the receipt's own title.
                        .padding(.trailing, room)
                }
                .overlay(alignment: .topLeading) {
                    if showsSidebar { sidebarDivider }
                }
        }
        .background(GlassWindowProbe { receiptRoom.attach($0) }.frame(width: 0, height: 0))
        .onChange(of: store.inspectedReceiptMessageId != nil) { _, open in
            if open { closingReceipt = nil }
            // A window's frame is never set inside SwiftUI's update.
            GlassWindowFrame.onNextTurn { receiptRoom.set(open: open, reduceMotion: reduceMotion) }
        }
        // What the receipt goes on showing while it closes.
        .onChange(of: store.inspectedReceipt) { _, receipt in
            if let receipt { closingReceipt = receipt }
        }
        // The Chat app's standalone buttons have no containers (Ron,
        // 2026-12-09).
        .environment(\.glassBareControls, AppRole.current == .chat)
        .frame(
            minWidth: receiptRoom.minimumWindowWidth,
            minHeight: GlassTokens.Size.chatWindowMinHeight)
        .glassWindow()
        .modifier(TermsHoldPresenter())
        .glassModal(isPresented: Binding(
            get: { AppRole.current == .chat && navigation.settingsRequest != nil },
            set: { if !$0 { navigation.settingsRequest = nil } })
        ) {
            ChatSettingsDialog(store: store, onClose: { navigation.settingsRequest = nil })
        }
        // The one-time Gateway offer, in the window's modal stack beside
        // Settings, and never over it or the terms sheet.
        .glassModal(isPresented: Binding(
            get: { offersGateway && !model.termsSheetOpen && navigation.settingsRequest == nil },
            set: { if !$0 { closeGatewayOffer() } })
        ) {
            GlassModal(
                title: AppsManagerWords.gatewayOfferTitle,
                width: .narrow,
                actions: gatewayInstall.isRunning
                    ? [] : [.cancel(AppsManagerWords.gatewayOfferNotNow) { closeGatewayOffer() }],
                busy: gatewayInstall.isRunning,
                onCancel: { closeGatewayOffer() }
            ) {
                GlassModalBody { GatewayOfferBody() }
            }
        }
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
                GlassModalBody {
                    Text(thread.temporary ? ChatWords.deleteConfirmTemporaryBody : ChatWords.deleteConfirmBody)
                        .glassType(GlassTokens.TypeScale.body)
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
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
                GlassModalBody {
                    GlassTextField(
                        ChatWords.rename,
                        text: $renameDraft,
                        showsLabel: false)
                }
            }
        }
        .glassModalHost()
        .environment(\.glassModalCloseLabel, MonitorWords.table?.close ?? "")
        .onChange(of: gatewayInstall.state) { _, state in
            if state == .installed { closeGatewayOffer() }
        }
        .onAppear {
            model.refreshAll()
            #if DEBUG
            if capture != nil { return }
            #endif
            offersGateway = GatewayOffer.shouldOffer
        }
        .onDisappear { store.discardTemporaryChatOnClose() }
        .onChange(of: navigation.chatRequests, initial: true) { _, _ in
            if navigation.pendingChatThreadId?.isEmpty == false { showsExplore = false }
            consumePendingChatThread()
        }
        .onChange(of: navigation.newChatRequests) { _, _ in
            showsExplore = false
            store.startNewChat()
        }
        // The menu-bar panel's question (`ChatHandoff`): looked for when the
        // Gateway pings, when Chat comes forward, and as the chat gets ready
        // to send it.
        .onReceive(DistributedNotificationCenter.default().publisher(for: ChatHandoff.ping)) { _ in
            takeHandedPrompt()
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            takeHandedPrompt()
        }
        .onChange(of: store.phase, initial: true) { _, _ in takeHandedPrompt() }
        .onChange(of: isCoreUnavailable) { _, _ in takeHandedPrompt() }
        .onChange(of: store.isStreaming) { _, streaming in
            if !streaming, handedPrompt != nil { takeHandedPrompt() }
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
        // Under the hidden title bar, as the Monitor's panes are.
        .ignoresSafeArea(.container, edges: .top)
    }

    /// The window's panes. `receiptRoom` is the room for the
    /// receipt inside the window's frame (`ChatReceiptRoom`).
    private func panes(receiptRoom: CGFloat) -> some View {
        HStack(spacing: 0) {
            if showsSidebar {
                ChatSidebarView(
                    store: store,
                    width: sidebarWidth,
                    isCoreLoading: isCoreLoading,
                    onSelectThread: { threadId in
                        showsExplore = false
                        Task { await store.openThread(threadId) }
                    },
                    onNewChat: {
                        showsExplore = false
                        store.startNewChat()
                    },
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
                    onOpenApps: { NearAISuite.openLauncher(openWindow) },
                    showsExplore: showsExplore,
                    onOpenExplore: { showsExplore = true })
                    .transition(reduceMotion ? .opacity : .move(edge: .leading).combined(with: .opacity))
            }

            // Drawn after the sidebar, so it lies over the sidebar's backing.
            // The pane stands in from the window's edge (Ron, 2026-12-08),
            // and from its leading edge too when no sidebar is beside it.
            Group {
                if showsExplore { explorePane } else { mainChatPane }
            }
                .padding([.trailing, .bottom], GlassFramedWindow.inset)
                .padding(.top, GlassFramedWindow.barHeight)
                .padding(.leading, showsSidebar ? 0 : GlassFramedWindow.inset)

            Color.clear
                .frame(width: receiptRoom)
                .overlay(alignment: .topLeading) {
                    if self.receiptRoom.isDrawn { receiptPanel }
                }
        }
    }

    /// From the settings navigation's width to the receipt's.
    private static let sidebarWidths = GlassTokens.Size.modalNavWidth...GlassTokens.Size.chatReceiptDrawerWidth

    private var sidebarWidth: CGFloat {
        let width = draggedSidebarWidth ?? CGFloat(keptSidebarWidth)
        return min(Self.sidebarWidths.upperBound, max(Self.sidebarWidths.lowerBound, width))
    }

    /// Over the seam between the sidebar and the chat pane: drag it to set
    /// the sidebar's width (Ron, 2026-12-09).
    private var sidebarDivider: some View {
        GlassColumnDivider(
            width: Binding(get: { sidebarWidth }, set: { draggedSidebarWidth = $0 }),
            in: Self.sidebarWidths
        ) {
            keptSidebarWidth = Double(sidebarWidth)
            draggedSidebarWidth = nil
        }
        .frame(width: GlassTokens.Space.s4)
        .padding(.top, GlassFramedWindow.barHeight)
        .padding(.bottom, GlassFramedWindow.inset)
        .padding(.leading, sidebarWidth - GlassTokens.Space.s4 / 2)
    }

    private var receiptPanel: some View {
        AttestationReceiptDrawer(
            receipt: store.inspectedReceiptMessageId == nil ? closingReceipt : store.inspectedReceipt,
            earlierRounds: store.inspectedEarlierRounds,
            fallbackSummary: inspectedFallbackSummary,
            isLoading: store.receiptLoading,
            onClose: { closeReceiptDrawer() },
            onVerifyAgain: { Task { await store.verifyInspectedReceiptAgain() } },
            onOpenLedger: { OpenMonitor.request(.inference) })
    }

    /// Dismissed or used: the offer never shows again (Explore's card stays).
    private func closeGatewayOffer() {
        offersGateway = false
        GatewayOffer.markDone()
    }

    // MARK: Explore

    /// Explore in the chat pane's place (Ron, 2026-12-14): the Apps
    /// Manager's list, without Chat's own card, under the window's bar,
    /// which names it.
    private var explorePane: some View {
        GlassPane(padding: 0, edge: GlassTokens.Shadow.chatPaneRidge) {
            ScrollView {
                ExploreList(companion: gatewayInstall)
                    .padding(GlassTokens.Space.panePadding)
            }
            .scrollIndicators(.never)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
    }

    // MARK: Main chat pane

    /// Sunk into the surface the sidebar is part of (Ron, 2026-12-08): the
    /// sidebar stays flat up to the seam and the edge drops away into the
    /// pane, so the pane casts no shadow.
    private var mainChatPane: some View {
        GlassPane(padding: 0, edge: GlassTokens.Shadow.chatPaneRidge) {
            VStack(spacing: 0) {
                ChatTopBarView(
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
                    onSelectModel: { store.selectModel($0) },
                    onOpenModelPicker: { Task { await store.loadModels(cacheOnly: true) } },
                    onInspectReceipt: inspectTopBarReceipt,
                    onToggleTemporary: { store.setTemporaryChat(!store.isTemporaryActive) },
                    onOpenMonitor: { OpenMonitor.request(.home(.overview)) })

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
                                store.inCurrentComposer { await $0.send(promptOverride: prompt) }
                            })
                    } else {
                        ChatThreadView(
                            messages: store.messages,
                            isStreaming: store.isStreaming || store.waitingForChatChange,
                            inspectedMessageId: store.inspectedReceiptMessageId,
                            runningToolCalls: store.activeRunningToolCalls,
                            pendingApprovals: store.activePendingApprovals,
                            onRegenerate: { messageId in
                                Task { await store.regenerate(messageId: messageId) }
                            },
                            onInspectReceipt: { messageId in
                                inspectReceipt(messageId)
                            },
                            versions: store.versions,
                            canSelectVersion: store.canSelectVersion,
                            onSelectVersion: { messageId, index in
                                Task { await store.selectVersion(messageId: messageId, index: index) }
                            },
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
            // behind the composer (Private Chat reference).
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
        // The Chat app's Settings is the dialog over this window.
        if AppRole.current != .chat { openWindow(id: WindowID.settings) }
    }

    /// Takes a question the menu-bar panel left (`ChatHandoff`), then sends
    /// it as a new chat once the chat can send: its core attached, its
    /// first load over, and the composer not held by the core.
    private func takeHandedPrompt() {
        guard AppRole.current == .chat else { return }
        if handedPrompt == nil, let request = ChatHandoff.take(directory: model.configDirectory) {
            showsExplore = false
            switch request {
            case .ask(let prompt): handedPrompt = prompt
            // The rail's Chat in the Gateway: a saved chat, or a new one.
            case .thread(let id): navigation.leaveChat(threadId: id)
            case .newChat: navigation.requestNewChat()
            }
        }
        guard let prompt = handedPrompt, store.client != nil, store.phase != .loading, !isCoreUnavailable,
              !store.isStreaming
        else { return }
        handedPrompt = nil
        Task { await store.askInNewChat(prompt) }
    }

    private func consumePendingChatThread() {
        guard let threadId = navigation.pendingChatThreadId, !threadId.isEmpty else { return }
        navigation.pendingChatThreadId = nil
        Task { await store.openThread(threadId) }
    }
}
