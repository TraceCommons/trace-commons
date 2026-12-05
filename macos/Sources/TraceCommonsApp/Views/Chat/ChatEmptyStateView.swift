import SwiftUI
import TCDesign
import TCShellCore

/// Centered empty-thread state: NEAR mark, short heading, active model/tier
/// subtitle, and the 2x2 starter card grid (3 prompts + 1 coding-tool launcher).
struct ChatEmptyStateView: View {
    let activeModelName: String
    let activeTier: String
    let isTemporary: Bool
    let disabled: Bool
    let onSelectPrompt: (String) -> Void
    let onLaunchTool: (String) -> Void

    private static let columns = [
        GridItem(.flexible(), spacing: GlassTokens.Space.s4),
        GridItem(.flexible(), spacing: GlassTokens.Space.s4),
    ]

    var body: some View {
        VStack(spacing: GlassTokens.Space.s8) {
            Spacer(minLength: GlassTokens.Space.s6)

            VStack(spacing: GlassTokens.Space.s4) {
                GlassNearMark()
                    .frame(width: 36, height: 36)

                Text(ChatWords.emptyHeading)
                    .glassType(GlassTokens.TypeScale.display)
                    .foregroundStyle(GlassColor.textPrimary)
                    .multilineTextAlignment(.center)
                    .accessibilityAddTraits(.isHeader)

                HStack(spacing: GlassTokens.Space.s3) {
                    GlassTag(
                        ChatWords.tierBadge(for: activeTier),
                        tone: ChatTierTone.tagTone(tier: activeTier))
                    Text(ChatWords.emptySubtitleText(
                        model: activeModelName,
                        tier: ChatWords.tierBadge(for: activeTier),
                        temporary: isTemporary))
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textSecondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }

            LazyVGrid(columns: Self.columns, spacing: GlassTokens.Space.s4) {
                ForEach(ChatWords.starters) { starter in
                    starterCard(starter)
                }
            }
            .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth)

            Spacer(minLength: GlassTokens.Space.s6)
        }
        .padding(.horizontal, GlassTokens.Space.s9)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func starterCard(_ starter: ChatStarterCopy) -> some View {
        Button {
            if let tool = starter.launchTool, !tool.isEmpty {
                onLaunchTool(tool)
            } else if let prompt = starter.prompt, !prompt.isEmpty {
                onSelectPrompt(prompt)
            }
        } label: {
            GlassCard(quiet: true, interactive: true) {
                HStack(alignment: .top, spacing: GlassTokens.Space.s3) {
                    VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                        Text(starter.title)
                            .glassType(GlassTokens.TypeScale.bodyStrong)
                            .foregroundStyle(GlassColor.textPrimary)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                        Text(starter.subtitle)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .lineLimit(2)
                            .multilineTextAlignment(.leading)
                    }
                    Spacer(minLength: 0)
                    if starter.launchTool != nil {
                        Image(systemName: "arrow.up.right")
                            .glassGlyph(11, weight: .semibold)
                            .foregroundStyle(GlassColor.textTertiary)
                            .padding(.top, 2)
                            .accessibilityHidden(true)
                    }
                }
            }
        }
        .buttonStyle(GlassPressStyle())
        .disabled(starter.launchTool == nil && disabled)
    }
}
