import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Guidance only: opening or copying the prompt does not change setup.
struct AgentConfigurationScreen: View {
    let copy: FirstRunCopy.AgentConfiguration
    /// Leaves the guidance for the Welcome screen it opened from. Labelled
    /// with the guidance's own Close (`agent_configuration.close`): Back is
    /// the frame's alone (`FirstRunFrameTests`).
    let onClose: () -> Void
    /// Welcome's own Get started (`welcome.start`), and what it does. The
    /// agent can reach the app only once setup here has begun, so the
    /// guidance leads on to it rather than only back: a tester on
    /// 2026-11-18 could not tell that Get started came first.
    let start: String
    let onStart: () -> Void
    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s7) {
            Text(copy.title)
                .glassType(GlassTokens.TypeScale.title)
                .accessibilityAddTraits(.isHeader)
            Text(copy.body)
                .glassType(GlassTokens.TypeScale.body)
            Text(copy.prerequisite)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textSecondary)
            ScrollView {
                Text(copy.prompt)
                    .glassType(GlassTokens.TypeScale.body)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
            }
            .background(GlassColor.textSecondary.opacity(0.06), in: RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous))
            HStack {
                // Glass pills beside the one primary, Get started, so the way
                // on is the action that stands out.
                Button(copy.close, action: onClose)
                    .keyboardShortcut(.cancelAction)
                    .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                Spacer()
                Button(copied ? copy.copied : copy.copy) {
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(copy.prompt, forType: .string)
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                Button(start, action: onStart)
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(GlassButtonStyle(.primary, size: .stage))
            }
        }
        .padding(.horizontal, FirstRunFrameLayout.barInset)
        .padding(.vertical, 32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
