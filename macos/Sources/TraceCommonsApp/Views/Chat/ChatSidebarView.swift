import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Collapsible left sidebar of the Chat window, 256pt wide unless the Chat
/// app's divider has been dragged:
/// wordmark + collapse control, New chat, live Search chats, grouped local
/// thread list, pinned Gateway Monitor launcher card, and Account footer.
struct ChatSidebarView: View {
    @EnvironmentObject private var model: AppModel
    @Bindable var store: ChatStore
    let width: CGFloat
    let isCoreLoading: Bool
    let onSelectThread: (String) -> Void
    let onNewChat: () -> Void
    let onRequestRename: (DaemonData.ChatThreadSummary) -> Void
    let onRequestDelete: (DaemonData.ChatThreadSummary) -> Void
    let onOpenMonitor: (MonitorDestination) -> Void
    let onOpenSettings: () -> Void
    let onOpenApps: () -> Void
    /// Whether the chat pane shows Explore, whose row is then selected and
    /// no chat's is (Ron, 2026-12-14).
    var showsExplore = false
    /// The Chat app's Explore row, above Settings.
    var onOpenExplore: () -> Void = {}

    private static let wordmarkHeight: CGFloat = 16

    private var needsNearAiSignIn: Bool {
        store.needsSignIn(credential: model.credentialStatus)
    }

    private var accountBalanceText: String {
        guard !isCoreLoading, let copy = model.privateInferenceCopy else {
            return ChatWords.unknownValue
        }
        return HomeFormat.balance(model.balanceStatus, copy: copy, calls: model.balanceCalls).value
    }

    /// The footer's title line (owner, 2026-12-07): always the core's "NEAR AI
    /// balance" word, never the sign-in method tag. The unknown value shows
    /// only when the table has not decoded.
    private var accountTitleText: String { ChatWords.accountFooterTitle }

    var body: some View {
        // The sidebar has no pane of its own: it lies on the window's
        // backing, which the chat pane is set into (Ron, 2026-12-08; in the
        // Gateway's chat too, 2026-12-09).
        sidebarColumn
            .padding(GlassTokens.Space.s5)
            .frame(width: width)
            .frame(maxHeight: .infinity, alignment: .topLeading)
    }

    private var sidebarColumn: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            if AppRole.current == .chat {
                // The Chat app (Ron, 2026-12-08): search leads its
                // row with a round New chat button after it, and no rule
                // stands over the footer.
                chatHeader
                HStack(spacing: GlassTokens.Space.s3) {
                    searchField
                    GlassRoundButton(
                        ChatWords.newChatAccessibility,
                        icon: .newChat,
                        action: onNewChat)
                }
                threadList
                settingsFooter
            } else {
                underBar(GlassNearWordmark().frame(height: Self.wordmarkHeight))
                newChatButton
                searchField
                threadList
                miniAppsLauncherCard
                GlassHairline(GlassTokens.Color.rule.color)
                accountFooter
            }
        }
    }

    /// The Chat app's header: the wordmark and the app's name.
    private var chatHeader: some View {
        underBar(SuiteAppTitle(name: AppsManagerWords.chatName))
    }

    /// The sidebar's header, under the window's bar (`ChatWindowBar`), which
    /// holds the sidebar button.
    private func underBar(_ header: some View) -> some View {
        header
            // On the same edge as the section headings and chat titles
            // below it (Ron, 2026-12-08).
            .padding(.leading, GlassTokens.Space.s3)
            .padding(.top, GlassFramedWindow.barHeight + GlassTokens.Space.s4 - GlassTokens.Space.s5)
    }

    // MARK: Search

    private var newChatButton: some View {
        Button(action: onNewChat) {
            HStack(spacing: GlassTokens.Space.s2) {
                Image(systemName: "plus")
                    .glassGlyph(11, weight: .semibold)
                    .accessibilityHidden(true)
                Text(ChatWords.newChat)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity)
        }
        .buttonStyle(GlassButtonStyle(.glass, size: .inline))
        .accessibilityLabel(ChatWords.newChatAccessibility)
    }

    private var searchField: some View {
        GlassTextField(
            ChatWords.searchAccessibility,
            text: $store.searchQuery,
            prompt: ChatWords.searchPlaceholder,
            showsLabel: false)
    }

    // MARK: Grouped local threads

    private var threadList: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                if isCoreLoading || (store.phase == .loading && store.threads.isEmpty) {
                    HStack {
                        Spacer(minLength: 0)
                        SettingsAwaiting()
                        Spacer(minLength: 0)
                    }
                    .padding(.vertical, GlassTokens.Space.s8)
                } else if store.groupedThreads.isEmpty {
                    let hasQuery = !store.searchQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    if hasQuery {
                        Text(ChatWords.noMatchingChats)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .padding(.horizontal, GlassTokens.Space.s3)
                            .padding(.vertical, GlassTokens.Space.s4)
                    } else if store.phase == .loaded {
                        Text(ChatWords.noChatsYet)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .padding(.horizontal, GlassTokens.Space.s3)
                            .padding(.vertical, GlassTokens.Space.s4)
                    }
                } else {
                    ForEach(store.groupedThreads) { section in
                        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                            Text(ChatWords.groupHeading(for: section.bucket))
                                .glassType(GlassTokens.TypeScale.eyebrow)
                                .foregroundStyle(GlassColor.textTertiary)
                                .padding(.horizontal, GlassTokens.Space.s3)

                            ForEach(section.threads) { thread in
                                ChatThreadRow(
                                    thread: thread,
                                    isSelected: store.activeThread?.id == thread.id && !showsExplore,
                                    onSelect: { onSelectThread(thread.id) },
                                    onTogglePin: { Task { await store.togglePin(thread) } },
                                    onRename: { onRequestRename(thread) },
                                    onDelete: { onRequestDelete(thread) })
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollIndicators(.never)
        .frame(maxHeight: .infinity)
    }

    // MARK: Pinned App Launcher card

    private var miniAppsLauncherCard: some View {
        GlassCard(quiet: true) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                HStack(spacing: GlassTokens.Space.s2) {
                    Text(AppsManagerWords.shortName)
                        .glassType(GlassTokens.TypeScale.eyebrow)
                        .foregroundStyle(GlassColor.textTertiary)
                        .lineLimit(1)
                    Spacer(minLength: GlassTokens.Space.s2)
                    Button(action: onOpenApps) {
                        HStack(spacing: GlassTokens.Space.s1) {
                            Text(AppsManagerWords.actionOpen)
                                .glassType(GlassTokens.TypeScale.caption.weight(.medium))
                                .lineLimit(1)
                            Image(systemName: "arrow.up.right")
                                .glassGlyph(9, weight: .semibold)
                                .accessibilityHidden(true)
                        }
                        .foregroundStyle(GlassColor.textSecondary)
                    }
                    .buttonStyle(GlassPressStyle())
                    .accessibilityLabel(AppsManagerWords.open)
                }

                VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                    MiniLauncherAppRow(
                        systemImage: "point.3.connected.trianglepath.dotted",
                        title: AppsManagerWords.gatewayName,
                        accessibilityLabel: "\(AppsManagerWords.actionOpen) \(AppsManagerWords.gatewayName)",
                        helpText: MenuPanelStatus.privateAISentence(model),
                        action: {
                            onOpenMonitor(model.requiresOnboarding ? .inference : .home(.overview))
                        },
                        trailing: {
                            HStack(spacing: GlassTokens.Space.s2) {
                                GlassStatusDot(
                                    MenuPanelStatus.privateAIDot(MenuPanelStatus.privateAI(model)),
                                    size: 6)
                                monitorStatusBadge
                            }
                        })

                    ForEach(AppsManagerEntry.partners.filter { $0.action != nil }) { entry in
                        if let url = partnerURL(entry.action) {
                            MiniLauncherAppRow(
                                systemImage: entry.systemImage,
                                title: entry.name,
                                accessibilityLabel: "\(AppsManagerWords.actionOpen) \(entry.name)",
                                helpText: entry.line,
                                action: { NSWorkspace.shared.open(url) },
                                trailing: {
                                    Image(systemName: "arrow.up.right")
                                        .glassGlyph(9, weight: .medium)
                                        .foregroundStyle(GlassColor.textTertiary)
                                        .accessibilityHidden(true)
                                })
                        }
                    }
                }
            }
        }
    }

    private func partnerURL(_ action: AppsManagerEntry.Action?) -> URL? {
        switch action {
        case .open(let url), .install(let url):
            return url
        case nil:
            return nil
        }
    }

    @ViewBuilder
    private var monitorStatusBadge: some View {
        if isCoreLoading {
            GlassBadge(count: nil, subtle: true)
        } else if model.status.paused {
            GlassTag(ChatWords.monitorPaused, tone: .ask)
        } else if let count = model.decisionsOwed, count > 0 {
            GlassBadge(count: count, label: ChatWords.waitingBadge(count: count))
        } else if model.decisionsOwed == nil {
            GlassBadge(count: nil, subtle: true)
        }
    }

    // MARK: Footer

    private var signInButton: some View {
        NearAiSignInButton(
            title: ChatWords.accountSignIn,
            accessibilityName: model.managedText("sign_in_near_ai_accessibility"),
            style: GlassButtonStyle(.glass, size: .inline)
        ) {
            Task { await model.signInToNearAI() }
        }
        .disabled(model.credentialBusy || (model.nearAiSigningIn && !model.canRestartNearAiBrowserSignIn))
    }

    /// The Chat app's footer (Ron, 2026-12-09): Settings in the corner, with
    /// its name. The account is in Settings; only a sign-in the chat waits
    /// for is offered here. Explore is the row above it (Ron, 2026-12-14):
    /// the Apps Manager's list, shown in the chat pane.
    private var settingsFooter: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            ChatSidebarRow(
                title: AppsManagerWords.explore, isSelected: showsExplore, action: onOpenExplore
            ) {
                Image(systemName: ExploreIcon.systemImage)
                    .glassGlyph(13, weight: .regular)
                    .frame(width: GlassTokens.Size.glyph, height: GlassTokens.Size.glyph)
            }
            HStack(spacing: GlassTokens.Space.s3) {
                ChatSidebarRow(title: MonitorWords.table?.settingsTitle ?? "", action: onOpenSettings) {
                    GlassGlyphView(.gear)
                }
                if needsNearAiSignIn { signInButton }
            }
        }
    }

    private var accountFooter: some View {
        HStack(spacing: GlassTokens.Space.s3) {
            if needsNearAiSignIn {
                signInButton
                Spacer(minLength: GlassTokens.Space.s2)
            } else {
                VStack(alignment: .leading, spacing: 1) {
                    Text(verbatim: accountTitleText)
                        .glassType(GlassTokens.TypeScale.label.weight(.semibold))
                        .foregroundStyle(GlassColor.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                    Text(verbatim: accountBalanceText)
                        .glassType(GlassTokens.TypeScale.caption)
                        .monospacedDigit()
                        .foregroundStyle(GlassColor.textSecondary)
                        .lineLimit(1)
                }
                Spacer(minLength: GlassTokens.Space.s2)
            }

            GlassRoundButton(
                ChatWords.accountSettingsAccessibility,
                icon: .glyph(.gear),
                small: true,
                action: onOpenSettings)
        }
    }
}

/// A row of the sidebar's foot, Explore or Settings: its icon and name,
/// with the chats' inset and hover, and a chat's selection while its place
/// is shown.
private struct ChatSidebarRow<Icon: View>: View {
    let title: String
    var isSelected = false
    let action: () -> Void
    @ViewBuilder let icon: () -> Icon

    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: GlassTokens.Space.s4) {
                icon()
                    .accessibilityHidden(true)
                Text(title)
                    .glassType(GlassTokens.TypeScale.label.weight(isSelected ? .semibold : .regular))
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textPrimary)
            .padding(.horizontal, GlassTokens.Space.s3)
            .frame(height: GlassTokens.Size.controlLarge)
            .background(
                RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                    .fill(
                        isSelected
                            ? GlassTokens.Color.controlSelected.color
                            : (hovering ? GlassTokens.Color.rowHover.color : Color.clear)))
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityAddTraits(isSelected ? .isSelected : [])
        .onHover { hovering = $0 }
    }
}

private struct ChatThreadRow: View {
    let thread: DaemonData.ChatThreadSummary
    let isSelected: Bool
    let onSelect: () -> Void
    let onTogglePin: () -> Void
    let onRename: () -> Void
    let onDelete: () -> Void

    @State private var hovering = false

    var body: some View {
        HStack(spacing: GlassTokens.Space.s1) {
            Button(action: onSelect) {
                HStack(spacing: GlassTokens.Space.s2) {
                    if thread.pinned {
                        Image(systemName: "pin.fill")
                            .glassGlyph(9, weight: .medium)
                            .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textTertiary)
                            .accessibilityHidden(true)
                    }
                    Text(verbatim: thread.title)
                        .glassType(GlassTokens.TypeScale.label.weight(isSelected ? .semibold : .regular))
                        .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(GlassPressStyle())
            .accessibilityAddTraits(isSelected ? .isSelected : [])

            if hovering {
                HStack(spacing: GlassTokens.Space.s1) {
                    Button(action: onTogglePin) {
                        Image(systemName: thread.pinned ? "pin.slash" : "pin")
                            .glassGlyph(10, weight: .medium)
                            .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textTertiary)
                    }
                    .buttonStyle(GlassPressStyle())
                    .accessibilityLabel(ChatWords.pinChatLabel(title: thread.title, pinned: thread.pinned))
                    .help(ChatWords.pinChatLabel(title: thread.title, pinned: thread.pinned))

                    Button(action: onDelete) {
                        Image(systemName: "trash")
                            .glassGlyph(10, weight: .medium)
                            .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textTertiary)
                    }
                    .buttonStyle(GlassPressStyle())
                    .accessibilityLabel(ChatWords.deleteChatLabel(title: thread.title))
                    .help(ChatWords.deleteChatLabel(title: thread.title))
                }
            } else {
                GlassStatusDot(ChatTierTone.dotStatus(tier: thread.tier), size: 6)
            }
        }
        .padding(.horizontal, GlassTokens.Space.s3)
        .padding(.vertical, GlassTokens.Space.s3)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                .fill(
                    isSelected
                        ? GlassTokens.Color.controlSelected.color
                        : (hovering ? GlassTokens.Color.rowHover.color : Color.clear))
        )
        .onHover { hovering = $0 }
        .contextMenu {
            Button(thread.pinned ? ChatWords.unpin : ChatWords.pin, action: onTogglePin)
                .accessibilityLabel(ChatWords.pinChatLabel(title: thread.title, pinned: thread.pinned))
            Button(ChatWords.rename, action: onRename)
                .accessibilityLabel(ChatWords.renameChatLabel(title: thread.title))
            Button(ChatWords.delete, role: .destructive, action: onDelete)
                .accessibilityLabel(ChatWords.deleteChatLabel(title: thread.title))
        }
    }
}

private struct MiniLauncherAppRow<Trailing: View>: View {
    let systemImage: String
    let title: String
    let accessibilityLabel: String
    let helpText: String?
    let action: () -> Void
    @ViewBuilder let trailing: () -> Trailing

    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: GlassTokens.Space.s2) {
                Image(systemName: systemImage)
                    .glassGlyph(11, weight: .medium)
                    .frame(width: 14)
                    .foregroundStyle(GlassColor.textSecondary)
                    .accessibilityHidden(true)
                Text(title)
                    .glassType(GlassTokens.TypeScale.label)
                    .foregroundStyle(GlassColor.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: GlassTokens.Space.s2)
                trailing()
            }
            .padding(.horizontal, GlassTokens.Space.s2)
            .padding(.vertical, GlassTokens.Space.s2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        .background(
            RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                .fill(hovering ? GlassTokens.Color.rowHover.color : Color.clear)
        )
        .onHover { hovering = $0 }
        .accessibilityLabel(accessibilityLabel)
        .helpIfAny(helpText ?? "")
    }
}

/// The chat window's panes, as its backing (`GlassWindowBacking`) is cut
/// round them: the chat pane, and the receipt's beside it. The sidebar has
/// no pane: it lies on the backing (Ron, 2026-12-08).
struct ChatPanesOutline: Shape {
    /// From the window's leading edge to the chat pane's.
    var paneLeading: CGFloat
    /// The receipt's room past the chat pane and its frame; 0 with none.
    var receiptRoom: CGFloat = 0
    /// From the window's top to the panes.
    var paneTop = GlassFramedWindow.barHeight

    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(paneLeading, receiptRoom) }
        set {
            paneLeading = newValue.first
            receiptRoom = newValue.second
        }
    }

    func path(in rect: CGRect) -> Path {
        let inset = GlassFramedWindow.inset
        func pane(x: CGFloat, width: CGFloat) -> Path {
            Path(
                roundedRect: CGRect(
                    x: x, y: rect.minY + paneTop, width: max(0, width),
                    height: max(0, rect.height - paneTop - inset)),
                cornerRadius: GlassTokens.Radius.pane, style: .continuous)
        }
        var panes = pane(x: rect.minX + paneLeading, width: rect.width - paneLeading - inset - receiptRoom)
        if receiptRoom > 0 {
            // At its full width from the start: the window's edge uncovers it.
            panes.addPath(pane(x: rect.maxX - receiptRoom, width: GlassTokens.Size.chatReceiptDrawerWidth))
        }
        return panes
    }
}
