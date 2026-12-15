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
    /// From the window's top to a three-pane window's map and inspector,
    /// which stand beside the main column's bar rather than under it: the
    /// frame's width, as at their foot (Ron, 2026-12-14).
    public static let sidePaneTop = inset
}

/// The surface the panes are set into: a pane darkened with the well fill,
/// so it reads as recessed, or the pane's own frosted glass. What the panes
/// cover is cut away: no glass ever samples a second glass under it (never
/// glass on glass).
public struct GlassWindowBacking<Panes: Shape>: View {
    /// What the backing is made of.
    public enum Ground: Sendable {
        /// A pane darkened with the well fill (the Chat app, the Apps
        /// Manager).
        case well
        /// A pane's frosted glass and nothing over it, as the Gateway's
        /// panes were before they were set into one frame. Content that sits
        /// flush on it (`GlassFlushPane`) has no pane of its own (Ron,
        /// 2026-12-14).
        case frosted
    }

    private let panes: Panes
    private let ground: Ground

    /// `panes` is the outline of every pane in the window, together.
    public init(panes: Panes, ground: Ground = .well) {
        self.panes = panes
        self.ground = ground
    }

    public var body: some View {
        ZStack {
            // The frame's material runs under the whole window, the panes
            // set into it included: they lie on it with no material of
            // their own, so there is one glass, never glass on glass, and
            // no second glass draws a lit rim round a pane (Ron, 2026-12-14).
            // A pane in the content layer (the map) covers it with its
            // opaque base.
            let material = GlassMaterial.current()
            if material != .opaque {
                GlassBackdrop(material: material, cornerRadius: GlassTokens.Radius.pane)
            }
            GlassPane(padding: 0) {
                switch ground {
                case .well: Rectangle().fill(GlassTokens.Color.wellFill.color)
                case .frosted: Color.clear
                }
            }
            .environment(\.glassPaneOnFrameMaterial, true)
            .mask(Around(panes: panes))
        }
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
