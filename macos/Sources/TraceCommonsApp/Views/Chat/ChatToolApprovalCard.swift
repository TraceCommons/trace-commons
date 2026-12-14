import SwiftUI
import TCDesign
import TCShellCore

/// Inline approval card shown when a write tool requests confirmation.
///
/// Zero prose is authored here: every label comes from `ChatWords` (backed by
/// `chat_copy.rs`).
struct ChatToolApprovalCard: View {
    let request: DaemonData.ChatToolApprovalRequest
    let onResolve: (DaemonData.ChatToolDecision) -> Void

    @State private var denyFeedback = ""

    var body: some View {
        GlassCard {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                HStack(spacing: GlassTokens.Space.s3) {
                    Image(systemName: "exclamationmark.shield")
                        .glassGlyph(13, weight: .semibold)
                        .foregroundStyle(GlassTokens.Color.statusAskText.color)
                        .accessibilityHidden(true)
                    Text(ChatWords.approvalTitleText(tool: request.tool, target: request.target))
                        .glassType(GlassTokens.TypeScale.bodyStrong)
                        .foregroundStyle(GlassColor.textPrimary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: GlassTokens.Space.s2)
                }

                previewBody

                GlassTextField(
                    ChatWords.approvalDenyReasonPlaceholder,
                    text: $denyFeedback,
                    showsLabel: false)

                HStack(spacing: GlassTokens.Space.s3) {
                    Button(ChatWords.approvalAllow) {
                        onResolve(.allow)
                    }
                    .buttonStyle(GlassButtonStyle(.primary, small: true))

                    if request.offerAllowForChat {
                        Button(ChatWords.approvalAllowForChat) {
                            onResolve(.allowForChat)
                        }
                        .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                    }

                    Spacer(minLength: GlassTokens.Space.s2)

                    Button(ChatWords.approvalDeny) {
                        let trimmed = denyFeedback.trimmingCharacters(in: .whitespacesAndNewlines)
                        onResolve(.deny(feedback: trimmed.isEmpty ? nil : trimmed))
                    }
                    .buttonStyle(GlassButtonStyle(.destructive, size: .inline))
                }
            }
        }
        .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth, alignment: .leading)
    }

    @ViewBuilder
    private var previewBody: some View {
        switch request.preview {
        case .fileDiff(let path, let diff):
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                Text(verbatim: path)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                diffView(diff)
            }
        case .fileNew(let path, let content):
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                Text(verbatim: path)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                codeBox(content)
            }
        case .fileMkdir(let path):
            Text(verbatim: path)
                .glassType(GlassTokens.TypeScale.mono)
                .foregroundStyle(GlassColor.textSecondary)
        case .fileMove(let from, let to):
            Text(verbatim: "\(from) \u{2192} \(to)")
                .glassType(GlassTokens.TypeScale.mono)
                .foregroundStyle(GlassColor.textSecondary)
        case .fields(let fields):
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                ForEach(fields) { field in
                    HStack(alignment: .top, spacing: GlassTokens.Space.s3) {
                        Text(verbatim: field.name)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .frame(minWidth: 72, alignment: .leading)
                        Text(verbatim: field.value)
                            .glassType(GlassTokens.TypeScale.mono)
                            .foregroundStyle(GlassColor.textPrimary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        case .unsupported(let kind):
            Text(verbatim: kind)
                .glassType(GlassTokens.TypeScale.caption)
                .foregroundStyle(GlassColor.textTertiary)
        }
    }

    private func diffView(_ diff: String) -> some View {
        let lines = diff.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        return ScrollView([.horizontal, .vertical]) {
            VStack(alignment: .leading, spacing: 1) {
                ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                    Text(verbatim: line)
                        .glassType(GlassTokens.TypeScale.mono)
                        .foregroundStyle(diffColor(for: line))
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(GlassTokens.Space.s3)
            .textSelection(.enabled)
        }
        .frame(maxHeight: 240)
        .background(
            RoundedRectangle(cornerRadius: GlassTokens.Radius.cardQuiet, style: .continuous)
                .fill(GlassTokens.Color.chartSurface.color)
        )
    }

    private func codeBox(_ content: String) -> some View {
        ScrollView([.horizontal, .vertical]) {
            Text(verbatim: content)
                .glassType(GlassTokens.TypeScale.mono)
                .foregroundStyle(GlassColor.textPrimary)
                .textSelection(.enabled)
                .padding(GlassTokens.Space.s3)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .frame(maxHeight: 240)
        .background(
            RoundedRectangle(cornerRadius: GlassTokens.Radius.cardQuiet, style: .continuous)
                .fill(GlassTokens.Color.chartSurface.color)
        )
    }

    private func diffColor(for line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") {
            return GlassTokens.Color.statusOnText.color
        }
        if line.hasPrefix("-") && !line.hasPrefix("---") {
            return GlassTokens.Color.statusOutsideText.color
        }
        if line.hasPrefix("@@") {
            return GlassColor.textTertiary
        }
        return GlassColor.textPrimary
    }
}
