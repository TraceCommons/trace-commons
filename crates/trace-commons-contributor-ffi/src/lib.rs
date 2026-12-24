//! The C ABI for `trace-commons-contributor`'s background daemon.
//!
//! A native application shell (SwiftUI on macOS, WinUI on Windows, GTK on
//! Linux) hosts the daemon loop in-process rather than shipping and
//! notarizing a second binary. This crate is the seam: it wraps the existing
//! Rust daemon (`trace_commons_contributor::daemon`) behind a small `extern
//! "C"` surface callable from Swift via a bridging header and from C# via
//! P/Invoke, and it contains no logic of its own beyond that translation.
//!
//! # Ownership rule (stated once, obeyed everywhere)
//!
//! Every `char*` **returned** by this library is owned by the caller and
//! freed with [`tc_string_free`]. Every `const char*` is **borrowed** and
//! valid only until the handle that owns it (`tc_handle` or `tc_preview`) is
//! freed. There are no other lifetime rules anywhere in this crate.
//!
//! `tc_daemon_start` returns a `tc_handle*`; `tc_daemon_stop` tears the
//! running daemon down but does **not** free that pointer (a concurrent
//! `tc_call`/`tc_preview_open`/`tc_subscribe` on another thread stays valid
//! and simply observes the daemon as stopped, rather than dereferencing
//! freed memory); [`tc_handle_free`] is the only function that reclaims it,
//! and -- like every free function here -- must not be called concurrently
//! with any other call still using the same pointer.
//!
//! # Panic safety
//!
//! Every exported function wraps its body in [`std::panic::catch_unwind`]
//! via the [`guard`] helper. A Rust panic must never unwind across the FFI
//! boundary into Swift, C#, or C -- that is undefined behaviour on every one
//! of those callers. A caught panic becomes an ordinary error string, and
//! every step that follows catching it -- building that string, writing an
//! out-param -- is audited (see each such call site) not to itself panic,
//! so nothing after the `catch_unwind` boundary can defeat it either.
//!
//! # What never crosses this boundary
//!
//! No path, token, URL, or trace/session content appears in any error
//! string returned by this crate. The daemon's own hash-only / label-only
//! discipline (see the workspace root `CLAUDE.md`) applies here exactly as
//! it does at the socket: several of the daemon crate's own internal error
//! messages embed filesystem paths for CLI/local-stderr consumption (e.g.
//! `ConfigStore::open`, `daemon::start_embedded`'s lock-file context), which
//! is fine for that surface but not safe to forward verbatim across a
//! language boundary a GUI might log or display. [`guard`] therefore
//! discards the underlying `anyhow::Error`'s `Display` text by default and
//! substitutes a fixed label; [`guard_forwarding`] is the explicit,
//! documented-per-call-site opt-in for a closure every one of whose error
//! paths is already known to produce a fixed, safe label.
//!
//! ## The preview exemption
//!
//! [`tc_preview_body`] **is** trace content, and that is deliberate. It is
//! the single exemption to the rule above, and it exists because a
//! contributor cannot consent to sending something they cannot see -- an
//! approval given against a size and a project name is not an informed one.
//! The exemption is bounded, and the bounds are the whole point:
//!
//! * **Post-redaction only.** The body is whatever the real redaction
//!   pipeline produced; raw session text never reaches this boundary.
//! * **Only for an entry the caller already holds.** It is reachable only
//!   through a `tc_preview*` the caller opened for a specific `entry_id`;
//!   there is no bulk or ambient content read.
//! * **Never onward.** It is never written to a log line, an audit entry, a
//!   history record, notification text, or a receipt. Nothing in this crate
//!   or the daemon copies it into any of those.
//!
//! Opening a preview also has a **side effect at rest**: the daemon writes
//! the redacted envelope it just built into the contributor's own 0700
//! state directory (0600, atomic) and the upload then sends exactly those
//! bytes, so that what was shown here and what leaves the machine cannot
//! diverge through a privacy filter that does not reproduce its own output.
//! Those bytes are post-redaction, one file per previewed entry, capped by
//! the envelope size limit, deleted as soon as the entry resolves, and
//! removed on logout. They never come back across this ABI: the only
//! content this boundary serves is the body returned to the caller who
//! asked for it.
//!
//! Everywhere else the rule remains absolute: no path, token, URL, or trace
//! content in any other returned string, on any error path, at any time.
//!
//! Preview content is also held to a stricter rule than "no *raw*
//! path/token": [`tc_preview_open`] fails outright, rather than silently
//! editing the text, if the body contains a byte that cannot cross the
//! boundary as `char*` (a NUL) -- preview exists precisely so it can never
//! disagree with what an upload sends, and a silently-truncated-or-stripped
//! body would violate that guarantee without telling anyone.

// `tc_handle` / `tc_preview` are named to match the C header
// (`include/trace_commons.h`) and the Swift/C# callers that bind to it
// verbatim, not Rust naming conventions.
#![allow(non_camel_case_types)]
// Dedicated C ABI boundary crate (`extern "C"` exports and pointer marshaling);
// crate-level `unsafe_code = "deny"` and `unsafe_op_in_unsafe_fn = "forbid"`
// govern the package while allowing the C ABI implementation here.
#![allow(unsafe_code)]

mod insights;
pub use insights::{tc_insights_call, tc_insights_copy_json};
mod mission_drafts;
pub use mission_drafts::tc_mission_drafts_call;
mod nudge;
pub use nudge::{tc_nudge_copy_json, tc_nudge_digest_help_json, tc_nudge_entry_tags_json};

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::UnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use trace_commons_contributor::config::{ConfigStore, OtherChannelStateDir};
use trace_commons_contributor::daemon::attached::{AttachError, AttachedDaemon};
use trace_commons_contributor::daemon::ipc::{self, ERR_BAD_PARAMS, Response};
use trace_commons_contributor::daemon::settings::{
    DaemonSettings, apply_settings_object, roots_declared,
};
use trace_commons_contributor::daemon::{EmbeddedDaemon, StartFailure};

/// Catches a panic; on an ordinary `Err`, returns a fixed, content-free
/// label rather than forwarding the underlying `anyhow::Error`'s `Display`
/// text, which might embed a path or other content unsafe to cross this
/// boundary (see the module doc). This is the default every call site
/// should use.
fn guard<T>(f: impl FnOnce() -> anyhow::Result<T> + UnwindSafe) -> Result<T, String> {
    guard_with(f, |_e| "operation-failed".to_string())
}

/// Like [`guard`], but forwards the underlying error's `Display` text
/// instead of a fixed label. Only for a closure every one of whose error
/// paths is already known, and documented at the call site, to produce a
/// fixed, safe label of its own -- so that forwarding it verbatim is exactly
/// as safe as [`guard`]'s default, not a way to route around it.
fn guard_forwarding<T>(f: impl FnOnce() -> anyhow::Result<T> + UnwindSafe) -> Result<T, String> {
    guard_with(f, |e| format!("{e:#}"))
}

fn guard_with<T>(
    f: impl FnOnce() -> anyhow::Result<T> + UnwindSafe,
    on_err: impl FnOnce(anyhow::Error) -> String,
) -> Result<T, String> {
    match std::panic::catch_unwind(f) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(on_err(e)),
        // A Rust panic must never unwind into Swift, C#, or C.
        Err(_) => Err("panic".to_string()),
    }
}

/// Shared panic tail for string exports whose closures handle ordinary
/// business errors themselves. Preserve their existing NULL/owned-error
/// convention without forwarding panic payloads across the C boundary.
/// Callers must uphold their exported function's writable `err` contract.
fn guarded_string(
    err: *mut *mut c_char,
    f: impl FnOnce() -> anyhow::Result<*mut c_char> + UnwindSafe,
) -> *mut c_char {
    guard(f).unwrap_or_else(|_| {
        set_last_error("panic");
        if !err.is_null() {
            unsafe { *err = to_owned_cstring("panic") };
        }
        std::ptr::null_mut()
    })
}

/// Like [`guarded_string`], for the exported functions with no `*err`
/// out-param.
fn guarded_string_no_err(
    f: impl FnOnce() -> anyhow::Result<*mut c_char> + UnwindSafe,
) -> *mut c_char {
    guard(f).unwrap_or_else(|_| {
        set_last_error("panic");
        std::ptr::null_mut()
    })
}

/// [`guarded_string`]'s panic tail for the exports that do not return an
/// owned string: the `i32` status and tone codes, and the `*mut tc_handle`
/// the daemon starts return. `sentinel` is the value that export documents
/// for a caught panic -- `-1`, `TC_WITNESS_STATE_UNREADABLE`,
/// `TC_WITNESS_TONE_REFUSED`, a NULL handle -- and it is per-call precisely
/// because those differ, and because each one is the fail-closed direction
/// for its own surface. Only a caught panic reaches this tail: every
/// converted closure turns its own business refusals into `Ok(..)` first, so
/// an ordinary refusal keeps the label it set and is never reclassified.
/// Callers must uphold their exported function's writable `err` contract.
fn guarded_scalar<T>(
    err: *mut *mut c_char,
    sentinel: T,
    f: impl FnOnce() -> anyhow::Result<T> + UnwindSafe,
) -> T {
    guard(f).unwrap_or_else(|_| {
        // `set_last_error`/`to_owned_cstring` are audited not to panic (see
        // their doc comments), so this tail cannot recurse.
        set_last_error("panic");
        if !err.is_null() {
            unsafe { *err = to_owned_cstring("panic") };
        }
        sentinel
    })
}

/// Like [`guarded_scalar`], for the exported functions with no `*err`
/// out-param, which report a caught panic through [`tc_last_error`] and
/// their sentinel alone.
fn guarded_scalar_no_err<T>(sentinel: T, f: impl FnOnce() -> anyhow::Result<T> + UnwindSafe) -> T {
    guard(f).unwrap_or_else(|_| {
        set_last_error("panic");
        sentinel
    })
}

thread_local! {
    static LAST_ERROR: std::cell::RefCell<Option<CString>> = const { std::cell::RefCell::new(None) };
}

/// Records `label` as this thread's last error. Uses `try_with`, not
/// `with`: a thread whose thread-local storage is already being torn down
/// (most notably during process/thread exit, when a `Drop` impl elsewhere
/// happens to call into this crate) would otherwise make `.with()` panic on
/// an ordinary error-reporting path -- exactly the kind of panic
/// `catch_unwind` is here to prevent, so the thing preventing it must not
/// itself be a fresh source of one. On that failure this is a silent no-op:
/// there is no thread-local left to record into, and no safe way to make
/// one.
fn set_last_error(label: &str) {
    let c = CString::new(sanitize_for_c(label)).unwrap_or_else(|_| CString::new("error").unwrap());
    let _ = LAST_ERROR.try_with(|cell| *cell.borrow_mut() = Some(c));
}

/// Strips embedded NULs, which cannot appear in a C string. Used only for
/// strings this crate constructs itself (fixed labels, JSON frames it
/// builds) -- never for preview content, which fails instead of being
/// silently edited; see [`tc_preview_open`].
fn sanitize_for_c(s: &str) -> String {
    s.replace('\0', "")
}

/// Allocate an owned, caller-freed C string from `s`, on the caller's
/// behalf, and register it so [`tc_string_free`] can detect a double-free
/// or a pointer of the wrong allocation kind rather than acting on it
/// blindly. Used for every `char*` this crate returns except
/// `tc_preview_open`'s body/summary (owned by the `tc_preview`, not
/// separately allocated).
fn to_owned_cstring(s: &str) -> *mut c_char {
    let ptr = CString::new(sanitize_for_c(s))
        .unwrap_or_else(|_| CString::new("encoding-error").unwrap())
        .into_raw();
    registry_insert(ptr as usize, AllocKind::String);
    ptr
}

/// Build a `Response`-shaped JSON error frame with a fixed code, using the
/// real `ipc::Response`/`ipc::IpcError` types (not a hand-rolled
/// `serde_json::json!` of the same shape) so this crate's synthesized
/// frames -- malformed params, null pointers -- cannot drift from what
/// `handle_local` actually serializes.
fn error_frame(code: &str, message: &str) -> String {
    let response = Response::err(0, code, message);
    serde_json::to_string(&response).unwrap_or_else(|_| {
        format!(
            "{{\"id\":0,\"error\":{{\"code\":\"{}\",\"message\":\"serialize-failed\"}}}}",
            code.replace('"', "")
        )
    })
}

// --- Allocation registry: double-free / cross-type-free / foreign-pointer
// detection --------------------------------------------------------------
//
// Every pointer this crate hands out is registered here on allocation and
// removed on free. A free function that receives a pointer not currently
// registered under its own kind -- because it was never one of ours,
// because it was already freed, or because it is a `tc_handle*` handed to
// `tc_preview_free` (or similar) -- refuses rather than acting on it: with
// only a raw pointer and no type information at the FFI boundary (Swift
// `OpaquePointer` / C# `IntPtr` give the caller no compiler help here),
// blindly calling `Box::from_raw`/`CString::from_raw` on the wrong
// allocation is undefined behaviour, not a catchable error. Turning it into
// a `tc_last_error` label plus a no-op is the only options available at
// this boundary.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AllocKind {
    String,
    Handle,
    Preview,
    Compute,
}

mod compute;
pub use compute::*;

static REGISTRY: LazyLock<Mutex<HashMap<usize, AllocKind>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Records `ptr` as a live allocation of `kind`.
///
/// Recovers from a poisoned mutex the same way `registry_take` and
/// `registry_is` do. Dropping the insert instead used to cost a leak -- the
/// allocation still worked, only its free was refused as unknown. Now that
/// the six borrowing entry points consult the registry too, a dropped insert
/// would hand the caller a handle that every one of them refuses forever, so
/// the one accessor that silently gave up is the one that can least afford
/// to.
fn registry_insert(ptr: usize, kind: AllocKind) {
    let mut r = match REGISTRY.lock() {
        Ok(r) => r,
        Err(p) => p.into_inner(),
    };
    r.insert(ptr, kind);
}

/// Removes `ptr` from the registry if, and only if, it is currently
/// registered as `kind`. `Ok(())` means the normal drop that follows is
/// acting on a real, live allocation of the right type. `Err(label)` means
/// deallocating would be a double-free, a cross-type free, or a pointer
/// this crate never allocated -- the caller must not proceed.
fn registry_take(ptr: usize, kind: AllocKind) -> Result<(), &'static str> {
    let mut r = match REGISTRY.lock() {
        Ok(r) => r,
        Err(p) => p.into_inner(),
    };
    // Inspect BEFORE removing. `remove` first would delete the entry and
    // only then report the mismatch, so a refused cross-type free would
    // unregister a live allocation: the pointer stays valid but every
    // `registry_is` check on it fails from then on, and its real free is
    // refused as unknown. A refusal must leave the registry untouched.
    match r.entry(ptr) {
        std::collections::hash_map::Entry::Occupied(found) if *found.get() == kind => {
            found.remove();
            Ok(())
        }
        std::collections::hash_map::Entry::Occupied(_) => Err("cross-type-free"),
        std::collections::hash_map::Entry::Vacant(_) => Err("double-free-or-unknown-pointer"),
    }
}

/// Whether `ptr` is currently registered under `kind`, without removing it.
///
/// This is what the borrowing accessors (`tc_preview_body`,
/// `tc_preview_summary_json`, `tc_preview_search`) consult before they
/// dereference, and what `handle_pointer_is_live` consults on behalf of
/// the six `tc_handle*` entry points that borrow rather than free a
/// handle (`tc_daemon_stop`, `tc_call`, `tc_subscribe`, `tc_unsubscribe`,
/// `tc_preview_open`, `tc_preview_turns_json`). Without it they trusted
/// the caller's pointer outright, so a stale (already-freed) or
/// cross-type pointer was a use-after-free or a type confusion rather
/// than the fixed error the rest of this ABI promises.
///
/// What this can and cannot guarantee, stated honestly:
///
/// * It **can** reject a pointer this crate never allocated, one already
///   passed to its free function, and one allocated as a different kind.
/// * It **cannot** make a concurrent free safe. Between this check and the
///   dereference that follows, another thread calling `tc_preview_free` can
///   deallocate the object; the registry entry is a `usize`, not shared
///   ownership of the allocation. The ABI contract is therefore unchanged:
///   a `tc_preview*` must not be freed while another thread is inside an
///   accessor for it. The registry narrows accidental misuse to a clean
///   error; it does not replace the caller's ownership discipline.
/// * A freed address can also be *reused* by a later allocation of the same
///   kind, in which case the check passes for a pointer whose original
///   object is gone. That is inherent to address-keyed bookkeeping.
fn registry_is(ptr: usize, kind: AllocKind) -> bool {
    let r = match REGISTRY.lock() {
        Ok(r) => r,
        Err(p) => p.into_inner(),
    };
    r.get(&ptr) == Some(&kind)
}

/// A fixed, safe label for any failure whose underlying `anyhow::Error`
/// might embed a filesystem path (state-directory or lock-file operations).
/// See the module doc's "What never crosses this boundary" section.
const ERR_DAEMON_START_FAILED: &str = "daemon-start-failed";

/// The contributor has not said which session folders to watch, so the
/// daemon will not start and has scanned nothing.
///
/// Distinct from `ERR_DAEMON_START_FAILED` on purpose. That label is
/// deliberately opaque because the failures behind it may embed a path;
/// this one is a fixed, content-free fact about configuration, and the
/// application shells have to tell the two apart -- a roots refusal routes
/// the contributor to the roots screen, every other start failure to the
/// generic notice. Flattening this into `daemon-start-failed` would leave
/// the shells guessing, and the only screen that can clear the refusal
/// unreachable.
const ERR_ROOTS_NOT_DECLARED: &str = "roots-not-declared";

/// Fixed labels for the start failures the daemon can name, each mapped from
/// a [`StartFailure`] variant rather than from the error's prose.
///
/// Every one exists because a contributor facing it has a different next
/// action. `ERR_DAEMON_START_FAILED` remains for everything else, and remains
/// opaque for the reason `finish_daemon_start` documents -- these are not a
/// relaxation of that rule but the cases where a fixed, content-free fact can
/// be stated without carrying any part of the underlying error across.
const ERR_ALREADY_RUNNING: &str = "already-running";
const ERR_STATE_DIR_NOT_WRITABLE: &str = "state-directory-not-writable";
const ERR_SETTINGS_UNREADABLE: &str = "settings-unreadable";
const ERR_IPC_BIND_FAILED: &str = "ipc-bind-failed";

/// The fixed label for a start failure, or `ERR_DAEMON_START_FAILED` when the
/// daemon did not name one.
///
/// Matches on the typed variant, never on the error text: the `anyhow` chain
/// behind these embeds state-directory and lock-file paths, and reading it to
/// decide a label is one careless `format!` away from forwarding them.
fn start_failure_label(err: &anyhow::Error) -> &'static str {
    match err.downcast_ref::<StartFailure>() {
        Some(StartFailure::AlreadyRunning) => ERR_ALREADY_RUNNING,
        Some(StartFailure::StateDirectoryNotWritable) => ERR_STATE_DIR_NOT_WRITABLE,
        Some(StartFailure::SettingsUnreadable) => ERR_SETTINGS_UNREADABLE,
        Some(StartFailure::IpcBindFailed) => ERR_IPC_BIND_FAILED,
        None => ERR_DAEMON_START_FAILED,
    }
}

/// Whether this store's persisted settings declare both session roots, as
/// `daemon::settings::roots_declared` defines it -- the single definition of
/// the rule, deliberately not restated here.
///
/// A settings file that cannot be read is NOT reported as a roots refusal:
/// the contributor's answer to "which folders?" is unknown rather than
/// absent, and pointing them at the roots screen would be a guess. It falls
/// through to the opaque start failure instead, which is also what
/// `start_embedded` would have produced from the same unreadable file.
fn roots_refusal(store: &ConfigStore) -> Option<&'static str> {
    let settings = DaemonSettings::load(store).ok()?;
    if roots_declared(&settings) {
        None
    } else {
        Some(ERR_ROOTS_NOT_DECLARED)
    }
}

/// The daemon that is actually running: the pieces `daemon::start_embedded`
/// returns, plus the `JoinHandle` for the supervise-loop task this crate
/// spawns itself (see `daemon::run_supervisor`'s doc for why `tc_handle`,
/// not the daemon crate, owns that task).
struct RunningDaemon {
    embedded: EmbeddedDaemon,
    supervisor: tokio::task::JoinHandle<anyhow::Result<()>>,
}

/// The daemon handle: an owned tokio runtime plus the running daemon's
/// shared state and background task handles.
///
/// `tc_daemon_start` returns `Box::into_raw(Box::new(tc_handle { .. }))`.
/// `tc_daemon_stop` tears the daemon down (idempotent, safe from any
/// thread) without freeing this allocation; `tc_handle_free` is the only
/// function that does, and must not race a call still using the handle.
pub struct tc_handle {
    rt: tokio::runtime::Runtime,
    /// Set when this handle reaches a daemon in ANOTHER process over the
    /// socket, instead of owning one in this one.
    ///
    /// The two backings are exclusive: `running` is always `None` on an
    /// attached handle and `attached` is always `None` on an embedded one.
    /// Every function that reads the daemon checks this first, because an
    /// attached handle has no `DaemonShared` to borrow -- `shared_of` would
    /// report it as stopped, which is the exact false statement this whole
    /// path exists to stop making.
    ///
    /// An attached handle still owns `rt`: nothing in it needs a runtime,
    /// but `tc_handle_free`'s contract is written around a handle owning
    /// one, and a handle that sometimes did not would make that contract
    /// conditional for no gain.
    attached: Option<Arc<AttachedDaemon>>,
    /// `None` once the daemon has been claimed for teardown -- by
    /// `tc_daemon_stop`, or implicitly by `tc_handle_free` tearing it down
    /// before freeing. Deliberately a plain `Option` and not a
    /// `Running/TearingDown/Stopped` state machine with a `Condvar`: see
    /// `stop_embedded`'s doc for why making a second concurrent stop *wait*
    /// for the first caller's teardown is unsound here.
    running: Mutex<Option<RunningDaemon>>,
    subscriptions: Mutex<HashMap<u64, tokio::task::JoinHandle<()>>>,
    next_subscription: AtomicU64,
    /// `false` from the moment `stop_embedded` claims `running` until its
    /// teardown thread has seen the supervisor end and closed the daemon.
    /// `true` otherwise, including on a handle that never ran one.
    ///
    /// `stop_embedded` stops waiting after [`STOP_WAIT_BOUND`] and leaves
    /// that thread running; `tc_handle_free` reads this to decide whether it
    /// may shut the runtime down or must leak it so the abandoned pass can
    /// finish (see `tc_handle_free`).
    teardown_finished: Arc<AtomicBool>,
}

/// Borrow the running daemon's shared state, or `None` if it has been
/// stopped (or has been claimed for teardown by a concurrent stop). The one
/// place `tc_call`, `tc_preview_open`, and `tc_subscribe` all read
/// `handle.running` from, so they agree on what "stopped" means.
///
/// `shared.shutdown` counts as stopped too, not only `running == None`.
/// A host can reach the daemon's own `"shutdown"` method through
/// `tc_call(h, "shutdown", "{}")`, which sets that flag and ends the
/// supervise loop but never touches `handle.running` -- so without this
/// check the handle stayed "running" over a daemon that was not: a
/// subsequent `tc_subscribe` returned a nonzero, documented-as-success
/// token for a task that exits on its very first poll, and `status` kept
/// reporting a healthy daemon. An undetectable zombie. Reading the flag
/// here, rather than special-casing `"shutdown"` in `tc_call`, keeps one
/// definition of "stopped" for all three entry points.
/// The attached daemon behind this handle, if it has one.
fn attached_of(handle: &tc_handle) -> Option<Arc<AttachedDaemon>> {
    handle.attached.as_ref().map(Arc::clone)
}

fn shared_of(handle: &tc_handle) -> Option<Arc<ipc::DaemonShared>> {
    let running = handle.running.lock().unwrap_or_else(|p| p.into_inner());
    let shared = running.as_ref().map(|r| Arc::clone(&r.embedded.shared))?;
    if shared.shutdown.load(Ordering::Relaxed) {
        return None;
    }
    Some(shared)
}

/// Opaque preview handle returned by `tc_preview_open`.
pub struct tc_preview {
    body: CString,
    summary_json: CString,
}

/// Build a running `tc_handle` from an already-open `ConfigStore` -- the
/// common tail shared by `tc_daemon_start` and
/// `tc_daemon_start_with_settings` once each has finished its own preamble
/// (nothing, for the former; applying `settings_json`, for the latter). Kept
/// as one function so the two entry points cannot drift on how the runtime,
/// `start_embedded`, and the supervisor task get wired together.
fn start_daemon_handle(store: ConfigStore) -> anyhow::Result<tc_handle> {
    // The app's stdout and stderr go nowhere, so a panic here (IronWire's
    // proxy runs on this runtime) would leave no trace. This records its
    // location, never its message; see `daemon::diagnostics_log`. This
    // crate's own test builds skip it (see the `test-keep-panic-messages`
    // feature) so their assertion messages survive; every other build
    // installs it. `cfg!` rather than `#[cfg]`, so the call is compiled, and
    // linted by `clippy --all-targets`, in every build, test builds included.
    let store = if cfg!(any(test, feature = "test-keep-panic-messages")) {
        store
    } else {
        trace_commons_contributor::daemon::diagnostics_log::install_for(store)?
    };
    // A floor of two workers, not tokio's default of "available
    // parallelism, or whatever TOKIO_WORKER_THREADS says". With exactly one
    // worker, `stop_embedded`'s join-on-the-supervisor and an in-flight
    // `tc_subscribe` callback are mutually exclusive demands on that single
    // worker -- and `tc_daemon_stop` is documented as callable from inside a
    // callback, which makes that a circular wait. It has not hung in
    // practice only because `watcher::tick` runs its scan under
    // `block_in_place`, which makes tokio spin up a transient replacement
    // worker; whether one happens to exist at that instant is a coin flip,
    // not a guarantee. Two is the smallest number that makes it one.
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .max(2);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .enable_all()
        .build()?;
    let embedded = rt.block_on(trace_commons_contributor::daemon::start_embedded(store))?;
    let supervisor_shared = Arc::clone(&embedded.shared);
    let supervisor = rt.spawn(trace_commons_contributor::daemon::run_supervisor(
        supervisor_shared,
        false,
    ));
    Ok(tc_handle {
        rt,
        attached: None,
        running: Mutex::new(Some(RunningDaemon {
            embedded,
            supervisor,
        })),
        subscriptions: Mutex::new(HashMap::new()),
        next_subscription: AtomicU64::new(1),
        teardown_finished: Arc::new(AtomicBool::new(true)),
    })
}

/// Turn a successful/failed `tc_handle` build into the out-param + return
/// value shape every `tc_daemon_start*` entry point reports, so the two
/// cannot drift on it. Never forwards `result`'s underlying anyhow text:
/// both `ConfigStore::open` and `daemon::start_embedded` embed the
/// state-directory / lock-file path in their error context for
/// CLI/local-stderr consumption, and that must not cross this boundary. See
/// the module doc.
fn finish_daemon_start(result: anyhow::Result<tc_handle>, err: *mut *mut c_char) -> *mut tc_handle {
    match result {
        Ok(handle) => {
            let ptr = Box::into_raw(Box::new(handle));
            registry_insert(ptr as usize, AllocKind::Handle);
            ptr
        }
        Err(e) => {
            let label = start_failure_label(&e);
            set_last_error(label);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(label) };
            }
            std::ptr::null_mut()
        }
    }
}

/// Runs the daemon loop on its own thread with its own runtime.
///
/// Returns NULL and sets `*err` (if `err` is non-null) on failure -- most
/// notably when another daemon already holds the exclusive lock on
/// `config_dir`, per `daemon.lock`'s existing single-instance contract. A
/// second `tc_daemon_start` against the same directory must fail rather than
/// let two loops race the same on-disk queue.
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string (or NULL).
/// `err`, if non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_daemon_start(
    config_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut tc_handle {
    guarded_scalar(err, std::ptr::null_mut(), || {
        let store_result: anyhow::Result<ConfigStore> = (|| {
            let dir = unsafe { borrow_str(config_dir) }?;
            // K2 (#1173): under a debug build's dev dry run, the separate
            // dry-run store, so neither the pre-start settings nor the
            // daemon ever write the real one.
            ConfigStore::open(std::path::PathBuf::from(dir))
                .and_then(trace_commons_contributor::daemon::dev_dry_run_store)
        })();
        let store = match store_result {
            Ok(store) => store,
            Err(e) => return Ok(finish_daemon_start(Err(e), err)),
        };

        // Fail closed before anything can scan. `tc_daemon_start` takes no
        // settings, so undeclared roots here can only mean the persisted
        // file never declared them -- there is no argument that could have.
        if let Some(label) = roots_refusal(&store) {
            set_last_error(label);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(label) };
            }
            return Ok(std::ptr::null_mut());
        }

        let result = start_daemon_handle(store);
        // Everything from here on, including turning a failure into the
        // out-param the caller sees, stays inside `guarded_scalar`'s
        // catch_unwind: `set_last_error` and `to_owned_cstring` are audited
        // not to panic themselves (see their doc comments), so nothing here
        // can escape it either. Only a genuine caught panic reaches
        // `guarded_scalar`'s tail -- this closure converts every
        // business-logic error to `Ok` and never lets one get there.
        Ok(finish_daemon_start(result, err))
    })
}

/// The fixed label `tc_daemon_attach` reports when nothing is listening on
/// the state directory's endpoint -- no daemon was ever started, or a
/// crashed one left the socket file behind with nothing behind it.
///
/// Deliberately distinct from `ERR_ALREADY_RUNNING`'s mirror image: a host
/// that just got `already-running` from a start and then this from an attach
/// is looking at a daemon that exited in between, which is a different
/// sentence from either failure alone.
/// The error-frame code and label for a stop asked of an attached handle.
const ERR_REFUSED: &str = "refused";
const ERR_ATTACHED_STOP_REFUSED: &str = "attached-stop-refused";
/// The label `tc_preview_open` reports on an attached handle: the redacted
/// body is the in-process content exemption and the socket does not carry it.
const ERR_PREVIEW_REQUIRES_EMBEDDED: &str = "preview-requires-embedded";

const ERR_NO_DAEMON_LISTENING: &str = "no-daemon-listening";

/// The fixed label for an attach that reached the endpoint and could not
/// hold it.
const ERR_ATTACH_FAILED: &str = "attach-failed";

/// The fixed label for a platform whose daemon endpoint cannot be attached
/// to at all. No shipped platform reports it: Unix attaches over its socket
/// and Windows over its named pipe with overlapped I/O. See
/// `daemon::attached`'s module doc.
///
/// Distinct from `ERR_ATTACH_FAILED` because nothing about the machine or
/// the daemon is wrong, and retrying will never help.
const ERR_ATTACH_UNSUPPORTED: &str = "attach-unsupported";

/// Attach to a daemon ALREADY RUNNING in another process, over its socket.
///
/// This is the answer to `tc_daemon_start` reporting `already-running`.
/// That label means another process holds `daemon.lock`, which the header
/// documents as "not an error to repair: the daemon the contributor wants is
/// already up" -- and until this existed a host had no way to act on that,
/// so every shell that hit it told the contributor their watcher was not
/// running while it was running.
///
/// The returned handle is a `tc_handle*` in every respect that matters to a
/// caller: `tc_call`, `tc_subscribe`, `tc_unsubscribe` and `tc_handle_free`
/// all take it, and `tc_handle_free` is still the only thing that frees it.
/// Three deliberate differences from a started handle, each reported rather
/// than silently degraded:
///
///   - `tc_daemon_stop` does NOT stop the daemon. The process on the other
///     end may be a service-managed daemon or another window, and a shell
///     that did not start it does not get to end it. Stop closes this
///     connection instead. `tc_call(h, "shutdown", ...)` is refused with
///     `"attached-stop-refused"` for the same reason.
///   - `tc_preview_open` is refused with `"preview-requires-embedded"`.
///     Previewing a redacted BODY is this ABI's in-process content
///     exemption; the socket's `preview` returns the summary only, and
///     answering with a summary where a body was asked for would be a
///     content promise this path cannot keep.
///   - Events arrive over the socket, so a subscriber gets the `snapshot`
///     frame the daemon sends a client that just subscribed -- which the
///     in-process `tc_subscribe` path never receives.
///
/// Returns NULL and sets `*err` to a fixed label on failure:
/// `"no-daemon-listening"` (nothing is there), `"state-directory-not-writable"`,
/// `"attach-failed"`, or `"attach-unsupported"` (a platform that cannot
/// hold the connection open; none shipped).
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string (or NULL).
/// `err`, if non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_daemon_attach(
    config_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut tc_handle {
    guarded_scalar(err, std::ptr::null_mut(), || {
        let fail = |label: &'static str| -> *mut tc_handle {
            set_last_error(label);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(label) };
            }
            std::ptr::null_mut()
        };

        let store = {
            let opened: anyhow::Result<ConfigStore> = (|| {
                let dir = unsafe { borrow_str(config_dir) }?;
                // The same store the start calls pick: under a debug
                // build's dev dry run the daemon holding the lock is in the
                // dry-run store, so that is where its socket is. Without
                // this an attach looked in the real directory, found
                // nothing (or the real daemon) and failed.
                ConfigStore::open(std::path::PathBuf::from(dir))
                    .and_then(trace_commons_contributor::daemon::dev_dry_run_store)
            })();
            match opened {
                Ok(store) => store,
                // Same rule as every other start path: the anyhow context
                // behind this embeds the state-directory path, so the label
                // is fixed and the error text never crosses.
                Err(_) => return Ok(fail(ERR_STATE_DIR_NOT_WRITABLE)),
            }
        };

        let attached = match AttachedDaemon::connect(&store) {
            Ok(attached) => attached,
            Err(AttachError::NotListening) => return Ok(fail(ERR_NO_DAEMON_LISTENING)),
            Err(AttachError::UnsupportedTransport) => {
                return Ok(fail(ERR_ATTACH_UNSUPPORTED));
            }
            Err(_) => return Ok(fail(ERR_ATTACH_FAILED)),
        };

        // One worker is enough: an attached handle runs no daemon loops and
        // spawns no tasks. It owns a runtime only so `tc_handle_free`'s
        // contract stays unconditional -- see `tc_handle::attached`.
        let rt = match tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(_) => return Ok(fail(ERR_ATTACH_FAILED)),
        };

        let handle = tc_handle {
            rt,
            attached: Some(Arc::new(attached)),
            running: Mutex::new(None),
            subscriptions: Mutex::new(HashMap::new()),
            next_subscription: AtomicU64::new(1),
            teardown_finished: Arc::new(AtomicBool::new(true)),
        };
        let raw = Box::into_raw(Box::new(handle));
        registry_insert(raw as usize, AllocKind::Handle);
        Ok(raw)
    })
}

/// Every numeric setting's valid range, in the unit `set_settings` itself
/// stores and validates -- seconds or bytes, never the minutes, hours or
/// megabytes a shell's own control is scaled in. A shell draws its
/// slider/stepper bounds from this rather than hard-coding a second copy of
/// the numbers `daemon::settings::apply_settings_object` enforces, which is
/// exactly the drift this call exists to prevent.
///
/// ```json
/// {"quiescence_secs":{"min":0,"max":14400},
///  "approval_hold_secs":{"min":0,"max":300},
///  "digest_interval_secs":{"min":3600,"max":86400}}
/// ```
///
/// Reads nothing and writes nothing; the same object for every caller on
/// this build. Returns an owned string; free it with [`tc_string_free`].
/// NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_settings_ranges_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let ranges = trace_commons_contributor::daemon::settings::settings_ranges();
        Ok(to_owned_cstring(&serde_json::to_string(&ranges)?))
    })
}

/// This build's channel identity: what the macOS app needs from
/// `trace_commons_contributor::channel` so it never holds its own copy
/// (staging design, sections 4.1 and 4.3).
///
/// ```json
/// {"channel":"production","state_dir_name":"trace-commons",
///  "state_dir_env":"TRACE_COMMONS_CONTRIBUTOR_DIR",
///  "url_scheme":"tracecommons",
///  "near_ai_dashboard_origin":"<NEAR AI dashboard origin>",
///  "near_ai_sign_in_providers":["near","github","google"]}
/// ```
///
/// `channel` is `production` or `staging`. The macOS app compares `channel`
/// with its Info.plist `TCChannel` and starts nothing on a mismatch.
/// `near_ai_dashboard_origin` is where the funding row's credits link points;
/// it takes no part in that check. `near_ai_sign_in_providers` is the
/// NEAR AI sign-in providers this build offers, in order
/// (`channel::NEAR_AI_SIGN_IN_PROVIDERS`); a staging build names `google` only. No key, secret
/// or keychain name is in it. Reads nothing and writes nothing; the same
/// object for every caller on this build. Returns an owned string; free it
/// with [`tc_string_free`]. NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_build_channel_json() -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::channel;
        let json = serde_json::json!({
            "channel": channel::CHANNEL,
            "state_dir_name": channel::STATE_DIR_NAME,
            "state_dir_env": channel::STATE_DIR_ENV,
            "url_scheme": channel::URL_SCHEME,
            "near_ai_dashboard_origin": channel::NEAR_AI_DASHBOARD_ORIGIN,
            "near_ai_sign_in_providers": channel::NEAR_AI_SIGN_IN_PROVIDERS,
        });
        Ok(to_owned_cstring(&serde_json::to_string(&json)?))
    })
}

/// Immutable feature build identity; no networking or disk access. Free with tc_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn tc_feature_profile_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let identity = trace_commons_contributor::feature_flags::build_profile_identity()?;
        Ok(to_owned_cstring(&serde_json::to_string(&identity)?))
    })
}

/// Whether this build's embedded feature profile declares `capability`
/// (1 = yes, 0 = no or invalid input). Synchronous; no networking or disk access.
///
/// # Safety
///
/// `capability` must be either null or a valid, NUL-terminated UTF-8 C string
/// readable for the duration of the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_feature_profile_has_capability(capability: *const c_char) -> i32 {
    guarded_scalar_no_err(0, || {
        let cap = match unsafe { borrow_str(capability) } {
            Ok(s) if !s.is_empty() => s,
            _ => return Ok(0),
        };
        Ok(i32::from(
            trace_commons_contributor::feature_flags::build_profile_has_capability(cap),
        ))
    })
}

/// The command-line tool's state for the app at `bundle_path`
/// (`cli_tool::probe`): the link this build's channel installs in
/// `/usr/local/bin`, what is there now, and the AppleScript that changes it.
///
/// ```json
/// {"command_name":"near-ai","link_path":"/usr/local/bin/near-ai",
///  "state":"not_installed","install_script":"do shell script ...",
///  "uninstall_script":null}
/// ```
///
/// `state` is `not_installed`, `installed`, `stale` (our link to an app that
/// moved), `foreign` (something this app did not create; no script is
/// offered) or `unavailable` (`bundle_path` is not an app bundle with an
/// executable `Contents/MacOS/near-ai`, as under `swift run`). Each script is
/// present only when its action is offered, and is one `do shell script ...
/// with administrator privileges` statement built from fixed text and
/// single-quoted, validated paths. Reads the link path and the bundle
/// without following the link, and writes nothing.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `bundle_path`, if non-null, must point to a valid, NUL-terminated C
/// string. NULL or a non-UTF-8 path reads as `unavailable`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_cli_tool_json(bundle_path: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::cli_tool;
        let bundle = if bundle_path.is_null() {
            String::new()
        } else {
            unsafe { borrow_str(bundle_path) }
                .map(str::to_owned)
                .unwrap_or_default()
        };
        let status = cli_tool::probe(
            std::path::Path::new(&bundle),
            std::path::Path::new(cli_tool::LINK_DIR),
        );
        Ok(to_owned_cstring(&serde_json::to_string(&status)?))
    })
}

/// The sentence the app shows instead of starting when its bundle and this
/// library disagree on the channel: `health_copy::CHANNEL_MISMATCH`.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_channel_mismatch_line() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::health_copy::CHANNEL_MISMATCH,
        ))
    })
}

/// The label a shell shows in its windows to mark a staging build:
/// `health_copy::window_label`, the core's word on a staging build and the
/// empty string on production, which shows nothing (staging design S7,
/// section 4.8).
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_channel_window_label() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::health_copy::window_label().unwrap_or(""),
        ))
    })
}

/// The app's name ([`trace_commons_contributor::brand::APP_NAME`]), for a
/// shell that titles a window the system names it by (the Windows main and
/// Settings windows in Alt-Tab and the taskbar). The name is written once,
/// in `brand.rs`; no shell holds its own copy.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_app_name() -> *mut c_char {
    guarded_string_no_err(|| Ok(to_owned_cstring(trace_commons_contributor::brand::APP_NAME)))
}

/// The state directory the contributor crate's `ConfigStore::resolve` would
/// pick (`config::resolve_state_dir`), so a shell that chooses its own
/// directory still gets the core's refusal of the other channel's.
///
/// Precedence: `explicit_dir`, used as given; then `override_dir`, the
/// value of this build's override variable (the `state_dir_env` of
/// [`tc_build_channel_json`]), refused when it resolves to the other
/// channel's default directory or inside it; then the platform default.
/// NULL or an empty string is unset. The shell passes the variable's value
/// rather than this library reading the process environment, so the caller
/// that decides what is set is the one asking.
///
/// Returns the directory as an owned string; free it with
/// [`tc_string_free`]. No store is opened and no directory is created (on
/// Windows the platform default may still move a legacy enrollment, as
/// `ConfigStore::resolve` does). On failure returns NULL
/// and, when `err` is non-null, sets `*err` to an owned label (free it with
/// [`tc_string_free`]) that names no path:
/// - `state-dir-other-channel`: the override names the other channel's
///   directory.
/// - `state-dir-unresolved`: anything else, including a non-UTF-8 argument
///   and a platform with no config directory.
/// - `panic`: a caught panic.
///
/// # Safety
/// `explicit_dir` and `override_dir`, if non-null, must point to valid,
/// NUL-terminated C strings. `err` must be NULL or point to a writable
/// `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_resolve_state_dir(
    explicit_dir: *const c_char,
    override_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    guarded_string(err, || {
        let arg = |ptr: *const c_char| -> Result<Option<std::path::PathBuf>, ()> {
            if ptr.is_null() {
                return Ok(None);
            }
            let text = unsafe { borrow_str(ptr) }.map_err(|_| ())?;
            Ok((!text.is_empty()).then(|| std::path::PathBuf::from(text)))
        };
        let (Ok(explicit), Ok(override_dir)) = (arg(explicit_dir), arg(override_dir)) else {
            return Ok(witness_fail(ERR_STATE_DIR_UNRESOLVED, err));
        };
        match trace_commons_contributor::config::resolve_state_dir(explicit, override_dir) {
            Ok(dir) => match dir.to_str() {
                Some(dir) => Ok(to_owned_cstring(dir)),
                None => Ok(witness_fail(ERR_STATE_DIR_UNRESOLVED, err)),
            },
            Err(e) if e.is::<OtherChannelStateDir>() => {
                Ok(witness_fail(ERR_STATE_DIR_OTHER_CHANNEL, err))
            }
            Err(_) => Ok(witness_fail(ERR_STATE_DIR_UNRESOLVED, err)),
        }
    })
}

/// The sentence the app shows instead of starting when
/// [`tc_resolve_state_dir`] refuses its override:
/// `health_copy::STATE_DIR_OVERRIDE_REFUSED`. It names no path.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_state_dir_override_refused_line() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::health_copy::STATE_DIR_OVERRIDE_REFUSED,
        ))
    })
}

/// `config::OtherChannelStateDir`'s label: fixed, and names no path.
const ERR_STATE_DIR_OTHER_CHANNEL: &str = "state-dir-other-channel";
const ERR_STATE_DIR_UNRESOLVED: &str = "state-dir-unresolved";

/// Fixed labels `tc_daemon_start_with_settings` can report via `*err` /
/// `tc_last_error` for a failure specific to `settings_json`, distinct from
/// `ERR_DAEMON_START_FAILED` (which stays opaque for the reason stated on
/// `finish_daemon_start`). These are safe to surface verbatim: every one is
/// already a fixed, content-free label by construction, either synthesized
/// here or produced by `daemon::settings::apply_settings_object` (see its
/// doc for why *that* function's labels never carry a value, only ever one
/// of a small fixed set of field names).
const ERR_SETTINGS_INVALID_ENCODING: &str = "settings-invalid-encoding";
const ERR_SETTINGS_INVALID_JSON: &str = "settings-invalid-json";
const ERR_SETTINGS_LOAD_FAILED: &str = "settings-load-failed";
const ERR_SETTINGS_WRITE_FAILED: &str = "settings-write-failed";

/// Apply `settings_json` (if any) onto the settings persisted in `store`,
/// before `tc_daemon_start_with_settings` calls `start_daemon_handle` --
/// see that function's doc for why this ordering is the entire point: the
/// supervisor's first tick fires immediately on start, so anything this
/// crate wants in effect for that first tick must already be on disk before
/// `start_embedded` (via `DaemonShared::load` -> `DaemonSettings::load`)
/// reads it.
///
/// A NULL `settings_json`, or one that is empty after trimming ASCII
/// whitespace, is a no-op: identical to `tc_daemon_start`, by design.
///
/// # Safety
/// `settings_json`, if non-null, must be a valid, NUL-terminated C string.
unsafe fn apply_pre_start_settings(
    store: &ConfigStore,
    settings_json: *const c_char,
) -> Result<(), &'static str> {
    if settings_json.is_null() {
        return Ok(());
    }
    let text = unsafe { borrow_str(settings_json) }.map_err(|_| ERR_SETTINGS_INVALID_ENCODING)?;
    if text.trim().is_empty() {
        return Ok(());
    }
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| ERR_SETTINGS_INVALID_JSON)?;
    let mut settings =
        DaemonSettings::load_for_preferences(store).map_err(|_| ERR_SETTINGS_LOAD_FAILED)?;
    let changed = apply_settings_object(&mut settings, &value)?;
    if changed {
        settings
            .save(store)
            .map_err(|_| ERR_SETTINGS_WRITE_FAILED)?;
    }
    Ok(())
}

/// Like `tc_daemon_start`, but applies `settings_json` -- a JSON object of
/// `DaemonSettings` fields -- to the persisted settings *before* starting
/// the daemon, so the supervisor's first tick (which fires immediately on
/// start; see `daemon::run_supervisor`) already observes the overridden
/// `claude_root` / `codex_root` rather than whatever was previously
/// persisted, or the conventional per-user default.
///
/// This closes a real gap: `tc_call(handle, "set_settings", ...)` only
/// works on an already-running daemon, by which point the first tick has
/// already scanned whatever was on disk before this call. A host that needs
/// the watcher to scan a non-default location from the very first pass --
/// most importantly a native application that wants to watch a relocated
/// session store, or a test harness that must never scan the real
/// `~/.claude` / `~/.codex` -- had no way to do that through this ABI
/// before this function existed, short of writing `daemon-settings.json`
/// onto disk by hand in the format `DaemonSettings::save` happens to use
/// today -- undocumented, unstable, and exactly the kind of thing a C ABI
/// exists to make unnecessary.
///
/// `settings_json` accepts exactly the fields `tc_call(handle,
/// "set_settings", ...)` does -- `quiescence_secs`, `digest_interval_secs`,
/// `approval_hold_secs`, `local_notifications`, `claude_root`,
/// `codex_root` -- validated by the
/// same function (`daemon::settings::apply_settings_object`), so there is
/// one definition of "a valid settings object", not two that can drift. An
/// unrecognized top-level key, or a recognized key holding the wrong JSON
/// type, is rejected with a fixed label rather than silently ignored: a
/// misspelled `claude_root` that was silently ignored would leave the
/// daemon watching the wrong directory with no signal to the host that
/// anything went wrong, which is precisely the failure mode this function
/// exists to close off.
///
/// `settings_json` may be NULL, or (after trimming ASCII whitespace) empty,
/// meaning "use whatever is currently persisted" -- identical to
/// `tc_daemon_start`. It is not otherwise optional: malformed JSON is a
/// fixed error label, never a panic.
///
/// Returns NULL and sets `*err` (if non-null) on failure. A `settings_json`
/// problem reports one of the fixed, content-free labels documented on
/// `apply_pre_start_settings` and `daemon::settings::apply_settings_object`
/// -- deliberately never `settings_json`'s own text, since it is the one
/// input to this function that may itself contain a filesystem path, which
/// is exactly the content this boundary must never echo back. Any other
/// failure reports the label `tc_daemon_start` would: `"already-running"`
/// when another daemon already holds the lock, the opaque
/// `"daemon-start-failed"` for an unavailable `config_dir`, and the other
/// named start failures.
///
/// The returned handle, on success, is exactly a `tc_daemon_start` handle:
/// it is freed the same way, by `tc_handle_free`, after `tc_daemon_stop`.
///
/// # Safety
/// `config_dir` and `settings_json` must each be a valid, NUL-terminated
/// UTF-8 C string, or NULL. `err`, if non-null, must point to writable
/// `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_daemon_start_with_settings(
    config_dir: *const c_char,
    settings_json: *const c_char,
    err: *mut *mut c_char,
) -> *mut tc_handle {
    guarded_scalar(err, std::ptr::null_mut(), || {
        let store_result: anyhow::Result<ConfigStore> = (|| {
            let dir = unsafe { borrow_str(config_dir) }?;
            // K2 (#1173): under a debug build's dev dry run, the separate
            // dry-run store, so neither the pre-start settings nor the
            // daemon ever write the real one.
            ConfigStore::open(std::path::PathBuf::from(dir))
                .and_then(trace_commons_contributor::daemon::dev_dry_run_store)
        })();
        let store = match store_result {
            Ok(store) => store,
            Err(_) => {
                return Ok(finish_daemon_start(
                    Err(anyhow::anyhow!("open-failed")),
                    err,
                ));
            }
        };

        // Applied, and durably saved, BEFORE `start_daemon_handle` calls
        // `start_embedded`: `DaemonShared::load` reads settings from disk
        // at that point, and the supervisor's first tick -- which fires
        // immediately, not after the first poll interval -- reads them
        // from `DaemonShared`. There is no ordering in which applying this
        // in memory only, or after `start_embedded`, would still beat that
        // first tick.
        if let Err(label) = unsafe { apply_pre_start_settings(&store, settings_json) } {
            set_last_error(label);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(label) };
            }
            return Ok(std::ptr::null_mut());
        }

        // After the pre-start settings, not before: the roots screen's whole
        // purpose is to supply the declaration in this same call, so a
        // settings object that declares both roots must be allowed to clear
        // a refusal the persisted file alone would have earned.
        if let Some(label) = roots_refusal(&store) {
            set_last_error(label);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(label) };
            }
            return Ok(std::ptr::null_mut());
        }

        let result = start_daemon_handle(store);
        Ok(finish_daemon_start(result, err))
    })
}

/// Start the daemon for a host that only uses the core's chat surface and
/// declares no session folders (the Windows Chat app).
///
/// Identical to `tc_daemon_start` -- same store opening, same
/// `start_daemon_handle`, same failure labels, same handle -- except that it
/// does not call `roots_refusal`. That refusal exists because an unset
/// source falls back to the contributor's real per-user agent folder. Here
/// the store is marked chat-only (in memory, never persisted), and
/// `DaemonSettings::source_roots` then resolves every undeclared session
/// source to `Off`, so no conventional per-user folder is read.
/// A declared `Watch` root is still honoured. `roots_declared` /
/// `roots_refusal` stay the single definition of the rule: this export
/// simply does not ask it. It applies no settings and writes none.
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string (or NULL).
/// `err`, if non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_daemon_start_chat_only(
    config_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut tc_handle {
    guarded_scalar(err, std::ptr::null_mut(), || {
        let store_result: anyhow::Result<ConfigStore> = (|| {
            let dir = unsafe { borrow_str(config_dir) }?;
            ConfigStore::open(std::path::PathBuf::from(dir))
                .and_then(trace_commons_contributor::daemon::dev_dry_run_store)
                .map(ConfigStore::into_chat_only)
        })();
        let result = store_result.and_then(start_daemon_handle);
        Ok(finish_daemon_start(result, err))
    })
}

/// Test-only: whether the daemon behind `handle` was started chat-only.
/// Not part of the C ABI.
///
/// # Safety
///
/// `handle` must be null or a handle returned by a start function that has
/// not been stopped.
#[cfg(any(test, feature = "test-keep-panic-messages"))]
#[doc(hidden)]
pub unsafe fn test_handle_is_chat_only(handle: *const tc_handle) -> bool {
    if !handle_pointer_is_live(handle) {
        return false;
    }
    let handle = unsafe { &*handle };
    let running = handle.running.lock().unwrap();
    running
        .as_ref()
        .is_some_and(|r| r.embedded.shared.store.is_chat_only())
}

/// Tear down the embedded daemon (idempotent) from a dedicated OS thread
/// that carries no tokio context of its own, so waiting on it (now with a
/// deadline, through a channel) is always safe regardless of the calling thread's own
/// context -- including from inside a `tc_subscribe` callback running on
/// this handle's own runtime, where calling `handle.rt.block_on(..)`
/// directly on the calling thread previously panicked ("cannot start a
/// runtime from within a runtime"); `guard` caught that panic, but by then
/// the panic had already unwound partway through freeing the handle in the
/// old design, destroying the runtime out from under the very thread
/// driving it (a segfault, reproduced in review). This function never frees
/// `handle`, so there is nothing for that unwind to corrupt even if the
/// dedicated thread's own teardown panics.
///
/// Exactly one caller wins the `running.take()` race and performs the
/// teardown; a second, concurrent caller sees `None` and returns
/// **immediately**, without waiting for the winner's teardown to finish.
/// That is a deliberately weaker guarantee than "stop returned means
/// teardown is complete", and it is the honest one -- an earlier revision
/// made the loser block on a `Condvar` until the winner finished, which
/// was unsound in two independent ways:
///
/// 1. **Use-after-free.** If the *winning* caller is `tc_handle_free`, it
///    runs `stop_embedded`, signals, and then `Box::from_raw(handle)` --
///    freeing the very `Mutex`/`Condvar` the loser is still parked inside
///    `wait_while` on and must re-acquire before it can return. The header
///    would have been advertising that as a safe combination.
/// 2. **Runtime deadlock.** `tc_daemon_stop` is documented as callable from
///    inside a `tc_subscribe` callback, i.e. from one of `handle.rt`'s own
///    worker threads. A callback thread that lost the race would park that
///    worker while the winner's teardown (joining the supervisor task)
///    needs a free worker to make progress. At `TOKIO_WORKER_THREADS=1`
///    neither call ever returns.
///
/// So the contract is: `tc_daemon_stop` is idempotent, but it is not a
/// teardown barrier for a *second concurrent* caller, and a caller must not
/// call `tc_handle_free` concurrently with `tc_daemon_stop`. Both are
/// stated in the header.
///
/// Nor is it an unbounded barrier for the winner. It waits for the teardown
/// thread for at most [`STOP_WAIT_BOUND`] and then returns, leaving that
/// thread to finish: the supervisor sees the shutdown flag only between the
/// steps of a pass, and one step can block for many seconds, which on the
/// macOS app's main thread at quit was a hung app. The thread still awaits
/// the supervisor before `EmbeddedDaemon::close`, so the exclusive lock is
/// released only once the pass has really ended, and it sets
/// `teardown_finished` last, which tells `tc_handle_free` whether the
/// runtime is safe to shut down.
fn stop_embedded(handle: &tc_handle) {
    // An attached handle does not own the daemon, so "stop" can only mean
    // "stop listening to it". Dropping the sink ends event delivery; the
    // connection itself closes when the handle is freed. Stopping the daemon
    // here would let any window tear down a service-managed daemon, which is
    // the thing `AttachedDaemon` refuses on the wire -- this is the same
    // refusal at the other end of the same handle.
    if let Some(attached) = attached_of(handle) {
        attached.clear_sink();
        return;
    }
    let running = handle
        .running
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .take();
    let Some(running) = running else {
        return;
    };
    handle.teardown_finished.store(false, Ordering::Release);
    let finished = Arc::clone(&handle.teardown_finished);
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    // Not joined: the caller waits on `done_rx` for at most
    // `STOP_WAIT_BOUND`, and the thread finishes on its own after that.
    // It owns everything it touches -- the daemon, the supervisor's
    // `JoinHandle`, `finished` -- and nothing borrowed from `handle`, so it
    // stays sound after `tc_handle_free` has freed the handle.
    let _ = std::thread::spawn(move || {
        let RunningDaemon {
            embedded,
            supervisor,
        } = running;
        embedded.shared.shutdown.store(true, Ordering::Relaxed);
        embedded.shared.shutdown_signal.notify_one();
        match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => {
                let _ = rt.block_on(supervisor);
            }
            Err(_) => {
                // No runtime to join the supervisor on: abort it outright
                // rather than dropping the `JoinHandle` and leaving it
                // detached-but-still-running. `JoinHandle::abort` needs no
                // executor of its own to call.
                supervisor.abort();
            }
        }
        // Only after the supervisor has ended: `close` releases the
        // exclusive lock, and a new daemon on this directory must not start
        // while the old pass can still write to it.
        embedded.close();
        finished.store(true, Ordering::Release);
        let _ = done_tx.send(());
    });
    // Any outcome returns. A timeout leaves the thread to finish on its
    // own; a disconnect means it ended without sending (it panicked), so
    // there is nothing left to wait for.
    let _ = done_rx.recv_timeout(STOP_WAIT_BOUND);
}

/// How long `tc_daemon_stop` waits for the supervise loop to end -- its
/// current pass, then the private-inference proxy's drain after it (whose
/// own budget is five seconds) -- before it returns and leaves the rest of
/// the teardown to run in the background.
///
/// A pass checks the shutdown flag only between steps, and a step can block
/// for seconds (a session-root scan, an account-admission read, an upload).
/// The macOS app calls `tc_daemon_stop` on the main thread while quitting,
/// and an unbounded wait there is a hung app. Two seconds lets an ordinary
/// pass, and the daemon's own clean-up after it, finish; past that the
/// person sees a spinning cursor, so we stop waiting.
const STOP_WAIT_BOUND: std::time::Duration = std::time::Duration::from_secs(2);

/// How long `tc_handle_free` waits for the handle's runtime to shut down:
/// for blocking work that is not part of the pass (the settlement scan, a
/// session renewal) to finish. Past it, that work is left running on its
/// own threads until it ends or the process exits.
const FREE_WAIT_BOUND: std::time::Duration = std::time::Duration::from_secs(1);

/// The fixed label the handle entry points below report for a pointer
/// that is not a live `tc_handle*`.
const ERR_INVALID_HANDLE_POINTER: &str = "invalid-handle-pointer";

/// The three other reasons `tc_subscribe` returns 0.
///
/// `tc_subscribe` returns 0 for a NULL handle, a non-live handle, a NULL
/// callback, and a stopped daemon. Only the non-live case recorded a label,
/// so a host following "token == 0, read `tc_last_error`" got a stale,
/// unrelated label for the other three. Labelling all four makes that
/// contract total.
const ERR_NULL_HANDLE: &str = "null-handle";
const ERR_NULL_CALLBACK: &str = "null-callback";
const ERR_DAEMON_NOT_RUNNING: &str = "daemon-not-running";

/// Validate a borrowed `tc_handle*` before any dereference, recording the
/// fixed label itself.
///
/// Mirrors [`preview_pointer_is_live`] exactly, for the same reason and
/// against the same threat. `tc_daemon_stop`, `tc_call`, `tc_subscribe`,
/// `tc_unsubscribe`, `tc_preview_open`, `tc_preview_turns_json` and
/// `tc_preview_unsure_spans_json` each
/// null-checked `handle` and then dereferenced it, with nothing in
/// between confirming it was ever a live `tc_handle*` at all -- a stale
/// pointer (already freed by `tc_handle_free`) or a cross-type one (a
/// `tc_preview*` passed here by mistake) was a use-after-free or a type
/// confusion, not the fixed error the free functions and the preview
/// accessors already promise. `registry_is`, not `registry_take`: every
/// one of these seven functions borrows the handle rather than consuming
/// it, exactly like the preview accessors borrow the preview.
///
/// This runs *outside* [`guard`] where the existing null check already
/// does (`tc_daemon_stop`, `tc_unsubscribe`), and immediately after the
/// null check but still before the first dereference where the null
/// check already lives inside a `guard`/`guard_forwarding` closure
/// (`tc_call`, `tc_subscribe`, `tc_preview_open`,
/// `tc_preview_turns_json`, `tc_preview_unsure_spans_json`) -- in both
/// places, strictly before any use of
/// `handle` as a reference. The reason is the same one
/// `preview_pointer_is_live` gives: `guard` discards the underlying error
/// text and substitutes `"operation-failed"`, which would hide the one
/// label a host needs to tell a stale or wrong-type handle from an
/// ordinary failure. It performs no dereference and cannot panic (the
/// registry mutex is poison-tolerant), so nothing is given up by running
/// it before the panic guard.
///
/// Carries the same two caveats `registry_is`'s own doc states: it cannot
/// make a concurrent free safe (this check and the dereference that
/// follows are not atomic with a racing `tc_handle_free`), and a freed
/// address can be reused by a later `tc_handle` allocation, in which case
/// the check passes for a pointer whose original object is gone. The
/// registry narrows accidental misuse to a clean error; it does not
/// replace the caller's ownership discipline.
fn handle_pointer_is_live(handle: *const tc_handle) -> bool {
    if registry_is(handle as usize, AllocKind::Handle) {
        return true;
    }
    set_last_error(ERR_INVALID_HANDLE_POINTER);
    false
}

/// Stop the daemon loop. Idempotent, and safe to call from any thread --
/// including from inside a `tc_subscribe` callback -- and safe to call
/// concurrently with `tc_call`/`tc_preview_open`/`tc_subscribe` on other
/// threads: those observe the daemon as stopped
/// (`{"error":{"code":"unavailable","message":"daemon-stopped"}}` /
/// `entry-id-invalid`-style failure) rather than dereferencing freed
/// memory, because this function does **not** free `handle`. Call
/// `tc_handle_free` once nothing else will use `handle` again to reclaim
/// it. Safe to call with NULL (no-op).
///
/// Detects and refuses a pointer that is not a live `tc_handle*` --
/// already freed by `tc_handle_free`, or a `tc_preview*` passed here by
/// mistake -- recording the fixed label `"invalid-handle-pointer"` via
/// `tc_last_error` and returning without dereferencing it.
///
/// Idempotent, but **not a teardown barrier for a second concurrent
/// caller**: if two threads call this at once, one performs the teardown
/// and the other returns immediately, possibly before the daemon has
/// actually finished stopping. Only the call that wins that race blocks
/// until teardown completes, or for [`STOP_WAIT_BOUND`] (2 seconds),
/// whichever is first; past the bound the teardown finishes in the
/// background, and the daemon keeps its lock on the state directory until
/// it has. See `stop_embedded`'s doc for why waiting
/// would be unsound rather than merely slower. A caller must **not** call
/// `tc_handle_free` concurrently with this function.
///
/// **Not** a synchronization point for `tc_subscribe` callbacks -- see
/// `tc_subscribe`'s doc. A callback can still be invoked, using `ctx`,
/// after this function has returned; only `tc_unsubscribe` guarantees
/// otherwise.
///
/// # Safety
/// `handle`, if non-null, must be a pointer previously returned by
/// `tc_daemon_start` and not already passed to `tc_handle_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_daemon_stop(handle: *mut tc_handle) {
    if handle.is_null() {
        return;
    }
    if !handle_pointer_is_live(handle) {
        return;
    }
    let _ = guard(|| {
        let handle_ref = unsafe { &*handle };
        stop_embedded(handle_ref);
        Ok(())
    });
}

/// Free a handle. This is the only function that reclaims the allocation
/// `tc_daemon_start` returned; `tc_daemon_stop` deliberately does not (see
/// its doc). Tears the daemon down first if `tc_daemon_stop` was not
/// already called. Safe to call with NULL (no-op). Detects and refuses a
/// double free or a pointer that is not a live `tc_handle*` (for instance a
/// `tc_preview*` passed here by mistake), recording a fixed label via
/// `tc_last_error` and leaking rather than acting on it -- the only
/// available response once the type of a raw pointer cannot be trusted.
///
/// Must be called from a plain thread that is not inside any tokio runtime
/// context -- in particular, never from inside a `tc_subscribe` callback.
/// `handle` owns its own `tokio::runtime::Runtime`; dropping a `Runtime`
/// from one of its own worker threads panics, and freeing `handle` is
/// exactly where that `Runtime` gets dropped. Calling from inside a runtime
/// context refuses instead of freeing (a deliberate, one-time leak of this
/// handle, safer than the crash freeing it would otherwise risk) and
/// records why via `tc_last_error`.
///
/// Bounded: its own stop (when `tc_daemon_stop` was not called first) waits
/// at most [`STOP_WAIT_BOUND`], and the runtime is shut down with
/// `Runtime::shutdown_timeout(FREE_WAIT_BOUND)` (1 second) rather than
/// dropped, since a `Runtime`'s drop waits for every blocking-pool thread
/// with no deadline. When the stop gave up on a pass that is still running,
/// the runtime is leaked instead: shutting it down would cancel that pass
/// at its next `.await`, part way through. Leaking at quit is the accepted
/// cost, the same trade as the in-flight-call leak in the hosts.
///
/// # Safety
/// `handle`, if non-null, must be a pointer previously returned by
/// `tc_daemon_start`, must not already have been passed to
/// `tc_handle_free`, and no other thread may be calling into it
/// concurrently with this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_handle_free(handle: *mut tc_handle) {
    if handle.is_null() {
        return;
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        set_last_error("free-refused-inside-runtime-context");
        return;
    }
    if let Err(label) = registry_take(handle as usize, AllocKind::Handle) {
        set_last_error(label);
        return;
    }
    let _ = guard(|| {
        {
            let handle_ref = unsafe { &*handle };
            stop_embedded(handle_ref);
        }
        let tc_handle {
            rt,
            attached,
            running,
            subscriptions,
            next_subscription: _,
            teardown_finished,
        } = *unsafe { Box::from_raw(handle) };
        if teardown_finished.load(Ordering::Acquire) {
            // Bounded, where dropping the runtime is not: `Runtime`'s drop
            // waits for every blocking-pool thread with no deadline.
            rt.shutdown_timeout(FREE_WAIT_BOUND);
        } else {
            // `stop_embedded` stopped waiting for a pass that is still
            // running. Shutting the runtime down would cancel that pass at
            // its next `.await`, part way through, and the teardown thread
            // only releases the lock once it ends. Leak the runtime instead:
            // the pass finishes and the teardown thread closes the daemon,
            // or the process exits first. One runtime per abandoned stop.
            std::mem::forget(rt);
        }
        // After the runtime, the order the fields dropped in before.
        drop(attached);
        drop(running);
        drop(subscriptions);
        Ok(())
    });
}

/// Same request handlers the socket serves, called in-process. Returns a
/// NUL-terminated JSON response the caller owns; free with
/// [`tc_string_free`]. Never returns NULL: every failure mode, including a
/// NULL `handle`/`method`/`params_json`, is reported as a JSON error frame
/// rather than a null pointer or a crash.
///
/// A non-NULL `handle` that is not a live `tc_handle*` -- already freed,
/// or a `tc_preview*` passed here by mistake -- is refused the same way:
/// a JSON error frame (`bad_params` / `"invalid-handle-pointer"`) rather than a
/// dereference of a pointer this crate cannot trust the type of.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start` (or NULL).
/// `method` and `params_json`, if non-null, must be valid NUL-terminated C
/// strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_call(
    handle: *mut tc_handle,
    method: *const c_char,
    params_json: *const c_char,
) -> *mut c_char {
    let outcome = guard(|| {
        let body: String = (|| {
            if handle.is_null() {
                return error_frame(ERR_BAD_PARAMS, "null-handle");
            }
            if !handle_pointer_is_live(handle) {
                return error_frame(ERR_BAD_PARAMS, ERR_INVALID_HANDLE_POINTER);
            }
            let handle = unsafe { &*handle };
            let method = match unsafe { borrow_str(method) } {
                Ok(m) => m,
                Err(_) => return error_frame(ERR_BAD_PARAMS, "invalid-method"),
            };
            let params_str = match unsafe { borrow_str(params_json) } {
                Ok(p) => p,
                Err(_) => return error_frame(ERR_BAD_PARAMS, "invalid-params"),
            };
            let params: serde_json::Value = match serde_json::from_str(params_str) {
                Ok(v) => v,
                Err(_) => return error_frame(ERR_BAD_PARAMS, "invalid-params-json"),
            };
            // An attached handle has no `DaemonShared` to borrow: the
            // daemon is in another process. Checked before `shared_of`,
            // which would otherwise report a perfectly healthy attached
            // handle as a stopped daemon.
            if let Some(attached) = attached_of(handle) {
                return match attached.call(method, &params) {
                    Ok(response) => serde_json::to_string(&response)
                        .unwrap_or_else(|_| error_frame("unavailable", "serialize-failed")),
                    Err(AttachError::StopRefused) => {
                        error_frame(ERR_REFUSED, ERR_ATTACHED_STOP_REFUSED)
                    }
                    Err(AttachError::NotListening)
                    | Err(AttachError::Disconnected)
                    | Err(AttachError::TimedOut)
                    // Unreachable: a handle only becomes attached by a
                    // successful `connect`, and on a platform that refuses
                    // one there is never an attached handle to call. Matched
                    // rather than left to a catch-all so that a new variant
                    // is still a compile error here.
                    | Err(AttachError::UnsupportedTransport) => {
                        error_frame("unavailable", "daemon-disconnected")
                    }
                    Err(AttachError::Transport(_)) => {
                        // The transport error carries an OS message that can
                        // name the socket path. Fixed label, as everywhere
                        // else on this boundary.
                        error_frame("unavailable", "attached-transport-failed")
                    }
                };
            }
            let Some(shared) = shared_of(handle) else {
                return error_frame("unavailable", "daemon-stopped");
            };
            let response = ipc::handle_local(&shared, method, params);
            serde_json::to_string(&response)
                .unwrap_or_else(|_| error_frame("unavailable", "serialize-failed"))
        })();
        Ok(to_owned_cstring(&body))
    });
    outcome.unwrap_or_else(|_| to_owned_cstring(&error_frame("unavailable", "panic")))
}

/// The unsure-span index over a redacted preview body, as an owned JSON
/// string: `{entry_id, body_digest, envelope_digest, span_count, spans:
/// [{label, byte_offset, byte_len}], spans_truncated}`. Free it with
/// [`tc_string_free`]. Returns NULL and sets `*err` (if non-null, also
/// owned, also freed with `tc_string_free`) on failure.
///
/// The C ABI twin of the socket's `preview_unsure_spans`, answered by the
/// same `ipc::open_preview_unsure_spans`, so the two cannot describe one
/// entry differently. Offsets into the body `tc_preview_body` returned and
/// a fixed label (`looks-like-email`, `looks-like-phone`,
/// `looks-like-key`); never the text at them.
///
/// `body_digest` is required and is the anchor, exactly as for
/// [`tc_preview_turns_json`]: a body that is not that one is refused with
/// `preview-body-changed`. A body the detector cannot index exactly is
/// refused with `preview-unsure-index-failed`.
///
/// A non-NULL `handle` that is not a live `tc_handle*` is refused before
/// any dereference: NULL plus `*err` set to `"invalid-handle-pointer"`.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start`. `entry_id` and
/// `body_digest` must be valid NUL-terminated C strings (or NULL, which is
/// an error). `err`, if non-null, must point to writable `*mut c_char`
/// storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_unsure_spans_json(
    handle: *mut tc_handle,
    entry_id: *const c_char,
    body_digest: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    // Every error below is a fixed, content-free label, as in
    // `tc_preview_turns_json`.
    let outcome = guard_forwarding(|| {
        if !err.is_null() {
            unsafe { *err = std::ptr::null_mut() };
        }
        if handle.is_null() {
            anyhow::bail!("null-handle");
        }
        if !handle_pointer_is_live(handle) {
            anyhow::bail!("{ERR_INVALID_HANDLE_POINTER}");
        }
        let handle = unsafe { &*handle };
        if handle.attached.is_some() {
            anyhow::bail!("{ERR_PREVIEW_REQUIRES_EMBEDDED}");
        }
        let entry_id = unsafe { borrow_str(entry_id) }?;
        let digest = unsafe { borrow_str(body_digest) }?.to_string();
        let id = entry_id
            .parse()
            .map_err(|_| anyhow::anyhow!("entry-id-invalid"))?;
        let Some(shared) = shared_of(handle) else {
            anyhow::bail!("daemon-stopped");
        };
        // Its own thread and runtime, for the reason `tc_preview_open`
        // gives: this may be called from inside a `tc_subscribe` callback.
        let spans = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "runtime-unavailable")?;
            rt.block_on(ipc::open_preview_unsure_spans(&shared, id, &digest))
                .map_err(|(_code, label)| label)
                .and_then(|value| {
                    serde_json::to_string(&value).map_err(|_| "unsure-spans-serialize-failed")
                })
        })
        .join()
        .map_err(|_| anyhow::anyhow!("unsure-spans-thread-panicked"))?;
        spans.map_err(|label| anyhow::anyhow!("{label}"))
    });
    match outcome {
        Ok(json) => to_owned_cstring(&json),
        Err(e) => {
            set_last_error(&e);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(&e) };
            }
            std::ptr::null_mut()
        }
    }
}

/// The instance an invite link names, as an owned UTF-8 string, or NULL if
/// the argument is not a usable invite.
///
/// This exists so a shell can satisfy the shared design spec's "resolve and
/// show the instance before committing" without being handed the invite's
/// code. `ParsedInvite` carries that code, and a shell cannot leak what it
/// was never given, so only the host crosses this boundary.
///
/// Not a daemon method, deliberately. Adding one would change the pinned
/// `METHODS` array that `hello` advertises and that
/// `hello_advertises_exactly_the_documented_method_set` holds to; this is a
/// pure function of its argument and touches no daemon state, so it belongs
/// on the binding rather than the protocol.
///
/// NULL covers every rejection, matching the single failure sentence the
/// spec gives the whole invite path: the caller must not distinguish "not a
/// URL" from "no code in it", because the interface does not.
///
/// # Safety
/// `invite`, if non-null, must be a valid NUL-terminated C string. The
/// returned pointer, if non-null, is owned by the caller and must be
/// released with [`tc_string_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_invite_issuer_host(invite: *const c_char) -> *mut c_char {
    let outcome = guard(|| {
        if invite.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(raw) = (unsafe { borrow_str(invite) }) else {
            return Ok(std::ptr::null_mut());
        };
        match trace_commons_contributor::commands::invite_issuer_host(raw) {
            Some(host) => Ok(to_owned_cstring(&host)),
            None => Ok(std::ptr::null_mut()),
        }
    });
    outcome.unwrap_or(std::ptr::null_mut())
}

/// Register an event callback, invoked on a background thread with a JSON
/// event frame each time the daemon publishes one (queue changes, status
/// changes, digests due, and so on), until `tc_unsubscribe` is called with
/// the returned token. `ctx` is passed back unchanged.
///
/// **`tc_daemon_stop` does *not* end a subscription and is not a
/// synchronization point for it.** `tc_daemon_stop` only sets a flag this
/// subscription's background task polls at most every 250ms, and any event
/// already buffered when it was called can still be delivered in that
/// window -- a callback invocation can start, and be actively running,
/// after `tc_daemon_stop` has already returned to its caller. Only
/// `tc_unsubscribe` is a real barrier. See its doc, and
/// `tests::a_callback_can_still_fire_after_tc_daemon_stop_returns` in
/// `tests/abi.rs`, which exists specifically so this claim and the actual
/// behavior cannot silently drift apart again.
///
/// Subscribing happens synchronously, before this function returns, so an
/// event published immediately after `tc_subscribe` returns is never missed
/// waiting for the background task to start polling. A burst of more than
/// 256 events between deliveries is reported to the callback as a single
/// synthetic `{"event":"lagged","data":{"skipped":N}}` frame rather than
/// silently dropped with no signal.
///
/// Returns 0 on failure -- 0 is never a valid subscription token. On
/// success, returns a nonzero token identifying this subscription for
/// `tc_unsubscribe`.
///
/// Every zero return records a fixed label retrievable with
/// `tc_last_error`, so "token == 0, read `tc_last_error`" is a total
/// contract: `"null-handle"`, `"invalid-handle-pointer"` (not a live
/// `tc_handle*`), `"null-callback"`, or `"daemon-not-running"`.
///
/// The callback runs on a background thread and is not itself unwind-safe
/// across languages: a callback that panics on the Swift/C# side is that
/// side's problem, exactly as an FFI callback always is -- this crate
/// cannot catch a panic that never entered Rust.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start`. `cb` must be a
/// valid function pointer for the lifetime of the subscription. `ctx`, if
/// non-null, **must remain valid until `tc_unsubscribe` returns -- full
/// stop.** `tc_daemon_stop` returning is not sufficient; see above.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_subscribe(
    handle: *mut tc_handle,
    cb: Option<extern "C" fn(event_json: *const c_char, ctx: *mut c_void)>,
    ctx: *mut c_void,
) -> u64 {
    unsafe { subscribe_inner(handle, None, cb, ctx) }
}

/// `tc_subscribe`, declaring which opt-in events this subscriber can render
/// (`subscribe`'s `accepts`), so it receives them. `accepts_json` is a
/// borrowed UTF-8 JSON array of event names, such as `["reengage_due"]`;
/// names this build does not know are ignored. NULL declares none and is
/// exactly `tc_subscribe`.
///
/// On the in-process path the subscription counts as a renderer until
/// `tc_unsubscribe` returns, so the daemon posts a standalone re-engagement
/// notification only while some subscriber can draw it. On the attached
/// path the declaration travels in the `subscribe` request.
///
/// Returns 0 on failure, recording a fixed `tc_last_error` label: every
/// label `tc_subscribe` records, plus `"subscribe-accepts-invalid"` when
/// `accepts_json` is not valid UTF-8 JSON holding an array of strings.
///
/// # Safety
/// As `tc_subscribe`. `accepts_json`, if non-null, must point to a
/// NUL-terminated string valid for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_subscribe_with_accepts(
    handle: *mut tc_handle,
    accepts_json: *const c_char,
    cb: Option<extern "C" fn(event_json: *const c_char, ctx: *mut c_void)>,
    ctx: *mut c_void,
) -> u64 {
    let parsed_accepts = guard(|| {
        if accepts_json.is_null() {
            return Ok(Some(None));
        }
        let parsed = unsafe { CStr::from_ptr(accepts_json) }
            .to_str()
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        // Every element is checked here, before either path: over the
        // socket the daemon's refusal arrives as a response, not an error,
        // and would otherwise leave the caller a live token with no events.
        match parsed {
            Some(value @ serde_json::Value::Array(_)) if ipc::subscribe_accepts_valid(&value) => {
                Ok(Some(Some(value)))
            }
            _ => {
                set_last_error(ipc::ERR_SUBSCRIBE_ACCEPTS_INVALID);
                Ok(None)
            }
        }
    });
    let accepts = match parsed_accepts {
        Ok(Some(accepts)) => accepts,
        Ok(None) => return 0,
        Err(e) => {
            set_last_error(&e);
            return 0;
        }
    };
    unsafe { subscribe_inner(handle, accepts, cb, ctx) }
}

/// The body both subscribe entry points share. `accepts` is `None` for
/// `tc_subscribe`: a subscriber that declares nothing.
unsafe fn subscribe_inner(
    handle: *mut tc_handle,
    accepts: Option<serde_json::Value>,
    cb: Option<extern "C" fn(event_json: *const c_char, ctx: *mut c_void)>,
    ctx: *mut c_void,
) -> u64 {
    let outcome = guard(|| {
        if handle.is_null() {
            set_last_error(ERR_NULL_HANDLE);
            return Ok(0u64);
        }
        if !handle_pointer_is_live(handle) {
            return Ok(0u64);
        }
        let handle_ref = unsafe { &*handle };
        let Some(cb) = cb else {
            set_last_error(ERR_NULL_CALLBACK);
            return Ok(0u64);
        };
        // Raw pointers are not `Send`; `ctx` is a caller-supplied opaque
        // token the caller promised (per this function's safety contract)
        // stays valid, so it is sound to hand across the spawned task.
        struct SendPtr(*mut c_void);
        unsafe impl Send for SendPtr {}

        // Attached first, for the same reason as `tc_call`: there is no
        // `DaemonShared` here and `shared_of` would refuse a healthy handle.
        // Events come off the socket, so the subscriber also receives the
        // `snapshot` frame the daemon sends whoever just subscribed -- the
        // courtesy the in-process path below never gets.
        if let Some(attached) = attached_of(handle_ref) {
            let ctx = SendPtr(ctx);
            let token = handle_ref.next_subscription.fetch_add(1, Ordering::Relaxed);
            let declared = accepts.clone().unwrap_or(serde_json::Value::Null);
            if attached
                .subscribe_with_accepts(
                    move |event| {
                        let ctx = &ctx;
                        let json = serde_json::to_string(&event).unwrap_or_default();
                        if let Ok(c) = CString::new(json) {
                            cb(c.as_ptr(), ctx.0);
                        }
                    },
                    &declared,
                )
                .is_err()
            {
                set_last_error(ERR_DAEMON_NOT_RUNNING);
                return Ok(0u64);
            }
            return Ok(token);
        }

        let Some(shared) = shared_of(handle_ref) else {
            set_last_error(ERR_DAEMON_NOT_RUNNING);
            return Ok(0u64);
        };
        let ctx = SendPtr(ctx);
        // The in-process subscriber's `accepts`, counted as a renderer for as
        // long as the task below delivers events. With none declared it
        // withholds every opt-in event, exactly as the socket does.
        let declaration = match accepts.as_ref().map(|a| shared.declare_renderer(a)) {
            None => None,
            Some(Ok(declaration)) => Some(declaration),
            Some(Err(label)) => {
                set_last_error(label);
                return Ok(0u64);
            }
        };

        // Subscribed here, synchronously, rather than inside the spawned
        // task: `broadcast::Receiver::subscribe` starts buffering from this
        // point, so an event published between this call returning and the
        // background task's first poll is still delivered instead of lost.
        let mut rx = shared.events.subscribe();
        let mut chat_rx = declaration
            .as_ref()
            .is_some_and(|d| {
                d.accepts_any(trace_commons_contributor::daemon::chat::CHAT_OPT_IN_EVENTS)
            })
            .then(|| shared.chat_events.subscribe());

        let token = handle_ref.next_subscription.fetch_add(1, Ordering::Relaxed);
        let shutdown = Arc::clone(&shared);

        let jh = handle_ref.rt.spawn(async move {
            let ctx = ctx;
            loop {
                if shutdown.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let mut tick =
                    std::pin::pin!(tokio::time::sleep(std::time::Duration::from_millis(250)));
                tokio::select! {
                    () = &mut tick => continue,
                    res = rx.recv() => {
                        match res {
                            // An opt-in event reaches only a subscriber that declared
                            // it, exactly as the socket withholds it from one that
                            // did not. `tc_subscribe` declares nothing. See
                            // `ipc::OPT_IN_EVENTS`.
                            Ok(event)
                                if ipc::event_is_opt_in(&event.event)
                                    && !declaration
                                        .as_ref()
                                        .is_some_and(|d| d.accepts(&event.event)) =>
                            {
                                continue;
                            }
                            Ok(event) => {
                                let json = serde_json::to_string(&event).unwrap_or_default();
                                if let Ok(c) = CString::new(json) {
                                    cb(c.as_ptr(), ctx.0);
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                                // A gap in the event stream is itself information
                                // the host needs -- silently continuing here would
                                // drop UI updates with no signal that anything was
                                // missed.
                                let json = serde_json::json!({
                                    "event": "lagged",
                                    "data": { "skipped": skipped },
                                })
                                .to_string();
                                if let Ok(c) = CString::new(json) {
                                    cb(c.as_ptr(), ctx.0);
                                }
                            }
                        }
                    }
                    chat_res = async {
                        match chat_rx.as_mut() {
                            Some(rx) => rx.recv().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        match chat_res {
                            Ok(event)
                                if declaration
                                    .as_ref()
                                    .is_some_and(|d| d.accepts(&event.event)) =>
                            {
                                let json = serde_json::to_string(&event).unwrap_or_default();
                                if let Ok(c) = CString::new(json) {
                                    cb(c.as_ptr(), ctx.0);
                                }
                            }
                            Ok(_) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                                chat_rx = None;
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                                let json = serde_json::json!({
                                    "event": "lagged",
                                    "data": { "skipped": skipped },
                                })
                                .to_string();
                                if let Ok(c) = CString::new(json) {
                                    cb(c.as_ptr(), ctx.0);
                                }
                            }
                        }
                    }
                }
            }
        });
        handle_ref
            .subscriptions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(token, jh);
        Ok(token)
    });
    outcome.unwrap_or(0)
}

/// Cancel a subscription returned by `tc_subscribe`. Blocks until the
/// subscription's background task has fully stopped before returning: a
/// caller that observes `tc_unsubscribe` return can rely on no further
/// invocation of that subscription's callback, not on an implementation
/// detail of how or when `handle`'s runtime happens to be torn down later.
/// This is the **only** function with that guarantee -- `tc_daemon_stop`
/// does not synchronize with subscriptions at all (see its doc); a callback
/// can still fire well after `tc_daemon_stop` has returned. `ctx` must stay
/// valid until `tc_unsubscribe` returns, full stop.
///
/// A no-op if `token` is 0 or unknown (already unsubscribed, or never
/// valid).
///
/// Also a no-op, recording the fixed label `"invalid-handle-pointer"` via
/// `tc_last_error`, if `handle` is non-null but not a live `tc_handle*`
/// -- refused before any dereference, the same as every other entry
/// point in this file.
///
/// Must be called from a plain thread that is not inside any tokio runtime
/// context -- in particular, never from inside a `tc_subscribe` callback,
/// including that subscription's own callback unsubscribing itself. Doing
/// so blocks joining a task that can only finish by returning from the very
/// callback frame making this call, which is a permanent hang: `abort()`
/// cannot preempt a callback already inside its synchronous invocation.
/// Calling from inside a runtime context refuses instead (a no-op; the
/// token stays valid, unlike `tc_handle_free`'s deliberate leak, since
/// nothing here was allocated) and records why via `tc_last_error`.
///
/// That check cannot distinguish true reentrancy from a host calling this
/// on a thread driving its own unrelated runtime, and since this function
/// returns `void` the refusal is **silent**. A binding author must check
/// `tc_last_error` after every `tc_unsubscribe` and treat a refusal as "the
/// barrier did not hold" -- retry from a plain thread before freeing `ctx`.
/// See the header's `tc_unsubscribe` entry.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start` (or NULL, a
/// no-op).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_unsubscribe(handle: *mut tc_handle, token: u64) {
    if handle.is_null() {
        return;
    }
    // Liveness first, then the token. Checking `token == 0` alongside the
    // null check would let a freed or wrong-kind handle paired with a zero
    // token return silently, with no `tc_last_error` -- and this function's
    // own contract, and the header's, promise the label for every non-null
    // handle that is not live.
    if !handle_pointer_is_live(handle) {
        return;
    }
    if token == 0 {
        return;
    }
    {
        // Attached handles keep no task per token -- there is one socket and
        // one sink. Disable cloned readers and drain any callback before the
        // host can free ctx; removing only the slot is not a callback barrier.
        let handle_ref = unsafe { &*handle };
        if let Some(attached) = attached_of(handle_ref) {
            if !attached.clear_sink_and_wait() {
                set_last_error("unsubscribe-refused-inside-runtime-context");
            }
            return;
        }
    }
    if tokio::runtime::Handle::try_current().is_ok() {
        // Refuse without touching `subscriptions`: a callback calling
        // `tc_unsubscribe` on its own token from inside itself would
        // otherwise abort() (which cannot preempt a task mid-synchronous-
        // callback-invocation) and then block joining a task that can only
        // finish once this very callback frame returns -- a permanent hang
        // of the calling thread and a runtime worker. Any other thread
        // still inside some tokio context (this handle's or an unrelated
        // one elsewhere in the host process) is refused too, conservatively
        // -- the check cannot tell the two cases apart, and treating both
        // as "possibly-reentrant" is safe where treating both as "safe to
        // block" is not.
        set_last_error("unsubscribe-refused-inside-runtime-context");
        return;
    }
    let _ = guard(|| {
        let handle_ref = unsafe { &*handle };
        let jh = {
            let mut subs = handle_ref
                .subscriptions
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            subs.remove(&token)
        };
        if let Some(jh) = jh {
            jh.abort();
            // A dedicated OS thread and a plain `JoinHandle::join`, as
            // `stop_embedded` uses (it adds a deadline) -- safe to block on regardless of
            // this calling thread's own context, and the only way to give
            // "no callback after this returns" a real guarantee rather
            // than an incidental one.
            let _ = std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    let _ = rt.block_on(jh);
                }
            })
            .join();
        }
        Ok(())
    });
}

/// Read the session file and run the real redaction pipeline for one queue
/// entry, entirely in-process -- this is why `preview` exists as a C ABI
/// call rather than only a socket method: the redacted body does not fit
/// the socket's 1 MiB frame cap, and computing preview locally guarantees it
/// can never disagree with what an upload sends (both run
/// `daemon::preview::build_preview`).
///
/// Returns NULL and sets `*err` (if non-null) on failure -- most commonly an
/// unknown `entry_id`, or (deliberately) a redacted body that contains a
/// byte that cannot cross this boundary as `char*` (a NUL): preview exists
/// to show exactly what an upload would send, so failing outright rather
/// than silently editing that content is the only option that keeps that
/// promise.
///
/// A non-NULL `handle` that is not a live `tc_handle*` is refused the
/// same way, before any dereference: NULL plus `*err` set to the fixed
/// label `"invalid-handle-pointer"`.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start`. `entry_id` must
/// be a valid NUL-terminated C string (or NULL). `err`, if non-null, must
/// point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_open(
    handle: *mut tc_handle,
    entry_id: *const c_char,
    err: *mut *mut c_char,
) -> *mut tc_preview {
    // `guard_forwarding`, not `guard`: every error this closure can
    // produce is already a fixed, content-free label --
    // `borrow_str`'s ("null-pointer"/"invalid-utf8"), this function's own
    // ("entry-id-invalid", "daemon-stopped", "body-contains-nul"), or
    // `ipc::open_preview`'s (already `&'static str` labels by
    // construction; see its doc comment in the daemon crate). Unlike
    // `tc_daemon_start`, nothing upstream of this call embeds a path.
    let outcome = guard_forwarding(|| {
        if handle.is_null() {
            anyhow::bail!("null-handle");
        }
        if !handle_pointer_is_live(handle) {
            anyhow::bail!("{ERR_INVALID_HANDLE_POINTER}");
        }
        let handle = unsafe { &*handle };
        // The redacted body is this ABI's in-process content exemption:
        // the socket's `preview` answers with the summary only. Refusing
        // is the honest outcome -- a summary where a body was asked for
        // would be a content promise this path cannot keep, and falling
        // through to `shared_of` would report a healthy attached handle
        // as a stopped daemon.
        if handle.attached.is_some() {
            anyhow::bail!("{ERR_PREVIEW_REQUIRES_EMBEDDED}");
        }
        let entry_id = unsafe { borrow_str(entry_id) }?;
        // Inferred as `uuid::Uuid` from `ipc::open_preview`'s signature
        // below -- the `uuid` crate is a transitive dependency (via
        // `trace-commons-contributor`), not a direct one this crate names,
        // per the brief's dependency list.
        let id = entry_id
            .parse()
            .map_err(|_| anyhow::anyhow!("entry-id-invalid"))?;
        let Some(shared) = shared_of(handle) else {
            anyhow::bail!("daemon-stopped");
        };
        // A dedicated OS thread with its own runtime, exactly as
        // `stop_embedded` and `tc_unsubscribe` use, and never
        // `handle.rt.block_on(..)` on the calling thread. This was the last
        // remaining reentrant `block_on` in the crate -- the same hazard
        // already fixed for `tc_daemon_stop`, and reproduced from a C host:
        // calling `tc_preview_open` from inside a `tc_subscribe` callback
        // (the most natural GUI flow there is -- receive `queue_changed`,
        // open the preview) runs on one of `handle.rt`'s own workers, where
        // tokio panics with "Cannot start a runtime from within a runtime".
        // `guard_forwarding` caught it and returned `err = "panic"`,
        // indistinguishable from a real internal panic, after tokio had
        // already dumped a backtrace to a signed menu-bar app's stderr.
        let preview = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "runtime-unavailable")?;
            rt.block_on(ipc::open_preview(&shared, id))
        })
        .join()
        .map_err(|_| anyhow::anyhow!("preview-thread-panicked"))?;
        let (summary, body) = preview.map_err(|label| anyhow::anyhow!("{label}"))?;
        // The body is content the contributor is being asked to approve
        // for upload; silently stripping a byte that cannot cross as
        // `char*` would make preview disagree with what actually gets
        // sent (see the module doc). Fail instead.
        let body = CString::new(body).map_err(|_| anyhow::anyhow!("body-contains-nul"))?;
        // Mapped to a fixed label rather than propagated via `?`, unlike
        // the code before this fix round: `guard_forwarding` forwards
        // whatever `Display` text reaches `guard_with`, and an unmapped
        // `serde_json::Error` here would not have been one of this
        // function's audited fixed labels.
        let summary_json = serde_json::to_string(&summary)
            .map_err(|_| anyhow::anyhow!("summary-serialize-failed"))?;
        let summary_json =
            CString::new(summary_json).map_err(|_| anyhow::anyhow!("summary-contains-nul"))?;
        Ok(tc_preview { body, summary_json })
    });
    match outcome {
        Ok(preview) => {
            let ptr = Box::into_raw(Box::new(preview));
            registry_insert(ptr as usize, AllocKind::Preview);
            ptr
        }
        Err(e) => {
            set_last_error(&e);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(&e) };
            }
            std::ptr::null_mut()
        }
    }
}

/// The turn index over a redacted preview body, as an owned JSON string:
/// `{entry_id, body_digest, envelope_digest, turn_count, turns: [{index,
/// role, tool_name, byte_offset, byte_len}]}`. Free it with
/// [`tc_string_free`]. Returns NULL and sets `*err` (if non-null, also
/// owned, also freed with `tc_string_free`) on failure.
///
/// An **overlay on the body, never a replacement for it.** A window renders
/// `tc_preview_body`'s bytes verbatim and draws a separator at each
/// `byte_offset`; the offsets index that exact string. Nothing here
/// re-renders the transcript, because a prose re-render would drop the
/// fields that have no prose form (`structured_payload`, `token_counts`,
/// `latency_ms`, `cost_usd`, `failure_modes`) and so would show a
/// contributor less than the artifact an approval covers.
///
/// `body_digest` is required and is the anchor: pass
/// `"sha256:<lowercase hex>"` over the exact UTF-8 bytes of the body being
/// displayed (the string `tc_preview_body` returned). A body the daemon
/// resolves that is not that one is refused with `preview-body-changed`
/// rather than indexed -- offsets against the wrong string still *look*
/// like a transcript, which is why this is not optional. Re-open the
/// preview, take the new body, and ask again.
///
/// Carries no redacted trace text: event-type labels, tool names the
/// envelope already records as metadata, and byte offsets.
///
/// A non-NULL `handle` that is not a live `tc_handle*` is refused the
/// same way, before any dereference: NULL plus `*err` set to the fixed
/// label `"invalid-handle-pointer"`.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start`. `entry_id` and
/// `body_digest` must be valid NUL-terminated C strings (or NULL, which is
/// an error). `err`, if non-null, must point to writable `*mut c_char`
/// storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_turns_json(
    handle: *mut tc_handle,
    entry_id: *const c_char,
    body_digest: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    // `guard_forwarding` for the same reason `tc_preview_open` uses it:
    // every error this closure can produce is already a fixed, content-free
    // label -- `borrow_str`'s, this function's own, or
    // `ipc::open_preview_turns`'s `&'static str` labels.
    let outcome = guard_forwarding(|| {
        if handle.is_null() {
            anyhow::bail!("null-handle");
        }
        if !handle_pointer_is_live(handle) {
            anyhow::bail!("{ERR_INVALID_HANDLE_POINTER}");
        }
        let handle = unsafe { &*handle };
        // The redacted body is this ABI's in-process content exemption:
        // the socket's `preview` answers with the summary only. Refusing
        // is the honest outcome -- a summary where a body was asked for
        // would be a content promise this path cannot keep, and falling
        // through to `shared_of` would report a healthy attached handle
        // as a stopped daemon.
        if handle.attached.is_some() {
            anyhow::bail!("{ERR_PREVIEW_REQUIRES_EMBEDDED}");
        }
        let entry_id = unsafe { borrow_str(entry_id) }?;
        let digest = unsafe { borrow_str(body_digest) }?.to_string();
        let id = entry_id
            .parse()
            .map_err(|_| anyhow::anyhow!("entry-id-invalid"))?;
        let Some(shared) = shared_of(handle) else {
            anyhow::bail!("daemon-stopped");
        };
        // A dedicated OS thread with its own runtime rather than
        // `handle.rt.block_on(..)`, for the reason spelled out in
        // `tc_preview_open`: the natural GUI flow calls this from inside a
        // `tc_subscribe` callback, which runs on one of `handle.rt`'s own
        // workers, where a nested `block_on` panics.
        let turns = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "runtime-unavailable")?;
            rt.block_on(ipc::open_preview_turns(&shared, id, &digest))
        })
        .join()
        .map_err(|_| anyhow::anyhow!("turns-thread-panicked"))?;
        turns.map_err(|label| anyhow::anyhow!("{label}"))
    });
    match outcome {
        Ok(json) => to_owned_cstring(&json),
        Err(e) => {
            set_last_error(&e);
            if !err.is_null() {
                unsafe { *err = to_owned_cstring(&e) };
            }
            std::ptr::null_mut()
        }
    }
}

/// The fixed label the borrowing preview accessors report for a pointer
/// that is not a live `tc_preview*`.
const ERR_INVALID_PREVIEW_POINTER: &str = "invalid-preview-pointer";

/// Validate a borrowed `tc_preview*` before any dereference, recording the
/// fixed label itself.
///
/// This runs *outside* [`guard`] on purpose: `guard` deliberately discards
/// the underlying error text and substitutes `"operation-failed"`, which
/// would hide the one label a host needs here to tell a bad pointer from an
/// ordinary failure. It performs no dereference and cannot panic (the
/// registry mutex is poison-tolerant), so nothing is given up by running it
/// before the panic guard.
fn preview_pointer_is_live(preview: *const tc_preview) -> bool {
    if registry_is(preview as usize, AllocKind::Preview) {
        return true;
    }
    set_last_error(ERR_INVALID_PREVIEW_POINTER);
    false
}

/// The redacted transcript, UTF-8. Borrowed: valid until `tc_preview_free`.
///
/// This is the one accessor in this ABI that deliberately carries trace
/// content, post-redaction, for an entry the caller already holds a preview
/// for. See the module doc's "The preview exemption" section.
///
/// Returns NULL and records a fixed `tc_last_error` label for a pointer
/// that is not a live `tc_preview*` (already freed, never ours, or another
/// kind of handle) -- see `registry_is` for what that check does and does
/// not guarantee.
///
/// # Safety
/// `preview` must be a live pointer from `tc_preview_open` (or NULL, which
/// returns NULL), and must not be freed concurrently by another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_body(preview: *const tc_preview) -> *const c_char {
    if preview.is_null() {
        return std::ptr::null();
    }
    if !preview_pointer_is_live(preview) {
        return std::ptr::null();
    }
    let outcome = guard(|| {
        let preview = unsafe { &*preview };
        Ok(preview.body.as_ptr())
    });
    outcome.unwrap_or_else(|e| {
        set_last_error(&e);
        std::ptr::null()
    })
}

/// Counts, sizes, and the opening prompt, as JSON. Borrowed: valid until
/// `tc_preview_free`.
///
/// Returns NULL and records a fixed `tc_last_error` label for a pointer
/// that is not a live `tc_preview*` -- see `registry_is`.
///
/// # Safety
/// `preview` must be a live pointer from `tc_preview_open` (or NULL, which
/// returns NULL), and must not be freed concurrently by another thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_summary_json(preview: *const tc_preview) -> *const c_char {
    if preview.is_null() {
        return std::ptr::null();
    }
    if !preview_pointer_is_live(preview) {
        return std::ptr::null();
    }
    let outcome = guard(|| {
        let preview = unsafe { &*preview };
        Ok(preview.summary_json.as_ptr())
    });
    outcome.unwrap_or_else(|e| {
        set_last_error(&e);
        std::ptr::null()
    })
}

/// Search the redacted body for `needle`, a local scan over the in-memory
/// string (no protocol -- see the design's rationale for why preview is
/// in-process). Matches are non-overlapping, left-to-right, and reported as
/// UTF-8 **byte** offsets (not character offsets) into the body. An empty
/// `needle` matches nothing (returns 0, `*matches_json = "[]"`) rather than
/// every position.
///
/// Returns the number of matches, or -1 on error (including a match count
/// that overflows a 32-bit count, which is reported as an error rather than
/// silently truncated). On success, `*matches_json` is set to an owned JSON
/// array of byte offsets; free with `tc_string_free`. On error,
/// `*matches_json` (if non-null) is set to NULL -- there is nothing to
/// free.
///
/// Returns -1 and records a fixed `tc_last_error` label for a pointer that
/// is not a live `tc_preview*` -- see `registry_is`.
///
/// # Safety
/// `preview` must be a live pointer from `tc_preview_open`, and must not be
/// freed concurrently by another thread. `needle` must be a valid
/// NUL-terminated C string. `matches_json`, if non-null, must point to
/// writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_search(
    preview: *const tc_preview,
    needle: *const c_char,
    matches_json: *mut *mut c_char,
) -> i32 {
    if !preview.is_null() {
        match guard(|| Ok(preview_pointer_is_live(preview))) {
            Ok(true) => {}
            Ok(false) => {
                let _ = guard(|| {
                    if !matches_json.is_null() {
                        unsafe { *matches_json = std::ptr::null_mut() };
                    }
                    Ok(())
                });
                return -1;
            }
            Err(e) => {
                set_last_error(&e);
                return -1;
            }
        }
    }
    let outcome = guard(|| {
        if preview.is_null() {
            anyhow::bail!("null-preview");
        }
        let preview = unsafe { &*preview };
        let needle = unsafe { borrow_str(needle) }?;
        if needle.is_empty() {
            return Ok((0i32, "[]".to_string()));
        }
        let body = preview
            .body
            .to_str()
            .map_err(|_| anyhow::anyhow!("invalid-utf8"))?;
        let mut offsets = Vec::new();
        let mut start = 0usize;
        while let Some(pos) = body[start..].find(needle) {
            let abs = start + pos;
            offsets.push(abs);
            start = abs + needle.len().max(1);
            if start > body.len() {
                break;
            }
        }
        let count =
            i32::try_from(offsets.len()).map_err(|_| anyhow::anyhow!("too-many-matches"))?;
        let json = serde_json::to_string(&offsets)?;
        Ok((count, json))
    });
    match outcome {
        Ok((count, json)) => {
            if !matches_json.is_null() {
                unsafe { *matches_json = to_owned_cstring(&json) };
            }
            count
        }
        Err(e) => {
            set_last_error(&e);
            if !matches_json.is_null() {
                unsafe { *matches_json = std::ptr::null_mut() };
            }
            -1
        }
    }
}

/// Count occurrences of `needle` in an entry's PRE-redaction session text.
///
/// Returns the match count, or -1 on error. Reports a COUNT ONLY: no offsets,
/// no context, no bytes.
///
/// Takes a handle and an entry id rather than a `tc_preview*` deliberately.
/// `tc_preview` holds `body` and `summary_json`, both post-redaction, and must
/// not acquire pre-redaction bytes: hanging the raw session off the preview
/// would keep an unredacted transcript resident for as long as a sheet stays
/// open. The daemon reads the file, counts, and drops it.
///
/// # Safety
/// `handle` must be a live pointer from `tc_daemon_start` (or NULL, which
/// returns -1), and must not be freed concurrently by another thread.
/// `entry_id` and `needle` must be valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_search_original(
    handle: *mut tc_handle,
    entry_id: *const c_char,
    needle: *const c_char,
) -> i32 {
    let outcome = guard(|| {
        if handle.is_null() {
            anyhow::bail!("null-handle");
        }
        if !handle_pointer_is_live(handle) {
            anyhow::bail!("{ERR_INVALID_HANDLE_POINTER}");
        }
        let handle = unsafe { &*handle };
        // Type inferred from `ipc::search_original`'s signature below: the
        // `uuid` crate is a transitive dependency here, not a direct one this
        // crate names, so naming it would add a dependency. Same reasoning as
        // `tc_preview_open`.
        let entry_id = unsafe { borrow_str(entry_id) }?
            .parse()
            .map_err(|_| anyhow::anyhow!("entry-id-invalid"))?;
        let needle = unsafe { borrow_str(needle) }?.to_string();
        let Some(shared) = shared_of(handle) else {
            anyhow::bail!("daemon-stopped");
        };
        // A dedicated thread with its own runtime, for the same reason
        // `tc_preview_open` uses one: this is callable from inside a
        // `tc_subscribe` callback, where `block_on` on a runtime worker panics
        // with "Cannot start a runtime from within a runtime".
        let count = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(ipc::search_original(&shared, entry_id, &needle))
                .map_err(|label| anyhow::anyhow!("{label}"))
        })
        .join()
        .map_err(|_| anyhow::anyhow!("panic"))??;
        i32::try_from(count).map_err(|_| anyhow::anyhow!("too-many-matches"))
    });
    outcome.unwrap_or_else(|e| {
        set_last_error(&e);
        -1
    })
}

/// Free a preview handle. Safe to call with NULL (no-op). Invalidates every
/// `const char*` previously returned by `tc_preview_body` /
/// `tc_preview_summary_json` for this handle. Detects and refuses a double
/// free or a pointer that is not a live `tc_preview*` (for instance a
/// `tc_handle*` passed here by mistake), recording a fixed label via
/// `tc_last_error` and leaking rather than acting on it.
///
/// # Safety
/// `preview`, if non-null, must be a pointer previously returned by
/// `tc_preview_open` and not already freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_preview_free(preview: *mut tc_preview) {
    if preview.is_null() {
        return;
    }
    if let Err(label) = registry_take(preview as usize, AllocKind::Preview) {
        set_last_error(label);
        return;
    }
    let _ = guard(|| {
        drop(unsafe { Box::from_raw(preview) });
        Ok(())
    });
}

/// Free a string returned by this library. Safe to call with NULL (no-op).
/// This is the only valid way to free any `char*` this crate returns; do
/// not free it with the caller's own allocator. Detects and refuses a
/// double free or a pointer this crate did not allocate as an owned
/// string (for instance a `tc_preview*`/`tc_handle*` passed here by
/// mistake), recording a fixed label via `tc_last_error` and leaking
/// rather than acting on it.
///
/// # Safety
/// `s`, if non-null, must be a pointer previously returned by a function in
/// this crate as an owned `char*`, and must not already have been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_string_free(s: *mut c_char) {
    if s.is_null() {
        return;
    }
    if let Err(label) = registry_take(s as usize, AllocKind::String) {
        set_last_error(label);
        return;
    }
    let _ = guard(|| {
        drop(unsafe { CString::from_raw(s) });
        Ok(())
    });
}

/// The last error recorded on the calling thread, or NULL if none has been
/// recorded yet. Borrowed: valid until the next call, on this same thread,
/// to any function in this crate that records a new error.
#[unsafe(no_mangle)]
pub extern "C" fn tc_last_error() -> *const c_char {
    let outcome = guard(|| {
        LAST_ERROR
            .try_with(|cell| {
                cell.borrow()
                    .as_ref()
                    .map(|c| c.as_ptr())
                    .unwrap_or(std::ptr::null())
            })
            .map_err(|_| anyhow::anyhow!("tls-unavailable"))
    });
    // No further error recording here: this function IS the error-reporting
    // accessor, so failing to read the thread-local has nothing useful left
    // to report into.
    outcome.unwrap_or(std::ptr::null())
}

/// Borrow a `&str` from an incoming `const char*`, null-checked and
/// UTF-8-checked. Both failure modes are ordinary errors, not crashes, per
/// the non-negotiable safety rules: a caller passing NULL, or bytes that are
/// not valid UTF-8, gets an error string back.
///
/// # Safety
/// `ptr`, if non-null, must point to a valid, NUL-terminated C string whose
/// backing memory outlives the returned borrow.
unsafe fn borrow_str<'a>(ptr: *const c_char) -> anyhow::Result<&'a str> {
    if ptr.is_null() {
        anyhow::bail!("null-pointer");
    }
    let c = unsafe { CStr::from_ptr(ptr) };
    c.to_str().map_err(|_| anyhow::anyhow!("invalid-utf8"))
}

/// Describe the session stores on this machine, so a roots screen can ask
/// the contributor about something specific.
///
/// Needs no handle: it runs BEFORE any daemon exists, which is the whole
/// point -- the screen that uses it is the one clearing the refusal that
/// stops a daemon from starting.
///
/// Returns an owned JSON array; free it with [`tc_string_free`]. Each
/// element carries `source` (`claude-code`, `codex`, `gemini-cli`, `cline`
/// or `opencode`), `path`, `exists`, `session_count`, `most_recent`,
/// `total_bytes` (the counted session files' size, or null when not
/// measured), `relocated_by_env` and `answers_at`. OpenCode identifies its database file;
/// selecting it explicitly opts into local session discovery.
///
/// `answers_at` is a fixed label this build ships with, never something
/// checked against the tool actually installed: it names what the released
/// tool defaults to, not what a contributor may have reconfigured it to do.
///
/// This is the one place in this ABI that deliberately returns a filesystem
/// path. Everywhere else a path is withheld, because elsewhere the caller is
/// being told about a trace. Here the caller is the contributor's own
/// machine asking the contributor which of their own folders to watch, and a
/// consent prompt that will not name what it is asking about is not a
/// consent prompt. It reads directory entries and session metadata only;
/// OpenCode uses a read-only database query, never transcript bodies.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_discover_sources() -> *mut c_char {
    guarded_string_no_err(|| {
        let found = trace_commons_contributor::source::discovery::probe_this_machine();
        let json = serde_json::to_string(&found).unwrap_or_else(|_| "[]".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Describe a folder the contributor has already named as their OpenCode
/// export directory, so a Customize screen can say "N sessions found" for
/// the folder they just picked rather than trusting the folder name alone.
///
/// Needs no handle, like [`tc_discover_sources`]. A path ending in
/// `opencode.db` describes a native store; a directory describes exports.
/// Existing directory declarations retain their export-only scope.
///
/// Returns an owned JSON object with the same shape as one row of
/// [`tc_discover_sources`] -- `source` (always `"opencode"`), `path`,
/// `exists`, `session_count`, `most_recent`, `relocated_by_env` (always
/// `false`: nothing relocates this folder but the contributor) and
/// `answers_at` (always `null`: OpenCode ships with no single default
/// vendor to name). Free it with [`tc_string_free`].
///
/// Reads session metadata only, including read-only SQLite metadata queries
/// for an explicitly selected native database.
///
/// Returns NULL for a NULL or non-UTF-8 `path`, recording `null-pointer` or
/// `invalid-utf8`, and NULL on a caught panic.
///
/// # Safety
/// `path` must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_discover_opencode_export(path: *const c_char) -> *mut c_char {
    guard_forwarding(|| {
        let path = unsafe { borrow_str(path) }?;
        let candidate = trace_commons_contributor::source::discovery::describe_opencode(
            std::path::Path::new(path),
        );
        let json = serde_json::to_string(&candidate).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
    .unwrap_or_else(|err| {
        set_last_error(&err);
        std::ptr::null_mut()
    })
}

/// Recognise a folder the contributor picked, by its layout alone, so "add
/// your tool" can say which tool's sessions it holds.
///
/// Needs no handle, like [`tc_discover_sources`]. Returns an owned JSON
/// array whose elements have the shape of one row of
/// [`tc_discover_sources`] -- `source` (`claude-code`, `codex`,
/// `gemini-cli`, `cline`, `opencode` or `trajectory`), `path` (the picked
/// folder itself), `exists`, `session_count`, `most_recent`,
/// `relocated_by_env` (always `false`) and `answers_at`. One element per kind
/// whose layout matches; a folder that fits two kinds (a flat folder of
/// `.json` files is both an OpenCode and a trajectory export) reports both,
/// and one that fits none, or is not there, is `[]`. Free it with
/// [`tc_string_free`].
///
/// Reads directory entries and metadata only, follows no symlink below the
/// picked folder, and never opens a file, per the same rule
/// [`tc_discover_sources`] follows.
///
/// Returns NULL for a NULL or non-UTF-8 `path`, recording `null-pointer` or
/// `invalid-utf8`, and NULL on a caught panic.
///
/// # Safety
/// `path` must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_describe_folder(path: *const c_char) -> *mut c_char {
    guard_forwarding(|| {
        let path = unsafe { borrow_str(path) }?;
        let found = trace_commons_contributor::source::discovery::describe_folder(
            std::path::Path::new(path),
        );
        let json = serde_json::to_string(&found).unwrap_or_else(|_| "[]".to_string());
        Ok(to_owned_cstring(&json))
    })
    .unwrap_or_else(|err| {
        set_last_error(&err);
        std::ptr::null_mut()
    })
}

/// Every fixed word on the routing surface, in one call.
///
/// Needs no handle: it describes the build, not a running daemon.
///
/// Returns an owned JSON object whose keys are `RoutingCopy`'s fields; free
/// it with [`tc_string_free`].
///
/// ONE CALL, NOT ONE PER STRING. `tc_scrub_detector_names` answers a single
/// question and returns a single list; this is a whole screen's wording and
/// must arrive as a set. Exporting the words one at a time would let a shell
/// take four of them and hand-write the fifth, and a hand-written word on
/// this surface is a privacy claim that silently stops matching the one the
/// other two shells print.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_routing_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::routing_copy::routing_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The C ABI's spelling of
/// [`trace_commons_contributor::routing_copy::ToolWiring`].
///
/// Anything outside 0..=1 is [`ToolWiring::Unknown`], which is the value
/// that claims nothing. That is deliberate rather than an error: a shell
/// built against a later header, or one that passed a value this build has
/// never heard of, must produce no verdict rather than a confident one.
fn tool_wiring_from_abi(value: i32) -> trace_commons_contributor::routing_copy::ToolWiring {
    use trace_commons_contributor::routing_copy::ToolWiring;
    match value {
        TC_TOOL_WIRING_WIRED => ToolWiring::Wired,
        TC_TOOL_WIRING_NOT_WIRED => ToolWiring::NotWired,
        _ => ToolWiring::Unknown,
    }
}

/// IronWire listed this tool and said it is pointed at a local address.
const TC_TOOL_WIRING_WIRED: i32 = 0;
/// IronWire listed this tool and said it is not.
const TC_TOOL_WIRING_NOT_WIRED: i32 = 1;

/// The tone values [`tc_routing_tool_tone`] and [`tc_routing_state_tone`]
/// answer in.
///
/// ONE NUMBERING FOR BOTH. A tool word can never be `HELD` -- only a daemon
/// state waits on something -- but giving the two calls separate numberings
/// would mean two `1`s meaning different things on one ABI, and a shell that
/// mapped the wrong one would mispaint a privacy claim rather than fail.
const TC_ROUTING_TONE_NEUTRAL: i32 = 0;
const TC_ROUTING_TONE_HELD: i32 = 1;
const TC_ROUTING_TONE_CLEAR: i32 = 2;
/// Reachable only from [`tc_routing_state_tone`], and only for the state
/// that is asking somebody to change something on this machine. Added
/// rather than folded into `NEUTRAL` because neutral is what the off
/// sentence is painted in, and "cannot read" painted like "off" is the
/// defect this value exists to remove.
const TC_ROUTING_TONE_ATTENTION: i32 = 3;

/// One tool's word, from what the contributor said about that tool's
/// sessions and what IronWire said about that tool.
///
/// `source_mode` is `get_settings`'s `*_source_mode` -- `off`, `watch` or
/// `unset`. `wiring` is `TC_TOOL_WIRING_*`; anything else is the unknown
/// state, which claims nothing.
///
/// THE BRANCH TABLE CROSSES, NOT ONLY THE WORDS. [`tc_routing_copy`] hands
/// a shell four words; without this call each shell also decides which of
/// the four a tool gets, and three native copies of that decision can drift
/// apart silently while every string stays identical. The words could not
/// drift; the branching could, in three places, and nothing in this repo
/// would have noticed.
///
/// Pair every call with [`tc_routing_tool_tone`] rather than comparing the
/// returned word against the private one. `Private` is a substring of the
/// denial that must never come back.
///
/// Returns an owned string; free it with [`tc_string_free`]. Returns NULL
/// for a NULL or non-UTF-8 `source_mode`, recording `null-pointer` or
/// `invalid-utf8`: a shell that cannot say what the contributor declared
/// should get no word rather than one built on a guess.
///
/// # Safety
/// `source_mode` must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_tool_word(
    source_mode: *const c_char,
    wiring: i32,
) -> *mut c_char {
    guard_forwarding(|| {
        let source_mode = unsafe { borrow_str(source_mode) }?;
        Ok(to_owned_cstring(
            trace_commons_contributor::routing_copy::tool_word(
                source_mode,
                tool_wiring_from_abi(wiring),
            ),
        ))
    })
    .unwrap_or_else(|err| {
        set_last_error(&err);
        std::ptr::null_mut()
    })
}

/// How the word [`tc_routing_tool_word`] returned is painted:
/// `TC_ROUTING_TONE_NEUTRAL` or `TC_ROUTING_TONE_CLEAR`.
///
/// Takes the same two inputs as the word, so the two stay in step by
/// construction. **A shell must not recover this by comparing the rendered
/// word against the private one** -- that is a text comparison against a
/// privacy claim, and `Private` is a substring of `Not private`.
///
/// Answers `TC_ROUTING_TONE_NEUTRAL` -- the tone that claims nothing -- for a
/// NULL or non-UTF-8 `source_mode` and on a caught panic. There is no
/// failure value: a styling call that returned an error would leave a shell
/// choosing a tone for itself, which is the thing this exists to stop.
///
/// # Safety
/// `source_mode` must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_tool_tone(source_mode: *const c_char, wiring: i32) -> i32 {
    use trace_commons_contributor::routing_copy::ToolTone;
    guard(|| {
        let Ok(source_mode) = (unsafe { borrow_str(source_mode) }) else {
            return Ok(TC_ROUTING_TONE_NEUTRAL);
        };
        Ok(
            match trace_commons_contributor::routing_copy::tool_tone(
                source_mode,
                tool_wiring_from_abi(wiring),
            ) {
                ToolTone::Neutral => TC_ROUTING_TONE_NEUTRAL,
                ToolTone::Clear => TC_ROUTING_TONE_CLEAR,
            },
        )
    })
    .unwrap_or(TC_ROUTING_TONE_NEUTRAL)
}

/// The daemon's routing state, in words.
///
/// Exported for the same reason [`tc_routing_tool_word`] is: the sentences
/// were already shared, but the mapping from `awaiting_rows` / `rows_seen`
/// / anything-else onto them was written out again in each shell, and three
/// copies of a branch can disagree while three copies of a string cannot.
///
/// An unfamiliar nonempty state reads as unavailable, not Off or a token
/// failure. NULL, non-UTF-8 and empty input preserve the legacy empty-state
/// behavior. None falls through to an "on" sentence.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_state_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        // Preserve legacy empty input; unfamiliar nonempty labels are
        // handled separately by the shared unavailable-state branch.
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::routing_copy::ironwire_state_line(state),
        ))
    })
}

/// How firmly the sentence [`tc_routing_state_line`] returned reads:
/// `TC_ROUTING_TONE_NEUTRAL`, `_HELD`, `_CLEAR` or `_ATTENTION`.
///
/// Exported for the reason the sentence is. This was the last routing branch
/// table still written out natively in all three shells -- `routing_tone` in
/// GTK, `tone(forState:)` in Swift, `StateTone` in C# -- three copies of one
/// decision that agreed today and could drift apart in silence tomorrow.
///
/// `awaiting_rows` is `HELD` and never an error, because a reader built a
/// moment ago starts empty by construction and that is the state a
/// contributor sees immediately after touching anything on this card.
///
/// `token_unreadable` is `ATTENTION`, and it is the only state that reaches
/// that value. It is a fact about this machine -- the reader could not be
/// built -- and not a verdict about anything remote, which is why it does
/// not read as an alarm; but it is not `NEUTRAL` either, because neutral is
/// the off sentence's tone and this state's switch is on.
///
/// Answers `TC_ROUTING_TONE_NEUTRAL` -- the tone that claims nothing -- for a
/// state this build has never heard of, for a NULL or non-UTF-8 `state`, and
/// on a caught panic. There is no failure value, for the reason on
/// [`tc_routing_tool_tone`].
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_state_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::routing_copy::StateTone;
    guard(|| {
        // An unreadable state is a state this build does not know, and the
        // rule for those is already the safe one -- the same rule, and the
        // same fallback, as `tc_routing_state_line`.
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::routing_copy::ironwire_state_tone(state) {
                StateTone::Neutral => TC_ROUTING_TONE_NEUTRAL,
                StateTone::Held => TC_ROUTING_TONE_HELD,
                StateTone::Clear => TC_ROUTING_TONE_CLEAR,
                StateTone::Attention => TC_ROUTING_TONE_ATTENTION,
            },
        )
    })
    .unwrap_or(TC_ROUTING_TONE_NEUTRAL)
}

/// The routing surface's "that file could not be used" sentence, assembled.
///
/// `token_path` may be NULL, which is the case where nothing resolved at
/// all; the sentence for that says what to do instead of naming a file it
/// does not have.
///
/// ASSEMBLED HERE, DELIBERATELY. The alternative -- exporting a template
/// with a `{path}` in it and letting each shell format it -- would make the
/// shells a fourth, fifth and sixth place this wording lives, each free to
/// drop a clause around the hole, and nothing in this repo would notice.
/// The sweep in `routing_copy` renders these sentences and checks them; it
/// can only do that for sentences finished on this side.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `token_path`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_token_line(token_path: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        // A NULL path is the "nothing resolved" case and not an error. Bytes
        // that are not UTF-8 are treated the same way: this sentence exists
        // to tell somebody what to do next, and refusing to produce it
        // because a path is oddly encoded would leave the screen silent.
        let path = if token_path.is_null() {
            None
        } else {
            unsafe { borrow_str(token_path) }.ok()
        };
        Ok(to_owned_cstring(
            &trace_commons_contributor::routing_copy::ironwire_token_line(path),
        ))
    })
}

/// The routing surface's "nothing answered" sentence, assembled.
///
/// `port` outside 1..=65535 -- including the 0 a caller passes for "no port
/// was tried" -- produces the sentence that names no port, rather than one
/// that names a port number nobody used.
///
/// Assembled here for the reason on [`tc_routing_token_line`].
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_routing_unreachable_line(port: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let port = u16::try_from(port).ok().filter(|p| *p != 0);
        Ok(to_owned_cstring(
            &trace_commons_contributor::routing_copy::ironwire_unreachable_line(port),
        ))
    })
}

/// The routing surface's discovery sentence, assembled.
///
/// `port` is what `discover_routing` reported, or 0 for a machine that
/// published no pointer. A port outside 1..=65535 is treated as 0 -- the
/// sentence for "nothing was discovered", which names no port rather than
/// naming one nothing published.
///
/// **A machine with no pointer is not an error**, and neither branch of
/// this sentence says otherwise. It is the ordinary state of a machine
/// without IronWire, which is most of them, and there is nothing for a
/// caller to handle: both branches are a real sentence.
///
/// Assembled here for the reason on [`tc_routing_token_line`].
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_routing_discovery_line(port: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let port = u16::try_from(port).ok().filter(|p| *p != 0);
        Ok(to_owned_cstring(
            &trace_commons_contributor::routing_copy::ironwire_discovery_line(port),
        ))
    })
}

/// The routing surface's "Last checked ..." sentence, assembled.
///
/// `when` is the shell's own humanised time -- "an hour ago", "yesterday".
/// That is the one piece of this surface each shell renders for itself,
/// because it is a rendering of a timestamp and not wording about routing.
/// The words around it are still written once, here.
///
/// A NULL or non-UTF-8 `when` returns NULL and records an error: unlike the
/// two sentences above there is no meaningful shorter form of this one --
/// "Last checked " with nothing after it is worse than no line at all -- and
/// a shell that has no timestamp should not be calling it.
///
/// Uses [`guard_forwarding`] rather than [`guard`], which the rule on that
/// function permits here: the closure's only error paths are
/// [`borrow_str`]'s two fixed labels, `null-pointer` and `invalid-utf8`.
/// Neither embeds any caller content, so forwarding them is exactly as safe
/// as the fixed label, and a shell can tell the two apart.
///
/// Returns an owned string; free it with [`tc_string_free`].
///
/// # Safety
/// `when` must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_routing_last_checked(when: *const c_char) -> *mut c_char {
    guard_forwarding(|| {
        let when = unsafe { borrow_str(when) }?;
        Ok(to_owned_cstring(
            &trace_commons_contributor::routing_copy::last_checked_line(when),
        ))
    })
    .unwrap_or_else(|err| {
        set_last_error(&err);
        std::ptr::null_mut()
    })
}

/// Every fixed sentence on the consent surface, in one call.
///
/// Needs no handle: it describes the build, not a running daemon.
///
/// Returns an owned JSON object whose keys are `ConsentCopy`'s fields; free
/// it with [`tc_string_free`].
///
/// ONE CALL, NOT ONE PER SENTENCE. Six sentences is not six exports: a
/// per-sentence export would let a shell take some of them and hand-write the
/// rest, and `gate_statement` and the `auto_*` three are claims about what
/// leaves this machine that a contributor reads immediately above an
/// irreversible button.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_consent_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::consent_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The per-tool states of the harness list.
///
/// DELIBERATELY DISJOINT from `TC_ROUTING_TONE_*` (0..=3),
/// `TC_WITNESS_TONE_*` (10..=14) and `TC_PRIVATE_INFERENCE_TONE_*`
/// (20..=24), for the reason those ranges give: a shell that cross-wired two
/// mappers with overlapping ranges would render one surface's value as
/// another's meaning, and a disjoint range makes that mistake wrong for every
/// value rather than only for the dangerous one.
///
/// A value this header does not define must be rendered as
/// `TC_HARNESS_STATE_UNKNOWN`. The unsafe direction here is the working
/// light: `TC_HARNESS_STATE_ANSWERING` is a claim that a call actually
/// arrived, and a state a shell has no words for must never be painted as
/// that.
pub const TC_HARNESS_STATE_UNKNOWN: i32 = 30;
pub const TC_HARNESS_STATE_NOT_CONNECTED: i32 = 31;
pub const TC_HARNESS_STATE_CONNECTED_NO_CALLS: i32 = 32;
pub const TC_HARNESS_STATE_ANSWERING: i32 = 33;
/// A call arrived in this tool's protocol family, and more than one connected
/// tool speaks that family, so it cannot be attributed to either. Its own
/// value precisely so a shell cannot render it as `ANSWERING` -- the ledger
/// records a facade, not a tool id, and this is the state where that limit
/// shows.
pub const TC_HARNESS_STATE_ACTIVITY_SHARED: i32 = 34;

/// What planning an edit turned out to be.
///
/// Disjoint again, and for the same reason. `TC_HARNESS_PLAN_UNKNOWN` is the
/// answer for an outcome this build has never heard of; it is not
/// committable, which is the safe direction.
pub const TC_HARNESS_PLAN_UNKNOWN: i32 = 40;
pub const TC_HARNESS_PLAN_CHANGES: i32 = 41;
pub const TC_HARNESS_PLAN_NOOP: i32 = 42;
pub const TC_HARNESS_PLAN_UNPARSEABLE: i32 = 43;
pub const TC_HARNESS_PLAN_NOT_INSTALLED: i32 = 44;
pub const TC_HARNESS_PLAN_ENTRY_UNUSABLE: i32 = 45;
pub const TC_HARNESS_PLAN_NO_CONFIG_PATH: i32 = 46;
pub const TC_HARNESS_PLAN_UNSUPPORTED_VERSION: i32 = 47;
pub const TC_HARNESS_PLAN_MODELS_UNAVAILABLE: i32 = 48;

/// One `harness_list` row's `state`, as a code.
///
/// `state` is the `state` field of a `harness_list` harness row:
/// `not_connected`, `connected_no_calls`, `answering`, `activity_shared` or
/// `unknown`.
///
/// Exported for the reason `tc_private_inference_state_tone` is: the mapping
/// from a label onto what a surface draws is one decision, and three native
/// copies of it agree today and drift in silence tomorrow. The dangerous
/// direction is specific here -- `answering` is the only value that means a
/// call was actually served, and it is the one a shell is most tempted to
/// infer from `connected`.
///
/// Answers `TC_HARNESS_STATE_UNKNOWN` for a label this build has never heard
/// of, for a NULL or non-UTF-8 `state`, and on a caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_harness_state_code(state: *const c_char) -> i32 {
    use trace_commons_contributor::harness_state::HarnessState;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(match HarnessState::from_label(state) {
            Some(HarnessState::NotConnected) => TC_HARNESS_STATE_NOT_CONNECTED,
            Some(HarnessState::ConnectedNoCalls) => TC_HARNESS_STATE_CONNECTED_NO_CALLS,
            Some(HarnessState::Answering) => TC_HARNESS_STATE_ANSWERING,
            Some(HarnessState::ActivityShared) => TC_HARNESS_STATE_ACTIVITY_SHARED,
            Some(HarnessState::Unknown) | None => TC_HARNESS_STATE_UNKNOWN,
        })
    })
    .unwrap_or(TC_HARNESS_STATE_UNKNOWN)
}

/// One `harness_plan` result's `outcome`, as a code.
///
/// `outcome` is `changes`, `noop`, `unparseable`, `not_installed`,
/// `entry_unusable` or `no_config_path`.
///
/// The branch that matters is `unparseable` against `noop`: one is "nothing
/// to change" and the other is "we refused to rewrite a file we could not
/// read, and it needs a human". A shell that collapses them tells a
/// contributor with a broken config file that everything is fine.
///
/// `occupied` is NOT an outcome. A plan can carry changes and occupied slots
/// at once, so the occupied list rides alongside on the response and must be
/// rendered whatever this returns.
///
/// Answers `TC_HARNESS_PLAN_UNKNOWN` for a label this build has never heard
/// of, for a NULL or non-UTF-8 `outcome`, and on a caught panic.
///
/// # Safety
/// `outcome`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_harness_plan_outcome_code(outcome: *const c_char) -> i32 {
    use trace_commons_contributor::harness_state::PlanOutcome;
    guard(|| {
        let outcome = if outcome.is_null() {
            ""
        } else {
            unsafe { borrow_str(outcome) }.unwrap_or("")
        };
        Ok(match PlanOutcome::from_label(outcome) {
            Some(PlanOutcome::Changes) => TC_HARNESS_PLAN_CHANGES,
            Some(PlanOutcome::Noop) => TC_HARNESS_PLAN_NOOP,
            Some(PlanOutcome::Unparseable) => TC_HARNESS_PLAN_UNPARSEABLE,
            Some(PlanOutcome::NotInstalled) => TC_HARNESS_PLAN_NOT_INSTALLED,
            Some(PlanOutcome::EntryUnusable) => TC_HARNESS_PLAN_ENTRY_UNUSABLE,
            Some(PlanOutcome::NoConfigPath) => TC_HARNESS_PLAN_NO_CONFIG_PATH,
            Some(PlanOutcome::UnsupportedVersion) => TC_HARNESS_PLAN_UNSUPPORTED_VERSION,
            Some(PlanOutcome::ModelsUnavailable) => TC_HARNESS_PLAN_MODELS_UNAVAILABLE,
            None => TC_HARNESS_PLAN_UNKNOWN,
        })
    })
    .unwrap_or(TC_HARNESS_PLAN_UNKNOWN)
}

/// The sentence for one `harness_list` row's `state`.
///
/// `state` is the same label [`tc_harness_state_code`] takes:
/// `not_connected`, `connected_no_calls`, `answering`, `activity_shared` or
/// `unknown`.
///
/// THE SENTENCE CROSSES, NOT ONLY THE CODE. Exporting the code alone left
/// each shell to write its own map from a state onto one of the payload's
/// sentences -- Swift, C# and Rust, three copies of one decision, agreeing
/// today and drifting in silence tomorrow. This is that decision.
///
/// TWO STATES ANSWER THE EMPTY STRING, AND THE EMPTINESS IS THE POINT.
/// `activity_shared` and `unknown` have no sentence and may not borrow one:
/// the answering sentence says a call from *it* reached this computer, and
/// the pronoun names the row's own tool, which is exactly what
/// `activity_shared` says cannot be worked out. Render an empty string as no
/// line at all, and never as the working light.
///
/// The empty string is also the answer for a label this build has never
/// heard of, for a NULL or non-UTF-8 `state`, and on a caught panic.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_harness_state_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::harness_state_line(state),
        ))
    })
}

/// The sentence one `harness_plan` outcome carries.
///
/// `outcome` is the same label [`tc_harness_plan_outcome_code`] takes:
/// `changes`, `noop`, `unparseable`, `not_installed`, `entry_unusable` or
/// `no_config_path`.
///
/// THE SENTENCE CROSSES, NOT ONLY THE CODE, for the reason
/// [`tc_harness_state_line`] gives. Only `unparseable` had a sentence
/// anywhere before this, and each shell wrote that one arm itself; the other
/// four non-committable outcomes had none at all, so a preview opened with a
/// title, a path, no changes, no explanation and a way out.
///
/// `changes` ANSWERS THE EMPTY STRING, and the emptiness is the point: a
/// plan with changes in it shows them, and a sentence above them announcing
/// that there are changes is this app narrating its own list. Render an
/// empty string as no line at all.
///
/// The empty string is also the answer for a label this build has never
/// heard of -- which may not borrow the nearest refusal -- for a NULL or
/// non-UTF-8 `outcome`, and on a caught panic.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `outcome`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_harness_outcome_line(outcome: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let outcome = if outcome.is_null() {
            ""
        } else {
            unsafe { borrow_str(outcome) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::harness_outcome_line(outcome),
        ))
    })
}

/// When the last call from a connected tool was answered here, assembled.
///
/// `seconds_ago` is how long ago the caller worked out that call arrived,
/// from a `harness_list` row's `last_call_at`. ABSENCE IS AN OUT-OF-RANGE
/// INTEGER, the convention [`tc_private_inference_serving_line`] already
/// uses: any negative value -- including the one a shell passes for an
/// absent or unparseable timestamp -- gives the empty string rather than a
/// sentence about a call nobody saw. A shell draws nothing for it, because
/// the state line above has already said the part that is true.
///
/// Assembled here rather than exported as a template with a hole in it, for
/// the reason on [`tc_routing_token_line`]: a shell handed a pattern is a
/// fourth place the wording drifts. Before this existed the sentence was
/// reachable only by the one shell that links this crate natively, and the
/// other two rendered nothing at all for the same state.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_harness_last_call_line(seconds_ago: i64) -> *mut c_char {
    guarded_string_no_err(|| {
        let seconds = u64::try_from(seconds_ago).ok();
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::harness_last_call_line(seconds),
        ))
    })
}

/// What the calls answered on this computer have cost since midnight,
/// assembled.
///
/// `micros` is millionths of a dollar, from a `harness_list` answer's
/// `spend.micros`. ABSENCE IS AN OUT-OF-RANGE INTEGER, the convention
/// [`tc_harness_last_call_line`] and [`tc_private_inference_serving_line`]
/// already use: any negative value -- which is what a shell passes for
/// `spend.known == false` -- gives the empty string, drawn as no line at
/// all.
///
/// THAT ENCODING IS THE POINT OF THIS EXPORT. "Nobody could measure this"
/// and "nothing was spent" are different facts, and a shell that formatted
/// its own amount would have to decide for itself what the first one looks
/// like. Every shell that has ever had to make that decision has eventually
/// rendered it as zero, which puts a confident figure in front of a
/// contributor that nothing supports -- the same class of defect as painting
/// a state this build has no words for as working.
///
/// The rounding is here for the smaller half of the same reason: three
/// shells rounding money three ways is three answers to one question.
///
/// The scope the figure does not cover -- another computer, a browser, work
/// a monthly plan already paid for -- is the payload's
/// `harnesses_spend_scope`, drawn beside this sentence and only when this
/// sentence is drawn at all.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_harness_spend_line(micros: i64) -> *mut c_char {
    guarded_string_no_err(|| {
        let micros = u64::try_from(micros).ok();
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::harness_spend_line(micros),
        ))
    })
}

/// Whether one action may be offered for a tool in this state.
///
/// `action` is `connect` or `disconnect`; `installed` and `connected` are the
/// booleans of the same names on a `harness_list` row, as `0` or non-zero.
///
/// THE BRANCH TABLE CROSSES, NOT ONLY THE WORDS, and the second rule is the
/// one worth crossing: a tool that is not installed cannot be connected, but
/// a tool that IS connected can always be disconnected, installed or not.
/// Uninstalling a coding tool does not remove the line we put in its config
/// file, and "remove only what we put there" is worth nothing if a shell
/// hides the control that does the removing.
///
/// The daemon also answers this per row, as `can_connect` / `can_disconnect`,
/// and **a shell must read the row's answer rather than asking here.** They do
/// not agree, deliberately.
///
/// This function takes `connected`, which on the wire is narrowed to "names
/// OUR destination port". The daemon derives both row flags from the broader
/// `wired` -- "names any local proxy" -- which is not on the wire, because
/// that is the value `plan` itself gates on, so the row never offers an action
/// the plan would refuse. A config left naming a stale or foreign port is
/// `wired && !connected`: the daemon offers only a disconnect, and asking this
/// function instead answers the reverse, stranding the row behind a connect
/// that comes back as a no-op.
///
/// It remains the right question for a caller that has no row -- the CLI, or a
/// test -- and it is what the daemon itself calls.
///
/// Answers `0` -- do not offer -- for an action this build does not know, for
/// a NULL or non-UTF-8 `action`, and on a caught panic. Not offering an
/// action is the safe direction; offering one that then refuses is not.
///
/// # Safety
/// `action`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_harness_action_available(
    action: *const c_char,
    installed: i32,
    connected: i32,
) -> i32 {
    use trace_commons_contributor::harness_state::{HarnessAction, action_available};
    guard(|| {
        let action = if action.is_null() {
            ""
        } else {
            unsafe { borrow_str(action) }.unwrap_or("")
        };
        let Some(action) = HarnessAction::from_label(action) else {
            return Ok(0);
        };
        Ok(i32::from(action_available(
            action,
            installed != 0,
            connected != 0,
        )))
    })
    .unwrap_or(0)
}

/// The tones the private-inference surface is painted in.
///
/// DELIBERATELY DISJOINT FROM BOTH `TC_ROUTING_TONE_*` (0..=3) AND
/// `TC_WITNESS_TONE_*` (10..=14), for the reason the witness range states:
/// a shell that cross-wired two mappers with overlapping ranges would render
/// one surface's value as another surface's meaning, and a disjoint range
/// makes that mistake wrong for every value rather than only for the
/// dangerous one.
///
/// This surface has a refused value and the routing surface does not.
/// `port_in_use`, `start_failed` and `crashed` are each "you asked for this,
/// it is not happening, and here is the way out", which is not what
/// `ATTENTION` means here -- `ATTENTION` is the listener that started and has
/// nowhere to pass a call on to.
///
/// A tone this header does not define must be rendered as
/// `TC_PRIVATE_INFERENCE_TONE_NEUTRAL`, never as `_CLEAR`. Unlike the witness
/// surface, whose unsafe direction is silence, the unsafe direction here is
/// the working light: neutral claims nothing, and a state a shell has no
/// words for must not be painted as a thing that is running.
pub const TC_PRIVATE_INFERENCE_TONE_NEUTRAL: i32 = 20;
pub const TC_PRIVATE_INFERENCE_TONE_HELD: i32 = 21;
pub const TC_PRIVATE_INFERENCE_TONE_CLEAR: i32 = 22;
pub const TC_PRIVATE_INFERENCE_TONE_ATTENTION: i32 = 23;
pub const TC_PRIVATE_INFERENCE_TONE_REFUSED: i32 = 24;

/// Every fixed word for a watcher another process is already running, as
/// one owned JSON object. Free it with [`tc_string_free`].
///
/// This is the surface a host renders after `tc_daemon_start` answers
/// `already-running` and `tc_daemon_attach` succeeds: the banner saying the
/// window is driving somebody else's watcher, plus a sentence for each fixed
/// start-failure label the ABI names. Needs no handle because it describes
/// the build. Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_attach_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::attach_copy::attach_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Every fixed word on the NEAR AI launcher (the Apps window, the apps in
/// the menu-bar panel, the rail's mini chat), as one owned JSON object whose
/// keys are `AppsManagerCopy`'s fields. Free it with [`tc_string_free`].
///
/// Needs no handle: it describes the build. Returns NULL only on a caught
/// panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_apps_manager_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::apps_manager_copy::apps_manager_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Every fixed word on the private-inference offer and settings surface, in
/// one call.
///
/// Needs no handle: it describes the build, not a running daemon.
///
/// Returns an owned JSON object whose keys are `PrivateInferenceCopy`'s
/// fields; free it with [`tc_string_free`].
///
/// ONE CALL, NOT ONE PER STRING, for the reason [`tc_routing_copy`] gives.
/// The sentence a per-string export would invite a shell to hand-write is
/// `offer_exposure`, which is the one saying that anything else on the
/// machine can use the contributor's configured accounts while the switch is
/// on. That sentence is the reason the offer is allowed to exist.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_private_inference_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::private_inference_copy::private_inference_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Every fixed word on the owned session-detail and reviewed-publication
/// surface, as one owned JSON object. Free it with [`tc_string_free`].
///
/// Needs no handle because it describes the build. Returns NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_public_run_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::public_run::public_run_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Every fixed word on the correction-derived skill surface, as one owned
/// JSON object. Free it with [`tc_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn tc_skill_learning_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::skill_loop::skill_learning_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Validate a native skill editor payload through the Rust skill contract.
/// Returns only validity, a fixed error label, exact Rust character counts,
/// and display limits. The draft text is never echoed across the ABI.
///
/// # Safety
/// `input_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_skill_draft_validate(input_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let draft = if input_json.is_null() {
            None
        } else {
            unsafe { borrow_str(input_json) }.ok().and_then(|input| {
                serde_json::from_str::<trace_commons_contributor::skill_loop::SkillDraft>(input)
                    .ok()
            })
        };
        let (valid, error, name_chars, description_chars, procedure_chars) = match draft {
            Some(draft) => {
                let error = trace_commons_contributor::skill_loop::validate_draft(&draft)
                    .err()
                    .map(|error| error.label());
                (
                    error.is_none(),
                    error,
                    draft.name.chars().count(),
                    draft.description.chars().count(),
                    draft.procedure.chars().count(),
                )
            }
            None => (false, Some("skill-draft-invalid"), 0, 0, 0),
        };
        let validation = serde_json::json!({
            "valid": valid,
            "error": error,
            "name_chars": name_chars,
            "description_chars": description_chars,
            "procedure_chars": procedure_chars,
            "name_max_chars": trace_commons_contributor::skill_loop::SKILL_NAME_MAX_CHARS,
            "description_max_chars": trace_commons_contributor::skill_loop::SKILL_DESCRIPTION_MAX_CHARS,
            "procedure_max_chars": trace_commons_contributor::skill_loop::SKILL_PROCEDURE_MAX_CHARS,
        });
        let json = serde_json::to_string(&validation).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Validate and normalize one loose native publication editor payload through
/// the shared Rust protocol. Returns an owned JSON validation result.
///
/// # Safety
/// `input_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_public_run_validate_editor(input_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let input = if input_json.is_null() {
            None
        } else {
            unsafe { borrow_str(input_json) }.ok().and_then(|input| {
                serde_json::from_str::<trace_commons_contributor::public_run::PublicRunEditorInput>(
                    input,
                )
                .ok()
            })
        };
        let validation = match input {
            Some(input) => trace_commons_contributor::public_run::validate_public_run_editor(input),
            None => trace_commons_contributor::public_run::PublicRunEditorValidation {
                draft: None,
                error: Some(
                    trace_commons_contributor::public_run::public_run_copy().publication_invalid,
                ),
            },
        };
        let json = serde_json::to_string(&validation).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The contributor-facing sentence for one session-detail error label.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_session_detail_error_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::public_run::session_detail_error_line(label),
        ))
    })
}

/// The contributor-facing sentence for one publication error label.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_public_run_error_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::public_run::publication_error_line(label),
        ))
    })
}

/// The contributor-facing sentence for one tested-skill error label.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_skill_learning_error_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::skill_loop::skill_learning_error_line(label),
        ))
    })
}

/// Whether quitting may interrupt owned model-call work, including draining.
/// Unknown/invalid status and caught panics conservatively retain requested_on.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_quit_needs_notice(
    requested_on: i32,
    state: *const c_char,
) -> i32 {
    guard(|| {
        let label = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(i32::from(
            trace_commons_contributor::private_inference_copy::quit_needs_notice(
                requested_on != 0,
                label,
            ),
        ))
    })
    .unwrap_or(i32::from(requested_on != 0))
}

/// The tooltip that explains why `Contribute` is armed or off.
///
/// `pinned` is 1 when a preview parsed and carries an enrollment, and 0
/// otherwise. ANY OTHER VALUE IS NOT PINNED -- see the header. Routing's
/// unknown values answer the tone that claims nothing; there is no sentence
/// here that claims nothing, so an unknown value gets the one that claims
/// less.
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS. Without this call each shell
/// keeps its own two-way choice between the sentences from
/// [`tc_consent_copy`], and three copies of that choice drift apart in
/// silence while every string stays identical.
///
/// Returns an owned string; free it with [`tc_string_free`]. Returns NULL
/// only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_consent_gate_help(pinned: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let line = trace_commons_contributor::consent_copy::gate_help(pinned == 1);
        Ok(to_owned_cstring(line))
    })
}

/// The notice for one void R6 made, from one element of `status`'s
/// `grant_voids` list, passed as the JSON object the daemon sent.
///
/// Returns an owned JSON object whose keys are `VoidNoticeCopy`'s fields --
/// `title`, `body`, `reasons_heading`, `reasons` (a list of sentences),
/// `rearm`, `acknowledge`, and `rearm_action` / `rearm_failed`, which are
/// `null` except on a project void carrying a `project_id` -- free it with
/// [`tc_string_free`].
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS. The choice between the project
/// and the automatic-grant wording, and each reason label's sentence, are
/// made in `consent_copy`; a shell passes the wire object through and does
/// not read `kind` or `reasons` to pick words itself.
///
/// A `kind` this build does not know, or a project void without a label,
/// gets a notice that says automatic contributing stopped without saying for
/// what, so no shell writes its own fallback. Returns NULL only for a NULL,
/// non-UTF-8 or unparseable argument, one that is not a JSON object, and on
/// a caught panic.
///
/// # Safety
/// `void_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_grant_void_notice(void_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        if void_json.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(text) = (unsafe { borrow_str(void_json) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(notice) = trace_commons_contributor::consent_copy::void_notice_for_wire(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        let json = serde_json::to_string(&notice).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The notice after a legacy invite identity moved to the contributor's NEAR
/// AI account, from `status`'s `legacy_invite_migration.notice` object,
/// passed as the JSON the daemon sent.
///
/// Returns an owned JSON object whose keys are `LegacyMigrationNoticeCopy`'s
/// fields -- `title`, `body`, `folders` (whether automatic folders were kept,
/// already chosen) and `acknowledge` -- free it with [`tc_string_free`]. Once
/// shown, a shell calls `acknowledge_legacy_invite_migration`.
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS: the choice of the `folders`
/// sentence is made in `consent_copy`, and a shell does not read
/// `folders_kept` to pick one. Returns NULL for a NULL, non-UTF-8 or
/// unparseable argument, JSON `null` (nothing to show), anything that is not
/// an object, and on a caught panic.
///
/// # Safety
/// `notice_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_legacy_migration_notice(notice_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        if notice_json.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(text) = (unsafe { borrow_str(notice_json) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(notice) =
            trace_commons_contributor::consent_copy::legacy_migration_notice_for_wire(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        let json = serde_json::to_string(&notice).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The account section's status while this app's account needs attention
/// (#1836 F1), from a `status` object -- the whole status, or an object
/// holding its `account_state`, `account_state_reason` and
/// `near_ai_login_unconfirmed` keys -- passed as JSON.
///
/// Returns an owned JSON object whose keys are `AccountAttentionCopy`'s
/// fields -- `title`, `body` (the reason's sentence, or null for a reason
/// this build does not know), `private_ai` (null unless a NEAR AI login is
/// stored), `action` (the "Set up again" button), the confirmation it opens
/// (`confirm_title`, `confirm_body`, `confirm_action`, `confirm_cancel`) and
/// `failed` -- free it with [`tc_string_free`]. Only `confirm_action`
/// unenrolls (`unenroll`); then the first run starts.
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS: a shell does not read
/// `account_state_reason` to choose a sentence. Returns NULL while there is
/// nothing to show (`account_state` is `ok`, absent or anything else), for a
/// NULL, non-UTF-8 or unparseable argument, anything that is not an object,
/// and on a caught panic.
///
/// # Safety
/// `status_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_account_attention_copy_json(status_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        if status_json.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(text) = (unsafe { borrow_str(status_json) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(copy) =
            trace_commons_contributor::consent_copy::account_attention_for_wire(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The notice for approved sessions held because the privacy witness is
/// busy, from `status`'s `witness_capacity` object, passed as the JSON the
/// daemon sent.
///
/// Returns an owned JSON object whose keys are `WitnessCapacityCopy`'s
/// fields -- `title`, `body` (counted, and agreeing in number), and
/// `next_check`, the label a shell puts beside `next_retry_at` rendered in
/// local time -- free it with [`tc_string_free`].
///
/// NULL when nothing is waiting (`waiting_sessions` absent, not a
/// non-negative integer, or zero), for a NULL, non-UTF-8 or unparseable
/// argument, and on a caught panic: a shell shows nothing then, and never
/// writes its own sentence.
///
/// # Safety
/// `capacity_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_witness_capacity_notice(capacity_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        if capacity_json.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(text) = (unsafe { borrow_str(capacity_json) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(notice) =
            trace_commons_contributor::consent_copy::witness_capacity_notice_for_wire(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        let json = serde_json::to_string(&notice).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// K11: what leaves this machine, to whom, and what this client checked.
///
/// `facts_json` is the daemon's `route_disclosure` result, passed through as
/// sent. Returns an owned JSON object `{"facts": .., "copy": ..}`: the facts,
/// canonicalised, and `RouteDisclosureCopy`'s words for exactly those facts
/// -- `title`, `route`, `witness` (with `check`, `classifier`, `origin` and
/// labels, or null), `local_filter`, `receipts`, `attested_bodies` (each a
/// sentence or null) and `session` (the per-session labels and lines). Free
/// it with [`tc_string_free`].
///
/// THE BRANCH CROSSES: a block is present only when it is true of the route,
/// so a shell renders what is there and decides nothing.
///
/// NULL for a NULL, non-UTF-8 or unparseable argument, for a shape this build
/// cannot read (an unknown `route` or `origin` is a newer daemon's answer,
/// never rendered as the nearest one), and on a caught panic. A shell shows
/// that it could not be read then, and writes no sentence of its own.
///
/// # Safety
/// `facts_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_route_disclosure_copy(facts_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        if facts_json.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(text) = (unsafe { borrow_str(facts_json) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(payload) =
            trace_commons_contributor::consent_copy::route_disclosure_for_wire(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        Ok(to_owned_cstring(&payload.to_string()))
    })
}

/// What a disclosure surface says when [`tc_route_disclosure_copy`] answers
/// NULL: `title`, `panel` and `session`. Owned JSON; free it with [`tc_string_free`].
/// NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_route_disclosure_unreadable_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::disclosure_unreadable_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The labels for the daemon's `certificate_detail`: `heading`,
/// `measurement_label`, `signer_label` and `verified_at_review` (the sentence
/// for the one verification the daemon reports). Owned JSON; free it with
/// [`tc_string_free`]. NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_certificate_detail_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::certificate_detail_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// K9 (#1118): the per-session notification's words -- the design's
/// "Notification. Body is the consent sentence; one action, 'Look, then
/// decide'."
///
/// Needs no handle, like [`tc_consent_copy`]: it describes the build, not a
/// running daemon. Returns an owned JSON object with `body` (the same
/// sentence [`tc_consent_copy`]'s `gate_statement` carries) and `action`;
/// free it with [`tc_string_free`]. NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_session_notification_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::session_notification_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// What a shell says when something outside the daemon fails: the clipboard
/// would not take a copy (`clipboard_failed`), or the background service did
/// not start for a reason other than another copy holding its lock
/// (`daemon_start_failed`). Approved by the owner 2026-11-22.
///
/// Needs no handle, because it is needed exactly when no daemon is there to
/// send a copy table. Returns an owned JSON object with those two keys; free
/// it with [`tc_string_free`]. NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_shell_failure_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::managed::copy::shell_failure_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// Parse `arg` as JSON and hand it to `build`, returning its answer as an
/// owned JSON string, or NULL for a NULL, non-UTF-8 or unparseable argument
/// and whenever `build` answers `None`.
///
/// # Safety
/// `arg`, if non-null, must point to a valid, NUL-terminated C string.
unsafe fn notice_from_wire(
    arg: *const c_char,
    build: impl FnOnce(&serde_json::Value) -> Option<serde_json::Value>,
) -> *mut c_char {
    if arg.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(text) = (unsafe { borrow_str(arg) }) else {
        return std::ptr::null_mut();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return std::ptr::null_mut();
    };
    let Some(notice) = build(&value) else {
        return std::ptr::null_mut();
    };
    let json = serde_json::to_string(&notice).unwrap_or_else(|_| "{}".to_string());
    to_owned_cstring(&json)
}

/// The notice for one armed folder whose arming wording no longer claims a
/// model scrubs its sessions (K5), from one element of `status`'s
/// `arming_rewordings` list, passed as the JSON object the daemon sent.
///
/// Returns an owned JSON object whose keys are `ArmingRewordedNoticeCopy`'s
/// fields; free it with [`tc_string_free`]. NULL only for a NULL, non-UTF-8
/// or unparseable argument, one that is not a JSON object, and on a caught
/// panic.
///
/// # Safety
/// `rewording_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_arming_reworded_notice(rewording_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(unsafe {
            notice_from_wire(rewording_json, |v| {
                trace_commons_contributor::consent_copy::arming_reworded_notice_for_wire(v)
                    .and_then(|n| serde_json::to_value(n).ok())
            })
        })
    })
}

/// The notice for armed folders the automatic-contribution gate is holding,
/// from `status`'s `automatic_contribution_held` object, passed as the JSON
/// the daemon sent.
///
/// Returns an owned JSON object whose keys are `GateHeldNoticeCopy`'s
/// fields; free it with [`tc_string_free`]. NULL when nothing is held, for a
/// NULL, non-UTF-8 or unparseable argument, and on a caught panic: a shell
/// shows nothing then, and never writes its own sentence.
///
/// # Safety
/// `held_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_gate_held_notice(held_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(unsafe {
            notice_from_wire(held_json, |v| {
                trace_commons_contributor::consent_copy::gate_held_notice_for_wire(v)
                    .and_then(|n| serde_json::to_value(n).ok())
            })
        })
    })
}

/// The sentence for one `private_inference_state` label.
///
/// `state` is the `state` field of `get_settings`/`status`'s
/// `private_inference_state` object: `off`, `running`, `running_no_backends`,
/// `running_elsewhere`, `stopping`, `port_in_use`, `start_failed` or `crashed`.
///
/// An empty, NULL or non-UTF-8 label reports that no usable status was provided.
/// An unfamiliar nonempty label reads as unavailable. Neither implies off.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_state_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::state_line(state),
        ))
    })
}

/// The menu-bar popover's one word for one `private_inference_state` label
/// (`private_inference_copy::menu_state`): "On", "Off", "Stopping", "Not
/// working", or "Unknown" for an unreported or unfamiliar label. The full
/// sentence stays at [`tc_private_inference_state_line`].
///
/// Exported so no shell re-implements the label-to-word mapping. Its dot is
/// [`tc_private_inference_menu_tone`].
///
/// An empty, NULL or non-UTF-8 label answers the unknown word. Returns an
/// owned string; free it with [`tc_string_free`]. NULL only on a caught
/// panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_menu_word(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::menu_state(state).0,
        ))
    })
}

/// The tone of the dot beside [`tc_private_inference_menu_word`]'s word, as a
/// `TC_PRIVATE_INFERENCE_TONE_*` value: CLEAR green, ATTENTION amber, REFUSED
/// red, NEUTRAL grey.
///
/// Answers `TC_PRIVATE_INFERENCE_TONE_NEUTRAL` for a label this build has
/// never heard of, for a NULL or non-UTF-8 `state`, and on a caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_menu_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::menu_state(state).1 {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// The Private AI runtime tile's word for one `private_inference_state`
/// label (`private_inference_copy::runtime_word`): every running label is
/// "On", a stopped one "Off", and an unreported or unfamiliar label
/// "Unknown", never "Off".
///
/// Exported so no shell re-implements the label-to-word mapping: a native
/// copy agrees today and reads a later daemon's state as off tomorrow.
///
/// An empty, NULL or non-UTF-8 label answers the unknown word. Returns an
/// owned string; free it with [`tc_string_free`]. NULL only on a caught
/// panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_runtime_word(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::runtime_word(state),
        ))
    })
}

/// How firmly the sentence [`tc_private_inference_state_line`] returned
/// reads: one of the `TC_PRIVATE_INFERENCE_TONE_*` values.
///
/// Exported for the reason [`tc_routing_state_tone`] is: the mapping from a
/// label onto a colour is one decision, and three native copies of it agree
/// today and drift in silence tomorrow.
///
/// Takes what the sentence takes, so the two stay in step by construction. A
/// shell must not recover this by reading the rendered sentence -- three of
/// the seven sentences begin with the same two words.
///
/// Answers `TC_PRIVATE_INFERENCE_TONE_NEUTRAL` for a label this build has
/// never heard of, for a NULL or non-UTF-8 `state`, and on a caught panic.
/// There is no failure value, for the reason on [`tc_routing_tool_tone`].
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_inference_state_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::state_tone(state) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// What a shell may offer for one credential state.
///
/// A range of its own, disjoint from every tone range for the reason those
/// ranges are disjoint from each other: a shell that cross-wired an action
/// onto a tone mapper would draw a button from a colour. There is no failure
/// value -- an unreadable label, a NULL pointer and a caught panic all answer
/// `TC_CREDENTIAL_ACTION_NONE`, which offers nothing.
///
/// `NONE` is the safe direction here, and not by analogy: `OBTAIN` opens a
/// browser and mints a key at a third party, so drawing it for a state
/// nobody could read is how a contributor ends up holding a second key their
/// own account lists and this app never mentions.
pub const TC_CREDENTIAL_ACTION_NONE: i32 = 30;
pub const TC_CREDENTIAL_ACTION_OBTAIN: i32 = 31;
pub const TC_CREDENTIAL_ACTION_CANCEL: i32 = 32;
pub const TC_CREDENTIAL_ACTION_FORGET: i32 = 33;
/// Copy a sign-in an earlier build kept in the macOS login keychain into the
/// store this build uses: the `near_ai_credential_migrate` method. Offered
/// only for `migration_available`, which only macOS produces.
pub const TC_CREDENTIAL_ACTION_MIGRATE: i32 = 34;

/// Why a connect control is not on offer, or the empty string.
///
/// `credentialed` is `harness_list`'s `destination_credentialed` as a
/// tri-state: any negative value means the field was absent, `0` false, `1`
/// true -- the encoding [`tc_private_inference_write_confirmed`] uses for the
/// same reason.
///
/// AN ABSENT FIELD IS NOT A REFUSED CONNECT. A daemon that predates the
/// credential gate answers the empty string, because telling somebody to sign
/// in before connecting a tool they can connect right now would be false.
///
/// Drawn once, beside the connect controls: the fact is about the destination
/// and not about any one tool. A destination the contributor runs themselves
/// reports credentialed and gets no sentence.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_harness_credential_notice(credentialed: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let credentialed = match credentialed {
            0 => Some(false),
            v if v > 0 => Some(true),
            _ => None,
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::harness_credential_notice(
                credentialed,
            ),
        ))
    })
}

/// The sentence for one `near_ai_credential_status` state label.
///
/// `state` is that method's `state` field: `absent`, `obtaining`, `failed`,
/// `cancelled` or `present`.
///
/// An empty, NULL or non-UTF-8 label reports that this daemon does not
/// answer the question. An unfamiliar nonempty label reports that the state
/// could not be read. NEITHER SAYS THAT NO KEY IS KEPT HERE: that is a claim
/// about the machine, and a shell that made it up would invite a second
/// sign-in.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_credential_state_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::credential_state_line(state),
        ))
    })
}

/// How firmly the sentence [`tc_near_ai_credential_state_line`] returned
/// reads: one of the `TC_PRIVATE_INFERENCE_TONE_*` values.
///
/// The same five values as the state row above it, because a shell maps
/// those onto colours once and a second enum with the same five meanings is
/// a second mapping to keep in agreement.
///
/// `present` is the only label that answers `_CLEAR`. Everything else --
/// including a label this build has never heard of, a NULL or non-UTF-8
/// `state`, and a caught panic -- answers `TC_PRIVATE_INFERENCE_TONE_NEUTRAL`.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_credential_state_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::credential_state_tone(state) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// The one action a shell may offer for a credential state: one of the
/// `TC_CREDENTIAL_ACTION_*` values.
///
/// THE BRANCH TABLE CROSSES, NOT ONLY THE WORDS. Three shells each deciding
/// which button belongs beside which state is three chances to draw "Sign in"
/// next to a key that is already here, or next to a state nobody could read.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_credential_action(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::CredentialAction;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::credential_action(state) {
                CredentialAction::None => TC_CREDENTIAL_ACTION_NONE,
                CredentialAction::Obtain => TC_CREDENTIAL_ACTION_OBTAIN,
                CredentialAction::Cancel => TC_CREDENTIAL_ACTION_CANCEL,
                CredentialAction::Forget => TC_CREDENTIAL_ACTION_FORGET,
                CredentialAction::Migrate => TC_CREDENTIAL_ACTION_MIGRATE,
            },
        )
    })
    .unwrap_or(TC_CREDENTIAL_ACTION_NONE)
}

/// What a shell may offer for one queue entry's eligibility state.
///
/// Distinct from the `TC_CREDENTIAL_ACTION_*` block above it despite both
/// having a "nothing" member: these govern different controls, and one
/// numbering shared between them is one renumbering away from drawing a
/// sign-in button on a queue row.
pub const TC_CONTRIBUTION_CONTROL_NONE: i32 = 50;
pub const TC_CONTRIBUTION_CONTROL_CONTRIBUTE: i32 = 51;

/// What the outcome list says about a contribution the commons refused.
///
/// **The empty string means "not one of these" and is the caller's signal to
/// use its own outcome table**, not a failure. Five labels are answered here;
/// everything else on that surface is still each shell's own, pending the
/// rest of `queue_outcome_counts` moving into the crate.
///
/// The one thing a caller must not do with a non-empty answer is combine it
/// with a sentence saying nothing was sent. On this path the envelope WAS
/// transmitted and the gate declined it after receiving it, which is why the
/// shells' defaults are wrong here -- "Held" is vague and "Nothing was sent."
/// is false. See #810.
///
/// `label` is the queue entry's `reason_label` in the server's own spelling,
/// with underscores. The hyphenated constants in `daemon::health` name the
/// same events for the health banner and are NOT what arrives here.
///
/// Returns an owned string; free it with `tc_string_free`. NULL only on a
/// caught panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_outcome_refusal_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::outcome_refusal_line(label)
                .unwrap_or(""),
        ))
    })
}

/// Shared queue outcome sentence, including a neutral unknown-label fallback.
/// Returns an owned string; free with `tc_string_free`. NULL on panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_queue_outcome_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::queue_outcome_line(label),
        ))
    })
}

/// The sentence for one NEAR AI login-enrollment control name.
///
/// Ten labels, each with its own sentence, and anything else -- including a
/// label from a newer daemon -- reaching the generic one. **Never the empty
/// string**: a refusal this build cannot name is still a refusal a
/// contributor has to be told about, unlike an attestation reason, where
/// silence is honest.
///
/// The three that refuse before anything is spent must not be collapsed by a
/// caller: `no_session` means sign in first, `commons_unreachable` means the
/// network, and `commons_unsupported` means this commons does not offer the
/// path at all. A contributor told the wrong one debugs the wrong thing.
///
/// Returns an owned string; free it with `tc_string_free`. NULL only on a
/// caught panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_enroll_line(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::near_ai_enroll_line(label),
        ))
    })
}

/// How firmly that sentence reads: one of the `TC_PRIVATE_INFERENCE_TONE_*`
/// values.
///
/// `no_session` is `_ATTENTION` -- there is a step the contributor can take,
/// and the surface should point at it rather than paint a wall.
/// `already_enrolled` is `_CLEAR`, because nothing was refused: the device is
/// joined, which is the outcome they wanted. Everything else, including an
/// unknown label and a caught panic, is `_REFUSED`.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_enroll_tone(label: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let label = if label.is_null() {
            ""
        } else {
            unsafe { borrow_str(label) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::near_ai_enroll_tone(label) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    // A caught panic reads as refused rather than neutral, matching the
    // generic sentence the line falls back to. Neutral would paint "not
    // available right now" as though nothing were wrong.
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_REFUSED)
}

/// The sentence for one row of the certificate-held list.
///
/// `evidence_admitted` is the daemon's `admission_evidence_required`
/// **verbatim, never its negation**. That flag is true for a contributor who
/// signed up through NEAR and therefore has NO invite, and false for one
/// enrolled on an invite. So a non-zero argument returns the CANDIDATE
/// reading -- "you can put this forward" -- and zero returns the ATTESTED
/// one. It looks backwards until you know which way the flag points, which
/// is exactly why the choice is here and not in each shell.
///
/// Three shells each writing `flag ? candidate : attested` would be three
/// chances to swap the two, and a swapped reading tells a contributor with
/// no invite that their session carries cryptographic proof when nothing has
/// attested it. There is one implementation and every shell passes the flag
/// through.
///
/// Any non-zero value is the flag set, so a shell may widen a native bool
/// however its language does. **A negative value is a caller error and
/// resolves to the CANDIDATE reading, the one that claims less.** Nothing
/// should send one -- a widened bool is 0 or 1 -- but the two arms are not
/// equally safe when something does: candidate says a session can be put
/// forward, attested asserts a security property, and a malformed argument
/// must not be able to produce the claim.
///
/// Returns an owned string; free it with `tc_string_free`. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_certificate_row_line(evidence_admitted: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::certificate_row_line(
                evidence_admitted != 0,
            ),
        ))
    })
}

/// The heading over that list, on the same split as
/// [`tc_certificate_row_line`] and with the same argument.
#[unsafe(no_mangle)]
pub extern "C" fn tc_certificate_list_title(evidence_admitted: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::certificate_list_title(
                evidence_admitted != 0,
            ),
        ))
    })
}

/// The sentence for one queue entry's `eligibility` label.
///
/// `state` is that field from a `list_pending` entry: `eligible`,
/// `ineligible_permanent`, `ineligible_configuration` or `unknown`.
///
/// **A shell that received NO `eligibility` field must not call this.** An
/// absent field means the contributor was invited and has no eligibility
/// question; answering one they do not have puts a caveat on work that
/// carries none. Absent is not `unknown`.
///
/// An empty, NULL, non-UTF-8 or unfamiliar `state` reports that the answer
/// has not been worked out. IT NEVER REPORTS AN INELIGIBILITY: a state this
/// build cannot read is not evidence about a contributor's session, and
/// saying it is would stop them offering work that is fine.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_eligibility_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::eligibility_state_line(state),
        ))
    })
}

/// How firmly the sentence [`tc_contribution_eligibility_line`] returned
/// reads: one of the `TC_PRIVATE_INFERENCE_TONE_*` values.
///
/// `eligible` is `_CLEAR` and `ineligible_configuration` is `_ATTENTION` --
/// the one state with something to do about it. Everything else, including a
/// state this build has never heard of, a NULL or non-UTF-8 `state` and a
/// caught panic, is `TC_PRIVATE_INFERENCE_TONE_NEUTRAL`. A permanent
/// ineligibility is deliberately NOT `_REFUSED`: nothing was refused and
/// nothing went wrong, and painting a contributor's ordinary older work as a
/// failure is a judgement this surface has no business making.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_eligibility_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::eligibility_state_tone(state) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// The one control a shell may offer for an eligibility state: one of the
/// `TC_CONTRIBUTION_CONTROL_*` values.
///
/// THE BRANCH TABLE CROSSES, NOT ONLY THE WORDS. Three shells each deciding
/// which rows get a send button is three chances to offer one beside a
/// session the server will refuse -- which is the defect this whole surface
/// exists to remove, and it is worse than an inert button: pressing it sends
/// a contributor's work and has it turned away.
///
/// `TC_CONTRIBUTION_CONTROL_NONE` is not "hide the row". Every session is
/// shown, because hiding a contributor's own work is its own dishonesty. The
/// row is present, unoffered, and carries its sentence.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_eligibility_control(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::ContributionControl;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::eligibility_control(state) {
                ContributionControl::None => TC_CONTRIBUTION_CONTROL_NONE,
                ContributionControl::Contribute => TC_CONTRIBUTION_CONTROL_CONTRIBUTE,
            },
        )
    })
    .unwrap_or(TC_CONTRIBUTION_CONTROL_NONE)
}

/// The sentence for one queue entry's `eligibility_reason` label.
///
/// **The EMPTY STRING for an absent, NULL, non-UTF-8 or unfamiliar reason**,
/// and a shell renders nothing for it. That is not the hedge the state line
/// makes: the state sentence has already said what is true, and a second
/// sentence guessing at a reason this build does not know would add a detail
/// nobody established. An `eligible` entry carries no reason at all.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `reason`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_eligibility_reason_line(
    reason: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let reason = if reason.is_null() {
            ""
        } else {
            unsafe { borrow_str(reason) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::eligibility_reason_line(reason),
        ))
    })
}

/// The sentence for one queue entry's `attestation` label.
///
/// `mark` is that field from a `list_pending` entry: `attested`,
/// `unattested_permanent`, `unattested_configuration` or `unknown`.
///
/// **EVERY SHELL CALLS THIS FOR EVERY ROW.** The opposite rule to
/// [`tc_contribution_eligibility_line`], which must not be called when the
/// wire carried no `eligibility` field. That field answers whether this
/// contributor may send this session -- a question only an evidence-admitted
/// contributor has. This one answers whether the session carries a checkable
/// copy of its last model call, which is a fact about the trace,
/// and the field is always present.
///
/// **The positive case is the interesting one here.** A session that IS
/// attested says so. A surface that only speaks up to explain what is missing
/// teaches a contributor that the mark means bad news.
///
/// An empty, NULL, non-UTF-8 or unfamiliar `mark` reports that the answer has
/// not been worked out. IT NEVER REPORTS AN UNATTESTED SESSION: a mark this
/// build cannot read is not evidence about a contributor's work.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `mark`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_attestation_line(mark: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let mark = if mark.is_null() {
            ""
        } else {
            unsafe { borrow_str(mark) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::attestation_state_line(mark),
        ))
    })
}

/// How firmly the sentence [`tc_contribution_attestation_line`] returned
/// reads: one of the `TC_PRIVATE_INFERENCE_TONE_*` values.
///
/// `attested` is `_CLEAR` -- the one mark on this surface that is good news --
/// and `unattested_configuration` is `_ATTENTION`, the one with something to
/// do about it. Everything else, including a mark this build has never heard
/// of, a NULL or non-UTF-8 `mark` and a caught panic, is
/// `TC_PRIVATE_INFERENCE_TONE_NEUTRAL`.
///
/// A permanently unattested session is deliberately NOT `_REFUSED`. Nothing
/// was refused and nothing went wrong: most of a contributor's history was
/// recorded before anything was keeping copies, and painting all of it as a
/// failure -- on a surface they cannot act on -- is a judgement this has no
/// business making.
///
/// # Safety
/// `mark`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_attestation_tone(mark: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let mark = if mark.is_null() {
            ""
        } else {
            unsafe { borrow_str(mark) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::attestation_state_tone(mark) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// The sentence for one queue entry's `attestation_reason` label.
///
/// **The EMPTY STRING for an absent, NULL, non-UTF-8 or unfamiliar reason**,
/// and a shell renders nothing for it -- the same rule
/// [`tc_contribution_eligibility_reason_line`] follows. An `attested` entry
/// carries no reason at all: there is nothing to explain.
///
/// The reason labels are the SAME THIRTEEN the eligibility reason line takes,
/// because a reason names a fact about the session rather than an answer to
/// either question. **The sentences are not the same**, and a shell must not
/// substitute one call for the other: five of the eligibility sentences say
/// the session cannot be sent, which is true for an evidence-admitted
/// contributor and false for an invited one, whose session sends perfectly
/// well and merely arrives without a copy of its call.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `reason`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_attestation_reason_line(
    reason: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let reason = if reason.is_null() {
            ""
        } else {
            unsafe { borrow_str(reason) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::attestation_reason_line(reason),
        ))
    })
}

/// Whether a group's submit control may be offered: one of the
/// `TC_CONTRIBUTION_CONTROL_*` values.
///
/// `pending` is a `list_projects` row's `pending_count`. `contributable` is
/// its `contributable_count`, or **any negative value when that key was
/// ABSENT** -- an invited contributor, for whom every pending session is
/// sendable.
///
/// ABSENT IS NOT ZERO, and this is the distinction most likely to be got
/// wrong. `contributable = 0` means the question applies and nothing in this
/// group can be sent, so nothing is offered. A negative `contributable` means
/// the question does not apply, and the control is offered on `pending`
/// alone. A shell that passed `0` for an absent field would refuse a control
/// to somebody whose sessions are all perfectly sendable.
///
/// A header offering "Submit all" on a group where nothing is eligible is a
/// press with no visible consequence -- the row-level rule ("shown, not
/// offered") applied one level up, and it crosses this ABI for the reason
/// [`tc_contribution_eligibility_control`] does.
#[unsafe(no_mangle)]
pub extern "C" fn tc_contribution_group_control(pending: i64, contributable: i64) -> i32 {
    use trace_commons_contributor::private_inference_copy::ContributionControl;
    guard(|| {
        let pending = u64::try_from(pending).unwrap_or(0);
        let contributable = u64::try_from(contributable).ok();
        Ok(
            match trace_commons_contributor::private_inference_copy::group_control(
                pending,
                contributable,
            ) {
                ContributionControl::None => TC_CONTRIBUTION_CONTROL_NONE,
                ContributionControl::Contribute => TC_CONTRIBUTION_CONTROL_CONTRIBUTE,
            },
        )
    })
    .unwrap_or(TC_CONTRIBUTION_CONTROL_NONE)
}

/// How many sessions a group submit is leaving behind, as a sentence.
///
/// `withheld` is `approve`'s `excluded_ineligible`, or the difference between
/// a project row's `pending_count` and its `contributable_count`.
///
/// **The EMPTY STRING for zero**, and for a negative value, which no honest
/// caller produces. Render nothing: there is no gap to explain, and a line
/// reading "0 sessions are not being sent" invents a caveat where none
/// exists.
///
/// The sentence says how many and NOT why. The reason a particular session
/// cannot be sent is that row's own sentence, one level in; a summary here
/// would stand for up to thirteen different reasons and would say nothing
/// true about any of them. Assembled on the Rust side for the reason on
/// [`tc_routing_token_line`]: three shells writing this sentence is three
/// chances for one of them to name a reason.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_contribution_withheld_line(withheld: i64) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::group_withheld_line(
                u64::try_from(withheld).unwrap_or(0),
            ),
        ))
    })
}

/// How many of `pending` are actually eligible, clamped to `pending`.
///
/// Before this existed, a caller that wanted both the eligible count and
/// [`tc_contribution_withheld_line`]'s sentence had to derive `withheld`
/// itself -- `pending` minus `contributable` -- which is the exact
/// arithmetic this call and [`tc_contribution_group_withheld_count`] now do
/// once, in the core, instead of in each shell's own language.
///
/// Same `pending`/`contributable` convention as
/// [`tc_contribution_group_control`]: `contributable` is a `list_projects`
/// row's `contributable_count`, or any NEGATIVE value for an ABSENT one --
/// never zero, which means the question applies and nothing qualifies.
///
/// `pending` is read as 0 on a negative value, which no honest caller
/// produces; a negative `contributable` is read as absent, per the
/// convention above.
#[unsafe(no_mangle)]
pub extern "C" fn tc_contribution_group_eligible_count(pending: i64, contributable: i64) -> i64 {
    guard(|| {
        let pending = u64::try_from(pending).unwrap_or(0);
        let contributable = u64::try_from(contributable).ok();
        Ok(
            trace_commons_contributor::private_inference_copy::group_eligibility(
                pending,
                contributable,
            )
            .eligible_count as i64,
        )
    })
    .unwrap_or(0)
}

/// `pending` minus [`tc_contribution_group_eligible_count`]'s answer, never
/// negative. The exact value [`tc_contribution_withheld_line`] expects.
///
/// Same `pending`/`contributable` convention as
/// [`tc_contribution_group_eligible_count`].
#[unsafe(no_mangle)]
pub extern "C" fn tc_contribution_group_withheld_count(pending: i64, contributable: i64) -> i64 {
    guard(|| {
        let pending = u64::try_from(pending).unwrap_or(0);
        let contributable = u64::try_from(contributable).ok();
        Ok(
            trace_commons_contributor::private_inference_copy::group_eligibility(
                pending,
                contributable,
            )
            .withheld_count as i64,
        )
    })
    .unwrap_or(0)
}

/// The sentence for one `near_ai_balance` `state`.
///
/// `state` is the `state` field of a `near_ai_balance` answer. A NULL or
/// non-UTF-8 pointer is treated as a missing state and gets the "this daemon
/// does not report a balance" sentence; a state this build has never heard of
/// gets its own sentence and BORROWS NOBODY'S. Neither may degrade to the
/// "no sign-in is kept here" sentence, which is a claim about this machine.
///
/// `known` answers the EMPTY STRING: that state's row is figures, and a
/// sentence above them announcing the read succeeded is this app narrating
/// itself.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_balance_state_line(state: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::private_inference_copy::balance_state_line(state),
        ))
    })
}

/// How firmly the balance row reads: one of the `TC_PRIVATE_INFERENCE_TONE_*`
/// values.
///
/// `known` is the only state that answers `_CLEAR`, and it means THE READ
/// SUCCEEDED, not that the balance is healthy. Nothing across this ABI judges
/// an amount. A shell that painted a low figure red would be inventing a
/// threshold nobody set, on an account whose ceiling may not exist at all.
///
/// Everything else -- including a state this build has never heard of, a NULL
/// or non-UTF-8 `state`, and a caught panic -- answers
/// `TC_PRIVATE_INFERENCE_TONE_NEUTRAL`, except the two states with a settled
/// meaning of their own.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_balance_state_tone(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::PrivateInferenceTone;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::balance_state_tone(state) {
                PrivateInferenceTone::Neutral => TC_PRIVATE_INFERENCE_TONE_NEUTRAL,
                PrivateInferenceTone::Held => TC_PRIVATE_INFERENCE_TONE_HELD,
                PrivateInferenceTone::Clear => TC_PRIVATE_INFERENCE_TONE_CLEAR,
                PrivateInferenceTone::Attention => TC_PRIVATE_INFERENCE_TONE_ATTENTION,
                PrivateInferenceTone::Refused => TC_PRIVATE_INFERENCE_TONE_REFUSED,
            },
        )
    })
    .unwrap_or(TC_PRIVATE_INFERENCE_TONE_NEUTRAL)
}

/// The one action a shell may offer beside a balance state: one of the
/// `TC_CREDENTIAL_ACTION_*` values.
///
/// The sign-in row's enum and not a second one, because the only action this
/// row has ever needed is that row's `OBTAIN`.
///
/// `no_session` and `session_expired` answer `TC_CREDENTIAL_ACTION_OBTAIN`,
/// and those two only. A refused session gets it WITHOUT a forget first: the
/// ceremony overwrites both records, and forgetting would throw away a
/// working key to fix an unrelated sign-in. Everything else answers
/// `TC_CREDENTIAL_ACTION_NONE`.
///
/// # Safety
/// `state`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_near_ai_balance_action(state: *const c_char) -> i32 {
    use trace_commons_contributor::private_inference_copy::CredentialAction;
    guard(|| {
        let state = if state.is_null() {
            ""
        } else {
            unsafe { borrow_str(state) }.unwrap_or("")
        };
        Ok(
            match trace_commons_contributor::private_inference_copy::balance_action(state) {
                CredentialAction::None => TC_CREDENTIAL_ACTION_NONE,
                CredentialAction::Obtain => TC_CREDENTIAL_ACTION_OBTAIN,
                CredentialAction::Cancel => TC_CREDENTIAL_ACTION_CANCEL,
                CredentialAction::Forget => TC_CREDENTIAL_ACTION_FORGET,
                CredentialAction::Migrate => TC_CREDENTIAL_ACTION_MIGRATE,
            },
        )
    })
    .unwrap_or(TC_CREDENTIAL_ACTION_NONE)
}

/// Turn a `near_ai_balance` integer into money, once, for all three shells.
///
/// `scale` IS THE WIRE'S OWN `scale` FIELD, not a constant. It is on the wire
/// because a daemon may change it, and a shell dividing by 1000000000 of its
/// own would then be wrong by a factor of a thousand. Pass what arrived.
///
/// # `present` is a separate argument, deliberately
///
/// Every other money export here encodes absence as an out-of-range integer.
/// This one cannot: these amounts are SIGNED, an overdrawn account is a
/// negative figure, and folding "null" onto "negative" would render a real
/// debt as no figure at all. So `present` is `0` for the wire's `null` and
/// non-zero otherwise, and a `0` gives the EMPTY STRING.
///
/// **An empty string is never `$0.00`.** A `null` on this wire means "we know
/// we do not know"; zero is a real balance and means the money is gone.
///
/// The rounding is DOWN, toward minus infinity, so a figure printed here is
/// never larger than the figure that arrived. Half-up would let 9.996 dollars
/// print as "$10.00", which is this ABI inventing somebody else's money. A
/// nonzero amount under a cent is "less than $0.01" rather than "$0.00", for
/// the same reason `tc_harness_spend_line` does it.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_near_ai_balance_amount(present: i32, nanos: i64, scale: u8) -> *mut c_char {
    guarded_string_no_err(|| {
        let text = if present == 0 {
            String::new()
        } else {
            trace_commons_contributor::private_inference_copy::format_amount(nanos, scale)
        };
        Ok(to_owned_cstring(&text))
    })
}

/// What is left, as a finished sentence.
///
/// `present`, `nanos` and `scale` are [`tc_near_ai_balance_amount`]'s, from
/// `remaining_nanos` and `scale`.
///
/// **`present == 0` DOES NOT GIVE THE EMPTY STRING HERE.** It gives the
/// sentence for an account with no spending limit set, because
/// `remaining_nanos` is nullable even when `state` is `known` -- the ordinary
/// case for an account nobody has capped -- and that contributor must not be
/// told they have $0.00 left.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_near_ai_balance_remaining_line(
    present: i32,
    nanos: i64,
    scale: u8,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let nanos = (present != 0).then_some(nanos);
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::balance_remaining_line(
                nanos, scale,
            ),
        ))
    })
}

/// The configured ceiling, as a finished sentence, or the empty string.
///
/// From `spend_limit_nanos`. `present == 0` gives the EMPTY STRING and not a
/// sentence: [`tc_near_ai_balance_remaining_line`] has already said the part
/// that matters about an uncapped account, and saying it twice is once too
/// many.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_near_ai_balance_limit_line(
    present: i32,
    nanos: i64,
    scale: u8,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let nanos = (present != 0).then_some(nanos);
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::balance_limit_line(nanos, scale),
        ))
    })
}

/// What the account has spent, as a finished sentence, or the empty string.
///
/// From `total_spent_nanos`. `present == 0` gives the empty string, drawn as
/// no line at all. A zero is NOT that: an account that has spent nothing
/// renders "$0.00", which is true.
///
/// `remaining_present` is whether the same reading's `remaining_nanos` is
/// non-null. Beside a remaining figure Spent rounds UP to the cent, so
/// Limit, Spent and what is left add up; with none it is floored like every
/// other amount. See `private_inference_copy::balance_spent_line`.
///
/// The figure is the WHOLE ACCOUNT, not this computer -- the payload's
/// `balance_what` says so, and it belongs beside this sentence.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_near_ai_balance_spent_line(
    present: i32,
    nanos: i64,
    scale: u8,
    remaining_present: i32,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let nanos = (present != 0).then_some(nanos);
        // Only whether there is one decides the rounding, not its value.
        let remaining = (remaining_present != 0).then_some(0);
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::balance_spent_line(
                nanos, remaining, scale,
            ),
        ))
    })
}

/// A credit figure as every shell draws it, from
/// `history_copy::credit_figure`: tenths rounded half away from zero, whole
/// figures whole ("48"), one decimal otherwise ("12.5"), "<0.1" above zero
/// and under 0.05, a comma between thousands ("1,234.5"), and a dash for a
/// value that is not finite. Pass the wire's figure; a shell with no figure draws its own
/// dash and does not call this.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_credit_figure(value: f64) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            &trace_commons_contributor::history_copy::credit_figure(value),
        ))
    })
}

/// A count as every shell draws it beside a credit figure, from
/// `history_copy::count_figure`: a comma between thousands ("1,234").
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_count_figure(count: u64) -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            &trace_commons_contributor::history_copy::count_figure(count),
        ))
    })
}

/// How long ago THIS COMPUTER asked, assembled.
///
/// `seconds_ago` is now minus the answer's `observed_at`. ABSENCE IS AN
/// OUT-OF-RANGE INTEGER, the convention [`tc_harness_last_call_line`] uses:
/// any negative value -- which is what a shell passes for a `null`
/// `observed_at` -- gives the empty string.
///
/// `observed_at` is the DAEMON'S clock at the moment the service answered,
/// not the service's own `updated_at`, so the sentence says when the question
/// was put and never that anything was updated then.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_near_ai_balance_observed_line(seconds_ago: i64) -> *mut c_char {
    guarded_string_no_err(|| {
        let seconds = u64::try_from(seconds_ago).ok();
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::balance_observed_line(seconds),
        ))
    })
}

/// The reported local port, assembled without a readiness claim.
///
/// `port` is the `port` field of `private_inference_state`. A value outside
/// 1..=65535 -- including the `0` a caller passes for the JSON `null` -- gives
/// the empty string rather than a sentence naming a number nobody bound. A
/// shell renders nothing for an empty string.
///
/// Assembled here for the reason on [`tc_routing_token_line`].
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_private_inference_serving_line(port: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let port = u16::try_from(port).ok().filter(|p| *p != 0);
        Ok(to_owned_cstring(
            &trace_commons_contributor::private_inference_copy::serving_line(port),
        ))
    })
}

/// Whether to put the offer in front of the contributor.
///
/// `answered` is `get_settings`'s `private_inference_offer_seen`; `on` is its
/// `private_inference`. Both are booleans as `0` or non-zero.
///
/// THE BRANCH TABLE CROSSES, NOT ONLY THE WORDS, and here the branch is the
/// one that decides whether to interrupt somebody. Three shells each deciding
/// when to ask is three chances to re-ask a contributor who already said no,
/// and nothing in this repository would notice one of them getting it wrong.
///
/// Answers `0` -- do not ask -- on a caught panic. Silence is the safe
/// direction for an interruption.
#[unsafe(no_mangle)]
pub extern "C" fn tc_private_inference_should_offer(answered: i32, on: i32) -> i32 {
    guard(|| {
        Ok(i32::from(
            trace_commons_contributor::private_inference_copy::should_offer(answered != 0, on != 0),
        ))
    })
    .unwrap_or(0)
}

/// Confirm a private-inference write. Each input is -1 (absent), 0 (false),
/// or 1 (true). An absent request is a marker-only decline. Invalid values and
/// caught panics refuse confirmation.
#[unsafe(no_mangle)]
pub extern "C" fn tc_private_inference_write_confirmed(
    requested_on: i32,
    echoed_seen: i32,
    echoed_on: i32,
) -> i32 {
    guard(|| {
        fn decode(value: i32) -> Option<Option<bool>> {
            match value {
                -1 => Some(None),
                0 => Some(Some(false)),
                1 => Some(Some(true)),
                _ => None,
            }
        }
        let (Some(requested), Some(seen), Some(on)) =
            (decode(requested_on), decode(echoed_seen), decode(echoed_on))
        else {
            return Ok(0);
        };
        Ok(i32::from(
            trace_commons_contributor::private_inference_copy::write_confirmed(requested, seen, on),
        ))
    })
    .unwrap_or(0)
}

/// The settings screen's session-source row for one tool, assembled.
///
/// `tool` is `claude`, `codex`, `gemini` or `cline`. `source_mode` is
/// `get_settings`'s `*_source_mode` -- `watch`, `off` or `unset`.
///
/// THREE MODES, THREE SENTENCES. `*_root_configured` is `mode == "watch"`
/// and is therefore false for both `off` and `unset`; a shell that branches
/// on it tells a contributor who declared a tool OFF that their sessions are
/// being read from the usual place, which is false in the fail-open
/// direction on the one screen they would check. A shell must call this with
/// the mode word and render what comes back, not derive a second branch from
/// the boolean.
///
/// Assembled here for the reason on [`tc_routing_token_line`]. Do not
/// reassemble it from parts, and do not build the `off` line as the `unset`
/// line with a "not" in front: no word on this surface may deny a privacy
/// claim another word makes.
///
/// `unset` is answered per tool, not once for everybody: an undeclared
/// `claude` or `codex` is scanned at its conventional location and its row
/// says sessions are read, while an undeclared `gemini` or `cline`
/// constructs no adapter and its row says nothing is opened. Render what
/// comes back for the tool you asked about; do not carry one tool's `unset`
/// sentence to another.
///
/// A mode this build does not know reads as `unset`, deliberately -- see
/// `source_copy::source_check_line`. A `tool` this build does not know is an
/// error, because there is no safe sentence for a tool with no name.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL with
/// `unknown-source-tool`, `null-pointer`, `invalid-utf8` or `panic` on
/// [`tc_last_error`].
///
/// Uses [`guard_forwarding`], which the rule on that function permits here:
/// every error label is fixed and none embeds caller content.
///
/// # Safety
/// `tool` and `source_mode` must point to valid, NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_source_check_line(
    tool: *const c_char,
    source_mode: *const c_char,
) -> *mut c_char {
    guard_forwarding(|| {
        let tool = unsafe { borrow_str(tool) }?;
        let source_mode = unsafe { borrow_str(source_mode) }?;
        let tool = trace_commons_contributor::source_copy::SourceTool::from_key(tool)
            .ok_or_else(|| anyhow::anyhow!("unknown-source-tool"))?;
        Ok(to_owned_cstring(
            &trace_commons_contributor::source_copy::source_check_line(tool, source_mode),
        ))
    })
    .unwrap_or_else(|err| {
        set_last_error(&err);
        std::ptr::null_mut()
    })
}

/// Shared editable-source settings copy and undeclared-source policy metadata.
/// Returns an owned JSON string; release it with `tc_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn tc_source_settings_copy() -> *mut c_char {
    guard(|| {
        let copy = trace_commons_contributor::source_copy::source_settings_copy();
        let json = serde_json::to_string(&copy)?;
        Ok(to_owned_cstring(&json))
    })
    .unwrap_or_else(|_| {
        set_last_error("panic");
        std::ptr::null_mut()
    })
}

/// The names of the secret detectors the scrubber runs, so a shell can tell
/// a contributor what is removed without transcribing the list.
///
/// Needs no handle: it describes the build, not a running daemon, and the
/// screen that asks is the first one a contributor sees.
///
/// Returns an owned JSON array of strings; free it with [`tc_string_free`].
///
/// NAMES ONLY. The patterns are deliberately not exposed here and must not
/// be added: a contributor deciding whether to trust the scrubbing needs to
/// know what it looks for, but publishing the regexes would tell someone
/// trying to slip a secret past it exactly what to avoid. The generated list
/// is the point -- a hand-written copy in a shell is a privacy claim that
/// silently stops being true the day a detector is added.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_scrub_detector_names() -> *mut c_char {
    guarded_string_no_err(|| {
        let names = trace_commons_protocol::trace_contribution::secret_leak_pattern_names();
        let json = serde_json::to_string(&names).unwrap_or_else(|_| "[]".to_string());
        Ok(to_owned_cstring(&json))
    })
}

// ---------------------------------------------------------------------------
// The redaction witness
// ---------------------------------------------------------------------------
//
// The witness was reachable only by hand-editing a config file or setting
// three environment variables, so nobody running a shipped app could turn it
// on, off, or even see whether it was on. These five calls are that surface.
//
// THERE IS NO BOOLEAN HERE, AND THERE MUST NEVER BE ONE. "Is a witness
// configured?" has two yes-answers that are opposites: a pinned witness
// certifies every submission, and an unpinned one REFUSES every submission
// before it touches the network. A shell rendering those the same shows
// "witness: on" through a total upload outage. `tc_witness_trust_state` is
// the only answer, and it has one value per condition.

/// No witness is configured. Local redaction runs, exactly as it does with
/// this feature absent. **Not degraded, not an error, not something to warn
/// about.**
pub const TC_WITNESS_STATE_ABSENT: i32 = 0;
/// A witness is configured and pinned. Submissions go through it.
pub const TC_WITNESS_STATE_PINNED: i32 = 1;
/// A witness is configured and nothing is pinned. **Every submission is
/// refused**, before any network call. This is an outage, and it looks
/// nothing like `TC_WITNESS_STATE_ABSENT`.
pub const TC_WITNESS_STATE_REFUSING_UNPINNED: i32 = 2;
/// A witness is configured and its pins could not be parsed. Also a total
/// refusal, and a different mistake: a contributor who mistyped a
/// measurement must not be told they pinned none.
pub const TC_WITNESS_STATE_REFUSING_PIN_MALFORMED: i32 = 3;
/// A witness is configured and pinned, and refuses because a trace's
/// inferences did not carry verified receipts. **Reserved**: no path returns
/// it in this build. It is declared now so the attested-inference work can
/// start returning it without moving any other value, and so a shell written
/// today already has a branch for it.
pub const TC_WITNESS_STATE_REFUSING_INFERENCE_RECEIPTS_MISSING: i32 = 4;
/// This device is not enrolled, so there is no config to hold a witness.
/// **Not `ABSENT`** -- absent is a decision a contributor made, this is a
/// device that cannot make it yet.
pub const TC_WITNESS_STATE_NOT_ENROLLED: i32 = -1;
/// The config could not be read. **Not `ABSENT`**: an unreadable config is
/// not a client redacting locally, it is a client whose behaviour is
/// unknown, and rendering it as "no witness" is the same conflation this
/// whole surface exists to prevent.
pub const TC_WITNESS_STATE_UNREADABLE: i32 = -2;

const ERR_WITNESS_NOT_ENROLLED: &str = "witness-not-enrolled";
const ERR_WITNESS_CONFIG_UNREADABLE: &str = "witness-config-unreadable";
const ERR_WITNESS_CONFIG_WRITE_FAILED: &str = "witness-config-write-failed";
const ERR_WITNESS_PINS_INVALID_JSON: &str = "witness-pins-invalid-json";

/// Open the store at `config_dir` and load the contributor config.
///
/// `Err(label)` is a fixed label; `Ok(None)` means this device is not
/// enrolled. The two are kept apart here rather than at each call site
/// because collapsing them is precisely the conflation this surface exists
/// to prevent.
///
/// # Safety
/// `config_dir`, if non-null, must be a valid NUL-terminated UTF-8 C string.
type WitnessConfigAt = (
    ConfigStore,
    trace_commons_contributor::config::ContributorConfig,
);

unsafe fn witness_config_at(
    config_dir: *const c_char,
) -> Result<Option<WitnessConfigAt>, &'static str> {
    let dir = unsafe { borrow_str(config_dir) }.map_err(|_| ERR_WITNESS_CONFIG_UNREADABLE)?;
    let store = ConfigStore::open(std::path::PathBuf::from(dir))
        .map_err(|_| ERR_WITNESS_CONFIG_UNREADABLE)?;
    match store.load_config() {
        Ok(Some(cfg)) => Ok(Some((store, cfg))),
        Ok(None) => Ok(None),
        Err(_) => Err(ERR_WITNESS_CONFIG_UNREADABLE),
    }
}

/// Record `label` as this thread's last error, write it to `*err` when the
/// caller asked for it, and return the null pointer the caller reports.
fn witness_fail(label: &'static str, err: *mut *mut c_char) -> *mut c_char {
    set_last_error(label);
    if !err.is_null() {
        unsafe { *err = to_owned_cstring(label) };
    }
    std::ptr::null_mut()
}

/// What the witness is doing, as one of the `TC_WITNESS_STATE_*` values.
///
/// The ONE call a shell must make before rendering anything about the
/// witness. Read the constants above: `ABSENT` and `REFUSING_UNPINNED` are
/// opposites, and no other call in this ABI will tell them apart for you,
/// because no other call in this ABI is allowed to reduce them to a boolean.
///
/// A VALUE THIS HEADER DOES NOT DEFINE MUST BE RENDERED AS "not usable",
/// NEVER AS `ABSENT`. A shell built against this header may be running
/// against a later library that has learned a new refusal, and defaulting an
/// unknown state to "no witness, all is well" turns a future refusal into
/// silence.
///
/// Needs no handle: it reads the config file, and the screen that calls it
/// is often the one deciding whether to start a daemon at all.
///
/// Records a fixed label via [`tc_last_error`] for the two negative values.
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_witness_trust_state(config_dir: *const c_char) -> i32 {
    guarded_scalar_no_err(TC_WITNESS_STATE_UNREADABLE, || {
        Ok(match unsafe { witness_config_at(config_dir) } {
            Ok(Some((_, cfg))) => trace_commons_contributor::witness::status::witness_status(&cfg)
                .state
                .abi_code(),
            Ok(None) => {
                set_last_error(ERR_WITNESS_NOT_ENROLLED);
                TC_WITNESS_STATE_NOT_ENROLLED
            }
            Err(label) => {
                set_last_error(label);
                TC_WITNESS_STATE_UNREADABLE
            }
        })
    })
}

/// The whole witness configuration, as an owned JSON object; free it with
/// [`tc_string_free`].
///
/// ```json
/// {"state":"refusing_unpinned","state_code":2,"refusal":"witness_expected_measurement",
///  "url":"https://witness.example","signing_address":"0x...",
///  "pinned_measurement_count":0,
///  "pinned_measurement_line":"No measurement is pinned.",
///  "pinned_measurements":[]}
/// ```
///
/// `pinned_measurements` is the pinned sets **verbatim**, in stored order,
/// and is exactly what [`tc_witness_configure`] takes as
/// `measurements_json` -- pre-fill an editor from it and hand it straight
/// back. Do not re-serialise it from a parsed measurement: a shell that
/// reformats a pin is a shell that can reformat it wrongly. Its length is
/// always `pinned_measurement_count`.
///
/// A stored entry this build cannot parse is returned AS IT IS STORED, not
/// omitted: the state is already `refusing_pin_malformed`, and the entry is
/// there so a contributor can see the typo. Omitting it would delete their
/// work the next time they saved.
///
/// `pinned_measurement_line` is the sentence for that count, or null when
/// there is no witness to count for. A shell must print this rather than a
/// bare numeral, and must not write its own.
///
/// `state` and `state_code` are the same answer [`tc_witness_trust_state`]
/// gives, carried here so a shell that already has the JSON does not make a
/// second call and does not re-derive the state from the other fields. **Do
/// not derive it from `url` being non-null** -- that is the boolean this
/// surface refuses to hand you, spelled differently. `refusal` is null
/// unless the state is a refusing one.
///
/// THE URL AND SIGNING ADDRESS ARE RETURNED VERBATIM, and are a deliberate,
/// narrow exception to this library's rule that no URL crosses this
/// boundary. They are the contributor's own configuration, not a value
/// derived from a session, and a screen that will not show what it is asking
/// a contributor to trust with their raw session is not a settings screen.
/// Nothing else about the witness path -- no quote, no signature, no
/// certificate body -- crosses.
///
/// Returns NULL and sets `*err` (owned; free with [`tc_string_free`]) when
/// the device is not enrolled or the config cannot be read. A NULL return is
/// never "no witness": that is `state: "absent"` on a successful call.
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string. `err`, if
/// non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_witness_status_json(
    config_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    guarded_string(err, || {
        let loaded = match unsafe { witness_config_at(config_dir) } {
            Ok(Some(loaded)) => loaded,
            Ok(None) => return Ok(witness_fail(ERR_WITNESS_NOT_ENROLLED, err)),
            Err(label) => return Ok(witness_fail(label, err)),
        };
        let status = trace_commons_contributor::witness::status::witness_status(&loaded.1);
        let json = serde_json::json!({
            "state": status.state,
            "state_code": status.state.abi_code(),
            "refusal": status.state.refusal_label(),
            "url": status.url,
            "signing_address": status.signing_address,
            "pinned_measurement_count": status.pinned_measurement_count,
            "pinned_measurement_line": status.pinned_measurement_line(),
            "pinned_measurements": status.pinned_measurements,
        });
        Ok(to_owned_cstring(&json.to_string()))
    })
}

/// Configure a witness. Returns 0 on success, -1 on failure with `*err` set
/// (owned; free with [`tc_string_free`]).
///
/// `measurements_json` is a JSON array of strings, each one measurement set
/// in `ExpectedMeasurements`' spelling
/// (`"mrtd=<hex>,mrconfigid=<hex>"`). It is a LIST because an image upgrade
/// moves the measurement and leaves the signing address where it is: an
/// operator adds the new measurement here before the fleet rolls, and a
/// client holding only the old one refuses the new deployment.
///
/// THIS CALL WILL NOT WRITE AN UNPINNED WITNESS. An empty array is refused
/// with `witness-pin-required`, and an array this build cannot parse is
/// refused with `witness-pin-malformed`, because either one produces a
/// client that refuses every submission from the moment it is saved. The
/// read side still reports both states, since a hand-edited file or the
/// `TRACE_COMMONS_WITNESS_*` environment variables can still create them --
/// this ABI simply declines to be the thing that does.
///
/// Takes effect on the next submission: the upload path reloads the config
/// per upload, so no daemon restart is needed. An entry already previewed
/// and approved is re-offered rather than uploaded, because turning a
/// witness on changes who builds the envelope and therefore what bytes a
/// contributor is approving.
///
/// # Safety
/// Every pointer argument must be a valid, NUL-terminated UTF-8 C string.
/// `err`, if non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_witness_configure(
    config_dir: *const c_char,
    url: *const c_char,
    signing_address: *const c_char,
    measurements_json: *const c_char,
    err: *mut *mut c_char,
) -> i32 {
    guarded_scalar(err, -1, || {
        let (store, mut cfg) = match unsafe { witness_config_at(config_dir) } {
            Ok(Some(loaded)) => loaded,
            Ok(None) => {
                witness_fail(ERR_WITNESS_NOT_ENROLLED, err);
                return Ok(-1);
            }
            Err(label) => {
                witness_fail(label, err);
                return Ok(-1);
            }
        };

        // Two C strings that are just text, read through `borrow_str` and
        // handed on. Only the JSON array needs parsing here -- the rest of
        // the validation (the URL's shape, the signing address, the pin
        // list) is `WitnessSettings::configure`, the same function Tauri's
        // `configure_witness` calls, so there is one implementation rather
        // than a second copy of these checks per shell.
        let url = match unsafe { borrow_str(url) } {
            Ok(url) => url,
            Err(_) => {
                witness_fail(
                    trace_commons_contributor::config::ERR_WITNESS_URL_INVALID,
                    err,
                );
                return Ok(-1);
            }
        };
        let signing_address = match unsafe { borrow_str(signing_address) } {
            Ok(address) => address,
            Err(_) => {
                witness_fail(
                    trace_commons_contributor::config::ERR_WITNESS_SIGNING_ADDRESS_INVALID,
                    err,
                );
                return Ok(-1);
            }
        };
        let measurements: Vec<String> = match unsafe { borrow_str(measurements_json) }
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<String>>(text).ok())
        {
            Some(entries) => entries,
            None => {
                witness_fail(ERR_WITNESS_PINS_INVALID_JSON, err);
                return Ok(-1);
            }
        };

        let admission_evidence = cfg.witness.as_ref().is_some_and(|w| w.admission_evidence);
        let settings = match trace_commons_contributor::config::WitnessSettings::configure(
            admission_evidence,
            url,
            signing_address,
            measurements,
        ) {
            Ok(settings) => settings,
            Err(label) => {
                witness_fail(label, err);
                return Ok(-1);
            }
        };

        // Recorded as entered in Settings, for the disclosure screens (K11).
        cfg.set_witness(
            settings,
            trace_commons_contributor::config::WitnessOrigin::Settings,
        );
        if store.save_config(&cfg).is_err() {
            witness_fail(ERR_WITNESS_CONFIG_WRITE_FAILED, err);
            return Ok(-1);
        }
        Ok(0)
    })
}

/// Remove the configured witness. Returns 1 if one was removed, 0 if there
/// was none to remove, and -1 on failure with `*err` set (owned; free with
/// [`tc_string_free`]).
///
/// Clearing returns the client to LOCAL REDACTION, which is a supported
/// mode, not a broken one. It is still a real change: submissions after this
/// carry a self-reported residual-risk verdict rather than a certified one,
/// so a shell should say what it is doing rather than presenting this as
/// switching off a setting.
///
/// Idempotent. Clearing a witness that is not there is 0 and not an error.
///
/// # Safety
/// `config_dir` must be a valid, NUL-terminated UTF-8 C string. `err`, if
/// non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_witness_clear(config_dir: *const c_char, err: *mut *mut c_char) -> i32 {
    guarded_scalar(err, -1, || {
        let (store, mut cfg) = match unsafe { witness_config_at(config_dir) } {
            Ok(Some(loaded)) => loaded,
            Ok(None) => {
                witness_fail(ERR_WITNESS_NOT_ENROLLED, err);
                return Ok(-1);
            }
            Err(label) => {
                witness_fail(label, err);
                return Ok(-1);
            }
        };
        if cfg.witness.is_none() {
            return Ok(0);
        }
        cfg.clear_witness();
        if store.save_config(&cfg).is_err() {
            witness_fail(ERR_WITNESS_CONFIG_WRITE_FAILED, err);
            return Ok(-1);
        }
        Ok(1)
    })
}

/// What the last submission THIS PROCESS made did about the witness, as an
/// owned JSON object; free it with [`tc_string_free`].
///
/// ```json
/// {"outcome":"certified","certificate_obtained":true,"certificate_verified":true,
///  "refusal":null,"n_of_m":{"n":3,"m":7}}
/// ```
///
/// `outcome` is one of:
///
/// - `"not_observed"` -- this process has made no submission. A shell that
///   has just started must say nothing about the last one rather than
///   guessing.
/// - `"local_redaction"` -- the submission was built locally because no
///   witness was configured. Expected; not a missing certificate.
/// - `"certified"` -- a certificate was obtained AND verified against the
///   bytes the witness returned. There is no path to this value that skipped
///   the verification.
/// - `"refused"` -- `refusal` carries the fixed label.
///   `certificate_obtained` separates a witness that answered with a
///   certificate that does not hold from one that never answered.
///
/// Every key is present in every outcome, so a shell never has to decide
/// what an absent key meant.
///
/// `n_of_m` is null unless the certificate carried a count of how many of a
/// trace's inferences carried a verified receipt, out of how many the trace
/// had. It is null on every certificate this build has seen; the field is
/// here so the attested-inference work needs no ABI change. WHEN IT IS
/// PRESENT, RENDER IT AS THE PAIR. There is no "attested" boolean to derive
/// from it and one must not be invented: a certificate attests mechanics and
/// a verdict, never that a trace is clean.
///
/// PROCESS-LOCAL, DELIBERATELY. Nothing is written to disk, because a file
/// would outlive a logout and show the next contributor to enroll on this
/// machine the previous one's submission outcome.
///
/// Needs no handle. Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_last_result_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let json = trace_commons_contributor::witness::status::last_result().to_json();
        Ok(to_owned_cstring(&json.to_string()))
    })
}

// ---------------------------------------------------------------------------
// The witness surface's words and tones
// ---------------------------------------------------------------------------
//
// A THIN PROJECTION, NOT A SECOND HOME. Every string and every tone below
// comes from `trace_commons_contributor::witness_copy`. The GTK shell does
// not go through this ABI at all -- it depends on the contributor crate
// directly -- so a word that existed only here would be a word GTK could not
// print, and the three shells would drift. Nothing in this file may invent a
// sentence, and a shell must not either: the Windows shell's interop tests
// (`NoWordingIsAuthoredInThisShell`) fail on a hand-authored literal, which
// is the same rule enforced from the other end.

/// The witness tones. **Deliberately disjoint from `TC_ROUTING_TONE_*`.**
///
/// The routing tone stops at `ATTENTION = 3` and has no refused value, and
/// its consumers (Windows' `RoutingSurface.FromAbiTone`, for one) spell out
/// their arms and map anything else to *neutral*. Numbering a witness
/// `REFUSED` as 4 would therefore make a refusal render as "nothing to say"
/// in any shell that cross-wired the two mappers -- exactly the failure this
/// surface exists to prevent. A disjoint range makes that mistake wrong for
/// every value instead of only for the dangerous one.
///
/// A TONE THIS HEADER DOES NOT DEFINE MUST BE RENDERED AS
/// `TC_WITNESS_TONE_REFUSED`, not as neutral. Every value added later is a
/// condition this build has no words for, and on this surface the safe
/// reading of "I do not know" is "nothing is going out", not "all is well".
pub const TC_WITNESS_TONE_NEUTRAL: i32 = 10;
/// Configured, and no answer has arrived yet.
pub const TC_WITNESS_TONE_HELD: i32 = 11;
/// Configured, pinned, and working.
pub const TC_WITNESS_TONE_CLEAR: i32 = 12;
/// Something needs fixing, but sessions still go out.
pub const TC_WITNESS_TONE_ATTENTION: i32 = 13;
/// Nothing is going out at all until this is resolved.
pub const TC_WITNESS_TONE_REFUSED: i32 = 14;

const ERR_WITNESS_STATE_UNKNOWN: &str = "witness-state-unknown";

/// Every fixed word on the witness surface, in one call.
///
/// Returns an owned JSON object whose keys are `WitnessCopy`'s fields; free
/// it with [`tc_string_free`].
///
/// ONE CALL, NOT ONE PER STRING, for the reason [`tc_routing_copy`] gives:
/// a shell handed the words one at a time takes some of them and writes the
/// rest, and a hand-written word on this surface is a privacy claim that
/// stops matching what the other shells print.
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::witness_copy::witness_copy();
        let json = serde_json::to_string(&copy).unwrap_or_else(|_| "{}".to_string());
        Ok(to_owned_cstring(&json))
    })
}

/// The sentence for a witness state, given one of the `TC_WITNESS_STATE_*`
/// values [`tc_witness_trust_state`] returned.
///
/// Returns an owned string; free it with [`tc_string_free`].
///
/// Returns NULL, and records the fixed label `"witness-state-unknown"` for
/// [`tc_last_error`], for a value this build cannot name. A shell that gets
/// NULL must render NO witness sentence rather than one of its own -- there
/// is no wording here it is allowed to substitute -- and should pair that
/// with [`tc_witness_state_tone`], which fails closed to
/// `TC_WITNESS_TONE_REFUSED` on the same input.
///
/// # Safety
/// This function is safe; it is `extern "C"` only.
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_state_line(state_code: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(state) =
            trace_commons_contributor::witness::status::WitnessTrustState::from_abi_code(
                state_code,
            )
        else {
            set_last_error(ERR_WITNESS_STATE_UNKNOWN);
            return Ok(std::ptr::null_mut());
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::witness_copy::witness_state_line(state),
        ))
    })
}

/// The tone [`tc_witness_state_line`]'s sentence is painted in, as one of
/// the `TC_WITNESS_TONE_*` values.
///
/// ONE BRANCH TABLE, NOT TWO: this takes what the sentence takes, so a shell
/// must not recover the tone by comparing the rendered sentence against
/// anything.
///
/// A state this build cannot name is `TC_WITNESS_TONE_REFUSED`, NOT neutral.
/// That is the fail-closed direction and it is deliberate: every state added
/// later is a condition this build has no sentence for, and the honest
/// reading of an unnameable state on a surface about whether sessions leave
/// the machine is "they are not".
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_state_tone(state_code: i32) -> i32 {
    guarded_scalar_no_err(TC_WITNESS_TONE_REFUSED, || {
        let Some(state) =
            trace_commons_contributor::witness::status::WitnessTrustState::from_abi_code(
                state_code,
            )
        else {
            set_last_error(ERR_WITNESS_STATE_UNKNOWN);
            return Ok(TC_WITNESS_TONE_REFUSED);
        };
        Ok(trace_commons_contributor::witness_copy::witness_state_tone(state).abi_code())
    })
}

/// The sentence for what the last submission this process made did about the
/// witness. Returns an owned string; free it with [`tc_string_free`].
///
/// The prose form of [`tc_witness_last_result_json`], and the only form a
/// shell may print: the JSON's `refusal` is a fixed operator label, not
/// wording, and `n_of_m` is a pair a shell must not phrase itself. When a
/// certificate carried a count, this sentence already contains it, as
/// `"3 of 7 model calls carried a receipt."` -- never as the word
/// "attested", and never as a claim that a session is clean.
///
/// Process-local, exactly like [`tc_witness_last_result_json`]: a shell that
/// has just started gets the sentence for "nothing sent yet".
///
/// Returns NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_last_result_line() -> *mut c_char {
    guarded_string_no_err(|| {
        let result = trace_commons_contributor::witness::status::last_result();
        Ok(to_owned_cstring(
            &trace_commons_contributor::witness_copy::witness_last_result_line(&result),
        ))
    })
}

/// The tone [`tc_witness_last_result_line`]'s sentence is painted in, as one
/// of the `TC_WITNESS_TONE_*` values.
///
/// A refused send is `TC_WITNESS_TONE_REFUSED` and never `ATTENTION`:
/// nothing was sent at all, which is not a degraded-but-working state.
/// Returns `TC_WITNESS_TONE_REFUSED` on a caught panic, for the same
/// fail-closed reason.
#[unsafe(no_mangle)]
pub extern "C" fn tc_witness_last_result_tone() -> i32 {
    guarded_scalar_no_err(TC_WITNESS_TONE_REFUSED, || {
        let result = trace_commons_contributor::witness::status::last_result();
        Ok(trace_commons_contributor::witness_copy::witness_last_result_tone(&result).abi_code())
    })
}

/// Shared native onboarding and notification copy. Free with `tc_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn tc_onboarding_copy() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::onboarding_copy::onboarding_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The first-run wording of #1030 (`first_run_copy::first_run_copy`): a JSON
/// object of per-screen groups, `{frame, join, folders, tools, rules, uses,
/// private_ai}`, each a map of strings. `{tool}`, `{host}`,
/// `{pay_range}`, `{count}`, `{folder}`, `{max}`, `{selected}`,
/// `{total}` and `{tools}` are placeholders the shell fills.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_first_run_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::first_run_copy::first_run_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The published Terms of Service (`terms::fetch_published_blocking`), as
/// one owned JSON object:
///
/// ```json
/// {"document": {"schema_version":"trace_commons.terms.v1","version":"...",
///               "effective":"...","in_effect":false,"title":"...",
///               "blocks":[...]},
///  "content_sha256": "<64 lowercase hex>"}
/// ```
///
/// `content_sha256` is the SHA-256 of the exact bytes the site served, the
/// value a shell hands back with the version when the person accepts. The
/// fetch is HTTPS-only to the document's own host, follows no redirect and
/// sends no credential. It needs no daemon and no state directory, so the
/// first run can call it before either exists. It blocks for up to the
/// fetch's timeouts: call it off the UI thread. It runs on its own thread
/// and runtime, so calling it from inside a tokio runtime is safe.
///
/// Returns an owned string; free it with [`tc_string_free`]. On failure
/// returns NULL and, when `err` is non-null, sets `*err` to an owned label
/// (free it with [`tc_string_free`]): `terms-unavailable`,
/// `terms-host-refused`, `terms-too-large`, a document refusal
/// (`terms-malformed`, `terms-schema-unknown`, `terms-version-invalid`,
/// `terms-empty`, `terms-link-refused`), or `panic`.
///
/// # Safety
/// `err` must be NULL or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_terms_document_json(err: *mut *mut c_char) -> *mut c_char {
    guarded_string(err, || {
        // Its own thread, so a caller already inside a tokio runtime does
        // not make the blocking fetch's runtime panic.
        let fetched = std::thread::spawn(fetch_terms_document)
            .join()
            .unwrap_or(Err(TERMS_FETCH_PANICKED));
        match fetched {
            Ok(fetched) => {
                let json = serde_json::json!({
                    "document": fetched.document,
                    "content_sha256": fetched.content_sha256,
                });
                Ok(to_owned_cstring(&serde_json::to_string(&json)?))
            }
            Err(label) => Ok(witness_fail(label, err)),
        }
    })
}

const TERMS_FETCH_PANICKED: &str = "panic";

#[cfg(not(test))]
fn fetch_terms_document() -> Result<trace_commons_contributor::terms::FetchedTerms, &'static str> {
    trace_commons_contributor::terms::fetch_published_blocking()
}

/// Under test the fetch never reaches the live site: it reads the outcome a
/// test set with [`terms_fetch_seam::set`], and is `terms-unavailable` when
/// none was set.
#[cfg(test)]
fn fetch_terms_document() -> Result<trace_commons_contributor::terms::FetchedTerms, &'static str> {
    terms_fetch_seam::take()
}

#[cfg(test)]
mod terms_fetch_seam {
    use std::sync::Mutex;
    use trace_commons_contributor::terms::{FetchedTerms, TERMS_UNAVAILABLE};

    static OUTCOME: Mutex<Option<Result<FetchedTerms, &'static str>>> = Mutex::new(None);

    pub(super) fn set(outcome: Result<FetchedTerms, &'static str>) {
        *OUTCOME.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
    }

    pub(super) fn take() -> Result<FetchedTerms, &'static str> {
        OUTCOME
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or(Err(TERMS_UNAVAILABLE))
    }
}

/// The first run's Traces line under the count
/// (`first_run_copy::traces_estimate_line`): `request` is a JSON object with
/// `traces` (the traces found) and `earns_credit`, each optional; an older
/// shell's `usd_micros_per_accepted_trace` and `credit_range` are ignored.
/// The line names no amount (owner, 2026-11-04), and the shell shows it as
/// it is.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL draws no
/// line: nothing found or counted yet, a NULL or
/// unreadable request, or a caught panic.
///
/// # Safety
/// `request`, if non-null, must be a valid NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_first_run_estimate_line(request: *const c_char) -> *mut c_char {
    let outcome = guard(|| {
        if request.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let Ok(raw) = (unsafe { borrow_str(request) }) else {
            return Ok(std::ptr::null_mut());
        };
        match trace_commons_contributor::first_run_copy::traces_estimate_line_json(raw) {
            Some(line) => Ok(to_owned_cstring(&line)),
            None => Ok(std::ptr::null_mut()),
        }
    });
    outcome.unwrap_or(std::ptr::null_mut())
}

// ---------------------------------------------------------------------------
// K3 (#1173): the copy commands that reached only Tauri. Each export below
// is the C ABI route to a sentence, or a table of them, the contributor core
// already assembles; none of them chooses or writes a word of its own.
// ---------------------------------------------------------------------------

/// Borrow an optional C string: NULL, or bytes that are not UTF-8, read as
/// `None` so a copy export can answer its own fallback rather than fail.
///
/// # Safety
/// `ptr`, if non-null, must point to a valid, NUL-terminated C string.
unsafe fn borrow_optional_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    unsafe { borrow_str(ptr) }.ok()
}

/// A JSON object of `label -> count`, as the daemon's `redaction_counts` and
/// `redactions_distinct` carry them. `None` for anything that is not one.
fn parse_count_map(text: &str) -> Option<std::collections::BTreeMap<String, u32>> {
    serde_json::from_str(text).ok()
}

/// The line shown when a session carries secrets that were found and left
/// in what would be sent (`preview_copy::residual_secret_line`).
///
/// `count` is the number of detection SITES, not of secrets: the sentence
/// never names a number of secrets, because one site can hold more than one.
/// `sites_json`, if non-null, is a JSON array of the sites' schema paths
/// (`events.3.correction`), named in the sentence in the order given; NULL,
/// or anything that is not an array of strings, names none.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `sites_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_residual_secret_line_text(
    count: u32,
    sites_json: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let sites: Vec<String> = unsafe { borrow_optional_str(sites_json) }
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        Ok(to_owned_cstring(
            &trace_commons_contributor::preview_copy::residual_secret_line(count, &sites),
        ))
    })
}

/// The preview's removed-summary panel (`redaction_summary::summary_copy`):
/// a JSON object `{"removed": [row], "still_present": [row]}`, each row
/// `{family, display, description, occurrences, distinct, detail}`.
///
/// `redactions_json` is the preview summary's `redaction_counts` object and
/// `distinct_json` its `redactions_distinct` object, both passed through as
/// the daemon sent them. A NULL or unparseable `distinct_json` reads as no
/// distinct counts, which the rows report as zero ("not measured").
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS: which family is a removal and
/// which is a secret still present, the grouping by family, the order and
/// every description are the core's. A shell renders the two lists under
/// their own headings and decides none of it.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable `redactions_json`, and on a caught panic.
///
/// # Safety
/// `redactions_json` and `distinct_json`, if non-null, must each point to a
/// valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_redaction_summary_json(
    redactions_json: *const c_char,
    distinct_json: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(redactions) =
            unsafe { borrow_optional_str(redactions_json) }.and_then(parse_count_map)
        else {
            return Ok(std::ptr::null_mut());
        };
        let distinct = unsafe { borrow_optional_str(distinct_json) }
            .and_then(parse_count_map)
            .unwrap_or_default();
        let copy =
            trace_commons_contributor::redaction_summary::summary_copy(&redactions, &distinct);
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The ignore-project control and its confirmation for one project
/// (`project_copy::ignore_project_copy`): a JSON object
/// `{title, body, button, tooltip, keep}`.
///
/// `project_label` is the label the queue shows for the project; `pending`
/// is how many of its sessions the confirmation will say it removes, as this
/// shell's queue shows them. A negative `pending` clamps to 0, which no
/// honest caller sends.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL or non-UTF-8 `project_label`, and on a caught panic.
///
/// # Safety
/// `project_label`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_project_ignore_copy_json(
    project_label: *const c_char,
    pending: i64,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(label) = (unsafe { borrow_optional_str(project_label) }) else {
            return Ok(std::ptr::null_mut());
        };
        let copy = trace_commons_contributor::project_copy::ignore_project_copy(
            label,
            usize::try_from(pending).unwrap_or(0),
        );
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// What is said after an ignore when the daemon removed a different number
/// of waiting sessions than the confirmation named
/// (`project_copy::ignore_project_reconciled`).
///
/// `promised` is the count the confirmation stated; `purged` is the
/// daemon's `purged` answer, which is the authority. Negative values clamp
/// to 0.
///
/// Returns an owned string; free it with [`tc_string_free`]. The EMPTY
/// STRING when the two agree, which is the ordinary case and says nothing.
/// NULL for a NULL or non-UTF-8 `project_label`, and on a caught panic.
///
/// # Safety
/// `project_label`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_project_ignore_reconciled_text(
    project_label: *const c_char,
    promised: i64,
    purged: i64,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(label) = (unsafe { borrow_optional_str(project_label) }) else {
            return Ok(std::ptr::null_mut());
        };
        let line = trace_commons_contributor::project_copy::ignore_project_reconciled(
            label,
            usize::try_from(promised).unwrap_or(0),
            u64::try_from(purged).unwrap_or(0),
        );
        Ok(to_owned_cstring(line.as_deref().unwrap_or("")))
    })
}

/// The arming offer and the arming confirmation for one project
/// (`project_copy::arming_offer_copy`): a JSON object
/// `{evidence, question, confirm, decline, body, body_with_backlog,
/// customize}`, `customize` being Customize's table (K5).
///
/// `project_label` is the project's label and `count` how many times the
/// contributor has contributed from it (`arming_suggestion`'s
/// `contributed_count`). A confirmation shown from Settings, where no count
/// is in hand, passes 0 and does not render `evidence`. `body` is the
/// confirmation every shell renders; `body_with_backlog` the one for
/// `set_project_mode`'s `include_backlog: true`. Both carry the same text
/// since switching a folder to Automatic includes its backlog by default.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL or non-UTF-8 `project_label`, and on a caught panic.
///
/// # Safety
/// `project_label`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_arming_offer_copy_json(
    project_label: *const c_char,
    count: u32,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(label) = (unsafe { borrow_optional_str(project_label) }) else {
            return Ok(std::ptr::null_mut());
        };
        let copy = trace_commons_contributor::project_copy::arming_offer_copy(label, count);
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The menu-bar Contribution mode pill (#1173,
/// `project_copy::contribution_mode_copy`): a JSON object `{title, mixed,
/// choices, override_active, clear}`, `choices` being `[{mode, label,
/// line}]` for Ask, Automatic and Never, in that order. `mode` is
/// what `set_contribution_override` takes.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_contribution_mode_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::project_copy::contribution_mode_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The confirmation for one contribution override (#1173,
/// `project_copy::contribution_override_confirm_copy`): a JSON object
/// `{mode, title, body, confirm, cancel, arming}`. `mode` is
/// `"notify_only"`, `"auto_upload"` or `"ignore"`, as
/// `set_contribution_override` takes it, or `"clear"` for the confirmation
/// before `clear_contribution_override`
/// (`project_copy::contribution_override_clear_confirm_copy`).
///
/// `arming` is the arming disclosure -- the Flow 1 grant screens' table,
/// with the disclosure the core chose for the configuration in
/// `config_dir` -- for `auto_upload`, and `null` otherwise. `config_dir` is
/// read for `auto_upload` only, and may be NULL for the other two.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unknown `mode`; for `auto_upload`, also for a NULL or
/// non-UTF-8 `config_dir` or a configuration that cannot be read, since the
/// disclosure is not guessed; and on a caught panic.
///
/// # Safety
/// `mode` and `config_dir`, if non-null, must point to valid, NUL-terminated
/// C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_override_confirm_json(
    mode: *const c_char,
    config_dir: *const c_char,
) -> *mut c_char {
    use trace_commons_contributor::daemon::policy::ProjectMode;
    guarded_string_no_err(|| {
        let Some(mode) = (unsafe { borrow_optional_str(mode) }) else {
            return Ok(std::ptr::null_mut());
        };
        if mode == trace_commons_contributor::project_copy::CONTRIBUTION_OVERRIDE_CLEAR_MODE {
            let copy =
                trace_commons_contributor::project_copy::contribution_override_clear_confirm_copy();
            return Ok(to_owned_cstring(&serde_json::to_string(&copy)?));
        }
        let Ok(mode) = serde_json::from_value::<ProjectMode>(serde_json::json!(mode)) else {
            return Ok(std::ptr::null_mut());
        };
        let config = if mode == ProjectMode::AutoUpload {
            let Some(dir) = (unsafe { borrow_optional_str(config_dir) }) else {
                return Ok(std::ptr::null_mut());
            };
            let Ok(store) = ConfigStore::open(std::path::PathBuf::from(dir)) else {
                return Ok(std::ptr::null_mut());
            };
            let Ok(config) = store.load_config() else {
                return Ok(std::ptr::null_mut());
            };
            config
        } else {
            None
        };
        let copy = trace_commons_contributor::project_copy::contribution_override_confirm_copy(
            mode,
            config.as_ref(),
        );
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The sentence for a refused `set_contribution_override` or
/// `clear_contribution_override` (#1173,
/// `project_copy::contribution_override_refusal_line`), from the IPC error's
/// label. A label this build does not know, and a NULL or non-UTF-8 one, get
/// the core's own fallback sentence, so no shell words a refusal itself.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_contribution_override_refusal_text(
    label: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = unsafe { borrow_optional_str(label) }.unwrap_or("");
        Ok(to_owned_cstring(
            trace_commons_contributor::project_copy::contribution_override_refusal_line(label),
        ))
    })
}

/// The Missions disclosure (M4, #1173; `consent_copy::missions_disclosure_copy`):
/// a JSON object `{title, matching, nothing_sent, credit}` -- matching
/// happens on this Mac, nothing is sent because of a mission, and a
/// mission's credit is projected until the commons records it, then
/// pending. Shown the first time Missions is opened and in Settings.
/// Approved 2026-10-06, every sentence.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_missions_disclosure_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::missions_disclosure_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The offer to move a legacy invite identity to a NEAR AI account
/// (`consent_copy::legacy_migration_offer`), as a JSON object of
/// `LegacyMigrationOfferCopy`'s fields. Shown only while
/// `status.legacy_invite_migration.offered` is true.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_legacy_migration_offer_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::legacy_migration_offer();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The sentence for a refused `legacy_invite_migrate`
/// (`consent_copy::legacy_migration_refusal_line`), from the IPC error's
/// label. A label this build does not know, and a NULL or non-UTF-8 one, get
/// the core's own fallback sentence, so no shell words a refusal itself.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_legacy_migration_refusal_text(label: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let label = unsafe { borrow_optional_str(label) }.unwrap_or("");
        Ok(to_owned_cstring(
            trace_commons_contributor::consent_copy::legacy_migration_refusal_line(label),
        ))
    })
}

/// The glass monitor's Traces words (`preview_copy::monitor_traces_copy`):
/// a JSON object of `MonitorTracesCopy`'s fields.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_monitor_traces_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::preview_copy::monitor_traces_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The glass monitor's other screens' words
/// (`preview_copy::monitor_screens_copy`): a JSON object of
/// `MonitorScreensCopy`'s fields.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_monitor_screens_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::preview_copy::monitor_screens_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The Windows app's own words (`preview_copy::windows_words_copy`): a JSON
/// object of `WindowsWordsCopy`'s fields, the words Windows says where the
/// Mac names the Dock and menu bar.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_windows_words_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::preview_copy::windows_words_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The compiled fallback for the remotely editable Private AI campaign.
/// Returns an owned JSON string; free it with [`tc_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn tc_private_ai_campaign_json() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::preview_copy::private_ai_campaign_json(),
        ))
    })
}

/// The words the macOS shell used to write in Swift
/// (`shell_words_copy::shell_words_copy`): withdrawal, the public profile,
/// the queue's and History's legacy words, the scrubbing caveat and the
/// Settings sections' sentences, as one JSON object of `ShellWordsCopy`'s
/// fields.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_shell_words_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::shell_words_copy::shell_words_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// NEAR AI Gateway Chat words (`chat_copy::chat_copy`): a JSON object of
/// `ChatCopy`'s fields, shared across desktop shells.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_chat_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::chat_copy::chat_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// One-line composer disclosure for a Gateway Chat privacy tier
/// (`chat_copy::tier_disclosure`): `"near_ai"`, `"external"`, or
/// `"incognito"`.
///
/// Fails closed on NULL, non-UTF-8, or any unknown tier string to the
/// `"incognito"` disclosure line, which claims the least.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
///
/// # Safety
/// `tier`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_chat_tier_disclosure_line(tier: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::managed::models::ModelTier;
        let parsed = match unsafe { borrow_optional_str(tier) } {
            Some("near_ai") => ModelTier::NearAi,
            Some("external") => ModelTier::External,
            Some("incognito") => ModelTier::Incognito,
            _ => ModelTier::Unknown,
        };
        Ok(to_owned_cstring(
            trace_commons_contributor::chat_copy::tier_disclosure(parsed),
        ))
    })
}

/// The grant screens' words for one disclosure the daemon chose and named
/// (`consent_copy::automatic_grant_copy_named`): a JSON object of
/// `AutomaticGrantCopy`'s fields. An armed folder's `list_projects` row says
/// which disclosure is true for it (`automatic_disclosure`); this only words
/// that answer and never chooses.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unknown `disclosure`, and on a caught panic.
///
/// # Safety
/// `disclosure`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_automatic_grant_copy_json(disclosure: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(name) = (unsafe { borrow_optional_str(disclosure) }) else {
            return Ok(std::ptr::null_mut());
        };
        match trace_commons_contributor::consent_copy::automatic_grant_copy_named(name) {
            Some(copy) => Ok(to_owned_cstring(&serde_json::to_string(&copy)?)),
            None => Ok(std::ptr::null_mut()),
        }
    })
}

/// The Traces badge's text equivalent
/// (`preview_copy::decisions_owed_text`). A negative `decisions_owed` is an
/// unknown count, which is never read as zero.
///
/// Returns an owned string; free it with [`tc_string_free`]. The EMPTY
/// STRING for zero (no badge). NULL only on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_decisions_owed_text(decisions_owed: i64) -> *mut c_char {
    guarded_string_no_err(|| {
        let count = u64::try_from(decisions_owed).ok();
        Ok(to_owned_cstring(
            &trace_commons_contributor::preview_copy::decisions_owed_text(count),
        ))
    })
}

/// The connecting-inference step's sentences (K12,
/// `consent_copy::inference_connection_copy`), as a JSON object of
/// `InferenceConnectionCopy`'s fields.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_inference_connection_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::inference_connection_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The payout-link section's words (`consent_copy::payout_link_copy`), as a
/// JSON object of `PayoutLinkCopy`'s fields. Every string is a draft for
/// owner review; templates carry `{org_name}`, which the shell fills with
/// the name the daemon's `payout_link_orgs` returned.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_payout_link_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::payout_link_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The referral words (`referral_copy::referral_copy`): the Settings
/// Referrals section, the code field on the NEAR AI sign-in step and the
/// Insights credit split, as a JSON object of `ReferralCopy`'s fields. Every
/// string is a draft for owner review; templates carry `{code}`, `{n}`,
/// `{date}` or `{amount}`, which the shell fills.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_referral_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::referral_copy::referral_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The Settings window's General words the Mac spells in Swift
/// (`settings_general_copy::settings_general_copy`): `general`,
/// `appearance`, `light`, `dark` and `system`. The Windows app's General
/// section reads them. Every word but `appearance` is a draft for owner
/// review.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_settings_general_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::settings_general_copy::settings_general_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// A typed referral code as it is shown, `TC-XXXXX-XXXXX`
/// (`trace_commons_protocol::referral::normalize_referral_code`, then
/// `format_referral_code`): the same reading the daemon applies before it
/// sends one, so a shell can check a field before anything is sent. Case,
/// `-` and spaces do not matter, `I` and `L` read as `1`, `O` as `0`, and the
/// `TC` prefix is optional.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL for text
/// that is not a code, for a NULL or non-UTF-8 `typed`, and on a caught
/// panic.
///
/// # Safety
/// `typed`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_referral_code_display(typed: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        // NULL and non-UTF-8 are not codes either.
        let Ok(typed) = (unsafe { borrow_str(typed) }) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(
            trace_commons_protocol::referral::normalize_referral_code(typed)
                .and_then(|code| trace_commons_protocol::referral::format_referral_code(&code))
                .map_or(std::ptr::null_mut(), |shown| to_owned_cstring(&shown)),
        )
    })
}

/// The Devices section's words (`consent_copy::account_devices_copy`), as
/// a JSON object of `AccountDevicesCopy`'s fields. Every string is a draft
/// for owner review; templates carry `{device}`, `{code}` or `{when}`.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_account_devices_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::account_devices_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The words for changing the NEAR AI login an account uses (F10,
/// `account_change_copy::account_change_copy`), as a JSON object of
/// `AccountChangeCopy`'s fields. Every string is owner-approved
/// (2026-11-03; the mismatch body 2026-11-02). Templates carry
/// `{provider}`, `{old_provider}` or `{new_provider}`, a login's title.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_account_change_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::account_change_copy::account_change_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The account section's own Set up again (`consent_copy::set_up_again_copy`),
/// for an enrolled app whatever its account's state: `action`, the
/// confirmation (`confirm_title`, `confirm_body`, `confirm_action`,
/// `confirm_cancel`) and `failed`, the same approved words as
/// [`tc_account_attention_copy_json`]'s. Only `confirm_action` unenrolls
/// (`unenroll`); then the first run starts.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_set_up_again_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::set_up_again_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The words for adding Train coding models to traces already sent
/// (`consent_copy::sent_traces_training_copy`), as a JSON object of
/// `SentTracesTrainingCopy`'s fields. Every string is a draft for owner
/// review; count templates carry `{count}`.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_sent_traces_training_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::consent_copy::sent_traces_training_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The Flow 1 grant screens' sentences
/// (`consent_copy::automatic_contribution_copy`), as a JSON object of
/// `AutomaticGrantCopy`'s fields, for the contributor configuration in
/// `config_dir`.
///
/// THE BRANCH CROSSES, NOT ONLY THE WORDS: the core chooses the disclosure
/// (R1) and exactly one of `patterns_only` and `model_scrubbed` is present.
/// A shell renders the one it is given and never reads `auto_scrub_*` to
/// pick.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL or non-UTF-8 `config_dir`, a state directory or configuration that
/// cannot be read, and on a caught panic.
///
/// # Safety
/// `config_dir`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_automatic_contribution_copy_json(
    config_dir: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(dir) = (unsafe { borrow_optional_str(config_dir) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(store) = ConfigStore::open(std::path::PathBuf::from(dir)) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(config) = store.load_config() else {
            return Ok(std::ptr::null_mut());
        };
        let copy =
            trace_commons_contributor::consent_copy::automatic_contribution_copy(config.as_ref());
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The quit prompt for what quitting would stop (`quit_copy::quit_prompt`),
/// as a JSON object `{title, body, confirm, cancel}`.
///
/// `stops_compute` and `stops_private_ai` are boolean (0/nonzero): a compute
/// worker is still running, and `tc_private_inference_quit_needs_notice`
/// answered 1. A shell quits without asking when both are false and does
/// not call this; called that way it returns NULL. Otherwise NULL only on a
/// caught panic, which a shell treats as a refused quit, never as "no
/// prompt".
///
/// Returns an owned JSON string; free it with [`tc_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn tc_quit_reason_prompt_json(
    stops_compute: i32,
    stops_private_ai: i32,
) -> *mut c_char {
    guarded_string_no_err(|| {
        match trace_commons_contributor::quit_copy::quit_prompt(
            stops_compute != 0,
            stops_private_ai != 0,
        ) {
            Some(prompt) => Ok(to_owned_cstring(&serde_json::to_string(&prompt)?)),
            None => Ok(std::ptr::null_mut()),
        }
    })
}

/// The withdrawal confirmation for a trace whose reach this machine cannot
/// know (`withdraw::confirmation_prompt_unknown`): the question, what
/// withdrawing does, that distributed copies cannot be recalled, and what
/// happens to credit, as one text with paragraphs separated by a blank line.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL only on a
/// caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_withdrawal_confirmation_prompt_text() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(
            trace_commons_contributor::withdraw::confirmation_prompt_unknown(),
        ))
    })
}

/// The "keychain" block of the private-AI credential status
/// (`DaemonSettings::keychain_status_json`): what the credential store at
/// `config_dir` currently holds, as labels and booleans only -- never the
/// inference key, never the session's refresh token. See the module's own
/// doc for the fields.
///
/// MAY PROMPT FOR OS STORAGE, the same as the daemon's own load: call this
/// off a shell's blocking worker, never its UI thread.
///
/// A NULL or non-UTF-8 `config_dir` returns NULL -- a caller error, not a
/// business state. A `config_dir` that cannot be opened fails the whole
/// call: NULL, with `*err` set to `credential-storage-unavailable`, the same
/// refusal Tauri's `private_ai_status` gives (owner decision, 2026-10-02).
/// A settings document that opens but cannot be loaded still answers
/// [`trace_commons_contributor::daemon::settings::keychain_status_unavailable_json`],
/// as Tauri does: the daemon's own `near_ai_credential_status` answer names
/// that storage failure with the action that fixes it.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. On
/// failure returns NULL and, when `err` is non-null, sets `*err` to an
/// owned label (free it with [`tc_string_free`]); `*err` is `panic` on a
/// caught panic.
///
/// # Safety
/// `config_dir`, if non-null, must point to a valid, NUL-terminated C
/// string. `err` must be NULL or point to a writable `char*`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_private_ai_keychain_status_json(
    config_dir: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    guarded_string(err, || {
        let Some(dir) = (unsafe { borrow_optional_str(config_dir) }) else {
            return Ok(std::ptr::null_mut());
        };
        let Ok(store) = ConfigStore::open(std::path::PathBuf::from(dir)) else {
            return Ok(witness_fail("credential-storage-unavailable", err));
        };
        let value = match DaemonSettings::load_with_cloud_credentials(&store) {
            Ok(settings) => settings.keychain_status_json(),
            Err(_) => {
                trace_commons_contributor::daemon::settings::keychain_status_unavailable_json()
            }
        };
        Ok(to_owned_cstring(&value.to_string()))
    })
}

/// Parse one deep link or launch argument
/// (`deep_link::parse_deep_link`): a JSON object naming exactly one action --
/// `{"kind":"enroll","invite":...}`, `{"kind":"public_run","slug":...,
/// "url":...}`, `{"kind":"credential","provider":...}`, or
/// `{"kind":"navigate","path":"/waiting"}`. This is PARSING ONLY: it never
/// opens a browser, never stores a pending link, and never acts -- the
/// caller decides what the action means.
///
/// Returns NULL and sets `*err` (owned; free with [`tc_string_free`]) to
/// `deep-link-invalid` for a link this build does not recognise, including
/// a malformed one and a NULL or non-UTF-8 `url`. Unknown and malformed are
/// refused identically, so a caller cannot branch on "why".
///
/// # Safety
/// `url`, if non-null, must point to a valid, NUL-terminated C string.
/// `err`, if non-null, must point to writable `*mut c_char` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_parse_deep_link_json(
    url: *const c_char,
    err: *mut *mut c_char,
) -> *mut c_char {
    guarded_string(err, || {
        let Some(url) = (unsafe { borrow_optional_str(url) }) else {
            return Ok(witness_fail(
                trace_commons_contributor::deep_link::DEEP_LINK_INVALID,
                err,
            ));
        };
        match trace_commons_contributor::deep_link::parse_deep_link(url) {
            Ok(action) => Ok(to_owned_cstring(&serde_json::to_string(&action)?)),
            Err(label) => Ok(witness_fail(label, err)),
        }
    })
}

/// Whether `url` is one of the fixed external destinations the app may hand
/// to the OS to open (`external_url::is_allowed`): the near.ai credits
/// dashboard, a tracecommons.ai public run, the CI fixture commit on
/// GitHub, and a loopback OAuth callback. The list is exactly Tauri's
/// `open_external_url` allowlist, unchanged, and every shell opens only
/// these.
///
/// Returns `1` for allowed, `0` for refused -- including a NULL or
/// non-UTF-8 `url`, and on a caught panic. Refusal is the safe sentinel.
///
/// # Safety
/// `url`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_external_url_is_allowed(url: *const c_char) -> i32 {
    guarded_scalar_no_err(0, || {
        let Some(url) = (unsafe { borrow_optional_str(url) }) else {
            return Ok(0);
        };
        Ok(i32::from(
            trace_commons_contributor::external_url::is_allowed(url),
        ))
    })
}

// ---------------------------------------------------------------------------
// K5 (#1173): the disclosure bundle and the Flow 1 decisions, which were
// taken in the Tauri shell and are now core functions. Each export below is
// the C ABI route to one of them; none chooses or writes anything itself.
// ---------------------------------------------------------------------------

/// The disclosure bundle (`disclosure_copy::contributor_disclosure_copy`):
/// the JSON object Tauri's `contributor_disclosure_copy` command returns,
/// with every shared copy table the onboarding, settings, history and
/// Private AI screens read.
///
/// `private_inference.states` maps each runtime state label the daemon
/// reports to `{line, working}`: the core's sentence, and whether an
/// indicator may paint that state as working. A label not in the map is
/// `private_inference.state_unknown` and an absent one
/// `private_inference.state_unreported`, neither working.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_contributor_disclosure_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        let copy = trace_commons_contributor::disclosure_copy::contributor_disclosure_copy();
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// What a shell checks before asking the daemon for the Flow 1 grant
/// (`flow1::grant_precondition`), for the configuration in `config_dir`.
///
/// `confirmed` is the grant screen's button: 1 pressed, anything else not.
/// Returns the EMPTY STRING when the grant may be asked for, and otherwise
/// the refusal's fixed label: `automatic-grant-confirmation-required`,
/// `automatic-grant-not-enrolled`, `automatic-grant-scope-required` (no
/// scope chosen through the picker; a saved floor scope is not a choice), or
/// `contributor-config-unreadable`. The daemon's `grant_automatic` still
/// refuses on its own -- without `confirmed: true` in the request, without a
/// chosen non-empty scope list, and on a changed witness; this is the first
/// line.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL for a NULL
/// or non-UTF-8 `config_dir`, and on a caught panic.
///
/// # Safety
/// `config_dir`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_grant_precondition_text(
    confirmed: i32,
    config_dir: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::flow1;
        let Some(dir) = (unsafe { borrow_optional_str(config_dir) }) else {
            return Ok(std::ptr::null_mut());
        };
        let config =
            ConfigStore::open(std::path::PathBuf::from(dir)).and_then(|store| store.load_config());
        let refusal = match config {
            Err(_) => Some(flow1::CONFIG_UNREADABLE),
            Ok(config) => flow1::grant_precondition(confirmed == 1, config.as_ref()).err(),
        };
        Ok(to_owned_cstring(refusal.unwrap_or("")))
    })
}

/// Whether the scope picker may continue (`flow1::scope_choice`): a JSON
/// object `{can_continue, missing_required}`.
///
/// `options_json` is `consent_options`'s answer passed through -- the object
/// `{"scopes": [...]}` or its array -- each scope at least `{name,
/// always_on}`. `selected_json` is a JSON array of the scope names ticked.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable argument, and on a caught panic.
///
/// # Safety
/// `options_json` and `selected_json`, if non-null, must each point to a
/// valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_scope_choice_json(
    options_json: *const c_char,
    selected_json: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::flow1::{ScopeOption, scope_choice};
        let Some(options) = unsafe { borrow_optional_str(options_json) }
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        let options = match options {
            serde_json::Value::Object(mut object) => {
                object.remove("scopes").unwrap_or(serde_json::Value::Null)
            }
            other => other,
        };
        let Ok(options) = serde_json::from_value::<Vec<ScopeOption>>(options) else {
            return Ok(std::ptr::null_mut());
        };
        let Some(selected) = unsafe { borrow_optional_str(selected_json) }
            .and_then(|text| serde_json::from_str::<Vec<String>>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        let choice = scope_choice(&options, &selected);
        Ok(to_owned_cstring(&serde_json::to_string(&choice)?))
    })
}

/// Where the Flow 1 onboarding starts (`flow1::start`): a JSON object
/// `{step, progress, privacy_included}`. `regrant` 1 is the re-grant (K10)
/// for a contributor already enrolled, which starts at the scope picker with
/// nothing carried over; anything else is a first run, at the welcome.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL only
/// on a caught panic.
#[unsafe(no_mangle)]
pub extern "C" fn tc_flow1_start_json(regrant: i32) -> *mut c_char {
    guarded_string_no_err(|| {
        let state = trace_commons_contributor::flow1::start(regrant == 1);
        Ok(to_owned_cstring(&serde_json::to_string(&state)?))
    })
}

/// The Flow 1 onboarding's next state (`flow1::apply`): `state_json` is the
/// state this export or [`tc_flow1_start_json`] last returned, passed back
/// as given, and `event_json` what the contributor did, `{"event": <name>,
/// ...}`. The step order, which step Back goes to, and that Back and a new
/// path or scope choice leave both disclosures unread, are the core's.
///
/// A shell sets `progress.connected` from the daemon's status before each
/// call; it is never a step remembered.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable argument, an event this build does not
/// know, an event the step on screen does not offer
/// (`flow1::event_belongs_to`; Back from the welcome or once done included),
/// and on a caught panic. A NULL leaves the state the shell holds as it was.
///
/// # Safety
/// `state_json` and `event_json`, if non-null, must each point to a valid,
/// NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_flow1_apply_json(
    state_json: *const c_char,
    event_json: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::flow1::{Flow1Event, Flow1State, apply};
        let Some(state) = unsafe { borrow_optional_str(state_json) }
            .and_then(|text| serde_json::from_str::<Flow1State>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        let Some(event) = unsafe { borrow_optional_str(event_json) }
            .and_then(|text| serde_json::from_str::<Flow1Event>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        // An event the step on screen does not offer moves nothing.
        let Ok(next) = apply(&state, event) else {
            return Ok(std::ptr::null_mut());
        };
        Ok(to_owned_cstring(&serde_json::to_string(&next)?))
    })
}

/// Every step still standing between the contributor and the grant
/// (`flow1::grant_blockers`), as a JSON array of labels in step order:
/// `connect`, `scope`, `path`, `scrub_disclosure`, `witness_disclosure`.
/// Empty when none is. A field missing from `progress_json` reads as that
/// step not done.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable `progress_json`, and on a caught panic.
///
/// # Safety
/// `progress_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_flow1_grant_blockers_json(progress_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::flow1::{Flow1Progress, grant_blockers};
        let Some(progress) = unsafe { borrow_optional_str(progress_json) }
            .and_then(|text| serde_json::from_str::<Flow1Progress>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        Ok(to_owned_cstring(&serde_json::to_string(&grant_blockers(
            &progress,
        ))?))
    })
}

/// Whether a shell may ask the daemon for the grant now
/// (`flow1::grant_request`): a JSON object `{ready, blockers,
/// witness_signing_address}`. `ready` is true exactly when `blockers` is
/// empty, and only then is `witness_signing_address` the witness the
/// disclosure screen showed (null for none) to pass to `grant_automatic`;
/// while anything blocks it is null and the grant is not asked for.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable `progress_json`, and on a caught panic.
///
/// # Safety
/// `progress_json`, if non-null, must point to a valid, NUL-terminated C
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_flow1_grant_request_json(progress_json: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        use trace_commons_contributor::flow1::{Flow1Progress, grant_request};
        let Some(progress) = unsafe { borrow_optional_str(progress_json) }
            .and_then(|text| serde_json::from_str::<Flow1Progress>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        let value = match grant_request(&progress) {
            Ok(witness) => serde_json::json!({
                "ready": true,
                "blockers": [],
                "witness_signing_address": witness,
            }),
            Err(blockers) => serde_json::json!({
                "ready": false,
                "blockers": blockers,
                "witness_signing_address": null,
            }),
        };
        Ok(to_owned_cstring(&serde_json::to_string(&value)?))
    })
}

/// The notice for one element of `status.grant_voids`, for a shell that can
/// give the Flow 1 grant (`consent_copy::void_notice_for_wire_with_regrant`):
/// [`tc_grant_void_notice`]'s object, plus `regrant` and `regrant_action`,
/// the sentence and the button that open the grant screens again. Both are
/// present on the automatic grant's notice and null on a project's; which
/// is the core's choice. A shell that cannot yet give the grant calls
/// [`tc_grant_void_notice`] instead.
///
/// Returns an owned JSON string; free it with [`tc_string_free`]. NULL for a
/// NULL, non-UTF-8 or unparseable argument, one that is not a JSON object,
/// and on a caught panic.
///
/// # Safety
/// `void_json`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_grant_void_notice_regrant_json(
    void_json: *const c_char,
) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(value) = unsafe { borrow_optional_str(void_json) }
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        else {
            return Ok(std::ptr::null_mut());
        };
        let Some(notice) =
            trace_commons_contributor::consent_copy::void_notice_for_wire_with_regrant(&value)
        else {
            return Ok(std::ptr::null_mut());
        };
        Ok(to_owned_cstring(&serde_json::to_string(&notice)?))
    })
}

/// The health banner's words (R6/R7, #1173): `health_copy::core_down_copy`
/// when `reachable` is 0, or `health_copy::health_copy_for_label` for
/// `label` when the daemon answered.
///
/// `reachable` is the caller's own liveness fact -- whether its IPC call to
/// the daemon answered at all -- and is never derived here; this export has
/// no way to probe a daemon on its own. When `reachable` is non-zero, a NULL
/// or empty `label` means a reachable daemon reported nothing wrong, and this
/// returns NULL: there is no banner to draw. A non-empty `label` this build
/// does not know -- including one that is not UTF-8 -- still gets the
/// on-hold banner, never NULL (which a shell reads as healthy) and never
/// raw-label text.
///
/// `max_queue_entries` is the daemon's configured queue limit
/// (`get_settings.max_queue_entries`), used only for `queue-full`'s count; 0
/// or negative means the caller does not know it, and the sentence then
/// names no number.
///
/// Returns an owned JSON string of `{title, detail, action, action_kind,
/// severity}`; free it with [`tc_string_free`]. NULL for nothing to show,
/// and on a caught panic.
///
/// # Safety
/// `label`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_health_copy_json(
    reachable: i32,
    label: *const c_char,
    max_queue_entries: i64,
) -> *mut c_char {
    use trace_commons_contributor::health_copy;
    guarded_string_no_err(|| {
        if reachable == 0 {
            let copy = health_copy::core_down_copy();
            return Ok(to_owned_cstring(&serde_json::to_string(&copy)?));
        }
        if label.is_null() {
            return Ok(std::ptr::null_mut());
        }
        let bytes = unsafe { CStr::from_ptr(label) }.to_bytes();
        if bytes.is_empty() {
            return Ok(std::ptr::null_mut());
        }
        let max = u64::try_from(max_queue_entries).ok().filter(|max| *max > 0);
        let copy = match std::str::from_utf8(bytes) {
            Ok(label) => health_copy::health_copy_for_label(label, max),
            // A condition is being reported; this build just cannot read
            // its name.
            Err(_) => health_copy::on_hold_copy(),
        };
        Ok(to_owned_cstring(&serde_json::to_string(&copy)?))
    })
}

/// The explanatory line under a `second_look` reason (R6/R7, #1173):
/// why one scrubbed session waits for a person instead of
/// moving on its own.
///
/// `reason` is one of `preview_copy`'s fixed `second_look` labels
/// (`nothing-matched`, `looks-unsure`, `trimmed-to-fit`). A NULL, non-UTF-8
/// or unrecognised `reason` returns NULL: this build has no sentence for it,
/// and a shell must not invent one or show the raw label.
///
/// Returns an owned string; free it with [`tc_string_free`]. NULL for an
/// unrecognised reason, and on a caught panic.
///
/// # Safety
/// `reason`, if non-null, must point to a valid, NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tc_second_look_line_text(reason: *const c_char) -> *mut c_char {
    guarded_string_no_err(|| {
        let Some(reason) = (unsafe { borrow_optional_str(reason) }) else {
            return Ok(std::ptr::null_mut());
        };
        match trace_commons_contributor::preview_copy::second_look_line(reason) {
            Some(line) => Ok(to_owned_cstring(line)),
            None => Ok(std::ptr::null_mut()),
        }
    })
}

/// Can this process reach the Cloud credential store?
///
/// Exists so a release pipeline can ask a *signed bundle* the question, which
/// no unit test can answer: entitlements are a property of the code signature
/// and `cargo test` never has one. Returns 0 reachable, 1 unentitled, 2
/// otherwise. Reads nothing and writes nothing.
#[unsafe(no_mangle)]
pub extern "C" fn tc_credential_store_self_check() -> i32 {
    guard(|| Ok(trace_commons_contributor::daemon::credential_store_self_check())).unwrap_or_else(
        |e| {
            set_last_error(&e);
            2
        },
    )
}

#[cfg(test)]
mod string_guard_tests {
    use super::*;

    fn borrowed_text(pointer: *const c_char) -> String {
        assert!(!pointer.is_null());
        unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .unwrap()
            .to_owned()
    }

    fn owned_text(pointer: *mut c_char) -> String {
        assert!(!pointer.is_null());
        let text = unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { tc_string_free(pointer) };
        text
    }

    #[test]
    fn caught_string_panics_return_only_the_fixed_owned_error_label() {
        let mut error = std::ptr::null_mut();
        let result = guarded_string(&mut error, || panic!("fixture-panic-payload"));
        assert!(result.is_null());
        assert_eq!(owned_text(error), "panic");
        assert_eq!(borrowed_text(tc_last_error()), "panic");
    }

    #[test]
    fn string_panic_reporting_does_not_require_an_error_output_pointer() {
        assert!(guarded_string(std::ptr::null_mut(), || panic!("fixture-panic-payload")).is_null());
        assert_eq!(borrowed_text(tc_last_error()), "panic");
        assert!(guarded_string_no_err(|| panic!("fixture-panic-payload")).is_null());
        assert_eq!(borrowed_text(tc_last_error()), "panic");
    }

    #[test]
    fn ordinary_witness_refusals_keep_their_label_instead_of_becoming_panics() {
        let mut error = std::ptr::null_mut();
        let slot = &mut error as *mut *mut c_char;
        let result = guarded_string(slot, || Ok(witness_fail("fixture-refusal", slot)));
        assert!(result.is_null());
        assert_eq!(owned_text(error), "fixture-refusal");
        assert_eq!(borrowed_text(tc_last_error()), "fixture-refusal");
    }

    #[test]
    fn successful_string_guards_transfer_the_original_owned_result() {
        let mut error = std::ptr::null_mut();
        let result = guarded_string(&mut error, || Ok(to_owned_cstring("result")));
        assert!(error.is_null());
        assert_eq!(owned_text(result), "result");
        assert_eq!(
            owned_text(guarded_string_no_err(|| Ok(to_owned_cstring("result")))),
            "result"
        );
    }
}

#[cfg(test)]
mod scalar_guard_tests {
    use super::*;

    fn borrowed_text(pointer: *const c_char) -> String {
        assert!(!pointer.is_null());
        unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .unwrap()
            .to_owned()
    }

    fn owned_text(pointer: *mut c_char) -> String {
        assert!(!pointer.is_null());
        let text = unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { tc_string_free(pointer) };
        text
    }

    #[test]
    fn caught_scalar_panics_return_the_sentinel_and_the_fixed_owned_error_label() {
        let mut error = std::ptr::null_mut();
        let result = guarded_scalar(&mut error, -1, || panic!("fixture-panic-payload"));
        assert_eq!(result, -1);
        assert_eq!(owned_text(error), "panic");
        assert_eq!(borrowed_text(tc_last_error()), "panic");
    }

    #[test]
    fn each_scalar_guard_reports_a_panic_through_its_own_sentinel() {
        assert_eq!(
            guarded_scalar(std::ptr::null_mut(), TC_WITNESS_STATE_UNREADABLE, || {
                panic!("fixture-panic-payload")
            }),
            TC_WITNESS_STATE_UNREADABLE
        );
        assert_eq!(borrowed_text(tc_last_error()), "panic");
        assert_eq!(
            guarded_scalar_no_err(TC_WITNESS_TONE_REFUSED, || panic!("fixture-panic-payload")),
            TC_WITNESS_TONE_REFUSED
        );
        assert_eq!(borrowed_text(tc_last_error()), "panic");
        // The daemon-start shape: the sentinel is a NULL handle pointer,
        // not an integer, and the panic tail must still report through it.
        let mut error = std::ptr::null_mut();
        let handle: *mut tc_handle = guarded_scalar(&mut error, std::ptr::null_mut(), || {
            panic!("fixture-panic-payload")
        });
        assert!(handle.is_null());
        assert_eq!(owned_text(error), "panic");
        assert_eq!(borrowed_text(tc_last_error()), "panic");
    }

    #[test]
    fn ordinary_scalar_refusals_keep_their_label_instead_of_becoming_panics() {
        let mut error = std::ptr::null_mut();
        let slot = &mut error as *mut *mut c_char;
        let result = guarded_scalar(slot, -1, || {
            witness_fail("fixture-refusal", slot);
            Ok(-1)
        });
        assert_eq!(result, -1);
        assert_eq!(owned_text(error), "fixture-refusal");
        assert_eq!(borrowed_text(tc_last_error()), "fixture-refusal");
        assert_eq!(
            guarded_scalar_no_err(TC_WITNESS_STATE_UNREADABLE, || {
                set_last_error("fixture-refusal-no-err");
                Ok(TC_WITNESS_STATE_NOT_ENROLLED)
            }),
            TC_WITNESS_STATE_NOT_ENROLLED
        );
        assert_eq!(borrowed_text(tc_last_error()), "fixture-refusal-no-err");
    }

    #[test]
    fn successful_scalar_guards_pass_the_value_through_untouched() {
        let mut error = std::ptr::null_mut();
        assert_eq!(guarded_scalar(&mut error, -1, || Ok(7)), 7);
        assert!(error.is_null());
        set_last_error("fixture-untouched");
        assert_eq!(guarded_scalar_no_err(TC_WITNESS_TONE_REFUSED, || Ok(3)), 3);
        assert_eq!(borrowed_text(tc_last_error()), "fixture-untouched");
    }
}

/// A4 (nudge design section 5): the in-process `tc_subscribe` path cannot
/// declare `accepts`, so it is an older shell's subscriber and must never
/// receive an opt-in event such as `reengage_due`.
#[cfg(test)]
mod in_process_subscribe_tests {
    use super::*;

    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

    extern "C" fn record_cb(event_json: *const c_char, _ctx: *mut c_void) {
        let text = unsafe { CStr::from_ptr(event_json) }.to_string_lossy();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let name = v["event"].as_str().unwrap_or_default().to_string();
        SEEN.lock().unwrap_or_else(|p| p.into_inner()).push(name);
    }

    #[test]
    fn an_in_process_subscriber_never_receives_an_opt_in_event() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        for root in ["claude-root", "codex-root"] {
            std::fs::create_dir_all(dir.path().join(root)).unwrap();
        }
        let settings = trace_commons_contributor::daemon::settings::DaemonSettings {
            claude_source: Some(
                trace_commons_contributor::daemon::settings::SourceDeclaration::Watch {
                    path: dir.path().join("claude-root"),
                },
            ),
            codex_source: Some(
                trace_commons_contributor::daemon::settings::SourceDeclaration::Watch {
                    path: dir.path().join("codex-root"),
                },
            ),
            ..Default::default()
        };
        settings.save(&store).unwrap();

        let path = CString::new(dir.path().to_str().unwrap()).unwrap();
        let mut err: *mut c_char = std::ptr::null_mut();
        let h = unsafe { tc_daemon_start(path.as_ptr(), &mut err) };
        assert!(!h.is_null(), "tc_daemon_start failed");
        let shared = shared_of(unsafe { &*h }).expect("an in-process daemon");

        let token = unsafe { tc_subscribe(h, Some(record_cb), std::ptr::null_mut()) };
        assert_ne!(token, 0);
        shared.publish(ipc::EVENT_REENGAGE_DUE, serde_json::json!({}));
        shared.publish(ipc::EVENT_QUEUE_CHANGED, serde_json::json!({}));
        for _ in 0..200 {
            if SEEN
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .iter()
                .any(|e| e == ipc::EVENT_QUEUE_CHANGED)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        unsafe { tc_unsubscribe(h, token) };
        drop(shared);
        unsafe { tc_daemon_stop(h) };
        unsafe { tc_handle_free(h) };

        let seen = SEEN.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert!(
            seen.iter().any(|e| e == ipc::EVENT_QUEUE_CHANGED),
            "the event published after it was never delivered: {seen:?}"
        );
        assert!(
            !seen.iter().any(|e| e == ipc::EVENT_REENGAGE_DUE),
            "an in-process subscriber received an opt-in event: {seen:?}"
        );
    }
    static SEEN_ACCEPTING: Mutex<Vec<String>> = Mutex::new(Vec::new());

    extern "C" fn record_accepting_cb(event_json: *const c_char, _ctx: *mut c_void) {
        let text = unsafe { CStr::from_ptr(event_json) }.to_string_lossy();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let name = v["event"].as_str().unwrap_or_default().to_string();
        SEEN_ACCEPTING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(name);
    }

    /// `tc_subscribe_with_accepts` on the in-process path: a subscriber
    /// that declares `reengage_due` receives it and counts as a renderer
    /// exactly until `tc_unsubscribe` returns. A malformed declaration is
    /// refused with a fixed label and counts nothing.
    #[test]
    fn an_in_process_subscriber_that_accepts_receives_and_counts() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        for root in ["claude-root", "codex-root"] {
            std::fs::create_dir_all(dir.path().join(root)).unwrap();
        }
        let settings = trace_commons_contributor::daemon::settings::DaemonSettings {
            claude_source: Some(
                trace_commons_contributor::daemon::settings::SourceDeclaration::Watch {
                    path: dir.path().join("claude-root"),
                },
            ),
            codex_source: Some(
                trace_commons_contributor::daemon::settings::SourceDeclaration::Watch {
                    path: dir.path().join("codex-root"),
                },
            ),
            ..Default::default()
        };
        settings.save(&store).unwrap();
        let path = CString::new(dir.path().to_str().unwrap()).unwrap();
        let mut err: *mut c_char = std::ptr::null_mut();
        let h = unsafe { tc_daemon_start(path.as_ptr(), &mut err) };
        assert!(!h.is_null(), "tc_daemon_start failed");
        let shared = shared_of(unsafe { &*h }).expect("an in-process daemon");

        let bad = CString::new("\"reengage_due\"").unwrap();
        let refused = unsafe {
            tc_subscribe_with_accepts(
                h,
                bad.as_ptr(),
                Some(record_accepting_cb),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(refused, 0);
        assert_eq!(
            unsafe { CStr::from_ptr(tc_last_error()) }.to_str().unwrap(),
            ipc::ERR_SUBSCRIBE_ACCEPTS_INVALID
        );
        assert!(!shared.has_renderer(ipc::EVENT_REENGAGE_DUE));

        let accepts = CString::new("[\"reengage_due\", \"some_future_event\"]").unwrap();
        let token = unsafe {
            tc_subscribe_with_accepts(
                h,
                accepts.as_ptr(),
                Some(record_accepting_cb),
                std::ptr::null_mut(),
            )
        };
        assert_ne!(token, 0);
        assert!(shared.has_renderer(ipc::EVENT_REENGAGE_DUE));
        shared.publish(ipc::EVENT_REENGAGE_DUE, serde_json::json!({}));
        for _ in 0..200 {
            if SEEN_ACCEPTING
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .iter()
                .any(|e| e == ipc::EVENT_REENGAGE_DUE)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        unsafe { tc_unsubscribe(h, token) };
        assert!(
            !shared.has_renderer(ipc::EVENT_REENGAGE_DUE),
            "the declaration outlived its subscription"
        );
        drop(shared);
        unsafe { tc_daemon_stop(h) };
        unsafe { tc_handle_free(h) };
        let seen = SEEN_ACCEPTING
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        assert!(
            seen.iter().any(|e| e == ipc::EVENT_REENGAGE_DUE),
            "an accepting subscriber missed reengage_due: {seen:?}"
        );
    }
}

/// Discovers installed coding tools without a daemon or subprocess.
/// Returns the same tools array as managed_snapshot (Claude Code, Codex and
/// OpenCode). Availability implies no trace access or contribution consent.
/// Free the returned owned JSON string with tc_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn tc_managed_tools_json() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(&serde_json::to_string(
            &trace_commons_contributor::managed::profiles::tools(),
        )?))
    })
}

/// Each coding tool's setup guide, `{source slug: https url}`, from
/// `install_guides`: the one table first run and managed sessions read.
/// Returns an owned JSON object; free it with tc_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn tc_install_guides_json() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(&serde_json::to_string(
            &trace_commons_contributor::install_guides::json(),
        )?))
    })
}

/// Shared managed-session wording, available before daemon startup.
/// Returns an owned JSON object; free it with tc_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn tc_managed_copy_json() -> *mut c_char {
    guarded_string_no_err(|| {
        Ok(to_owned_cstring(&serde_json::to_string(
            &trace_commons_contributor::managed::copy::copy(),
        )?))
    })
}

#[cfg(test)]
mod managed_availability_tests {
    use super::*;

    fn owned_json(pointer: *mut c_char) -> serde_json::Value {
        assert!(!pointer.is_null());
        // SAFETY: these exports return owned NUL-terminated strings. Copy the
        // JSON before releasing the allocation exactly once through the ABI.
        let text = unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .unwrap()
            .to_owned();
        unsafe { tc_string_free(pointer) };
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn tools_and_copy_are_available_without_a_daemon_handle() {
        let tools = owned_json(tc_managed_tools_json());
        let rows = tools.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for (row, name) in rows.iter().zip(["claude", "codex", "opencode"]) {
            assert_eq!(row["tool"], name);
            assert!(row["installed"].is_boolean());
            assert!(row["install_url"].as_str().unwrap().starts_with("https://"));
            assert_eq!(row.as_object().unwrap().len(), 3);
        }
        let copy = owned_json(tc_managed_copy_json());
        for key in [
            "tools_title",
            "tools_empty",
            "install",
            "refresh",
            "tool_unavailable",
        ] {
            assert!(copy[key].is_string(), "missing {key}");
        }
        assert_eq!(copy, trace_commons_contributor::managed::copy::copy());
        let guides = owned_json(tc_install_guides_json());
        assert_eq!(guides, trace_commons_contributor::install_guides::json());
        assert_eq!(guides["claude-code"], tools[0]["install_url"]);
    }
}

/// Quitting the macOS app calls `tc_daemon_stop` then `tc_handle_free` on
/// the main thread. Neither may wait on daemon work for longer than its
/// documented bound, however long that work runs.
#[cfg(test)]
mod bounded_teardown_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Far longer than either bound, so a teardown that waits for it is
    /// unmistakable.
    const BLOCKED_FOR: Duration = Duration::from_secs(10);
    /// Generous over the bounds, for slow CI runners.
    const ASSERT_UNDER: Duration = Duration::from_secs(6);

    fn store_with_roots(dir: &std::path::Path) -> ConfigStore {
        let store = ConfigStore::open(dir.to_path_buf()).unwrap();
        std::fs::create_dir_all(dir.join("claude-root")).unwrap();
        let settings = trace_commons_contributor::daemon::settings::DaemonSettings {
            claude_source: Some(
                trace_commons_contributor::daemon::settings::SourceDeclaration::Watch {
                    path: dir.join("claude-root"),
                },
            ),
            ..Default::default()
        };
        settings.save(&store).unwrap();
        store
    }

    /// A live embedded handle whose supervise loop is replaced by `fake`:
    /// a pass that is still running when the stop arrives.
    fn handle_with_supervisor(
        dir: &std::path::Path,
        fake: impl FnOnce(&tokio::runtime::Runtime) -> tokio::task::JoinHandle<anyhow::Result<()>>,
    ) -> *mut tc_handle {
        let mut handle = start_daemon_handle(store_with_roots(dir)).unwrap();
        let replacement = fake(&handle.rt);
        let running = handle.running.get_mut().unwrap().as_mut().unwrap();
        std::mem::replace(&mut running.supervisor, replacement).abort();
        let h = finish_daemon_start(Ok(handle), std::ptr::null_mut());
        assert!(!h.is_null());
        h
    }

    /// The pass shape the user's CPU report showed: synchronous work under
    /// `block_in_place` (as `daemon::run_blocking` does), which ignores the
    /// shutdown flag until it returns.
    fn blocked_pass(rt: &tokio::runtime::Runtime) -> tokio::task::JoinHandle<anyhow::Result<()>> {
        rt.spawn(async {
            tokio::task::block_in_place(|| std::thread::sleep(BLOCKED_FOR));
            Ok(())
        })
    }

    #[test]
    fn stop_and_free_do_not_wait_out_a_blocked_pass() {
        let dir = tempfile::tempdir().unwrap();
        let h = handle_with_supervisor(dir.path(), blocked_pass);
        // Let the fake pass enter its blocking section.
        std::thread::sleep(Duration::from_millis(200));

        let started = Instant::now();
        unsafe { tc_daemon_stop(h) };
        let stop_took = started.elapsed();

        let started = Instant::now();
        unsafe { tc_handle_free(h) };
        let free_took = started.elapsed();

        assert!(
            stop_took < ASSERT_UNDER,
            "tc_daemon_stop waited {stop_took:?} for a blocked pass"
        );
        assert!(
            free_took < ASSERT_UNDER,
            "tc_handle_free waited {free_took:?} for a blocked pass"
        );
    }

    #[test]
    fn free_does_not_wait_out_a_blocking_pool_task() {
        let dir = tempfile::tempdir().unwrap();
        let h = handle_with_supervisor(dir.path(), |rt| rt.spawn(async { Ok(()) }));
        // Off-pass blocking work, like the settlement scan or a session
        // renewal, still running when the host frees the handle.
        unsafe { &*h }
            .rt
            .spawn_blocking(|| std::thread::sleep(BLOCKED_FOR));
        std::thread::sleep(Duration::from_millis(200));

        unsafe { tc_daemon_stop(h) };
        let started = Instant::now();
        unsafe { tc_handle_free(h) };
        let free_took = started.elapsed();

        assert!(
            free_took < ASSERT_UNDER,
            "tc_handle_free waited {free_took:?} for a blocking-pool task"
        );
    }

    /// Giving up the wait must not give up the store: the exclusive lock
    /// stays held until the abandoned pass has actually finished, so a new
    /// daemon on the same directory cannot overlap it.
    #[test]
    fn an_abandoned_pass_keeps_the_lock_until_it_ends() {
        const SHORT_PASS: Duration = Duration::from_secs(8);
        let dir = tempfile::tempdir().unwrap();
        let h = handle_with_supervisor(dir.path(), |rt| {
            rt.spawn(async {
                tokio::task::block_in_place(|| std::thread::sleep(SHORT_PASS));
                Ok(())
            })
        });
        std::thread::sleep(Duration::from_millis(200));
        let started = Instant::now();
        unsafe { tc_daemon_stop(h) };
        unsafe { tc_handle_free(h) };
        assert!(
            started.elapsed() < SHORT_PASS,
            "teardown waited out the pass"
        );

        assert!(
            start_daemon_handle(ConfigStore::open(dir.path().to_path_buf()).unwrap()).is_err(),
            "a second daemon started while the abandoned pass still ran"
        );

        let deadline = Instant::now() + SHORT_PASS + Duration::from_secs(15);
        loop {
            if let Ok(handle) =
                start_daemon_handle(ConfigStore::open(dir.path().to_path_buf()).unwrap())
            {
                let h = finish_daemon_start(Ok(handle), std::ptr::null_mut());
                unsafe { tc_daemon_stop(h) };
                unsafe { tc_handle_free(h) };
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the lock was never released after the pass ended"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(test)]
mod terms_document_tests {
    use super::*;
    use std::sync::Mutex;
    use trace_commons_contributor::terms::{FetchedTerms, TERMS_UNAVAILABLE};
    use trace_commons_protocol::terms::TermsDocument;

    /// The fetch seam is one process-wide slot; these tests take turns on it.
    static SEAM: Mutex<()> = Mutex::new(());

    fn owned_text(pointer: *mut c_char) -> String {
        assert!(!pointer.is_null());
        let text = unsafe { CStr::from_ptr(pointer) }
            .to_str()
            .expect("owned text is UTF-8")
            .to_string();
        unsafe { tc_string_free(pointer) };
        text
    }

    #[test]
    fn terms_document_json_tolerates_a_null_err_pointer() {
        let _turn = SEAM.lock().unwrap_or_else(|e| e.into_inner());
        terms_fetch_seam::set(Err(TERMS_UNAVAILABLE));
        let out = unsafe { tc_terms_document_json(std::ptr::null_mut()) };
        assert!(out.is_null());
    }

    #[test]
    fn terms_document_json_sets_an_owned_label() {
        let _turn = SEAM.lock().unwrap_or_else(|e| e.into_inner());
        terms_fetch_seam::set(Err(TERMS_UNAVAILABLE));
        let mut err: *mut c_char = std::ptr::null_mut();
        let out = unsafe { tc_terms_document_json(&mut err) };
        assert!(out.is_null());
        assert_eq!(owned_text(err), TERMS_UNAVAILABLE);
    }

    #[test]
    fn terms_document_json_carries_the_document_and_its_hash() {
        let _turn = SEAM.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = include_bytes!("../../trace-commons-protocol/tests/fixtures/terms-v1.json");
        let document = TermsDocument::parse(bytes).expect("fixture parses");
        let hash = "a".repeat(64);
        terms_fetch_seam::set(Ok(FetchedTerms {
            document: document.clone(),
            content_sha256: hash.clone(),
        }));
        let mut err: *mut c_char = std::ptr::null_mut();
        let out = unsafe { tc_terms_document_json(&mut err) };
        assert!(err.is_null());
        let value: serde_json::Value = serde_json::from_str(&owned_text(out)).unwrap();
        assert_eq!(value["content_sha256"], hash.as_str());
        assert_eq!(value["document"]["version"], "2026-08-22-draft");
        assert_eq!(value["document"]["in_effect"], false);
        let round_trip = TermsDocument::parse(value["document"].to_string().as_bytes())
            .expect("the document crosses the boundary intact");
        assert_eq!(round_trip, document);
    }
}

#[cfg(test)]
mod chat_ffi_tests {
    use super::*;
    use trace_commons_contributor::chat_copy::{
        ChatCopy, TIER_DISCLOSURE_EXTERNAL, TIER_DISCLOSURE_INCOGNITO, TIER_DISCLOSURE_NEAR_AI,
        chat_copy,
    };

    fn take_owned(ptr: *mut c_char) -> String {
        assert!(!ptr.is_null());
        let text = unsafe { CStr::from_ptr(ptr) }
            .to_str()
            .expect("owned string is UTF-8")
            .to_string();
        unsafe { tc_string_free(ptr) };
        text
    }

    #[test]
    fn chat_copy_json_round_trips_core_table() {
        let json = take_owned(tc_chat_copy_json());
        let decoded: ChatCopy = serde_json::from_str(&json).expect("ChatCopy JSON decodes");
        assert_eq!(decoded, chat_copy());
    }

    #[test]
    fn chat_tier_disclosure_line_fails_closed_on_null_unknown_and_invalid_utf8() {
        let near = CString::new("near_ai").unwrap();
        let ext = CString::new("external").unwrap();
        let inc = CString::new("incognito").unwrap();
        let unknown = CString::new("future_tier").unwrap();
        let empty = CString::new("").unwrap();
        let invalid_utf8: [u8; 3] = [0xff, 0xfe, 0x00];

        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(near.as_ptr()) }),
            TIER_DISCLOSURE_NEAR_AI
        );
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(ext.as_ptr()) }),
            TIER_DISCLOSURE_EXTERNAL
        );
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(inc.as_ptr()) }),
            TIER_DISCLOSURE_INCOGNITO
        );
        // NULL, unknown, empty, and non-UTF-8 must all fail closed to Incognito.
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(std::ptr::null()) }),
            TIER_DISCLOSURE_INCOGNITO
        );
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(unknown.as_ptr()) }),
            TIER_DISCLOSURE_INCOGNITO
        );
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(empty.as_ptr()) }),
            TIER_DISCLOSURE_INCOGNITO
        );
        assert_eq!(
            take_owned(unsafe { tc_chat_tier_disclosure_line(invalid_utf8.as_ptr().cast()) }),
            TIER_DISCLOSURE_INCOGNITO
        );
    }
}
