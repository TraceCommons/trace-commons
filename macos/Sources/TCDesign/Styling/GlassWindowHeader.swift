import AppKit

/// A double-click on a window's header expands the window to fill the
/// screen, and another puts it back (Ron, 2026-12-09), as a title bar does.
///
/// The windows hide their title bar and draw their own header under it, so
/// AppKit never saw the double-click. One monitor serves every window of the
/// app. It acts only where the click lands on the window itself: the hosting
/// view gives up a click on empty header and keeps one on a control, so a
/// quick double press on a button is never taken. A header's own text lets
/// the click through with `allowsHitTesting(false)`.
@MainActor
public enum GlassWindowHeader {
    /// Headers taller than the title bar, by window, held weakly.
    private static let heights = NSMapTable<NSWindow, NSNumber>.weakToStrongObjects()
    private static var monitor: Any?

    /// Call once, when the app has launched.
    public static func install() {
        guard monitor == nil else { return }
        // The press, not the release: a press on the background starts
        // AppKit's window drag, which takes the release.
        monitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { event in
            MainActor.assumeIsolated { handles(event) } ? nil : event
        }
    }

    static func set(height: CGFloat, of window: NSWindow) {
        heights.setObject(NSNumber(value: Double(height)), forKey: window)
    }

    private static func handles(_ event: NSEvent) -> Bool {
        guard event.clickCount == 2, let window = event.window, window.attachedSheet == nil,
              window.styleMask.contains([.titled, .fullSizeContentView]), !window.styleMask.contains(.fullScreen),
              let frameView = window.contentView?.superview
        else { return false }
        let titleBar = window.frame.height - window.contentLayoutRect.maxY
        let height = max(titleBar, CGFloat(heights.object(forKey: window)?.doubleValue ?? 0))
        guard event.locationInWindow.y >= window.frame.height - height,
              frameView.hitTest(frameView.convert(event.locationInWindow, from: nil)) === frameView
        else { return false }
        return act(on: window, setting: UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick"))
    }

    /// What System Settings says a double-click on a title bar does: expand
    /// unless the person chose Minimize or Do Nothing.
    private static func act(on window: NSWindow, setting: String?) -> Bool {
        switch setting {
        case "None":
            return false
        case "Minimize":
            window.performMiniaturize(nil)
        default:
            // A window of one size has nothing to expand.
            guard window.isZoomable, window.styleMask.contains(.resizable),
                  window.contentMinSize != window.contentMaxSize
            else { return false }
            window.performZoom(nil)
        }
        return true
    }
}
