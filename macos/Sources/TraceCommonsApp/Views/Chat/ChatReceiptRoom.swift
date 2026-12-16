import AppKit
import Observation
import SwiftUI
import TCDesign

/// The room the chat window makes for the receipt (Ron, 2026-12-09):
/// the window's frame extends past the chat pane and the receipt sits in it
/// as a second inset pane, the chat pane keeping its width.
///
/// The window grows and shrinks by the Monitor's rule
/// (`GlassPaneLayout.windowFrame(onScreen:)`; Ron, 2026-10-30): on its
/// right, sliding left only when the screen's edge is in the way. While it
/// moves, the receipt's room is read from the window's own width, so the
/// chat pane does not reflow. Where the window cannot grow (full screen, or
/// as wide as the screen) the chat pane gives up the room instead.
@MainActor
@Observable
final class ChatReceiptRoom {
    /// The receipt pane and the frame on its trailing side.
    static let full = GlassTokens.Size.chatReceiptDrawerWidth + GlassTokens.Space.s4
    /// How much wider the window is for an open receipt, kept so a window
    /// the system puts back at that width is narrowed again.
    private static let growthKey = "chat.receiptGrowth"

    private struct Move {
        let fromWidth: CGFloat
        let toWidth: CGFloat
        let fromRoom: CGFloat
        let toRoom: CGFloat

        func room(at width: CGFloat) -> CGFloat {
            let progress = min(1, max(0, (width - fromWidth) / (toWidth - fromWidth)))
            return fromRoom + (toRoom - fromRoom) * progress
        }
    }

    private var settled: CGFloat = 0
    private var move: Move?
    /// Whether the receipt is drawn: from its opening until it has closed.
    private(set) var isDrawn = false
    /// The narrowest the window may be: wider while a receipt it grew for
    /// is open, so the chat pane keeps its own minimum.
    private(set) var minimumWindowWidth = GlassTokens.Size.chatWindowMinWidth

    @ObservationIgnored private weak var window: NSWindow?
    @ObservationIgnored private var moves = 0
    @ObservationIgnored private let defaults = UserDefaults.standard

    private var growth: CGFloat {
        get { CGFloat(defaults.double(forKey: Self.growthKey)) }
        set { defaults.set(Double(newValue), forKey: Self.growthKey) }
    }

    /// The room past the chat pane's frame in a window `width` wide.
    func room(at width: CGFloat) -> CGFloat {
        move?.room(at: width) ?? settled
    }

    /// The window has appeared, or been put back, with no receipt open.
    func attach(_ window: NSWindow) {
        guard self.window !== window else { return }
        self.window = window
        GlassWindowFrame.onNextTurn { [self] in
            guard !isDrawn, growth > 0 else { return }
            if !window.styleMask.contains(.fullScreen) {
                window.setFrame(frame(of: window, width: window.frame.width - growth), display: true)
            }
            growth = 0
        }
    }

    func set(open: Bool, reduceMotion: Bool) {
        moves += 1
        let current = moves
        let target = open ? Self.full : 0
        if open { isDrawn = true }
        minimumWindowWidth = GlassTokens.Size.chatWindowMinWidth

        guard let window, !window.styleMask.contains(.fullScreen) else {
            return slide(to: target, move: current, reduceMotion: reduceMotion)
        }
        // A window expanded to the screen keeps its width.
        if window.isZoomed { growth = 0 }
        let width = window.frame.width
        let room = room(at: width)
        // The window's width with no receipt, less what it has grown so far.
        let base = width - growth * room / Self.full
        let frame = frame(of: window, width: open ? base + Self.full : base)
        if open { growth = max(0, frame.width - base) }
        guard frame.width != width else {
            return slide(to: target, move: current, reduceMotion: reduceMotion)
        }
        if reduceMotion {
            move = nil
            settled = target
            window.setFrame(frame, display: true)
            return finish(current)
        }
        move = Move(fromWidth: width, toWidth: frame.width, fromRoom: room, toRoom: target)
        NSAnimationContext.runAnimationGroup { context in
            context.duration = GlassTokens.Motion.standard
            context.timingFunction = CAMediaTimingFunction(
                controlPoints: Float(GlassTokens.Motion.easeX1), Float(GlassTokens.Motion.easeY1),
                Float(GlassTokens.Motion.easeX2), Float(GlassTokens.Motion.easeY2))
            window.animator().setFrame(frame, display: true)
        } completionHandler: {
            MainActor.assumeIsolated {
                guard self.moves == current else { return }
                self.settled = target
                self.move = nil
                self.finish(current)
            }
        }
    }

    /// The receipt takes or gives back its room inside the window as it is.
    private func slide(to target: CGFloat, move current: Int, reduceMotion: Bool) {
        if let window { settled = room(at: window.frame.width) }
        move = nil
        guard let animation = GlassMotion.standard(reduceMotion) else {
            settled = target
            return finish(current)
        }
        withAnimation(animation) {
            settled = target
        } completion: {
            MainActor.assumeIsolated { self.finish(current) }
        }
    }

    private func finish(_ current: Int) {
        guard moves == current else { return }
        if settled == 0 {
            isDrawn = false
            growth = 0
        } else if let window, !window.styleMask.contains(.fullScreen),
                  window.frame.width >= GlassTokens.Size.chatWindowMinWidth + Self.full
        {
            minimumWindowWidth = GlassTokens.Size.chatWindowMinWidth + Self.full
        }
    }

    private func frame(of window: NSWindow, width: CGFloat) -> CGRect {
        GlassPaneLayout.windowFrame(
            onScreen: window.frame, width: max(GlassTokens.Size.chatWindowMinWidth, width),
            visible: window.screen?.visibleFrame ?? window.frame)
    }
}
