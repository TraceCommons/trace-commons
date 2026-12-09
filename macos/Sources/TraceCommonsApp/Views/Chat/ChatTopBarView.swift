import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Top toolbar of the Chat main pane: sidebar expand (when collapsed), 3-tier
/// model picker, clickable TEE / Privacy proof pill, Temporary toggle,
/// and persistent Monitor launcher pill.
struct ChatTopBarView: View {
    let showsSidebar: Bool
    let catalog: DaemonData.ChatModelCatalog?
    let selectedModelId: String?
    let activeModelName: String
    let activeTier: String
    let latestReply: DaemonData.ChatMessage?
    let isTemporary: Bool
    let canToggleTemporary: Bool
    let isStreaming: Bool
    let isReceiptOpen: Bool
    let decisionsOwed: Int?
    let isCoreLoading: Bool
    let onExpandSidebar: () -> Void
    let onSelectModel: (String) -> Void
    let onOpenModelPicker: () -> Void
    let onInspectReceipt: () -> Void
    let onToggleTemporary: () -> Void
    let onOpenMonitor: () -> Void
    /// The open conversation's title, drawn in the Chat app's header.
    var threadTitle: String? = nil
    /// Whether `chat_proof_seal` is enabled.
    var showsProofSeal: Bool = false

    /// The Chat app says nothing under its top bar when Temporary is on:
    /// the toggle's own state and tooltip carry it (Ron, 2026-12-08).
    private var showsTemporaryHint: Bool { isTemporary && AppRole.current != .chat }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            HStack(spacing: GlassTokens.Space.s3) {
                if !showsSidebar {
                    Color.clear
                        .frame(width: GlassTokens.Space.windowControlsWidth, height: 1)
                        .accessibilityHidden(true)

                    GlassRoundButton(
                        ChatWords.expandSidebarAccessibility,
                        systemImage: "sidebar.left",
                        small: true,
                        action: onExpandSidebar)
                }

                if AppRole.current == .chat {
                    // The title shows only while the sidebar is hidden: the
                    // sidebar's selected row names the chat otherwise (Ron,
                    // 2026-12-08).
                    if !showsSidebar {
                    // The Chat app's header names the conversation; its
                    // model picker is in the composer (Private Chat
                    // reference).
                    // Smaller and not bold (Ron, 2026-12-08).
                    Text(verbatim: threadTitle ?? ChatWords.newChat)
                        .glassType(GlassTokens.TypeScale.title.weight(.regular))
                        .foregroundStyle(GlassColor.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        // In a pill, on the control fill of the round
                        // buttons around it (Ron, 2026-12-08).
                        .padding(.horizontal, GlassTokens.Space.s6)
                        .frame(minHeight: GlassTokens.Size.controlLarge)
                        .glassSurface(.control, radius: GlassTokens.Size.controlLarge / 2)
                        .accessibilityAddTraits(.isHeader)
                    }
                } else {
                    ChatModelPickerView(
                        catalog: catalog,
                        selectedModelId: selectedModelId,
                        activeDisplayName: activeModelName,
                        activeTier: activeTier,
                        isDisabled: isStreaming,
                        onSelect: onSelectModel,
                        onOpen: onOpenModelPicker)
                }

                Spacer(minLength: GlassTokens.Space.s4)

                if let latestReply, latestReply.status == .complete {
                    if showsProofSeal {
                        // The seal leads the proof pill; it opens the checks,
                        // and the receipt from there (fork; Ron, 2026-12-08).
                        ChatProofPill(
                            proof: ChatProof(message: latestReply),
                            modelId: latestReply.receiptSummary?.modelId ?? latestReply.modelId ?? "",
                            isReceiptOpen: isReceiptOpen,
                            onInspectReceipt: onInspectReceipt)
                    } else {
                        let receipt = latestReply.receiptSummary
                        let proof = receipt?.proofLabel ?? .unrecorded
                        let tier = receipt?.tier ?? latestReply.tier
                        let label = ChatTierTone.pillLabel(tier: tier, proof: proof)
                        Button(action: onInspectReceipt) {
                            GlassTag(label, tone: ChatTierTone.tagTone(tier: tier, proof: proof))
                        }
                        .buttonStyle(GlassPressStyle())
                        .accessibilityLabel(ChatWords.inspectReceiptLabel(
                            proof: label, model: receipt?.modelId ?? latestReply.modelId ?? ""))
                        .accessibilityAddTraits(isReceiptOpen ? .isSelected : [])
                    }
                }

                if AppRole.current == .chat {
                    // The Chat app's toggle is a dashed chat bubble (Ron,
                    // 2026-12-08); the words are its name and tooltip.
                    GlassRoundButton(
                        ChatWords.temporaryToggleAccessibility,
                        icon: .temporaryChat,
                        isOn: isTemporary,
                        help: ChatWords.temporaryHint,
                        action: onToggleTemporary)
                        .disabled(!canToggleTemporary)
                } else {
                Button(action: onToggleTemporary) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Image(systemName: isTemporary ? "eye.slash.fill" : "eye.slash")
                            .glassGlyph(11, weight: .medium)
                            .accessibilityHidden(true)
                        Text(ChatWords.temporaryToggle)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .inline, selected: isTemporary))
                .disabled(!canToggleTemporary)
                .accessibilityLabel(ChatWords.temporaryToggleAccessibility)
                .helpIfAny(ChatWords.temporaryHint)
                }

                // The Monitor pill is the Gateway's (fork).
                if AppRole.current != .chat {
                Button(action: onOpenMonitor) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Text(ChatWords.openMonitor)
                            .lineLimit(1)
                        if isCoreLoading {
                            GlassBadge(count: nil, subtle: true)
                        } else if let count = decisionsOwed, count > 0 {
                            GlassBadge(count: count)
                        } else if decisionsOwed == nil {
                            GlassBadge(count: nil, subtle: true)
                        }
                    }
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                .accessibilityLabel(ChatWords.openMonitorAccessibility)
                }
            }
            .padding(.horizontal, GlassTokens.Space.s6)
            .padding(.top, GlassTokens.Space.s4)
            .padding(.bottom, showsTemporaryHint ? GlassTokens.Space.s1 : GlassTokens.Space.s4)
            // The chat pane runs to the window's edges, so the top bar is
            // where the window is moved from.
            .windowDragArea()

            if showsTemporaryHint {
                Text(ChatWords.temporaryHint)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .padding(.horizontal, GlassTokens.Space.s6)
                    .padding(.bottom, GlassTokens.Space.s3)
            }

            // The Chat app's top bar has no rule under it (fork; Ron,
            // 2026-12-08).
            if AppRole.current != .chat { GlassHairline(GlassTokens.Color.rule.color) }
        }
    }
}
