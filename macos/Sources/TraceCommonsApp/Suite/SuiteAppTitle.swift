import SwiftUI
import TCDesign

/// A suite app's title in its own window (Ron, 2026-12-09): the NEAR AI
/// wordmark, a vertical divider, then the app's name, on one row
/// (`design/CONVENTIONS.md`).
struct SuiteAppTitle: View {
    let name: String

    /// The wordmark's height, and the row's.
    static let height = GlassTokens.Space.s8

    var body: some View {
        HStack(spacing: GlassTokens.Space.s4) {
            GlassNearWordmark()
                .frame(height: Self.height)
            Rectangle()
                // `rule` all but vanishes at this length on the backing.
                .fill(GlassTokens.Color.hairlineHighContrast.color)
                .frame(width: 1)
                .accessibilityHidden(true)
            Text(name)
                .glassType(GlassTokens.TypeScale.label)
                .foregroundStyle(GlassColor.textSecondary)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
        }
        .frame(height: Self.height)
        // A double-click here is the window header's.
        .allowsHitTesting(false)
    }
}
