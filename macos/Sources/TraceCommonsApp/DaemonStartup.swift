// INTEGRATION: AppModel owns one DaemonStartup and calls start from its main-
// actor startDaemon entry point. Publish running/needsRoots/refused only in the
// completion. Capture AppModel weakly and return false if it cannot adopt the
// result; return true after retaining a successful daemon or handling an error.
// Call cancel() before AppModel shutdown clears its client. Already-adopted
// daemons keep the existing subscription-aware shutdown path. Constructors and
// shutdown closures are injectable for barrier tests; both run off the UI.

import Foundation
import TCBridge

/// Owns a pending daemon until the main actor accepts it. A cancelled start
/// never publishes its result and disposes of any late daemon.
@MainActor
final class DaemonStartup {
    typealias Construct = @Sendable (String, String?) throws -> TCDaemon
    /// Attaches to a core another app hosts, waiting up to the interval for
    /// one to appear; nil when none did (`CoreHandover`).
    typealias Attach = @Sendable (String, TimeInterval) -> TCDaemon?
    /// Runs the core in this process, or throws (`.alreadyRunning` while
    /// another holds the state directory's lock).
    typealias Host = @Sendable (String, String?) throws -> TCDaemon

    /// Which core a start prefers (the NEAR AI apps share one,
    /// `CoreHandover`).
    enum Preference: Equatable, Sendable {
        /// Run the core here, or attach to the one already running.
        case either
        /// Attach to a core another app runs, waiting up to the interval for
        /// one to listen, and run one here only if none did. For an app
        /// whose host quit while the Gateway runs: the Gateway runs it.
        case attachFirst(TimeInterval)
        /// Run the core here, waiting up to the interval for the lock of a
        /// core that is still stopping, and attach only if it is not let go
        /// by then. For the Gateway taking a core another app released:
        /// until that core has stopped it still answers, and attaching to
        /// it would leave this app on a core that then goes.
        case hostFirst(TimeInterval)
    }
    typealias Shutdown = @Sendable (TCDaemon) -> Void
    typealias Completion = @MainActor @Sendable (Result<TCDaemon, Error>) -> Bool

    private let worker = DispatchQueue(label: "ai.tracecommons.daemon-startup", qos: .userInitiated)
    private let construct: Construct
    private let attach: Attach
    private let host: Host
    private let shutdown: Shutdown
    private var pending: Pending?

    var isStarting: Bool { pending != nil }

    init(
        construct: @escaping Construct = { directory, settings in
            var attempt = 0
            while true {
                do {
                    return try DaemonStartup.hostHere(directory, settings)
                } catch TCDaemon.TCError.alreadyRunning {
                    // Another process holds this state directory's lock -- a
                    // previous instance of this app that has not exited, or a
                    // `trace-commons-contributor daemon` under a service
                    // manager. `trace_commons.h` calls that label "not an error
                    // to repair: the daemon the contributor wants is already
                    // up", so the shell attaches to it instead of announcing
                    // that the watcher is not running while it is running.
                    //
                    // Here rather than in AppModel deliberately: this closure
                    // already runs off the UI thread, and attaching opens a
                    // socket and waits on the first reply.
                    //
                    // `settings` is deliberately dropped on this path. They were
                    // already persisted by the failed start attempt, and the
                    // running daemon owns its own settings; pushing them over
                    // the socket would let a second window overwrite what the
                    // daemon is actually using.
                    //
                    // With three NEAR AI apps on one core, the lock's
                    // holder may not be listening yet (another app is starting
                    // it) or any more (an app stopped it to hand it to the
                    // Gateway, and its last pass still holds the lock). That
                    // is not "nothing is listening": wait briefly, then try
                    // both again, hosting the core if the lock came free.
                    do {
                        return try TCDaemon(attachingTo: directory)
                    } catch TCDaemon.TCError.noDaemonListening where attempt < 40 {
                        attempt += 1
                        Thread.sleep(forTimeInterval: 0.25)
                    }
                }
            }
        },
        attach: @escaping Attach = { directory, wait in
            let deadline = Date().addingTimeInterval(wait)
            while true {
                if let daemon = try? TCDaemon(attachingTo: directory) { return daemon }
                if Date() >= deadline { return nil }
                Thread.sleep(forTimeInterval: 0.25)
            }
        },
        host: @escaping Host = { directory, settings in
            try DaemonStartup.hostHere(directory, settings)
        },
        shutdown: @escaping Shutdown = { daemon in daemon.shutdown() }
    ) {
        self.construct = construct
        self.attach = attach
        self.host = host
        self.shutdown = shutdown
    }

    /// Runs the core in this process. The Chat app starts it chat-only
    /// (`TCDaemon(chatOnlyConfigDir:)`): only the Gateway's first run
    /// declares the session roots, so a plain start would refuse with
    /// `rootsNotDeclared` on a Mac with Chat alone, and Chat's sign-in and
    /// chats would have no core. Chat sends no settings.
    nonisolated static func hostHere(_ directory: String, _ settings: String?) throws -> TCDaemon {
        try hostHere(directory, settings, chatOnly: AppRole.current == .chat)
    }

    nonisolated static func hostHere(_ directory: String, _ settings: String?, chatOnly: Bool) throws -> TCDaemon {
        chatOnly
            ? try TCDaemon(chatOnlyConfigDir: directory)
            : try TCDaemon(configDir: directory, settingsJSON: settings)
    }

    /// Refuses a duplicate while a start is pending. The synchronous C
    /// initializer cannot be interrupted: cancelling and then starting again
    /// stops the late daemon before the serial worker begins the next start.
    ///
    /// `preference`: which core to start on when the NEAR AI apps
    /// pass it between them (`Preference`).
    @discardableResult
    func start(
        configDirectory: String,
        settingsJSON: String?,
        preference: Preference = .either,
        completion: @escaping Completion
    ) -> Bool {
        guard pending == nil else { return false }
        let attempt = Pending(worker: worker, shutdown: shutdown)
        pending = attempt
        let construct = construct
        let attach = attach
        let host = host
        worker.async { [weak self] in
            guard attempt.mayConstruct else { return }
            attempt.finish(Result {
                switch preference {
                case .either:
                    break
                case .attachFirst(let wait):
                    if let attached = attach(configDirectory, wait) { return attached }
                case .hostFirst(let wait):
                    let deadline = Date().addingTimeInterval(wait)
                    while Date() < deadline, attempt.mayConstruct {
                        do {
                            return try host(configDirectory, settingsJSON)
                        } catch TCDaemon.TCError.alreadyRunning {
                            Thread.sleep(forTimeInterval: 0.25)
                        }
                    }
                }
                return try construct(configDirectory, settingsJSON)
            })
            Task { @MainActor [weak self] in
                guard let self, self.pending === attempt else {
                    attempt.cancel()
                    return
                }
                attempt.deliver(to: completion)
                if self.pending === attempt { self.pending = nil }
            }
        }
        return true
    }

    /// Returns without waiting for an OS prompt or daemon teardown.
    func cancel() {
        pending?.cancel()
        pending = nil
    }

    deinit {
        pending?.cancel()
    }

    /// Owns a startup result until it is accepted. TCDaemon protects its
    /// concurrent calls, while adoption, cancellation and off-main disposal
    /// still need one owner. Result and cancelled are accessed under lock;
    /// construction and disposal happen on worker. Only deliver takes a
    /// result onto the main actor. A rejected
    /// result is retained here before the main-actor reference is released,
    /// so its blocking destructor cannot run there with a live handle.
    private final class Pending: @unchecked Sendable {
        private let lock = NSLock()
        private let worker: DispatchQueue
        private let shutdown: Shutdown
        private var cancelled = false
        private var result: Result<TCDaemon, Error>?

        init(worker: DispatchQueue, shutdown: @escaping Shutdown) {
            self.worker = worker
            self.shutdown = shutdown
        }

        var mayConstruct: Bool {
            lock.lock()
            defer { lock.unlock() }
            return !cancelled
        }

        // Called only on worker, which may dispose immediately on cancellation.
        func finish(_ result: Result<TCDaemon, Error>) {
            lock.lock()
            self.result = result
            let discard = cancelled
            lock.unlock()
            if discard { dispose() }
        }

        func cancel() {
            lock.lock()
            cancelled = true
            lock.unlock()
            worker.async { self.dispose() }
        }

        @MainActor
        func deliver(to completion: Completion) {
            lock.lock()
            guard !cancelled, let result else {
                lock.unlock()
                return
            }
            self.result = nil
            lock.unlock()
            if !completion(result) {
                lock.lock()
                self.result = result
                cancelled = true
                lock.unlock()
                worker.async { self.dispose() }
            }
        }

        // Never called on the main actor. Taking under the lock makes repeated
        // cancellation and a finishing constructor dispose at most once.
        private func dispose() {
            lock.lock()
            let result = self.result
            self.result = nil
            lock.unlock()
            if case .success(let daemon) = result { shutdown(daemon) }
        }
    }
}
