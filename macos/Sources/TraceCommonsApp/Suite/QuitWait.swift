import Foundation

/// A quit of the Gateway that waits, out of sight, for what Chat is doing on
/// the core the Gateway hosts.
///
/// Stopping that core would cut off a reply being written, forget a
/// temporary chat or end a browser sign-in. So the person's quit hides the
/// Gateway at once and finishes when none of them is left, or when Chat has
/// gone. Opening the Gateway again gives the quit up (`cancel`).
@MainActor
final class QuitWait {
    private let checkEvery: Duration
    private var waiting: Task<Void, Never>?

    init(checkEvery: Duration = CoreHandover.checkEvery) {
        self.checkEvery = checkEvery
    }

    var isWaiting: Bool { waiting != nil }

    /// Whether a quit asks the core at all: only the Gateway's, while it
    /// hosts the core and Chat is open to lose something. A signal, and the
    /// system ending the session, never wait.
    nonisolated static func applies(
        isGateway: Bool, hostsCore: Bool, chatIsRunning: Bool, bySignal: Bool, endsSession: Bool
    ) -> Bool {
        isGateway && hostsCore && chatIsRunning && !bySignal && !endsSession
    }

    /// The reasons a quit event carries when the system is logging out,
    /// restarting or shutting down (`kAEQuitReason`; AERegistry.h):
    /// kAELogOut, kAEReallyLogOut, kAEShowRestartDialog, kAERestart,
    /// kAEShowShutdownDialog, kAEShutDown.
    nonisolated private static let sessionEnds: Set<UInt32> = Set(
        ["logo", "rlgo", "rrst", "rest", "rsdn", "shut"].map { code in
            code.utf8.reduce(0) { $0 << 8 | UInt32($1) }
        })

    /// `kAEQuitReason` ('why?') and the quit event ('aevt', 'quit'), spelled
    /// here as `LaunchRouting` spells its own, with no Carbon import.
    nonisolated static let quitReasonKey: UInt32 = 0x7768_793F

    nonisolated static func isQuitEvent(eventClass: UInt32, eventID: UInt32) -> Bool {
        eventClass == LaunchRouting.kCoreEventClassCode && eventID == 0x7175_6974
    }

    /// Whether a quit event's reason is the session ending. An ordinary quit
    /// carries none.
    nonisolated static func endsSession(reason: UInt32?) -> Bool {
        reason.map(sessionEnds.contains) ?? false
    }

    /// Asks `holds` now and every `checkEvery` until it says no, then calls
    /// `finish` once. `hide` runs once, the first time it says yes. A second
    /// call while one waits does nothing.
    func begin(
        holds: @escaping @MainActor () async -> Bool,
        hide: @escaping @MainActor () -> Void,
        finish: @escaping @MainActor () -> Void
    ) {
        guard waiting == nil else { return }
        waiting = Task { @MainActor [weak self, checkEvery] in
            var hidden = false
            while await holds() {
                guard !Task.isCancelled else { return }
                if !hidden {
                    hidden = true
                    hide()
                }
                try? await Task.sleep(for: checkEvery)
                guard !Task.isCancelled else { return }
            }
            // Given up while the core was answering: `cancel` has already
            // cleared `waiting`, which may be a later quit's by now.
            guard !Task.isCancelled, let self else { return }
            self.waiting = nil
            finish()
        }
    }

    /// Gives the wait up; `finish` does not run.
    func cancel() {
        waiting?.cancel()
        waiting = nil
    }
}
