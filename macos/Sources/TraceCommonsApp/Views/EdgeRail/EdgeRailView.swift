import AppKit
import Observation
import SwiftUI
import TCBridge
import TCDesign
import TCShellCore

/// The edge rail's content (`EdgeRailController`): closed, a short handle
/// on the screen edge; open, the icon rail with the hovered icon's peek
/// beside it. Each peek is a compact summary of one of the app's tabs, in
/// the app's own cards and words (owner, 2026-10-11). Every word is the
/// core's (`MonitorEdgeRailCopy`, and the tables each tab already shows).
struct EdgeRailView: View {
    let state: EdgeRailState
    /// Asks the controller to open or close the rail, with the animation
    /// the rail slides with (`EdgeRailOpening`): it sizes the panel and
    /// changes `state.open`, each in its turn.
    let request: (Bool, Animation?) -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @EnvironmentObject private var model: AppModel
    /// The pending close: leaving the rail for a moment, as the pointer
    /// does crossing from an icon to its peek, does not close it.
    @State private var closing: Task<Void, Never>?
    /// The peeks' data, read through the app's live client as the
    /// window's is, and only while the rail is open: a closed rail reads
    /// nothing.
    @State private var data: EdgeRailData
    /// The app's navigation: the Chat peek's New chat asks it for a new
    /// draft, as Cmd-N does.
    let navigation: MainWindowNavigation?

    @MainActor
    init(state: EdgeRailState, data: EdgeRailData? = nil, navigation: MainWindowNavigation? = nil,
         request: @escaping (Bool, Animation?) -> Void) {
        self.state = state
        self._data = State(initialValue: data ?? EdgeRailData())
        self.navigation = navigation
        self.request = request
    }

    /// The clicks read while the rail is held.
    @State private var outside = EdgeRailClicks()
    /// Whether the pointer is over the rail.
    @State private var hovering = false
    /// Where the open rail is drawn in its panel (top-left origin).
    @State private var railFrame: CGRect = .zero
    /// The peek drawn.
    private var peek: EdgeRailPeek { state.peek }

    private var rail: MonitorEdgeRailCopy? { MonitorWords.table?.edgeRail }

    /// What the rail's reads hang on: the window's attachment and whether
    /// the rail is open.
    private struct Reading: Hashable {
        let attachment: MonitorWindowView.Attachment
        let open: Bool
    }

    var body: some View {
        Group {
            if state.open {
                HStack(alignment: .center, spacing: GlassTokens.Space.edgeRailGap) {
                    EdgeRailPeekCard(
                        peek: peek, data: data, navigation: navigation, close: { setOpen(false) },
                        pin: { state.pinned = $0 }, outsideClicks: state.outsideClicks, menuShown: { state.menuOpen = $0 })
                        .frame(width: GlassTokens.Size.edgeRailPeekWidth)
                    icons
                }
                .padding(.trailing, GlassTokens.Space.edgeRailInset)
                // Where the rail is drawn in its panel, the gap between the
                // peek and the icons and the inset to the screen's edge
                // included: the pointer is on the rail only inside it.
                .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { railFrame = $0 }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
                .transition(reduceMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
            } else {
                handle
            }
        }
        .onChange(of: NearAISuite.railHasMiniChat) { _, available in
            if !available, state.peek == .chat {
                state.peek = .privateAI
                state.pinned = false
            }
        }
        // Let go of (the mini chat lost the keyboard, or its reply ended)
        // with the pointer elsewhere: close as leaving the rail does.
        .onChange(of: state.pinned) { _, pinned in
            if !pinned, !hovering, state.open { closeSoon() }
        }
        .onHover { inside in
            hovering = inside
            if inside {
                closing?.cancel()
                closing = nil
                if !state.open { setOpen(true) }
            } else if state.open, !state.pinned {
                closeSoon()
            }
        }
        // Hover alone does not close the rail reliably (Ron, 2026-12-14:
        // "it won't auto collapse after hovering over it"): the hover area
        // is the whole open panel, clear parts and all, so leaving the
        // drawn rail above or below it, or to its left inside the panel,
        // was still "hovering"; and a pointer that brushed the edge and
        // went on opened the rail after it had gone, with no leave to
        // come. While the rail is open and not held, the pointer is read
        // against where the rail is drawn.
        .task(id: Watch(open: state.open, pinned: state.pinned)) { await watchPointer() }
        // Held, it stays until a click outside it (Ron, 2026-12-22), in
        // this app or another.
        .onChange(of: state.pinned, initial: true) { _, pinned in
            guard pinned else { return outside.stop() }
            outside.start { _ in if !pointerOnRail(NSEvent.mouseLocation) { state.outsideClicks += 1 } }
        }
        .onDisappear { outside.stop() }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(rail?.railLabel ?? "")
        .task(id: Reading(attachment: MonitorWindowView.Attachment(model), open: state.open)) {
            guard state.open else { return }
            await data.run(MonitorWindowView.sampleClient() ?? model.daemonData,
                           awaiting: MonitorWindowView.Attachment(model).awaiting)
        }
    }

    /// What the pointer watch hangs on.
    private struct Watch: Hashable {
        let open: Bool
        let pinned: Bool
    }

    /// How often the open rail reads the pointer, and how long the pointer
    /// may be off the rail before it closes: the hover's own grace, so
    /// crossing from an icon to its peek does not close it.
    static let pointerCheck: Duration = .milliseconds(100)
    static let closeGrace: Duration = .milliseconds(300)

    /// Closes the rail once the pointer has been off it for `closeGrace`.
    /// A rail opened from VoiceOver waits for the pointer to move first; a
    /// menu being tracked holds it.
    private func watchPointer() async {
        guard state.open, !state.pinned, EdgeRailController.reviewPeek == nil else { return }
        let start = NSEvent.mouseLocation
        var offSince: ContinuousClock.Instant?
        while !Task.isCancelled {
            try? await Task.sleep(for: Self.pointerCheck)
            guard !Task.isCancelled, state.open, !state.pinned else { return }
            let point = NSEvent.mouseLocation
            if point != start { state.openedForAccessibility = false }
            if state.openedForAccessibility || RunLoop.main.currentMode == .eventTracking || pointerOnRail(point) {
                offSince = nil
                continue
            }
            let now = ContinuousClock.now
            guard let since = offSince else {
                offSince = now
                continue
            }
            if now - since >= Self.closeGrace {
                setOpen(false)
                return
            }
        }
    }

    /// Whether `point` (screen coordinates) is on the drawn rail, or, while
    /// a folder row's menu is open, anywhere in the rail's panel.
    private func pointerOnRail(_ point: CGPoint) -> Bool {
        guard let panel = NSApp.windows.first(where: { $0 is EdgeRailPanel }) else { return true }
        let area = state.menuOpen ? CGRect(origin: .zero, size: panel.frame.size) : railFrame
        guard area.width > 0, area.height > 0 else { return true }
        let onScreen = CGRect(
            x: panel.frame.minX + area.minX, y: panel.frame.maxY - area.maxY,
            width: area.width, height: area.height)
        return onScreen.contains(point)
    }

    private func closeSoon() {
        guard EdgeRailController.reviewPeek == nil else { return }
        closing?.cancel()
        closing = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, !state.pinned else { return }
            setOpen(false)
        }
    }

    private func setOpen(_ open: Bool) {
        if !open {
            state.openedForAccessibility = false
            state.menuOpen = false
        }
        request(open, reduceMotion ? nil : GlassMotion.curve(GlassTokens.Motion.slide))
    }

    /// The closed rail: its handle on the edge (`GlassRailHandle`).
    private var handle: some View {
        GlassRailHandle()
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .trailing)
            .contentShape(Rectangle())
            .accessibilityElement()
            .accessibilityLabel(rail?.handleLabel ?? "")
            .accessibilityAddTraits(.isButton)
            .accessibilityAction {
                state.openedForAccessibility = true
                setOpen(true)
            }
    }

    /// The icon rail, a pane on the desktop: one tile per peek, a rule,
    /// then the app.
    private var icons: some View {
        VStack(spacing: GlassTokens.Space.s1) {
            ForEach(EdgeRailPeek.shown) { tile in
                EdgeRailTile(
                    icon: tile.icon,
                    label: tile.name(nav: MonitorWords.table?.settingsNav, shell: MonitorWords.table?.shell),
                    selected: peek == tile,
                    held: state.pinned
                ) { state.peek = tile }
            }
            GlassRailRule()
            GlassRailTile(selected: false) {
                setOpen(false)
                // The Gateway, whichever app draws the rail (Ron, 2026-12-22).
                NearAISuite.open(.gateway)
            } label: {
                // The NEAR AI mark in the brand blue (owner, 2026-10-22), in
                // place of the app icon.
                GlassNearMark()
                    .frame(width: Self.markSide, height: Self.markSide)
            }
            .help(rail?.openApp ?? "")
            .accessibilityLabel(rail?.openApp ?? "")
        }
        .padding(.vertical, GlassTokens.Space.s3)
        .frame(width: GlassTokens.Size.edgeRailWidth)
        .glassTier(.pane)
    }

    /// The N mark's side on the app's tile: the size of the tiles' glyphs.
    static let markSide: CGFloat = 20
}

/// Mouse-downs anywhere, in this app's windows and every other's, while
/// started. It reads them and passes each on.
@MainActor
final class EdgeRailClicks {
    private var monitors: [Any] = []

    func start(_ clicked: @escaping @MainActor (NSEvent) -> Void) {
        stop()
        let mask: NSEvent.EventTypeMask = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        let local = NSEvent.addLocalMonitorForEvents(matching: mask) { event in
            MainActor.assumeIsolated { clicked(event) }
            return event
        }
        let global = NSEvent.addGlobalMonitorForEvents(matching: mask) { event in
            MainActor.assumeIsolated { clicked(event) }
        }
        monitors = [local, global].compactMap { $0 }
    }

    func stop() {
        monitors.forEach(NSEvent.removeMonitor)
        monitors = []
    }
}

/// One icon on the rail (`GlassRailTile`). Hovering it shows its peek, as
/// clicking does; while the rail is held only a click does, so crossing the
/// icons never takes the chat being typed in away.
private struct EdgeRailTile: View {
    let icon: EdgeRailIcon
    let label: String
    let selected: Bool
    let held: Bool
    let select: () -> Void

    var body: some View {
        GlassRailTile(selected: selected, action: select) {
            switch icon {
            case .symbol(let name):
                Image(systemName: name).glassGlyph(17, weight: .regular)
            case .traceNodes:
                // In the tile's own ink, the size of the tiles' glyphs.
                GlassTraceNodesGlyph(ink: selected ? GlassTokens.Color.textOnSelected.color : GlassColor.textPrimary)
                    .frame(width: EdgeRailView.markSide, height: EdgeRailView.markSide)
            }
        }
        .onHover { if $0, !held { select() } }
        .help(label)
        .accessibilityLabel(label)
    }
}

/// The rail's own reads: the Traces tree and status, the Private AI calls
/// and tools, Home's rollup and credit for the Account tiles, subscription
/// usage limits for Insights, and saved chats when Chat is enabled.
@Observable
@MainActor
final class EdgeRailData {
    let traces: TracesStore
    let inference: InferenceStore
    let home: HomeStore
    let chat: EdgeRailChatList
    private(set) var subscriptions: SubscriptionUsageModel?

    /// Stores already loaded may be handed in (the debug screenshots, which
    /// never run the rail's attaching task).
    init(traces: TracesStore? = nil, inference: InferenceStore? = nil, home: HomeStore? = nil,
         chat: EdgeRailChatList? = nil, subscriptions: SubscriptionUsageModel? = nil) {
        self.traces = traces ?? TracesStore(client: nil)
        self.inference = inference ?? InferenceStore(client: nil)
        self.home = home ?? HomeStore(client: nil)
        self.chat = chat ?? EdgeRailChatList()
        self.subscriptions = subscriptions
    }

    /// Attaches the client and follows it until the calling task ends.
    func run(_ client: (any DaemonDataClient)?, awaiting: Bool) async {
        traces.attach(client, awaiting: awaiting)
        inference.attach(client, awaiting: awaiting)
        home.attach(client, awaiting: awaiting)
        chat.attach(client, awaiting: awaiting)
        if let client, !awaiting {
            subscriptions = SubscriptionUsageModel(
                reader: { @Sendable refresh, interactive, provider, login in
                    try await client.subscriptionUsage(
                        refresh: refresh, interactive: interactive, provider: provider, login: login)
                },
                writer: { @Sendable provider, on in
                    try await client.setSubscriptionUsage(provider: provider, on: on)
                })
        } else {
            subscriptions = nil
        }
        async let a: () = traces.run()
        async let b: () = inference.run()
        async let c: () = home.run()
        async let d: () = observeSubscriptions()
        async let e: () = chat.run()
        _ = await (a, b, c, d, e)
    }

    private func observeSubscriptions() async {
        if let subscriptions {
            await subscriptions.observe(readOnOpen: true)
        }
    }
}

/// The hovered icon's peek: its tab's name and a compact summary of the tab
/// in the tab's own cards; no link or line under them (owner, 2026-10-22).
/// The open rail's height (`edgeRailOpenHeight`) holds the tallest.
private struct EdgeRailPeekCard: View {
    let peek: EdgeRailPeek
    let data: EdgeRailData
    let navigation: MainWindowNavigation?
    let close: () -> Void
    var pin: (Bool) -> Void = { _ in }
    var outsideClicks = 0
    /// Says whether a folder row's menu is open, which may reach past the
    /// peek's own bounds (`EdgeRailState.menuOpen`).
    var menuShown: (Bool) -> Void = { _ in }

    @EnvironmentObject private var model: AppModel

    private var shell: MonitorShellCopy? { MonitorWords.table?.shell }
    private var nav: MonitorSettingsNavCopy? { MonitorWords.table?.settingsNav }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            header
            content
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(GlassTokens.Space.panePadding)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassTier(.pane)
    }

    /// The peek's title, with Private AI's On or Off right after it, and
    /// the menu-bar popover's buttons in the top right corner (owner,
    /// 2026-10-22): Private AI's Settings, which opens Settings at Private
    /// AI, and Quit; Traces' Watching, Settings and Quit.
    private var header: some View {
        HStack(spacing: GlassTokens.Space.s2) {
            Text(peek.name(nav: nav, shell: shell))
                .glassType(GlassTokens.TypeScale.heading)
                .foregroundStyle(GlassColor.textPrimary)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            if peek == .privateAI, model.privateInferenceCopy != nil {
                PrivateAIStatusLabel()
                    .padding(.leading, GlassTokens.Space.s4)
            }
            Spacer(minLength: GlassTokens.Space.s4)
            if peek == .traces {
                WatchingMenuButton()
            }
            GlassRoundButton(MonitorWords.table?.settingsTitle ?? MenuWords.settings, icon: .glyph(.gear)) {
                open(.settings(EdgeRailSettings.section(peek)))
            }
            GlassRoundButton(MenuWords.quit, systemImage: "power") { NSApp.terminate(nil) }
        }
        // No containers, as the menu-bar panel's header has none (Ron,
        // 2026-12-14).
        .environment(\.glassBareControls, true)
    }

    @ViewBuilder
    private var content: some View {
        switch peek {
        case .privateAI: privateAI
        case .traces: traces
        case .insights: EdgeRailUsagePeek(subscriptions: data.subscriptions)
        case .chat where NearAISuite.railHasMiniChat:
            EdgeRailMiniChat(list: data.chat, navigation: navigation, pin: pin, outsideClicks: outsideClicks, close: close)
        case .chat:
            EdgeRailChatPeek(list: data.chat) { $0.perform(navigation: navigation, close: close) }
                // Read again each time the peek is shown; the rail's open
                // task follows thread changes while it stays open.
                .task { await data.chat.reload() }
        }
    }

    // MARK: Private AI

    /// Private AI, compact (owner, 2026-10-22): the NEAR AI tools, one
    /// button each, while signed in and a tool can be started (a button
    /// opens the Private AI tab at that tool's launch dialog, as the
    /// popover's do); Home's Credit and Balance tiles under them; and a
    /// small Private AI map at the foot.
    private var privateAI: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            if let snapshot = model.managedSnapshot, snapshot.nearAiSignedIn, MenuPanelStatus.showsToolButtons(snapshot) {
                HistoryFilterFlow(spacing: GlassTokens.Space.s3) {
                    ForEach(snapshot.signInStartTools, id: \.self) { tool in
                        ManagedToolButton(tool: tool) {
                            model.pendingManagedLaunch = tool
                            open(.inference)
                        }
                    }
                }
                .disabled(model.managedBusy)
            }
            HomeAccountTiles(store: data.home) { open(.inference) }
                // Over the map, so the Balance tile's coins fall over it.
                .zIndex(1)
            if let label = model.privateInferenceCopy?.destination {
                EdgeRailPrivateAIMap(data: data, label: label)
            }
        }
    }

    // MARK: Traces

    /// Traces, compact (owner, 2026-10-22): the watched directories as the
    /// tree draws them, every one, in a list that scrolls, each with its
    /// Submit split button and its "..." menu; then the shared and kept
    /// graph. The card of what is where and the watcher's switch are gone:
    /// Watching is in the header.
    private var traces: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            EdgeRailFolderList(store: data.traces, open: open, menuShown: menuShown)
            EdgeRailTracesGraph(data: data)
        }
    }

    // MARK: Shared

    /// Opens the app at a destination and puts the rail away.
    private func open(_ destination: MonitorDestination) {
        close()
        OpenMonitor.request(destination)
    }
}

/// The Traces graph in a peek: the shared and kept legend over the last
/// days' bars, as the graph under the tree draws them, without its
/// controls.
private struct EdgeRailTracesGraph: View {
    let data: EdgeRailData
    @State private var hovered: String?

    var body: some View {
        let history = TracesGraphFooter.readable(data.home.history, failure: data.home.failures["list_history"])
        let complete = TracesGraphFooter.countable(data.home.history, failure: data.home.failures["list_history"]) != nil
        let buckets = TracesGraphModel.buckets(
            shared: TracesGraphModel.sharedTimes(history ?? [], tool: nil),
            kept: TracesGraphModel.keptTimes(data.traces.tree.allSessions, tool: nil),
            offset: 0, now: .now, range: .days)
        let shown = buckets.first { $0.start.formatted(.iso8601) == hovered }
        let words = MonitorShellWords.graphWords
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            HStack(spacing: GlassTokens.Space.s3) {
                GlassLegendCell(
                    MenuWords.shared,
                    value: TracesGraphFooter.figure(shown?.shared ?? buckets.map(\.shared).reduce(0, +),
                                                    known: history != nil && complete),
                    status: .shared)
                GlassLegendCell(MenuWords.kept, value: String(shown?.kept ?? buckets.map(\.kept).reduce(0, +)), status: .kept)
            }
            GlassBarGraph(buckets.map { TracesGraphFooter.bar($0, words: words) }, scaleFloor: 5, hovered: $hovered)
                .frame(height: EdgeRailGraph.height)
        }
    }
}

enum EdgeRailGraph {
    /// A peek's graph height: the bars and their day labels, which draw
    /// below the bars, so the frame holds both.
    static let height: CGFloat = 110
    /// The Private AI peek's map height.
    static let mapHeight: CGFloat = 190
}

/// Where a peek's Settings button opens Settings: Private AI's own section
/// from its peek (owner, 2026-10-22), General from Traces', and Insights
/// from Insights'.
enum EdgeRailSettings {
    static func section(_ peek: EdgeRailPeek) -> SettingsSection {
        switch peek {
        case .privateAI: .privateAI
        case .traces, .chat: .general
        case .insights: .insights
        }
    }
}

/// The Traces peek's folder list's height: a row's height, and the list's
/// tallest, seven rows; more scroll.
enum EdgeRailFolderListHeights {
    static let rowPitch: CGFloat = GlassTokens.Size.listRow + 2
    static let maxHeight: CGFloat = 7 * rowPitch

    /// The list's height for `count` rows: all of them up to seven.
    static func height(rows count: Int) -> CGFloat {
        min(CGFloat(count) * rowPitch, maxHeight)
    }

    /// How many rows the list draws: every folder, and the sessions of the
    /// open ones.
    static func rows(_ folders: [TracesTree.FolderNode], expanded: Set<String>) -> Int {
        folders.reduce(0) { $0 + 1 + (expanded.contains($1.id) ? $1.sessions.count : 0) }
    }
}

/// The Private AI peek's map (owner, 2026-10-22): the window's Private AI
/// map (`PrivateAIFlowMap`), small, on a card.
private struct EdgeRailPrivateAIMap: View {
    let data: EdgeRailData
    let label: String
    @EnvironmentObject private var model: AppModel

    var body: some View {
        GeometryReader { proxy in
            PrivateAIFlowMap(
                traces: data.traces, inference: data.inference, label: label,
                sentence: { MonitorWindowView.rowSentence($0, copy: model.privateInferenceCopy, calls: model.harnessCalls) },
                space: FlowMapScene.space(for: proxy.size))
        }
        .frame(height: EdgeRailGraph.mapHeight)
        .glassTier(.card)
    }
}

/// The Traces peek's watched directories (owner, 2026-10-22): every one
/// the tree draws, as its rows draw them, in a list that scrolls, each with
/// its disclosure chevron opening its sessions under it, its Submit split
/// button and its "..." menu, which float over what is below as the tree's
/// do. Submit sends the folder at once, as the tree's does. A session's
/// Review, Submit all as, and a rule change that asks first open the
/// Traces tab, where their reviews and dialogs are: the rail holds none.
struct EdgeRailFolderList: View {
    let store: TracesStore
    let open: (MonitorDestination) -> Void
    /// Told whether a row's menu is open.
    var menuShown: (Bool) -> Void = { _ in }
    @State private var rowMenu: TracesTreeView.RowMenu?
    /// The folders open to show their sessions; none at first.
    @State private var expanded: Set<String> = []

    /// Flat children let the lazy stack defer individual sessions, even
    /// when a folder contains most of the queue.
    static func drawnRows(_ folders: [TracesTree.FolderNode], expanded: Set<String>) -> [TracesTreeView.DrawnRow] {
        folders.flatMap { folder in
            [.folder(folder)] + (expanded.contains(folder.id)
                ? folder.sessions.map { .session($0, off: folder.mode == .ignore) } : [])
        }
    }

    var body: some View {
        let folders = store.tree.folders.filter { $0.mode != .ignore }
        if let words = store.words, !folders.isEmpty {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                Text(words.tree.treeTitle)
                    .glassType(GlassTokens.TypeScale.bodyStrong)
                    .foregroundStyle(GlassColor.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.bottom, GlassTokens.Space.s2)
                ScrollView {
                    LazyVStack(spacing: GlassTokens.Space.s1) {
                        ForEach(Self.drawnRows(folders, expanded: expanded)) { drawn in
                            switch drawn {
                            case .folder(let folder): row(folder, words: words)
                            case .session(let entry, let off): sessionRow(entry, off: off, words: words)
                            }
                        }
                    }
                    .environment(\.glassTreeRoot, .folder)
                }
                .scrollIndicators(.automatic)
                .frame(height: EdgeRailFolderListHeights.height(rows: EdgeRailFolderListHeights.rows(folders, expanded: expanded)))
                // Over the list, not inside it, so a menu at its last row is
                // not cut off at the list's foot.
                .overlayPreferenceValue(TracesMenuAnchors.self, alignment: .topLeading) { anchors in
                    GeometryReader { space in menus(anchors, in: space, words: words) }
                }
                .onChange(of: rowMenu != nil) { _, shown in menuShown(shown) }
                .onDisappear { menuShown(false) }
            }
        }
    }

    /// A folder row as the tree's: its Submit, as the split button while
    /// the core's outcome words are read, and its "..." menu when it has a
    /// rule to change or can be ignored.
    @ViewBuilder
    private func row(_ folder: TracesTree.FolderNode, words: MonitorTracesCopy) -> some View {
        #if DEBUG
        let _ = OtherCollectionRowBodies.record("railFolders", folder.id)
        #endif
        let offer = store.groupOffer(folder)
        let submits = offer.offersContribute && store.mayContributeFolder(folder)
        let busy = store.submittingFolder == folder.id
        let switchable = folder.mode != nil && folder.offerableModes.contains(.ignore)
        let menu = (folder.mode != nil && !folder.offerableModes.isEmpty) || (switchable && folder.mode != .ignore)
        let outcome = store.disclosure?.outcome
        let split = submits && outcome != nil
        let title = busy ? words.tree.submitting : TracesTreeView.submitTitle(offer.count, words: words)
        let writing = store.writing.contains(folder.id)
        let submitTip = submits ? TracesTreeView.submitHelp(offer.withheldLine, words: words) : ""
        let floats = rowMenu == .folder(folder.id) || rowMenu == .submit(folder.id)
        GlassListRow(
            depth: .folder, tile: .folder, title: folder.label,
            sub: TracesTreeView.folderSub(folder, words: words, modeLabels: store.disclosure?.folderModeLabels ?? [:]),
            off: folder.mode == .ignore,
            expanded: folder.sessions.isEmpty ? nil : expanded.contains(folder.id),
            submitTitle: submits && !split ? title : nil,
            submitHelp: submitTip,
            accessory: split ? AnyView(
                GlassSplitButton(title, menuLabel: outcome?.submitAllAs ?? "", menuOpen: rowMenu == .submit(folder.id),
                                 onMenu: { rowMenu = TracesTreeView.toggled(.submit(folder.id), current: rowMenu) }) {
                    submit(folder)
                }
                .actionHelp(submitTip)
                .disabled(busy)) : nil,
            expandLabel: folder.label,
            menuLabel: menu ? words.tree.folderMenu : "",
            menuOpen: rowMenu == .folder(folder.id),
            onToggleExpand: { toggle(folder.id) },
            onSelect: { open(.traces(entryId: nil)) },
            onSubmit: submits && !busy ? { submit(folder) } : nil,
            onMenu: menu ? { rowMenu = TracesTreeView.toggled(.folder(folder.id), current: rowMenu) } : nil)
            // Its own height: the list's spare room is not the rows'.
            .fixedSize(horizontal: false, vertical: true)
            .disabled(writing)
            .opacity(writing ? TracesRowBusy.opacity : 1)
            .anchorPreference(key: TracesMenuAnchors.self, value: .bounds) {
                floats ? [TracesTreeView.rowID(.folder(projectID: folder.id)): $0] : [:]
            }
    }

    /// A session under its open folder, as the tree's row draws it: its
    /// tool, when, its state, and Submit, which sends it at once as the
    /// tree's does (owner, 2026-10-22). The row itself opens it in the
    /// Traces tab, where its review is. No "..." menu: Dismiss asks first,
    /// and the rail holds no dialog.
    private func sessionRow(_ entry: DaemonData.QueueEntry, off: Bool, words: MonitorTracesCopy) -> some View {
        #if DEBUG
        OtherCollectionRowBodies.record("railSessions", entry.entryId)
        #endif
        let lines = store.lines(entry)
        return GlassListRow(
            depth: .session, tile: TracesTreeView.sessionTile(entry), title: TracesTreeView.when(entry),
            sub: TracesTreeView.sub(entry, held: words.held, ineligible: lines.ineligible,
                                    attestation: lines.attestation, words: words),
            flag: TracesTreeView.flag(entry, ineligible: lines.ineligible != nil, attestation: lines.tone),
            off: off,
            submitTitle: words.tree.submit,
            // On the pill, which sends it; the row's click opens it.
            submitHelp: words.tree.submitTraceTip,
            onSelect: { open(.traces(entryId: entry.entryId)) },
            onSubmit: store.maySubmitSession(entry, folderIgnored: off)
                ? { Task { await store.submitSession(entry, folderIgnored: off) } } : nil)
            .fixedSize(horizontal: false, vertical: true)
            .disabled(store.acting.contains(entry.entryId))
            .opacity(store.acting.contains(entry.entryId) ? TracesRowBusy.opacity : 1)
    }

    /// Opens a folder to show its sessions, or closes it, at once: nothing
    /// in the rail's view animates a change of its size (#1517).
    private func toggle(_ id: String) {
        expanded.formSymmetricDifference([id])
    }

    /// The open menu, at its row: the folder's rule and Ignore, or Submit
    /// all as.
    @ViewBuilder
    private func menus(_ anchors: [String: Anchor<CGRect>], in space: GeometryProxy, words: MonitorTracesCopy) -> some View {
        if let menu = rowMenu, let id = TracesTreeView.folderID(of: menu),
           let anchor = anchors[TracesTreeView.rowID(.folder(projectID: id))],
           let folder = store.tree.folders.first(where: { $0.id == id }) {
            let rect = space[anchor]
            let ignorable = folder.mode != nil && folder.offerableModes.contains(.ignore) && folder.mode != .ignore
            Group {
                if menu == .folder(id) {
                    TracesFolderMenu(
                        folder: folder, ruleTitle: words.inspector.contributionRule,
                        ignoreLabel: ignorable ? words.tree.ignoreFolder : nil,
                        onRule: { mode in
                            rowMenu = nil
                            change(folder, mode)
                        },
                        onIgnore: {
                            rowMenu = nil
                            change(folder, .ignore)
                        },
                        onDismiss: { rowMenu = nil })
                } else if let outcome = store.disclosure?.outcome {
                    TracesSubmitMenu(
                        label: outcome.submitAllAs, tip: outcome.submitAllAsTooltip,
                        onPick: {
                            rowMenu = nil
                            open(.traces(entryId: nil))
                        },
                        onDismiss: { rowMenu = nil })
                        .offset(TracesSubmitMenu.offset)
                }
            }
            .frame(width: rect.width, height: rect.height, alignment: .topTrailing)
            .offset(x: rect.minX, y: rect.minY)
        }
    }

    /// A rule change: made here when it needs no confirmation, as the
    /// tree's is; one that asks first opens the Traces tab.
    private func change(_ folder: TracesTree.FolderNode, _ mode: ProjectMode) {
        switch TracesTreeView.modeChange(folder, mode) {
        case .noop, .unavailable: return
        case .apply: Task { await store.setFolderMode(folder, mode, promised: folder.sessions.count) }
        case .confirm: open(.traces(entryId: nil))
        }
    }

    private func submit(_ folder: TracesTree.FolderNode) {
        Task { await store.contributeFolder(folder, verdict: nil) }
    }
}

/// The Edge Rail's subscription usage peek: remaining quota for Claude,
/// Codex, and Gemini logins with reset times, pace, and per-login Refresh.
struct EdgeRailUsagePeek: View {
    let subscriptions: SubscriptionUsageModel?
    private static let copy = TCInsights.copy() ?? [:]

    private func text(_ key: String) -> String { Self.copy[key] ?? "" }

    var body: some View {
        GlassPeriodicTimeline(from: .now, by: 60) { date in
            let logins = InsightsLimitsRows.rows(
                subscriptions?.supportedProviders ?? [], now: date, copy: Self.copy)
            if !logins.isEmpty {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                    if let failure = subscriptions?.failureKey {
                        Text(text(failure)).insightsError()
                    }
                    ScrollView(.vertical) {
                        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                            ForEach(logins) { row in
                                EdgeRailSubscriptionCard(
                                    row: row,
                                    subscriptions: subscriptions,
                                    copy: Self.copy
                                )
                            }
                        }
                    }
                    .frame(maxHeight: 540)
                }
            } else {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                    Text(subscriptions?.failureKey.map(text) ?? text("analytics_subscriptions_empty"))
                        .insightsCaption()
                }
                .padding(GlassTokens.Space.s5)
                .frame(maxWidth: .infinity, alignment: .leading)
                .glassTier(.card)
            }
        }
    }
}

private struct EdgeRailSubscriptionCard: View {
    let row: InsightsLimitsRows.Row
    let subscriptions: SubscriptionUsageModel?
    let copy: [String: String]

    private func text(_ key: String) -> String { copy[key] ?? "" }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            HStack(alignment: .firstTextBaseline, spacing: GlassTokens.Space.s2) {
                Text(row.account)
                    .glassType(GlassTokens.TypeScale.label.weight(.semibold))
                    .foregroundStyle(GlassColor.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: GlassTokens.Space.s2)
                refreshButton
            }
            if let headline = row.headline {
                Text(headline)
                    .glassType(GlassTokens.TypeScale.caption.weight(.semibold))
                    .foregroundStyle(row.paceWarns ? GlassStatus.outside.textColor : GlassColor.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let session = row.session {
                InsightsUsageRow(label: text("analytics_limits_session_left"), value: session)
                if row.sessionPermille != nil {
                    EdgeRailUsageBar(remainingPermille: row.sessionPermille, warns: row.paceWarns)
                }
            }
            if let reset = row.sessionReset {
                InsightsUsageRow(label: text("analytics_usage_session_resets"), value: reset)
            }
            if let weekly = row.weekly {
                InsightsUsageRow(label: text("analytics_limits_weekly_left"), value: weekly)
                if row.weeklyPermille != nil {
                    EdgeRailUsageBar(remainingPermille: row.weeklyPermille, warns: row.paceWarns)
                }
            }
            if let reset = row.weeklyReset {
                InsightsUsageRow(label: text("analytics_usage_weekly_resets"), value: reset)
            }
            ForEach(row.modelWindows) { modelWindow in
                InsightsUsageRow(label: modelWindow.label, value: modelWindow.remaining)
                if modelWindow.remainingPermille != nil {
                    EdgeRailUsageBar(
                        remainingPermille: modelWindow.remainingPermille,
                        warns: (modelWindow.remainingPermille ?? 1_000) <= 200
                    )
                }
                if let reset = modelWindow.reset {
                    Text(InsightsOverviewWords.fill(text("analytics_limits_resets_in"), ["time": reset]))
                        .insightsCaption()
                }
            }
            if let banked = row.banked {
                InsightsUsageRow(label: text("analytics_subscriptions_banked"), value: banked)
            }
            if !row.measured {
                Text(row.state ?? text("analytics_limits_refresh_to_see"))
                    .insightsCaption()
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let freshness = row.freshness {
                Text(freshness)
                    .insightsCaption()
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(GlassTokens.Space.s5)
        .frame(maxWidth: .infinity, alignment: .leading)
        .glassTier(.card)
    }

    private var refreshButton: some View {
        let name = text("analytics_subscriptions_provider_" + row.provider)
        let accessibility = InsightsOverviewWords.fill(
            text("analytics_subscriptions_refresh_login_accessibility"),
            ["harness": name, "login": row.loginLabel])
        return GlassRefreshButton(
            accessibility,
            title: SettingsLegacyWords.refresh,
            small: true,
            isRefreshing: subscriptions?.isRefreshing(provider: row.provider, login: row.loginId) ?? false
        ) {
            subscriptions?.refresh(provider: row.provider, login: row.loginId)
        }
        .disabled(!(subscriptions?.canRefresh(provider: row.provider, login: row.loginId) ?? false))
    }
}

private struct EdgeRailUsageBar: View {
    let remainingPermille: Int?
    var warns: Bool = false

    var body: some View {
        let fraction = remainingPermille.map { CGFloat(max(0, min(1_000, $0))) / 1_000 } ?? 0
        GeometryReader { proxy in
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(GlassColor.ink(0.1))
                if remainingPermille != nil {
                    Capsule()
                        .fill(warns ? GlassStatus.outside.textColor : GlassTokens.Color.chartSeries1.color)
                        .frame(width: max(fraction > 0 ? 3 : 0, proxy.size.width * fraction))
                }
            }
        }
        .frame(height: 3)
        .accessibilityHidden(true)
    }
}
