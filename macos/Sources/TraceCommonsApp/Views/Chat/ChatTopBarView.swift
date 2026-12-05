import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Top toolbar of the Chat main pane: sidebar expand (when collapsed), 3-tier
/// model picker, clickable TEE / Privacy proof pill, Temporary toggle,
/// persistent Monitor launcher pill, and Split View tiling button.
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
    let onSplitView: () -> Void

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

                ChatModelPickerView(
                    catalog: catalog,
                    selectedModelId: selectedModelId,
                    activeDisplayName: activeModelName,
                    activeTier: activeTier,
                    isDisabled: isStreaming,
                    onSelect: onSelectModel,
                    onOpen: onOpenModelPicker)

                Spacer(minLength: GlassTokens.Space.s4)

                if let latestReply, latestReply.status == .complete {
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

                GlassRoundButton(
                    ChatWords.splitViewAccessibility,
                    systemImage: "rectangle.split.2x1",
                    small: true,
                    action: onSplitView)
            }
            .padding(.horizontal, GlassTokens.Space.s6)
            .padding(.top, GlassTokens.Space.s4)
            .padding(.bottom, isTemporary ? GlassTokens.Space.s1 : GlassTokens.Space.s4)

            if isTemporary {
                Text(ChatWords.temporaryHint)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .padding(.horizontal, GlassTokens.Space.s6)
                    .padding(.bottom, GlassTokens.Space.s3)
            }

            GlassHairline(GlassTokens.Color.rule.color)
        }
    }
}
