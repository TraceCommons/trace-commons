import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Collapsible 256pt left sidebar of the Chat window:
/// wordmark + collapse control, New chat, live Search chats, grouped local
/// thread list, pinned Gateway Monitor launcher card, and Account footer.
struct ChatSidebarView: View {
    @EnvironmentObject private var model: AppModel
    @Bindable var store: ChatStore
    let isCoreLoading: Bool
    let onCollapse: () -> Void
    let onSelectThread: (String) -> Void
    let onNewChat: () -> Void
    let onRequestRename: (DaemonData.ChatThreadSummary) -> Void
    let onRequestDelete: (DaemonData.ChatThreadSummary) -> Void
    let onOpenMonitor: (MonitorDestination) -> Void
    let onOpenSettings: () -> Void
    var onOpenApps: (() -> Void)? = nil

    private static let wordmarkHeight: CGFloat = 16

    private static let monitorTabColumns = [
        GridItem(.flexible(), spacing: GlassTokens.Space.s2),
        GridItem(.flexible(), spacing: GlassTokens.Space.s2),
    ]

    private var needsNearAiSignIn: Bool {
        NearAiSignInOffer.balanceOffers(
            state: model.balanceStatus.state,
            renewalFailure: model.accountRenewalFailure,
            failed: model.nearAiSignInFailed)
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
        if AppRole.current == .chat {
            // Ron, 2026-12-08: in the Chat app the sidebar is one piece with
            // the chat pane. It has no pane of its own: it sits on the
            // window's darker backing (`ChatWindowBacking`), which the chat
            // pane is set into.
            sidebarColumn
                .padding(GlassTokens.Space.s5)
                .frame(width: GlassTokens.Size.chatSidebarWidth)
                .frame(maxHeight: .infinity, alignment: .topLeading)
        } else {
            GlassPane(padding: GlassTokens.Space.s5) {
                sidebarColumn
            }
            .frame(width: GlassTokens.Size.chatSidebarWidth)
        }
    }

    private var sidebarColumn: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            chatHeader
            if AppRole.current == .chat {
                // The Chat app (fork; Ron, 2026-12-08): search leads its
                // row with a round New chat button after it, and no rule
                // stands over the footer.
                HStack(spacing: GlassTokens.Space.s3) {
                    searchField
                    GlassRoundButton(
                        ChatWords.newChatAccessibility,
                        systemImage: "plus",
                        action: onNewChat)
                }
                threadList
                accountFooter
            } else {
                newChatButton
                searchField
                threadList
                if let onOpenApps {
                    miniAppsLauncherCard(onOpenApps: onOpenApps)
                } else {
                    monitorLauncherCard
                }
                GlassHairline(GlassTokens.Color.rule.color)
                accountFooter
            }
        }
    }

    /// Sidebar header shared by Gateway Chat and the Chat app (both draw under
    /// the hidden title bar): the collapse button sits level with the traffic
    /// lights, then the wordmark clear below them.
    private var chatHeader: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s9) {
            HStack {
                Spacer(minLength: 0)
                GlassRoundButton(
                    ChatWords.collapseSidebarAccessibility,
                    systemImage: "sidebar.left",
                    small: true,
                    action: onCollapse)
            }
            .padding(.top, GlassTokens.Space.s1)
            // On the same edge as the section headings and chat titles
            // below it (Ron, 2026-12-08).
            GlassNearWordmark()
                .frame(height: Self.wordmarkHeight)
                .padding(.leading, GlassTokens.Space.s3)
        }
    }

    // MARK: Header & search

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
                                    isSelected: store.activeThread?.id == thread.id,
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

    // MARK: Pinned App Launcher / Gateway Monitor card

    private func miniAppsLauncherCard(onOpenApps: @escaping () -> Void) -> some View {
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

    private var monitorLauncherCard: some View {
        GlassCard(quiet: true) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                HStack(spacing: GlassTokens.Space.s2) {
                    Text(ChatWords.monitorLauncherTitle)
                        .glassType(GlassTokens.TypeScale.eyebrow)
                        .foregroundStyle(GlassColor.textTertiary)
                        .lineLimit(1)
                    Spacer(minLength: GlassTokens.Space.s2)
                    monitorStatusBadge
                }

                PrivateAIStatusLabel {
                    onOpenMonitor(.inference)
                }

                LazyVGrid(columns: Self.monitorTabColumns, spacing: GlassTokens.Space.s2) {
                    monitorTabPill(
                        title: MonitorWindowView.Tab.home.title,
                        destination: .home(.overview),
                        disabled: model.requiresOnboarding)
                    monitorTabPill(
                        title: MonitorWindowView.Tab.inference.title,
                        destination: .inference,
                        disabled: false)
                    monitorTabPill(
                        title: MonitorWindowView.Tab.traces.title,
                        destination: .traces(entryId: nil),
                        disabled: model.requiresOnboarding)
                    monitorTabPill(
                        title: MonitorWindowView.Tab.insights.title,
                        destination: .insights,
                        disabled: model.requiresOnboarding)
                }
            }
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

    private func monitorTabPill(title: String, destination: MonitorDestination, disabled: Bool) -> some View {
        Button {
            onOpenMonitor(destination)
        } label: {
            Text(title)
                .glassType(GlassTokens.TypeScale.caption.weight(.medium))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(GlassButtonStyle(.glass, size: .inline))
        .disabled(disabled)
    }

    // MARK: Account footer

    private var accountFooter: some View {
        HStack(spacing: GlassTokens.Space.s3) {
            if needsNearAiSignIn {
                NearAiSignInButton(
                    title: ChatWords.accountSignIn,
                    accessibilityName: model.managedText("sign_in_near_ai_accessibility"),
                    style: GlassButtonStyle(.glass, size: .inline)
                ) {
                    Task { await model.signInToNearAI() }
                }
                .disabled(model.credentialBusy || (model.nearAiSigningIn && !model.canRestartNearAiBrowserSignIn))
                Spacer(minLength: GlassTokens.Space.s2)
            } else if AppRole.current == .chat {
                // The Chat app shows the account as a round avatar (Ron,
                // 2026-12-08). `account_login` is the sign-in method tag
                // (e.g. "github"), not a display name, so pass nil for the
                // placeholder until a real display name is available.
                ChatAccountAvatar(name: nil)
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

                    Button(action: onDelete) {
                        Image(systemName: "trash")
                            .glassGlyph(10, weight: .medium)
                            .foregroundStyle(isSelected ? GlassTokens.Color.textOnSelected.color : GlassColor.textTertiary)
                    }
                    .buttonStyle(GlassPressStyle())
                    .accessibilityLabel(ChatWords.deleteChatLabel(title: thread.title))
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

/// The Chat app's window backing (Ron, 2026-12-08): the surface the sidebar
/// lies on and the chat pane is set into, so it shows as the sidebar and as
/// a narrow frame round the pane.
///
/// It is a pane, darkened with the well fill so it reads as recessed.
/// Everything the chat pane covers is cut away, and so is whatever lies
/// past the pane's trailing edge when another pane stands there: no glass
/// ever samples a second glass under it (never glass on glass).
struct ChatWindowBacking: View {
    /// From the window's leading edge to the chat pane's.
    let paneLeading: CGFloat
    /// The frame's width on the pane's other three sides.
    let inset: CGFloat
    /// From the chat pane's trailing edge to the window's when a pane
    /// stands beside it; nil when the chat pane is the last.
    let besidePane: CGFloat?

    var body: some View {
        GlassPane(padding: 0) {
            Rectangle().fill(GlassTokens.Color.wellFill.color)
        }
        .mask(
            AroundChatPaneMask(
                paneLeading: paneLeading, inset: inset, besidePane: besidePane ?? 0,
                radius: GlassTokens.Radius.pane))
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// The backing's own rect less the chat pane's rounded rect, and less the
/// room of a pane beside it.
private struct AroundChatPaneMask: Shape {
    var paneLeading: CGFloat
    let inset: CGFloat
    var besidePane: CGFloat
    let radius: CGFloat

    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(paneLeading, besidePane) }
        set {
            paneLeading = newValue.first
            besidePane = newValue.second
        }
    }

    func path(in rect: CGRect) -> Path {
        let trailing = besidePane > 0 ? besidePane : inset
        let paneRect = CGRect(
            x: rect.minX + paneLeading, y: rect.minY + inset,
            width: max(0, rect.width - paneLeading - trailing),
            height: max(0, rect.height - inset * 2))
        var cut = Path(roundedRect: paneRect, cornerRadius: radius, style: .continuous)
        if besidePane > 0 {
            // From the middle of the chat pane's trailing corners on.
            cut.addRect(CGRect(
                x: paneRect.maxX - radius, y: rect.minY,
                width: rect.maxX - paneRect.maxX + radius, height: rect.height))
        }
        return Path(rect).subtracting(cut)
    }
}

/// The account as a round avatar (Ron, 2026-12-08): up to two initials
/// taken from the account name, or a person placeholder when there is no
/// name. Its name is the account name; with none it says nothing.
struct ChatAccountAvatar: View {
    let name: String?

    var body: some View {
        let initials = Self.initials(of: name)
        ZStack {
            Circle().fill(GlassTokens.Color.tintNeutral.color)
            if let initials {
                Text(verbatim: initials)
                    .glassType(GlassTokens.TypeScale.label)
                    .foregroundStyle(GlassColor.textSecondary)
            } else {
                Image(systemName: "person.fill")
                    .glassGlyph(12, weight: .regular)
                    .foregroundStyle(GlassColor.textSecondary)
            }
        }
        .frame(width: GlassTokens.Size.controlLarge, height: GlassTokens.Size.controlLarge)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: name ?? ""))
        .accessibilityHidden(initials == nil)
    }

    /// The first letters of the name's first two words. An email keeps
    /// only what comes before its @, and a NEAR account drops its `.near`.
    static func initials(of name: String?) -> String? {
        guard var base = name?.trimmingCharacters(in: .whitespacesAndNewlines), !base.isEmpty else {
            return nil
        }
        if let at = base.firstIndex(of: "@") { base = String(base[..<at]) }
        if base.lowercased().hasSuffix(".near") { base = String(base.dropLast(5)) }
        let words = base.split(whereSeparator: { " ._-".contains($0) })
        let letters = words.prefix(2).compactMap { $0.first(where: \.isLetter) }
        return letters.isEmpty ? nil : String(letters).uppercased()
    }
}
