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

    private var accountTitleText: String {
        if let login = model.status.accountLogin, !login.isEmpty {
            return login
        }
        if let destination = model.privateInferenceCopy?.destination, !destination.isEmpty {
            return destination
        }
        return ChatWords.unknownValue
    }

    var body: some View {
        GlassPane(padding: GlassTokens.Space.s5) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                headerRow
                newChatButton
                searchField
                threadList
                monitorLauncherCard
                GlassHairline(GlassTokens.Color.rule.color)
                accountFooter
            }
            .padding(.top, max(0, GlassTokens.Space.windowControlsInset - GlassTokens.Space.s5))
        }
        .frame(width: GlassTokens.Size.chatSidebarWidth)
    }

    // MARK: Header & search

    private var headerRow: some View {
        HStack(spacing: GlassTokens.Space.s3) {
            GlassNearWordmark()
                .frame(height: Self.wordmarkHeight)
            Spacer(minLength: GlassTokens.Space.s2)
            GlassRoundButton(
                ChatWords.collapseSidebarAccessibility,
                systemImage: "sidebar.left",
                small: true,
                action: onCollapse)
        }
    }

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

    // MARK: Pinned Gateway Monitor launcher card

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
