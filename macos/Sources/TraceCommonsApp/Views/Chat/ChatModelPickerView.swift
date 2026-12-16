import SwiftUI
import TCDesign
import TCShellCore

/// Top-bar 3-tier NEAR Private AI model selector popover.
///
/// Groups models strictly in `catalog.tierOrder` (`ModelTier::ORDER`: `near_ai`,
/// `external`, `incognito`) using the core's managed group headings via
/// `AppModel.managedText(ManagedSurface.modelGroupKey(_:))`.
struct ChatModelPickerView: View {
    @EnvironmentObject private var model: AppModel
    let catalog: DaemonData.ChatModelCatalog?
    let selectedModelId: String?
    let activeDisplayName: String
    let activeTier: String
    let isDisabled: Bool
    let onSelect: (String) -> Void
    let onOpen: () -> Void

    @State private var isOpen = false
    @Environment(\.glassBareControls) private var bare

    private var groupedModels: [(tier: String, heading: String, models: [DaemonData.ChatModel])] {
        guard let catalog else { return [] }
        let order = catalog.tierOrder.isEmpty ? ["near_ai", "external", "incognito"] : catalog.tierOrder
        var sections: [(tier: String, heading: String, models: [DaemonData.ChatModel])] = []
        var usedIds: Set<String> = []

        for tier in order {
            let matching = catalog.models.filter { $0.tierLabel == tier }
            guard !matching.isEmpty else { continue }
            for item in matching { usedIds.insert(item.id) }
            let heading = model.managedText(ManagedSurface.modelGroupKey(tier))
            sections.append((tier: tier, heading: heading, models: matching))
        }

        let remaining = catalog.models.filter { !usedIds.contains($0.id) }
        if !remaining.isEmpty {
            sections.append((tier: "unknown", heading: ChatWords.tierBadge(for: "unknown"), models: remaining))
        }
        return sections
    }

    var body: some View {
        Button {
            isOpen.toggle()
            if isOpen { onOpen() }
        } label: {
            HStack(spacing: GlassTokens.Space.s3) {
                GlassStatusDot(ChatTierTone.dotStatus(tier: activeTier), size: GlassTokens.Size.dot)
                Text(activeDisplayName)
                    .glassType(GlassTokens.TypeScale.label.weight(bare ? .regular : .semibold))
                    .foregroundStyle(bare ? GlassColor.textSecondary : GlassColor.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Image(systemName: "chevron.down")
                    .glassGlyph(10, weight: .semibold)
                    .foregroundStyle(GlassColor.textTertiary)
                    .accessibilityHidden(true)
            }
            .padding(.horizontal, bare ? GlassTokens.Space.s3 : GlassTokens.Space.s5)
            .frame(minHeight: bare ? GlassTokens.Size.control : GlassTokens.Size.controlLarge)
            .modifier(PickerSurface(bare: bare))
        }
        .buttonStyle(GlassPressStyle())
        .disabled(isDisabled || catalog == nil || catalog?.models.isEmpty == true)
        .accessibilityLabel(ChatWords.modelPickerLabel(model: activeDisplayName))
        .popover(isPresented: $isOpen, arrowEdge: .bottom) {
            GlassPopover(onDismiss: { isOpen = false }) {
                ScrollView {
                    VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                        ForEach(Array(groupedModels.enumerated()), id: \.offset) { _, section in
                            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                                HStack(spacing: GlassTokens.Space.s2) {
                                    Text(section.heading)
                                        .glassType(GlassTokens.TypeScale.eyebrow)
                                        .foregroundStyle(GlassColor.textTertiary)
                                    Spacer(minLength: GlassTokens.Space.s2)
                                    GlassTag(
                                        ChatWords.tierBadge(for: section.tier),
                                        tone: ChatTierTone.tagTone(tier: section.tier))
                                }
                                .padding(.horizontal, GlassTokens.Space.s3)

                                VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                                    ForEach(section.models) { item in
                                        modelRow(item)
                                    }
                                }
                            }
                        }
                    }
                    .frame(width: 310, alignment: .leading)
                }
                .frame(maxHeight: 380)
                .scrollIndicators(.never)
            }
        }
    }

    private func modelRow(_ item: DaemonData.ChatModel) -> some View {
        let isSelected = item.id == selectedModelId
        return Button {
            onSelect(item.id)
            isOpen = false
        } label: {
            HStack(spacing: GlassTokens.Space.s3) {
                GlassStatusDot(ChatTierTone.dotStatus(tier: item.tierLabel), size: GlassTokens.Size.dot)
                VStack(alignment: .leading, spacing: 1) {
                    Text(item.displayName)
                        .glassType(GlassTokens.TypeScale.label.weight(isSelected ? .semibold : .medium))
                        .foregroundStyle(GlassColor.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    if item.displayName != item.id {
                        Text(item.id)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    if let verifiedAt = catalog?.deploymentVerifiedAtUnix[item.id],
                       !ChatWords.deploymentVerifiedAt.isEmpty
                    {
                        let date = Date(timeIntervalSince1970: TimeInterval(verifiedAt))
                        Text("\(ChatWords.deploymentVerifiedAt) · \(date.formatted(date: .abbreviated, time: .shortened))")
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textSecondary)
                    }
                }
                Spacer(minLength: GlassTokens.Space.s2)
                if isSelected {
                    Image(systemName: "checkmark")
                        .glassGlyph(11, weight: .semibold)
                        .foregroundStyle(GlassColor.accentText)
                        .accessibilityHidden(true)
                }
            }
            .padding(.horizontal, GlassTokens.Space.s4)
            .padding(.vertical, GlassTokens.Space.s3)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                    .fill(isSelected ? GlassTokens.Color.rowHover.color : Color.clear)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }
}

/// The picker's pill, or no container where the window's controls are bare
/// (the Chat app; Ron, 2026-12-09).
private struct PickerSurface: ViewModifier {
    let bare: Bool

    func body(content: Content) -> some View {
        if bare {
            content.glassBareControl(in: Capsule())
        } else {
            content.glassSurface(.control, hover: GlassTokens.Color.controlHover)
        }
    }
}
