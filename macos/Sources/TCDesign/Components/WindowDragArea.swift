import AppKit
import SwiftUI

extension View {
    /// Lets a press in this view's empty space move the window, as a title
    /// bar's would, with a double click doing what the person chose in
    /// System Settings (zoom, minimize or nothing). Controls drawn over it
    /// still take their own clicks.
    ///
    /// For a window whose panes run to its edges: such a window is movable
    /// by its background (`glassWindow()`), but the glass panes take every
    /// press, so with no gap around them nothing moved it (Chat,
    /// 2026-12-09). `WindowDragGesture` would do this, but it needs
    /// macOS 15.
    public func windowDragArea() -> some View {
        background(GlassWindowDragArea())
    }
}

private struct GlassWindowDragArea: NSViewRepresentable {
    func makeNSView(context: Context) -> GlassWindowDragAreaView { GlassWindowDragAreaView() }
    func updateNSView(_ view: GlassWindowDragAreaView, context: Context) {}
}

final class GlassWindowDragAreaView: NSView {
    /// The system's title-bar double-click setting (`AppleActionOnDoubleClick`:
    /// "Maximize", "Minimize" or "None"; absent means zoom).
    private let doubleClickPreference: () -> String?

    init(doubleClickPreference: @escaping () -> String? = {
        UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick")
    }) {
        self.doubleClickPreference = doubleClickPreference
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override var mouseDownCanMoveWindow: Bool { true }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        if event.clickCount == 2 {
            switch doubleClickPreference() {
            case "Minimize": window.performMiniaturize(nil)
            case "None": break
            default: window.performZoom(nil)
            }
            return
        }
        window.performDrag(with: event)
    }
}
