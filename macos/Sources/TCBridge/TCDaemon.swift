import CTraceCommons
import Foundation

/// Thin, safe wrapper around the trace-commons-contributor-ffi C ABI.
///
/// This file, together with `TCPreview.swift` and `TCSubscription.swift`, is
/// the ONLY place in this package where a raw `tc_handle*` / `tc_preview*` /
/// `char*` pointer appears. Every function follows the ownership rule stated
/// in `trace_commons.h`: every `char*` this library returns is owned by the
/// caller and freed here with `tc_string_free` before the wrapper method
/// returns it as a plain Swift `String`.
///
/// It is also the only place that decides WHEN the handle may be freed. The
/// host calls methods here from many threads at once and then quits; the
/// gate below is what makes those two facts compatible. Safe to use from any
/// thread.
///
/// Sendable invariant: after initialization, every read and write of
/// `handle`, `inFlight`, and `closing` holds `gate`; `isAttached` is immutable.
/// An admitted ABI call owns an in-flight count until it returns. Teardown
/// closes admission and exclusively takes the handle only after those calls
/// drain, or leaks it if their completion cannot be proved. No raw handle
/// escapes this bridge. The C ABI permits the admitted calls to overlap.
/// Swift cannot verify this condition-variable/raw-pointer ownership, so the
/// conformance is unchecked. New mutable fields must preserve this invariant.
/// Subscription tokens retain their separate, caller-owned lifetime contract.
public final class TCDaemon: @unchecked Sendable {
    // MARK: - Handle lifetime
    //
    // WHY A COUNTED GATE AND NOT AN ACTOR, A SERIAL QUEUE, OR A PLAIN LOCK.
    //
    // What `trace_commons.h` actually requires is narrower than "one call at
    // a time". It says tc_call / tc_preview_open / tc_subscribe MAY run
    // concurrently on other threads, and that tc_handle_free "must not be
    // called concurrently with any other call still using the same pointer"
    // and must run on a plain thread outside any tokio runtime. So the real
    // requirement is a shared/exclusive one: many concurrent users of the
    // pointer, exactly one exclusive teardown, and no way for a new user to
    // start once teardown has begun.
    //
    // - An `actor` would serialize everything, including a preview redaction
    //   pass that blocks for as long as it takes to read and redact a
    //   session file. That call is documented as blocking; parking it on an
    //   actor would block every unrelated `status` behind it, and blocking
    //   work on Swift's cooperative pool starves that pool. It would also
    //   force every synchronous `DaemonClient` method to become `async`.
    // - A serial DispatchQueue has the same serialization cost plus a second
    //   thread-affinity question the header cares about (teardown must be on
    //   a plain thread), which a queue does not let us state directly.
    // - A plain mutex held across the C call would serialize just the same,
    //   and a mutex cannot express "wait until the last in-flight call has
    //   left" without a condition variable anyway.
    //
    // So: an NSCondition guarding an in-flight counter plus a `closing`
    // flag. `withHandle` admits any number of concurrent callers while the
    // handle is live and refuses every caller once teardown starts;
    // `shutdown` flips the flag, waits for the counter to reach zero, and
    // only then performs unsubscribe / stop / free, in that order, on the
    // calling thread. NSCondition is Foundation, so no new dependency.
    //
    // AND IF THE WAIT DOES NOT COMPLETE, WE LEAK. A handle that is still
    // reachable by an in-flight C call, or a subscription whose barrier the
    // ABI refused to confirm, is never passed to tc_handle_free. The process
    // is exiting: an unfreed handle costs nothing, and a use-after-free is a
    // crash or worse. `ShutdownOutcome.leaked` says which case it was.
    private let gate = NSCondition()
    private var handle: OpaquePointer?
    private var inFlight = 0
    private var closing = false

    /// What teardown managed to do. `.leaked` is a deliberate, safe outcome,
    /// not an error to recover from -- see the note above.
    public enum ShutdownOutcome: Equatable {
        /// Everything drained; the handle was freed.
        case freed
        /// Teardown could not prove the handle was idle, so it was NOT
        /// freed. The payload is a fixed label, safe to log.
        case leaked(String)
    }

    public enum TCError: Error, Equatable, CustomStringConvertible {
        case startFailed(String)
        case previewFailed(String)
        case daemonGone
        /// The contributor has not said which session folders to watch, so
        /// the daemon refused to start and has scanned nothing.
        ///
        /// Its own case rather than a `startFailed` carrying a label,
        /// because the two lead somewhere different: this one routes to the
        /// screen that collects the folders, and every other start failure
        /// to a notice with nothing to do. Flattening them is what left the
        /// old shell with a refusal it could never clear.
        case rootsNotDeclared

        /// Another process holds this state directory's lock.
        ///
        /// Its own case for the same reason `rootsNotDeclared` is: the two
        /// lead somewhere different. This one is not a refusal to report at
        /// all -- the header calls it "not an error to repair: the daemon the
        /// contributor wants is already up" -- and it routes to `attach`.
        /// Flattening it into `startFailed` is what made the shell announce
        /// that the watcher was not running while it was running.
        case alreadyRunning

        /// Nothing is listening on the state directory's endpoint. Only
        /// `attach` produces this; a start would have said something else.
        case noDaemonListening

        /// The state directory itself could not be written or opened.
        case stateDirectoryNotWritable

        /// `daemon-settings.json` exists and this version cannot parse it.
        case settingsUnreadable

        /// The control socket could not be bound.
        case ipcBindFailed

        public var description: String {
            switch self {
            // DRAFT, NEEDS APPROVAL (2026-11-04). Rule 8: shell-local.
            case .startFailed(let msg): return "App start failed: \(msg)"
            case .previewFailed(let msg): return "tc_preview_open failed: \(msg)"
            // DRAFT, NEEDS APPROVAL (2026-11-04). Rule 8: shell-local.
            case .daemonGone: return "The app has already stopped."
            case .rootsNotDeclared:
                return """
                    This app hasn't been told which session folders to watch, and it \
                    won't guess. Nothing is being watched.
                    """
            // Every sentence below comes from `attach_copy` in the Rust
            // contributor crate, not from here: one written in this shell is
            // one the GTK and Windows shells never get. The label is the
            // fallback only when the ABI could not answer at all, which is
            // the same thing this type already does for an unrecognized one.
            case .alreadyRunning: return TCDaemon.line("already-running")
            case .noDaemonListening: return TCDaemon.line("no-daemon-listening")
            case .stateDirectoryNotWritable: return TCDaemon.line("state-directory-not-writable")
            case .settingsUnreadable: return TCDaemon.line("settings-unreadable")
            case .ipcBindFailed: return TCDaemon.line("ipc-bind-failed")
            }
        }
    }

    /// The sentence for a fixed label, falling back to the label itself if
    /// the ABI could not answer. Not a sentence authored here.
    private static func line(_ label: String) -> String {
        TCAttach.line(forLabel: label) ?? label
    }

    /// The fixed labels the C ABI reports, mapped to the cases that lead
    /// somewhere. Matched, not parsed: `trace_commons.h` documents them as
    /// fixed, content-free strings precisely so a host can branch on them,
    /// and it lists this set as complete.
    ///
    /// A label not in this table is treated as `startFailed`, which is what
    /// the header asks for: "treat an unrecognized label as equivalent to
    /// `daemon-start-failed` rather than assuming it is safe to display."
    private static let namedFailures: [String: TCError] = [
        "roots-not-declared": .rootsNotDeclared,
        "already-running": .alreadyRunning,
        "no-daemon-listening": .noDaemonListening,
        "state-directory-not-writable": .stateDirectoryNotWritable,
        "settings-unreadable": .settingsUnreadable,
        "ipc-bind-failed": .ipcBindFailed,
    ]

    /// How many calls are inside the C ABI with the handle right now.
    /// Diagnostics only -- true the instant it is read and possibly not the
    /// instant after. `shutdown` does not consult it; it waits on the
    /// condition instead.
    public var inFlightCalls: Int {
        gate.lock()
        defer { gate.unlock() }
        return inFlight
    }

    /// Runs `body` with the raw handle, or returns nil if the handle is gone
    /// or teardown has begun. Every use of the pointer in this file goes
    /// through here -- that is the whole invariant: while `body` runs, the
    /// in-flight count is nonzero, and `shutdown` cannot reach
    /// tc_handle_free while the count is nonzero.
    ///
    /// Callable from any thread. It does NOT serialize `body` against other
    /// callers, because the header explicitly permits that concurrency.
    private func withHandle<T>(_ body: (OpaquePointer) throws -> T) rethrows -> T? {
        gate.lock()
        guard !closing, let h = handle else {
            gate.unlock()
            return nil
        }
        inFlight += 1
        gate.unlock()
        defer {
            gate.lock()
            inFlight -= 1
            if inFlight == 0 { gate.broadcast() }
            gate.unlock()
        }
        return try body(h)
    }

    /// Starts the daemon against `configDir`.
    ///
    /// Never touches the real ~/.claude or ~/.codex trees, and no longer
    /// relies on the caller to have arranged that: the C ABI itself refuses
    /// to start unless both session roots are declared, reporting
    /// `roots-not-declared`, which surfaces here as
    /// `TCError.rootsNotDeclared`.
    ///
    /// `settingsJSON` is applied and durably persisted BEFORE the watcher's
    /// first tick, and the roots check runs after it -- so passing a settings
    /// object naming both folders is how a caller turns a refusal into a
    /// running daemon in one call. That is the roots screen's entire
    /// mechanism. Passing nil (the default) uses whatever is already
    /// persisted, exactly like the old initializer.
    ///
    /// Do not build `settingsJSON` by string concatenation: a folder a
    /// contributor picked can contain quotes and backslashes. Encode it.
    public convenience init(configDir: String, settingsJSON: String? = nil) throws {
        var errPtr: UnsafeMutablePointer<CChar>?
        let h: OpaquePointer? = configDir.withCString { cDir in
            withUnsafeMutablePointer(to: &errPtr) { errOut in
                if let settingsJSON {
                    return settingsJSON.withCString { cSettings in
                        tc_daemon_start_with_settings(cDir, cSettings, errOut)
                    }
                }
                return tc_daemon_start(cDir, errOut)
            }
        }
        try self.init(handleOrNil: h, errPtr: errPtr)
    }

    /// Starts the daemon for the Chat app (`tc_daemon_start_chat_only`): it
    /// never refuses on undeclared session roots, because the store is marked
    /// chat-only in memory and every undeclared session source resolves to
    /// off, so no per-user agent folder is read. A declared root is still
    /// watched. It applies no settings and writes none. Fails as `init(configDir:)`
    /// does, `alreadyRunning` included. Windows' Chat starts the same way
    /// (`TcDaemon.StartChatOnly`).
    public convenience init(chatOnlyConfigDir configDir: String) throws {
        var errPtr: UnsafeMutablePointer<CChar>?
        let h: OpaquePointer? = configDir.withCString { cDir in
            withUnsafeMutablePointer(to: &errPtr) { errOut in
                tc_daemon_start_chat_only(cDir, errOut)
            }
        }
        try self.init(handleOrNil: h, errPtr: errPtr)
    }

    /// Attach to a daemon ALREADY RUNNING in another process.
    ///
    /// This is what `TCError.alreadyRunning` is for. The daemon holding the
    /// lock may be a previous instance of this app that has not exited, or a
    /// `trace-commons-contributor daemon` under a service manager; either
    /// way it is the watcher the contributor wants, and it is reachable.
    ///
    /// The handle behaves like a started one except that it cannot stop the
    /// daemon and cannot open a redacted body preview -- see
    /// `tc_daemon_attach` in `trace_commons.h`. `isAttached` is how a caller
    /// tells, so a shell can say what it cannot do rather than failing at
    /// the moment somebody asks.
    public convenience init(attachingTo configDir: String) throws {
        var errPtr: UnsafeMutablePointer<CChar>?
        let h: OpaquePointer? = configDir.withCString { cDir in
            withUnsafeMutablePointer(to: &errPtr) { errOut in
                tc_daemon_attach(cDir, errOut)
            }
        }
        try self.init(handleOrNil: h, errPtr: errPtr, attached: true)
    }

    /// The shared tail of both initializers: turn the ABI's
    /// pointer-plus-owned-label pair into either a handle or a typed error,
    /// so the two cannot drift on how a label is read or freed.
    private init(
        handleOrNil h: OpaquePointer?,
        errPtr: UnsafeMutablePointer<CChar>?,
        attached: Bool = false
    ) throws {
        if h == nil {
            let message: String
            if let e = errPtr {
                message = String(cString: e)
                tc_string_free(e)
            } else {
                message = "unknown error"
            }
            throw Self.namedFailures[message] ?? TCError.startFailed(message)
        }
        // A successful call can still have written a label; free it rather
        // than leaking the allocation the ABI handed over.
        if let e = errPtr { tc_string_free(e) }
        self.isAttached = attached
        self.handle = h
    }

    /// Whether this handle reaches a daemon in another process.
    ///
    /// Not cosmetic: an attached handle cannot stop the daemon and cannot
    /// open a body preview, and a shell that does not know which kind it
    /// holds can only find out by trying and failing in front of somebody.
    public let isAttached: Bool

    /// Calls `method` with `paramsJSON` (a JSON object literal, e.g. "{}")
    /// and returns the daemon's JSON response as a Swift String. Never
    /// throws: per the header, tc_call never returns NULL, it returns a
    /// JSON error frame on failure.
    ///
    /// Once `shutdown` has begun this refuses with the same `unavailable`
    /// frame the ABI itself would produce for a stopped daemon, rather than
    /// racing teardown for the pointer.
    public func call(_ method: String, params paramsJSON: String = "{}") -> String {
        let result: UnsafeMutablePointer<CChar>?? = withHandle { h in
            method.withCString { cMethod in
                paramsJSON.withCString { cParams in
                    tc_call(h, cMethod, cParams)
                }
            }
        }
        // Outer optional: teardown refused us. Inner optional: the ABI
        // returned NULL, which the header says never happens.
        guard let inner = result else {
            return "{\"error\":{\"code\":\"unavailable\",\"message\":\"handle-freed\"}}"
        }
        guard let resultPtr = inner else {
            // Header guarantees this never happens, but stay defensive.
            return "{\"error\":{\"code\":\"unavailable\",\"message\":\"null-response\"}}"
        }
        defer { tc_string_free(resultPtr) }
        return String(cString: resultPtr)
    }

    // MARK: - Preview

    /// Opens the in-process preview for `entryID`: the redacted body plus a
    /// summary. This is the C ABI's deliberate content exemption -- the
    /// socket's `preview` method returns the summary only.
    ///
    /// Blocks the calling thread for the duration of the redaction pass, so
    /// callers run it off the main thread.
    public func openPreview(entryID: String) throws -> TCPreview {
        var errPtr: UnsafeMutablePointer<CChar>?
        let opened: OpaquePointer?? = withHandle { h in
            entryID.withCString { cEntry in
                withUnsafeMutablePointer(to: &errPtr) { errOut in
                    tc_preview_open(h, cEntry, errOut)
                }
            }
        }
        // Outer optional nil: the handle is gone or teardown started. The
        // redaction pass itself runs inside the gate, so the handle cannot
        // be freed underneath it.
        guard let inner = opened else { throw TCError.daemonGone }
        guard let p = inner else {
            let message: String
            if let e = errPtr {
                message = String(cString: e)
                tc_string_free(e)
            } else {
                message = "unknown error"
            }
            throw TCError.previewFailed(message)
        }
        return TCPreview(pointer: p)
    }

    /// `tc_preview_turns_json`: the turn index over the redacted body whose
    /// digest is `bodyDigest`, as JSON, or the export's refusal label. A
    /// body that is not that one is refused (`preview-body-changed`) rather
    /// than indexed. Blocks like `openPreview`, so callers run it off the
    /// main thread. Reached through `TCPreviewTurns`.
    public func previewTurns(entryID: String, bodyDigest: String) -> Result<String, TCPreviewTurns.Refusal> {
        var errPtr: UnsafeMutablePointer<CChar>?
        let raw: UnsafeMutablePointer<CChar>?? = withHandle { h in
            entryID.withCString { cEntry in
                bodyDigest.withCString { cDigest in
                    withUnsafeMutablePointer(to: &errPtr) { errOut in
                        tc_preview_turns_json(h, cEntry, cDigest, errOut)
                    }
                }
            }
        }
        // The refusal is owned whichever way the call went: freed here.
        let refusal: String? = errPtr.map { e in
            defer { tc_string_free(e) }
            return String(cString: e)
        }
        guard let inner = raw else { return .failure(TCPreviewTurns.Refusal(label: "handle-freed")) }
        guard let json = inner else {
            return .failure(TCPreviewTurns.Refusal(label: refusal ?? "null-response"))
        }
        defer { tc_string_free(json) }
        return .success(String(cString: json))
    }

    /// How many times `needle` appears in an entry's PRE-redaction session
    /// text. `nil` on error, and `nil` when the handle is gone.
    ///
    /// A COUNT, never content -- that is the whole bound of the ABI call
    /// behind this, and the reason it is allowed to read unredacted bytes at
    /// all. Takes an entry id rather than an open preview because a preview
    /// lives as long as its sheet, and an unredacted transcript must not.
    public func searchOriginal(entryID: String, needle: String) -> Int? {
        let count: Int32? = withHandle { h in
            entryID.withCString { cEntry in
                needle.withCString { cNeedle in
                    tc_search_original(h, cEntry, cNeedle)
                }
            }
        }
        guard let count, count >= 0 else { return nil }
        return Int(count)
    }

    // MARK: - Subscription

    /// Registers `handler`, invoked with each JSON event frame the daemon
    /// publishes, on a Rust background thread. `handler` must therefore do
    /// its own hop to the main actor before touching observable state; see
    /// `DaemonHost` for the one call site that does. Sendable captures must
    /// also tolerate overlapping registrations during `redeclare`, when
    /// the same handler can receive two callbacks.
    ///
    /// Returns nil if the ABI refused (NULL handle or a stopped daemon --
    /// token 0 is never valid).
    ///
    /// `accepts` names the opt-in events this subscriber can render, such as
    /// `reengage_due` (`tc_subscribe_with_accepts`, which forwards them on
    /// an attached handle's socket too). Empty declares none and is exactly
    /// `tc_subscribe`: a subscriber that cannot draw an opt-in event never
    /// receives one, and the daemon never counts it as a renderer.
    public func subscribe(accepts: [String] = [], _ handler: @escaping @Sendable (String) -> Void) -> TCSubscription? {
        // ctx must stay alive until tc_unsubscribe RETURNS, per the header's
        // SUBSCRIPTION LIFETIME rule -- retained here, released only by a
        // tc_unsubscribe that we confirmed was not refused.
        let box = TCCallbackBox(handler)
        let ctx = Unmanaged.passRetained(box).toOpaque()
        let token = register(ctx, accepts: accepts)
        // Refused by teardown: no subscription was ever registered, so no
        // callback can fire and the ctx retain is ours to drop.
        if token == 0 {
            Unmanaged<TCCallbackBox>.fromOpaque(ctx).release()
            return nil
        }
        return TCSubscription(token: token, ctx: ctx)
    }

    /// Changes what `subscription` declares to `accepts`, keeping its
    /// handler, and answers the subscription that now stands -- or nil if
    /// the ABI refused, when `subscription` still stands unchanged.
    ///
    /// The two paths differ, and only this type knows which it is on:
    ///
    /// - Attached: there is one event sink per connection, a repeat
    ///   `subscribe` replaces it and its declaration (the IPC contract's
    ///   rule), and any `tc_unsubscribe` clears the sink whatever the token.
    ///   So the same handler is subscribed again and the old token is NOT
    ///   unsubscribed; a second subscription beside it would take its
    ///   frames instead.
    /// - In process: the handler is registered anew with the new
    ///   declaration first, then the old registration is ended, so there is
    ///   never a moment with none. A frame published inside that window can
    ///   reach the handler twice.
    public func redeclare(_ subscription: TCSubscription, accepts: [String]) -> TCSubscription? {
        let ctx = subscription.ctx
        if isAttached {
            let token = register(ctx, accepts: accepts)
            return token == 0 ? nil : TCSubscription(token: token, ctx: ctx)
        }
        // The new registration holds its own retain on the same ctx; ending
        // the old one releases the old retain.
        _ = Unmanaged<TCCallbackBox>.fromOpaque(ctx).retain()
        let token = register(ctx, accepts: accepts)
        if token == 0 {
            Unmanaged<TCCallbackBox>.fromOpaque(ctx).release()
            return nil
        }
        unsubscribe(subscription)
        return TCSubscription(token: token, ctx: ctx)
    }

    /// The C trampoline every subscription registers: `ctx` is a retained
    /// `TCCallbackBox`.
    private static let callback: @convention(c) (UnsafePointer<CChar>?, UnsafeMutableRawPointer?) -> Void = {
        eventJSON, ctx in
        guard let eventJSON, let ctx else { return }
        let box = Unmanaged<TCCallbackBox>.fromOpaque(ctx).takeUnretainedValue()
        // The event_json pointer is borrowed for this call only, so it is
        // copied into a Swift String before anything else.
        box.handler(String(cString: eventJSON))
    }

    /// Registers `ctx` with `accepts` declared; 0 when refused.
    private func register(_ ctx: UnsafeMutableRawPointer, accepts: [String]) -> UInt64 {
        let callback = Self.callback
        let acceptsJSON = accepts.isEmpty
            ? nil
            : (try? JSONEncoder().encode(accepts)).map { String(decoding: $0, as: UTF8.self) }
        let registered: UInt64? = withHandle { h in
            if let acceptsJSON {
                return acceptsJSON.withCString { tc_subscribe_with_accepts(h, $0, callback, ctx) }
            }
            return tc_subscribe(h, callback, ctx)
        }
        return registered ?? 0
    }

    /// Cancels `subscription` and releases its ctx.
    ///
    /// `tc_unsubscribe` returns void and, per the header, refuses SILENTLY
    /// when called from a thread that is inside any tokio runtime context --
    /// including a host's own unrelated runtime. A host that assumed success
    /// would free ctx while callbacks can still fire. So the prior
    /// `tc_last_error` value is noted first, and a NEW error after the call
    /// means the barrier did not hold: ctx is kept alive, the token stays
    /// valid, and this returns false so the caller can retry from a plain
    /// thread.
    ///
    /// The pre/post comparison is the best a thread-local, last-error-only
    /// surface allows -- a genuinely identical error string recorded by the
    /// refusal would read as stale. Call this from a plain thread (the main
    /// thread qualifies; Swift's cooperative pool is not a tokio runtime).
    @discardableResult
    public func unsubscribe(_ subscription: TCSubscription) -> Bool {
        let confirmed: Bool? = withHandle { h in
            Self.attemptUnsubscribe(h, subscription)
        }
        guard confirmed == true else { return false }
        Unmanaged<TCCallbackBox>.fromOpaque(subscription.ctx).release()
        return true
    }

    /// One tc_unsubscribe attempt against a handle the caller has already
    /// established is live. Returns whether the barrier held; does NOT
    /// release ctx -- that is the caller's decision, because only the caller
    /// knows whether it is done retrying.
    private static func attemptUnsubscribe(
        _ h: OpaquePointer,
        _ subscription: TCSubscription
    ) -> Bool {
        let before = tc_last_error().map { String(cString: $0) }
        tc_unsubscribe(h, subscription.token)
        let after = tc_last_error().map { String(cString: $0) }
        if let after, after != before { return false }
        return true
    }

    // MARK: - Teardown

    /// Stops the daemon loop. Idempotent. Does NOT end subscriptions and is
    /// not a synchronization point for them -- unsubscribe first. A no-op
    /// once `shutdown` has begun, which already stops the daemon itself.
    public func stop() {
        _ = withHandle { h in tc_daemon_stop(h) }
    }

    /// Ordered teardown: refuse new calls, wait for in-flight calls to
    /// leave, unsubscribe (the ABI's only real barrier), stop, free.
    ///
    /// MUST be called from a plain thread that is not inside a tokio runtime
    /// and not inside a tc_subscribe callback. The main thread qualifies;
    /// Swift's cooperative pool is not a tokio runtime.
    ///
    /// Blocks the calling thread for up to `drainTimeout` plus
    /// `unsubscribeTimeout`, plus at most 3 seconds inside `tc_daemon_stop`
    /// (2) and `tc_handle_free` (1), which stop waiting on a daemon pass
    /// that is still running (TEARDOWN BOUNDS in the header). That is the
    /// point: teardown that does not block
    /// is teardown that does not know whether it is safe to free. The
    /// previous implementation slept a fixed 200ms and freed regardless,
    /// which is the defect this replaces -- a sleep is a guess, and a guess
    /// that loses is a use-after-free.
    ///
    /// Returns `.leaked` -- WITHOUT freeing -- if either wait fails. See the
    /// note at the top of this type for why leaking is the correct answer.
    @discardableResult
    public func shutdown(
        unsubscribing subscription: TCSubscription? = nil,
        drainTimeout: TimeInterval = 3.0,
        unsubscribeTimeout: TimeInterval = 2.0
    ) -> ShutdownOutcome {
        gate.lock()
        if closing || handle == nil {
            // A second call. The first one either freed the handle or
            // deliberately leaked it; either way there is nothing here to
            // do, and re-entering teardown is exactly the concurrent-free
            // the header forbids.
            gate.unlock()
            return .freed
        }
        closing = true
        let deadline = Date().addingTimeInterval(drainTimeout)
        while inFlight > 0 {
            if !gate.wait(until: deadline) { break }
        }
        let drained = inFlight == 0
        let h = handle
        // Nulled under the lock whatever happens next: no Swift path may
        // reach this pointer again, freed or leaked.
        handle = nil
        gate.unlock()

        guard let h else { return .freed }
        guard drained else {
            // A call is still inside the C ABI with this pointer. Freeing it
            // now is the use-after-free. Leak it.
            return .leaked("in-flight-calls-did-not-drain")
        }

        if let subscription {
            // The main thread is not inside a tokio runtime, so the first
            // attempt should hold. If the ABI refuses anyway (it refuses
            // silently, hence the tc_last_error comparison inside
            // attemptUnsubscribe), retry once on a genuinely fresh thread
            // and JOIN it -- with a deadline, because tc_unsubscribe blocks
            // until the callback is guaranteed not to fire again and we
            // cannot let a hung callback hang app termination.
            var confirmed = Self.attemptUnsubscribe(h, subscription)
            if !confirmed {
                confirmed = Self.retryUnsubscribeOnPlainThread(
                    h,
                    subscription,
                    timeout: unsubscribeTimeout
                )
            }
            guard confirmed else {
                // The barrier did not hold, or we stopped waiting for it. A
                // callback can still fire, using ctx and the handle. So ctx
                // is NOT released and the handle is NOT freed. If the retry
                // thread is still running it is operating on a pointer that
                // stays valid forever, which is precisely why leaking is
                // safe here.
                return .leaked("unsubscribe-not-confirmed")
            }
            Unmanaged<TCCallbackBox>.fromOpaque(subscription.ctx).release()
        }

        // Sequential, on this one thread: tc_daemon_stop must not run
        // concurrently with tc_handle_free, and nothing else can reach `h`
        // now.
        tc_daemon_stop(h)
        tc_handle_free(h)
        return .freed
    }

    /// Retries `attemptUnsubscribe` on a new plain Thread and waits for it,
    /// bounded. A Thread rather than a task or a queue on purpose: the
    /// header's refusal check is "am I inside any tokio runtime context",
    /// which is thread-local, so the retry has to be a thread that has
    /// demonstrably never entered one.
    private static func retryUnsubscribeOnPlainThread(
        _ h: OpaquePointer,
        _ subscription: TCSubscription,
        timeout: TimeInterval
    ) -> Bool {
        let done = NSCondition()
        // A reference box rather than captured `var`s: the retry thread can
        // outlive this function (that is the whole timeout case), and a
        // class the box and this frame share keeps that legal instead of
        // mutating a stack variable from two threads.
        let state = UnsubscribeRetryState()
        // Both the handle and the subscription cross a thread boundary
        // here on purpose, which is exactly what the header asks for (a
        // plain thread with no runtime context). `SendableHandle` states
        // that intent rather than leaving it to a warning: `h` is not freed
        // by anyone while this retry can still run -- shutdown either
        // confirms the retry and frees afterwards, or gives up and leaks.
        let carried = SendableHandle(raw: h, subscription: subscription)
        let thread = Thread {
            let ok = attemptUnsubscribe(carried.raw, carried.subscription)
            done.lock()
            state.result = ok
            state.finished = true
            done.broadcast()
            done.unlock()
        }
        thread.start()

        let deadline = Date().addingTimeInterval(timeout)
        done.lock()
        while !state.finished {
            if !done.wait(until: deadline) { break }
        }
        let outcome = state.finished ? state.result : false
        done.unlock()
        return outcome
    }

    /// Kept for callers that never subscribed (the FFI demo). Same drain and
    /// same leak-rather-than-free rule as `shutdown`.
    @discardableResult
    public func close() -> ShutdownOutcome {
        shutdown()
    }

    deinit {
        // Best-effort only, and deliberately timid: a host should call
        // shutdown() explicitly, as AppModel.shutdown() does. Anything that
        // was still using the handle would have kept this object alive, so
        // reaching deinit with work in flight should be impossible -- but if
        // the counters say otherwise, leak rather than free.
        gate.lock()
        let h = handle
        let idle = inFlight == 0 && !closing
        handle = nil
        gate.unlock()
        guard let h, idle else { return }
        tc_daemon_stop(h)
        tc_handle_free(h)
    }
}

/// The handle plus subscription, moved to the retry thread. Unchecked
/// because a raw C pointer carries no Swift-visible ownership: the safety
/// argument is the leak-rather-than-free rule on `TCDaemon.shutdown`, not
/// anything the compiler can see.
private struct SendableHandle: @unchecked Sendable {
    let raw: OpaquePointer
    let subscription: TCSubscription
}

/// Shared state for the bounded unsubscribe retry. Every field is read and
/// written only while that retry's own NSCondition is held.
private final class UnsubscribeRetryState: @unchecked Sendable {
    var finished = false
    var result = false
}

/// Heap box carrying a Swift closure across the C `void* ctx` boundary. A C
/// function pointer cannot capture, so the closure has to travel this way.
final class TCCallbackBox {
    let handler: @Sendable (String) -> Void
    init(_ handler: @escaping @Sendable (String) -> Void) {
        self.handler = handler
    }
}

/// A live subscription token plus the retained ctx it was registered with.
/// Opaque on purpose: only `TCDaemon.unsubscribe` may release the ctx, and
/// only after the ABI confirms the barrier held.
public final class TCSubscription {
    internal let token: UInt64
    internal let ctx: UnsafeMutableRawPointer

    internal init(token: UInt64, ctx: UnsafeMutableRawPointer) {
        self.token = token
        self.ctx = ctx
    }
}
