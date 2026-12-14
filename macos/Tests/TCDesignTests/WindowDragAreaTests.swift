import AppKit
import XCTest

@testable import TCDesign

/// A window whose panes run to its edges has no background left to drag it
/// by (Chat, 2026-12-09: the window opened against the screen's left edge
/// and could not be moved). A drag area moves it as a title bar would.
final class WindowDragAreaTests: XCTestCase {
    private final class RecordingWindow: NSWindow {
        var drags = 0
        var zooms = 0
        var minimizes = 0
        override func performDrag(with event: NSEvent) { drags += 1 }
        override func performZoom(_ sender: Any?) { zooms += 1 }
        override func performMiniaturize(_ sender: Any?) { minimizes += 1 }
    }

    @MainActor
    private func press(_ view: NSView, in window: NSWindow, clicks: Int) {
        let event = NSEvent.mouseEvent(
            with: .leftMouseDown, location: NSPoint(x: 10, y: 10), modifierFlags: [],
            timestamp: 0, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: clicks, pressure: 1)!
        view.mouseDown(with: event)
    }

    @MainActor
    func test_aPressInTheAreaDragsTheWindowAndADoubleClickDoesWhatTheSystemSays() {
        let cases: [(preference: String?, zooms: Int, minimizes: Int)] = [
            (nil, 1, 0), ("Maximize", 1, 0), ("Minimize", 0, 1), ("None", 0, 0),
        ]
        for c in cases {
            let window = RecordingWindow(
                contentRect: NSRect(x: 0, y: 0, width: 200, height: 100),
                styleMask: [.titled, .resizable], backing: .buffered, defer: true)
            let area = GlassWindowDragAreaView(doubleClickPreference: { c.preference })
            area.frame = NSRect(x: 0, y: 0, width: 200, height: 40)
            window.contentView?.addSubview(area)

            // It takes the press itself rather than passing it through.
            XCTAssertTrue(area.hitTest(NSPoint(x: 10, y: 10)) === area, "\(String(describing: c.preference))")

            press(area, in: window, clicks: 1)
            XCTAssertEqual(window.drags, 1, "\(String(describing: c.preference))")
            press(area, in: window, clicks: 2)
            XCTAssertEqual(window.drags, 1, "a double click does not start a drag")
            XCTAssertEqual(window.zooms, c.zooms, "\(String(describing: c.preference))")
            XCTAssertEqual(window.minimizes, c.minimizes, "\(String(describing: c.preference))")
        }
    }
}
