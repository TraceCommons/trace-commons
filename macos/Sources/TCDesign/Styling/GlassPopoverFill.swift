import AppKit
import SwiftUI

public extension View {
    /// The content of a system `.popover`, as one surface: the tier's fill
    /// tints the system popover itself, edge to edge and through its arrow,
    /// and the popover's own glass, corners and rim are the only frame. A
    /// rounded tier drawn inside it read as a card inset in Apple's
    /// container, with the system glass showing round its corners (Ron,
    /// 2026-12-09). Only for what a `.popover` presents; a surface that
    /// floats in the app's own window is `glassSurface`.
    func glassPopoverSurface(_ tier: GlassTier = .popover) -> some View {
        modifier(GlassPopoverSurface(tier: tier))
    }
}

private struct GlassPopoverSurface: ViewModifier {
    let tier: GlassTier

    func body(content: Content) -> some View {
        if GlassMaterial.paintsForCapture {
            // A rasterized capture has no system popover round it.
            content.glassSurface(tier)
        } else {
            content
                .environment(\.glassGround, tier.ground ?? .menu)
                .background(GlassPopoverFill(fill: tier == .menu
                    ? GlassTokens.Color.menuFill : GlassTokens.Color.popoverFill))
        }
    }
}

/// Puts the fill in the popover's frame view, behind its content: the frame
/// view is the popover's whole outline, arrow included, and clips what is
/// in it to that outline.
private struct GlassPopoverFill: NSViewRepresentable {
    let fill: GlassRGBA

    func makeNSView(context: Context) -> NSView { Probe(fill: fill) }

    func updateNSView(_ view: NSView, context: Context) {}

    private final class Probe: NSView {
        private let tint: FillView

        init(fill: GlassRGBA) {
            tint = FillView(fill: fill)
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not used") }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            tint.removeFromSuperview()
            guard let content = window?.contentView else { return }
            let frame = content.superview ?? content
            tint.frame = frame.bounds
            tint.autoresizingMask = [.width, .height]
            frame.addSubview(tint, positioned: .below, relativeTo: frame === content ? nil : content)
        }
    }

    /// The fill as a layer that follows the appearance.
    private final class FillView: NSView {
        private let fill: GlassRGBA

        init(fill: GlassRGBA) {
            self.fill = fill
            super.init(frame: .zero)
            wantsLayer = true
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not used") }

        override var wantsUpdateLayer: Bool { true }

        override func updateLayer() {
            effectiveAppearance.performAsCurrentDrawingAppearance {
                layer?.backgroundColor = fill.dynamicNSColor.usingColorSpace(.sRGB)?.cgColor
            }
        }

        override func viewDidChangeEffectiveAppearance() {
            super.viewDidChangeEffectiveAppearance()
            needsDisplay = true
        }

        /// Never in the way of the popover's own clicks.
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }
}
