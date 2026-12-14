import SwiftUI

/// The one window frame every app draws (Ron, 2026-12-09): a continuous,
/// darker backing the panes are set into. The window's buttons and toolbar
/// sit on the backing, in a bar over the panes; the panes stand `inset` in
/// from the window's other edges and `inset` apart, each with the sunken
/// `chatPaneRidge` edge. The desktop never shows between two panes.
public enum GlassFramedWindow {
    /// The frame's width round the panes and between them.
    public static let inset = GlassTokens.Space.s4
    /// From the window's top to the bar's controls, level with the window's
    /// buttons.
    public static let barTop = GlassTokens.Space.s3
    /// From the window's top to the panes.
    public static let barHeight = barTop + GlassTokens.Size.control + GlassTokens.Space.s4
}

/// The surface the panes are set into: a pane darkened with the well fill,
/// so it reads as recessed. What the panes cover is cut away: no glass ever
/// samples a second glass under it (never glass on glass).
public struct GlassWindowBacking<Panes: Shape>: View {
    private let panes: Panes

    /// `panes` is the outline of every pane in the window, together.
    public init(panes: Panes) {
        self.panes = panes
    }

    public var body: some View {
        GlassPane(padding: 0) {
            Rectangle().fill(GlassTokens.Color.wellFill.color)
        }
        .mask(Around(panes: panes))
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private struct Around: Shape {
        var panes: Panes

        var animatableData: Panes.AnimatableData {
            get { panes.animatableData }
            set { panes.animatableData = newValue }
        }

        func path(in rect: CGRect) -> Path {
            Path(rect).subtracting(panes.path(in: rect))
        }
    }
}
