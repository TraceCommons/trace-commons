import SwiftUI
import TCDesign
import TCShellCore

/// One app's section in the Gateway's menu-bar panel (fork; Ron,
/// 2026-12-14): the app's name with its Open on one row, level with the
/// wordmark's "near", and the app's rows under it. It replaced the app
/// cards, whose one-line descriptions it does not carry. The name and a
/// link arrow after it are one button that opens the app, with no
/// container (Ron, 2026-12-14).
struct SuiteMenuSection<Content: View>: View {
    let title: String
    let open: () -> Void
    let content: Content

    init(_ title: String, open: @escaping () -> Void, @ViewBuilder content: () -> Content) {
        self.title = title
        self.open = open
        self.content = content()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            HStack(spacing: 0) {
                Button(action: open) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Text(title)
                            .glassType(GlassTokens.TypeScale.bodyStrong)
                            .lineLimit(1)
                        // The link-out arrow the app's other open-elsewhere
                        // links carry, at a small round button's glyph size.
                        Image(systemName: "arrow.up.right")
                            .glassGlyph(GlassRoundButton.symbolSize(small: true), weight: .medium)
                            .accessibilityHidden(true)
                    }
                    .foregroundStyle(GlassColor.textPrimary)
                    // The hover lines up with the pills below it (Ron,
                    // 2026-12-14): it starts at the panel's edge, as they
                    // do, and is their height; the name still starts where
                    // the wordmark's "near" does.
                    .padding(.horizontal, GlassTokens.Space.s4)
                    .frame(height: GlassTokens.Size.controlLarge)
                    .glassBareControl(in: Capsule())
                }
                .buttonStyle(GlassPressStyle())
                .accessibilityLabel("\(AppsManagerWords.actionOpen) \(title)")
                .accessibilityAddTraits(.isHeader)
                .help("\(AppsManagerWords.actionOpen) \(title)")
                Spacer(minLength: 0)
            }
            content
        }
    }
}

/// The Chat section's composer (Ron, 2026-12-14): a question typed here is
/// handed to the Chat app, which opens and sends it as a new chat
/// (`ChatHandoff`). Return or the arrow sends; nothing is answered in the
/// panel.
struct SuiteMenuComposer: View {
    @EnvironmentObject private var model: AppModel
    @State private var text = ""
    @FocusState private var focused: Bool

    private var canSend: Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !model.configDirectory.isEmpty
    }

    var body: some View {
        GlassCard(quiet: true) {
            HStack(alignment: .bottom, spacing: GlassTokens.Space.s3) {
                TextField(
                    text: $text,
                    prompt: Text(ChatAppWords.placeholder(model: ""))
                        .foregroundStyle(GlassTokens.Color.placeholder.color),
                    axis: .vertical
                ) {
                    Text(ChatWords.composerAccessibility)
                }
                .textFieldStyle(.plain)
                .lineLimit(1...4)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textPrimary)
                .focused($focused)
                .onSubmit(send)
                .accessibilityLabel(ChatWords.composerAccessibility)
                // Chat's own Send (`ChatSendArrow`): the accent arrow, which
                // reverses out under the pointer, with no container.
                Button(action: send) {
                    ChatSendArrow(canSend: canSend)
                }
                .buttonStyle(GlassPressStyle())
                .disabled(!canSend)
                .accessibilityLabel(ChatWords.sendAccessibility)
            }
        }
    }

    private func send() {
        guard canSend, ChatHandoff.send(text, directory: model.configDirectory) else { return }
        text = ""
        focused = false
    }
}
