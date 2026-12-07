//! Dedicated embedded IronWire proxy (`ChatRoute`) and unified ledger reader
//! (`ChatLedger`) for Near AI Gateway Chat.
//!
//! Architecture invariants (§2.1):
//! - Decoupled from the coding-tool `private_inference` switch so Chat works
//!   whenever NEAR AI sign-in is active.
//! - Uses `managed::route::ironwire_config(false, base_url)` (`capture.enabled = true`,
//!   `capture.bodies = false`, `capture.receipts = true`, `privacy.mode = "full"`,
//!   `trusted_backends = ["nearai"]`), never enables `CredentialFiles::Discover`,
//!   and attaches `NearAiQuoteAttestor` sharing `DaemonShared::near_ai_pins`.
//! - Binds lazily on `127.0.0.1:0` inside `<state_dir>/chat-route/` (`0700`) and
//!   rebuilds when the NEAR AI key fingerprint changes (deferred while other
//!   chat streams are live) and stops on sign-out.
//! - `ChatLedger` wraps the live `IronWireLedger` plus a read-only SQLite
//!   fallback on `<state_dir>/chat-route/ledger.sqlite` so Monitor, Menu Bar,
//!   and Insights see Gateway Chat calls even before a chat is sent in the
//!   current daemon run. Row IDs are namespaced by [`CHAT_LEDGER_ID_OFFSET`].

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use ironwire_proxy::embed::{self, EmbedOptions, HostSecret, StartupProbes, UpdateChecks};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

use crate::config::{ConfigStore, DAEMON_CHAT_ROUTE_DIR};
use crate::daemon::ipc::DaemonShared;
use crate::managed::route::{ironwire_config, near_ai_base_url};
use crate::routing::ironwire::{
    IronWireLedger, SummaryGroup, SummaryProofCounts, SummaryTotal, SummaryView,
};
use crate::routing::proof_attestor::{
    HttpAttestationSource, NearAiQuoteAttestor, VerifiedModelEvidence,
};
use crate::routing::{ProofStatus, RoutedExchange, RoutingLedger};

/// Strictly positive ID namespace offset for Gateway Chat ledger rows so they
/// never collide with shared IronWire SQLite rowids and stay reversible for
/// `inference_call_proof` lookups.
pub const CHAT_LEDGER_ID_OFFSET: i64 = 1_i64 << 48;

const READY_WITHIN: Duration = Duration::from_secs(15);
const MAX_ROWS: usize = 100_000;
const MAX_DB_BYTES: u64 = 512 * 1024 * 1024;
const MAX_TEXT_TOTAL_BYTES: usize = 32 * 1024 * 1024;

/// Columns read from `chat-route/ledger.sqlite`, matching `routing/managed_history.rs`.
macro_rules! chat_exchange_columns {
    () => {
        "SELECT id, started_at, client_session_id, total_ms, facade, path, backend, requested_model, served_model, upstream_id, request_sha256, response_sha256, body_ref, rung, attempts, input_tokens, cache_read_tokens, cache_write_tokens, output_tokens, cost_usd, status, proof FROM exchanges"
    };
}

const SELECT_ALL_EXCHANGES: &str = concat!(chat_exchange_columns!(), " ORDER BY id LIMIT ?1");
const SELECT_SERVED_EXCHANGES: &str = concat!(
    chat_exchange_columns!(),
    " WHERE failure IS NULL ORDER BY id LIMIT ?1"
);

/// Content-free startup/runtime error for [`ChatRoute`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRouteError {
    SignInRequired,
    StorageUnavailable,
    StartFailed,
    /// The key changed while another thread's stream is still on the old
    /// proxy; rebuilding now would hold this turn behind that stream's drain
    /// (or cut it), so the turn is refused until the other stream ends.
    Busy,
}

/// Optional extra receipt fields read from `chat-route/ledger.sqlite` when the
/// underlying IronWire schema stores them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReceiptDetails {
    pub signature_kind: Option<String>,
    pub signing_algo: Option<String>,
    pub signing_address: Option<String>,
}

/// Handle to the currently active [`ChatRoute`] instance for one turn.
#[derive(Clone)]
pub struct ActiveChatRoute {
    pub port: u16,
    pub attestor: Option<Arc<NearAiQuoteAttestor>>,
    pub home: PathBuf,
}

impl std::fmt::Debug for ActiveChatRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveChatRoute")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

struct RunningProxy {
    port: u16,
    key_sha256: String,
    attestor: Option<Arc<NearAiQuoteAttestor>>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
    owner: tokio::task::JoinHandle<()>,
}

impl RunningProxy {
    fn is_finished(&self) -> bool {
        self.owner.is_finished()
    }

    fn request_shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }

    async fn shutdown(mut self) {
        self.request_shutdown();
        let _ = self.owner.await;
    }
}

/// Lazy embedded IronWire proxy dedicated to Near AI Gateway Chat.
pub struct ChatRoute {
    home: PathBuf,
    ledger: Arc<ChatLedger>,
    /// Serializes lazy startup, credential-change rebuilds, and shutdown.
    lifecycle: tokio::sync::Mutex<()>,
    /// Current live proxy handle (leaf `std::sync::Mutex` so synchronous
    /// shutdown requests and evidence lookups never need `.await`).
    running: Mutex<Option<RunningProxy>>,
}

impl std::fmt::Debug for ChatRoute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatRoute").finish_non_exhaustive()
    }
}

impl ChatRoute {
    #[must_use]
    pub fn new(store: &ConfigStore, ledger: Arc<ChatLedger>) -> Self {
        Self {
            home: store.dir().join(DAEMON_CHAT_ROUTE_DIR),
            ledger,
            lifecycle: tokio::sync::Mutex::new(()),
            running: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Query cached TDX quote evidence from the active `NearAiQuoteAttestor`
    /// without performing any network I/O.
    #[must_use]
    pub fn verified_evidence(&self, model: &str) -> Option<VerifiedModelEvidence> {
        let guard = self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .as_ref()
            .and_then(|r| r.attestor.as_ref())
            .and_then(|a| a.verified_evidence(model))
    }

    /// Ensure the dedicated embedded IronWire proxy is running with the
    /// current NEAR AI inference key, lazily starting it, or rebuilding it
    /// when the key fingerprint changes or the proxy has exited.
    ///
    /// A credential ceremony that leaves the key unchanged does not rebuild:
    /// the running proxy already holds that key. A real key change while
    /// `streams_active` (another thread's stream is on the old proxy) is
    /// refused with [`ChatRouteError::Busy`] rather than rebuilding: the old
    /// proxy's shutdown drains that stream with no timeout, so a rebuild
    /// would either stall this turn behind it or cut it. Sign-out does not go
    /// through here; [`super::close_route_without_sign_in`] cancels streams
    /// and stops the proxy.
    pub async fn ensure_ready(
        &self,
        shared: &DaemonShared,
        key: &str,
        streams_active: bool,
    ) -> Result<ActiveChatRoute, ChatRouteError> {
        if key.is_empty() {
            return Err(ChatRouteError::SignInRequired);
        }
        let _guard = self.lifecycle.lock().await;
        let key_sha256 = fingerprint(key);

        let existing = {
            let mut slot = self
                .running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match slot.as_ref() {
                Some(active) if !active.is_finished() && active.key_sha256 == key_sha256 => {
                    return Ok(ActiveChatRoute {
                        port: active.port,
                        attestor: active.attestor.clone(),
                        home: self.home.clone(),
                    });
                }
                Some(active) if !active.is_finished() && streams_active => {
                    return Err(ChatRouteError::Busy);
                }
                Some(_) => slot.take(),
                None => None,
            }
        };

        if let Some(old) = existing {
            self.ledger.detach_live();
            old.shutdown().await;
        }

        let base_url = near_ai_base_url().to_string();
        let home = self.home.clone();
        let store = shared.store.clone();
        let pins = Arc::clone(&shared.near_ai_pins);
        let key_owned = key.to_owned();

        // Spawn onto the daemon's long-lived runtime when available so proxy
        // tasks never die with a `handle_local` throwaway runtime.
        let started = {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let home_for_spawn = home.clone();
            let store_for_spawn = store.clone();
            let pins_for_spawn = Arc::clone(&pins);
            let key_for_spawn = key_owned.clone();
            let base_for_spawn = base_url.clone();
            let key_hash_for_spawn = key_sha256.clone();

            let spawned = shared.spawn_detached(move |_owned| async move {
                let res = start_proxy_instance(
                    &store_for_spawn,
                    &home_for_spawn,
                    &key_for_spawn,
                    &base_for_spawn,
                    pins_for_spawn,
                    key_hash_for_spawn,
                )
                .await;
                let _ = tx.send(res);
            });

            if spawned.is_some() {
                rx.await.map_err(|_| ChatRouteError::StartFailed)?
            } else {
                start_proxy_instance(&store, &home, &key_owned, &base_url, pins, key_sha256).await
            }
        }?;

        let (proxy, live_ledger) = started;
        let active = ActiveChatRoute {
            port: proxy.port,
            attestor: proxy.attestor.clone(),
            home: self.home.clone(),
        };

        self.ledger.attach_live(live_ledger);
        *self
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(proxy);

        Ok(active)
    }

    /// Whether a proxy is held (running, or exited and not yet reaped).
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    /// Non-blocking shutdown signal for synchronous teardown paths such as
    /// `EmbeddedDaemon::close`.
    pub fn request_shutdown(&self) {
        self.ledger.detach_live();
        if let Ok(mut slot) = self.running.lock() {
            if let Some(proxy) = slot.as_mut() {
                proxy.request_shutdown();
            }
        }
    }

    /// Gracefully stop accepting requests and drain the embedded IronWire
    /// proxy.
    pub async fn shutdown(&self) {
        let _guard = self.lifecycle.lock().await;
        self.ledger.detach_live();
        let proxy = {
            self.running
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
        };
        if let Some(proxy) = proxy {
            proxy.shutdown().await;
        }
    }
}

async fn start_proxy_instance(
    store: &ConfigStore,
    home: &Path,
    key: &str,
    base_url: &str,
    pins: Arc<crate::routing::proof_attestor::PinProvider>,
    key_sha256: String,
) -> Result<(RunningProxy, Arc<IronWireLedger>), ChatRouteError> {
    prepare_chat_route_home(home)?;

    // Capture metadata & receipts only; never capture prompt/response bodies.
    let home_store =
        ConfigStore::open(home.to_path_buf()).map_err(|_| ChatRouteError::StorageUnavailable)?;
    home_store
        .write_daemon_file("config.toml", ironwire_config(false, base_url).as_bytes())
        .map_err(|_| ChatRouteError::StorageUnavailable)?;

    let attestor = build_chat_attestor(store, key, pins);
    let options = chat_embed_options(key, attestor.clone());

    let proxy = embed::start_with_options(home, Some(0), options, |_, _| {})
        .await
        .map_err(|_| ChatRouteError::StartFailed)?;
    let port = proxy.port();

    let token = match read_control_token(home) {
        Ok(tok) => tok,
        Err(err) => {
            proxy.shutdown().await;
            return Err(err);
        }
    };

    if let Err(err) = wait_ready_and_pin(port, &token).await {
        proxy.shutdown().await;
        return Err(err);
    }

    let live_ledger = Arc::new(IronWireLedger::new(port, token));
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let retained_home = home.to_path_buf();
    let owner = tokio::spawn(async move {
        let mut proxy = proxy;
        tokio::select! {
            _ = &mut shutdown_rx => {}
            _ = proxy.wait() => {}
        }
        proxy.stop_accepting().await;
        proxy.shutdown().await;
        let _ = fs::remove_file(retained_home.join("control.token"));
    });

    let running = RunningProxy {
        port,
        key_sha256,
        attestor,
        shutdown_tx: Some(shutdown_tx),
        owner,
    };
    Ok((running, live_ledger))
}

fn prepare_chat_route_home(home: &Path) -> Result<(), ChatRouteError> {
    crate::managed::profiles::private_directory(home)
        .map_err(|_| ChatRouteError::StorageUnavailable)?;
    // Refuse any pre-existing symlinks inside `<state_dir>/chat-route/`.
    for entry in fs::read_dir(home).map_err(|_| ChatRouteError::StorageUnavailable)? {
        let entry = entry.map_err(|_| ChatRouteError::StorageUnavailable)?;
        let meta =
            fs::symlink_metadata(entry.path()).map_err(|_| ChatRouteError::StorageUnavailable)?;
        if meta.file_type().is_symlink() {
            return Err(ChatRouteError::StorageUnavailable);
        }
    }
    Ok(())
}

fn build_chat_attestor(
    store: &ConfigStore,
    key: &str,
    pins: Arc<crate::routing::proof_attestor::PinProvider>,
) -> Option<Arc<NearAiQuoteAttestor>> {
    let cfg = store.load_config().ok().flatten()?;
    let source = HttpAttestationSource::new(
        &crate::config::config_allowlist(&cfg),
        &cfg.ingest_url,
        key.to_owned(),
    )
    .ok()?;
    Some(Arc::new(NearAiQuoteAttestor::new(Box::new(source), pins)))
}

/// Build `EmbedOptions` for Gateway Chat: host-supplied NEAR AI key only,
/// never `CredentialFiles::Discover`, token capture off, and the shared
/// `NearAiQuoteAttestor` attached when available.
fn chat_embed_options(key: &str, attestor: Option<Arc<NearAiQuoteAttestor>>) -> EmbedOptions {
    let key_owned = key.to_owned();
    let mut options = EmbedOptions::default()
        .with_update_checks(UpdateChecks::Off)
        .with_startup_probes(StartupProbes::Configured)
        .with_credentials(move |name| {
            (name == "NEARAI_API_KEY").then(|| HostSecret::from(key_owned.clone()))
        });
    options.token_capture_enabled = Some(false);
    if let Some(attestor) = attestor {
        let dyn_attestor: Arc<dyn ironwire_proxy::proof::SignerAttestor> = attestor;
        options = options.with_signer_attestor(dyn_attestor);
    }
    options
}

fn read_control_token(home: &Path) -> Result<String, ChatRouteError> {
    let path = home.join("control.token");
    let meta = fs::symlink_metadata(&path).map_err(|_| ChatRouteError::StorageUnavailable)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 4096 {
        return Err(ChatRouteError::StorageUnavailable);
    }
    let raw = fs::read_to_string(&path).map_err(|_| ChatRouteError::StorageUnavailable)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ChatRouteError::StorageUnavailable);
    }
    Ok(trimmed.to_string())
}

async fn wait_ready_and_pin(port: u16, token: &str) -> Result<(), ChatRouteError> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|_| ChatRouteError::StartFailed)?;
    let deadline = tokio::time::Instant::now() + READY_WITHIN;
    loop {
        let resp = client
            .get(format!("http://127.0.0.1:{port}/_ironwire/status"))
            .bearer_auth(token)
            .send()
            .await;
        if let Ok(resp) = resp {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let nearai_present = val["backends"].as_array().is_some_and(|backends| {
                        backends.iter().any(|b| b["id"].as_str() == Some("nearai"))
                    });
                    if nearai_present {
                        break;
                    }
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ChatRouteError::StartFailed);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let pinned = client
        .post(format!("http://127.0.0.1:{port}/_ironwire/pin"))
        .bearer_auth(token)
        .json(&serde_json::json!({"backend": "nearai"}))
        .send()
        .await
        .map_err(|_| ChatRouteError::StartFailed)?;
    if pinned.status().is_success() {
        Ok(())
    } else {
        Err(ChatRouteError::StartFailed)
    }
}

fn fingerprint(key: &str) -> String {
    format!("{:x}", Sha256::digest(key.as_bytes()))
}

fn offset_row(mut row: RoutedExchange) -> RoutedExchange {
    row.id = row
        .id
        .filter(|id| *id > 0)
        .and_then(|id| id.checked_add(CHAT_LEDGER_ID_OFFSET));
    row
}

/// Unified ledger reader over `ChatRoute`'s live `IronWireLedger` plus a
/// read-only SQLite fallback on `<state_dir>/chat-route/ledger.sqlite`.
pub struct ChatLedger {
    home: PathBuf,
    /// Off until Gateway Chat is enabled and first used in this daemon run;
    /// while off, `refresh` reads nothing and every accessor is empty.
    active: std::sync::atomic::AtomicBool,
    live: RwLock<Option<Arc<IronWireLedger>>>,
    /// Raw (un-offset) exchanges snapshot, sorted by `(started_at, id)`.
    snapshot: RwLock<Vec<RoutedExchange>>,
    last_refresh_at: RwLock<Option<DateTime<Utc>>>,
}

impl std::fmt::Debug for ChatLedger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatLedger").finish_non_exhaustive()
    }
}

impl ChatLedger {
    /// Construct an inactive `ChatLedger` pointing at `<state_dir>/chat-route/`.
    /// Nothing is read from disk until [`ChatLedger::activate`].
    #[must_use]
    pub fn new(store: &ConfigStore) -> Self {
        Self::new_at_home(store.dir().join(DAEMON_CHAT_ROUTE_DIR))
    }

    /// Construct an inactive `ChatLedger` for an explicit `chat-route`
    /// directory.
    #[must_use]
    pub fn new_at_home(home: PathBuf) -> Self {
        Self {
            home,
            active: std::sync::atomic::AtomicBool::new(false),
            live: RwLock::new(None),
            snapshot: RwLock::new(Vec::new()),
            last_refresh_at: RwLock::new(None),
        }
    }

    /// Arm the ledger once Gateway Chat is enabled and used. The next
    /// [`ChatLedger::refresh`] loads the SQLite fallback off the async thread.
    pub(crate) fn activate(&self) {
        self.active
            .store(true, std::sync::atomic::Ordering::Release);
    }

    /// Arm the ledger for a background reader (Monitor, Menu Bar, Insights)
    /// without waiting for a `chat_*` call, and load the SQLite fallback once
    /// so the reader sees history already on disk. Idempotent: only the call
    /// that flips the ledger on reads the file.
    pub(crate) fn activate_and_load(&self) {
        if self.active.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return;
        }
        if let Ok(Some(rows)) = load_sqlite_fallback(&self.home) {
            if let Ok(mut snap) = self.snapshot.write() {
                *snap = rows;
            }
            if let Ok(mut at) = self.last_refresh_at.write() {
                *at = Some(Utc::now());
            }
        }
    }

    fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Acquire)
    }

    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    pub(crate) fn attach_live(&self, ledger: Arc<IronWireLedger>) {
        if let Ok(mut guard) = self.live.write() {
            *guard = Some(ledger);
        }
    }

    pub(crate) fn detach_live(&self) {
        if let Ok(mut guard) = self.live.write() {
            *guard = None;
        }
    }

    /// Refresh the in-memory ledger snapshot from the live `IronWireLedger` if
    /// `ChatRoute` is running, or from `<state_dir>/chat-route/ledger.sqlite`
    /// read-only when idle.
    pub async fn refresh(&self) {
        if !self.is_active() {
            return;
        }
        let live = self.live.read().ok().and_then(|g| g.clone());
        if let Some(live) = live {
            live.refresh().await;
            if live.last_refresh_at().is_some() {
                // The live ledger only answers its own recent window; merge
                // it over the snapshot so older rows loaded from the SQLite
                // fallback survive.
                let rows = live.exchanges_since(DateTime::UNIX_EPOCH);
                if let Ok(mut snap) = self.snapshot.write() {
                    merge_live_rows(&mut snap, rows);
                }
                if let Ok(mut at) = self.last_refresh_at.write() {
                    *at = Some(Utc::now());
                }
                return;
            }
        }

        let home = self.home.clone();
        let loaded = tokio::task::spawn_blocking(move || load_sqlite_fallback(&home))
            .await
            .unwrap_or(Err(()));
        if let Ok(Some(rows)) = loaded {
            if let Ok(mut snap) = self.snapshot.write() {
                *snap = rows;
            }
            if let Ok(mut at) = self.last_refresh_at.write() {
                *at = Some(Utc::now());
            }
        } else if let Ok(None) = loaded {
            if let Ok(mut snap) = self.snapshot.write() {
                snap.clear();
            }
            if let Ok(mut at) = self.last_refresh_at.write() {
                *at = Some(Utc::now());
            }
        }
    }

    /// All cached Gateway Chat exchanges with row IDs offset by
    /// [`CHAT_LEDGER_ID_OFFSET`].
    #[must_use]
    pub fn rows(&self) -> Vec<RoutedExchange> {
        let Ok(snap) = self.snapshot.read() else {
            return Vec::new();
        };
        snap.iter().cloned().map(offset_row).collect()
    }

    /// Cached Gateway Chat exchanges at or after `from`, with row IDs offset
    /// by [`CHAT_LEDGER_ID_OFFSET`].
    #[must_use]
    pub fn rows_since(&self, from: DateTime<Utc>) -> Vec<RoutedExchange> {
        let Ok(snap) = self.snapshot.read() else {
            return Vec::new();
        };
        snap.iter()
            .filter(|row| row.started_at >= from)
            .cloned()
            .map(offset_row)
            .collect()
    }

    /// Cached Gateway Chat exchanges at or after `from` with their raw SQLite
    /// rowids (useful for per-store cursors such as `insights_week`).
    #[must_use]
    pub fn raw_rows_since(&self, from: DateTime<Utc>) -> Vec<RoutedExchange> {
        let Ok(snap) = self.snapshot.read() else {
            return Vec::new();
        };
        snap.iter()
            .filter(|row| row.started_at >= from)
            .cloned()
            .collect()
    }

    /// Look up an exchange by its namespaced `inference_calls` ID
    /// (`raw_id + CHAT_LEDGER_ID_OFFSET`), reversing the offset.
    #[must_use]
    pub fn proof_for_offset_id(&self, offset_id: i64) -> Option<RoutedExchange> {
        if offset_id <= CHAT_LEDGER_ID_OFFSET {
            return None;
        }
        let raw_id = offset_id - CHAT_LEDGER_ID_OFFSET;
        let snap = self.snapshot.read().ok()?;
        snap.iter()
            .find(|row| row.id == Some(raw_id))
            .cloned()
            .map(offset_row)
    }

    /// Look up the most recent exchange matching upstream `chat_id`
    /// (`chatcmpl-*`), returning the row with its namespaced offset ID.
    #[must_use]
    pub fn lookup_by_upstream_id(&self, chat_id: &str) -> Option<RoutedExchange> {
        if chat_id.is_empty() {
            return None;
        }
        let snap = self.snapshot.read().ok()?;
        snap.iter()
            .rev()
            .find(|row| row.upstream_id.as_deref() == Some(chat_id))
            .cloned()
            .map(offset_row)
    }

    /// When this ledger last successfully loaded rows (live or SQLite fallback).
    #[must_use]
    pub fn last_refresh_at(&self) -> Option<DateTime<Utc>> {
        self.last_refresh_at.read().ok().and_then(|at| *at)
    }

    #[must_use]
    pub fn has_rows(&self) -> bool {
        self.snapshot.read().is_ok_and(|rows| !rows.is_empty())
    }

    /// Content-free [`SummaryView`] over cached Gateway Chat rows at or after
    /// `since`, ready for `daemon::managed_history::merge`.
    #[must_use]
    pub(crate) fn summary(&self, since: DateTime<Utc>) -> Option<SummaryView> {
        let snap = self.snapshot.read().ok()?;
        if snap.is_empty() {
            return None;
        }
        let mut summary = SummaryView {
            enabled: true,
            receipts: true,
            since,
            groups: Vec::new(),
            routed: empty_total(),
            outside: empty_total(),
            unknown: empty_total(),
        };
        let mut groups = BTreeMap::new();
        for row in snap.iter().filter(|row| row.started_at >= since) {
            let route = match row.proof {
                None => "unknown",
                Some(ProofStatus::Outside) => "outside",
                Some(_) => "routed",
            };
            let model = row
                .served_model
                .clone()
                .or_else(|| row.requested_model.clone());
            let group = groups
                .entry((model.clone(), row.backend.clone(), route))
                .or_insert_with(|| SummaryGroup {
                    group_id: String::new(),
                    model,
                    backend: row.backend.clone(),
                    route: route.to_string(),
                    work_kind: None,
                    total: empty_total(),
                });
            add_row_to_total(&mut group.total, row)?;
            add_row_to_total(
                match route {
                    "routed" => &mut summary.routed,
                    "outside" => &mut summary.outside,
                    _ => &mut summary.unknown,
                },
                row,
            )?;
        }
        if groups.len() > 4096 {
            return None;
        }
        summary.groups = groups.into_values().collect();
        summary.valid(since).then_some(summary)
    }
}

/// Merge `live` rows over `snapshot` by row id (live wins), keep rows only
/// the snapshot holds, re-sort by `(started_at, id)` and keep the newest
/// [`MAX_ROWS`]. Rows without an id cannot be matched and are taken from
/// `live` alone.
fn merge_live_rows(snapshot: &mut Vec<RoutedExchange>, live: Vec<RoutedExchange>) {
    let mut by_id: BTreeMap<i64, RoutedExchange> = BTreeMap::new();
    for row in snapshot.drain(..) {
        if let Some(id) = row.id {
            by_id.insert(id, row);
        }
    }
    let mut unkeyed = Vec::new();
    for row in live {
        match row.id {
            Some(id) => {
                by_id.insert(id, row);
            }
            None => unkeyed.push(row),
        }
    }
    let mut merged: Vec<RoutedExchange> = by_id.into_values().chain(unkeyed).collect();
    merged.sort_by_key(|row| (row.started_at, row.id));
    if merged.len() > MAX_ROWS {
        let excess = merged.len() - MAX_ROWS;
        merged.drain(..excess);
    }
    *snapshot = merged;
}

fn empty_total() -> SummaryTotal {
    SummaryTotal {
        calls: 0,
        priced_calls: 0,
        cost_usd: 0.0,
        proof: SummaryProofCounts {
            verified: 0,
            gateway_only: 0,
            unattested: 0,
            pending: 0,
            unavailable: 0,
            failed: 0,
            outside: 0,
            unrecorded: 0,
        },
    }
}

fn add_row_to_total(total: &mut SummaryTotal, row: &RoutedExchange) -> Option<()> {
    total.calls = total.calls.checked_add(1)?;
    if let Some(cost) = row.cost_usd {
        if !cost.is_finite() || cost < 0.0 {
            return None;
        }
        total.priced_calls = total.priced_calls.checked_add(1)?;
        total.cost_usd += cost;
    }
    if !total.cost_usd.is_finite() || total.cost_usd * 1_000_000.0 >= u64::MAX as f64 {
        return None;
    }
    let slot = match row.proof {
        Some(ProofStatus::Verified) => &mut total.proof.verified,
        Some(ProofStatus::GatewayOnly) => &mut total.proof.gateway_only,
        Some(ProofStatus::Unattested) => &mut total.proof.unattested,
        Some(ProofStatus::Pending) => &mut total.proof.pending,
        Some(ProofStatus::Unavailable) => &mut total.proof.unavailable,
        Some(ProofStatus::Failed) => &mut total.proof.failed,
        Some(ProofStatus::Outside) => &mut total.proof.outside,
        None => &mut total.proof.unrecorded,
    };
    *slot = slot.checked_add(1)?;
    Some(())
}

/// Read-only, symlink-safe SQLite fallback reader for `<home>/ledger.sqlite`.
///
/// Returns `Ok(None)` when `<home>` or `ledger.sqlite` does not exist yet.
/// Returns `Err(())` on symlink violations, oversized files, or corrupt rows.
pub(crate) fn load_sqlite_fallback(home: &Path) -> Result<Option<Vec<RoutedExchange>>, ()> {
    match fs::symlink_metadata(home) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(m) if !m.is_dir() || m.file_type().is_symlink() => return Err(()),
        Ok(_) => {}
    }

    let db_path = home.join("ledger.sqlite");
    let metadata = match fs::symlink_metadata(&db_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
        Ok(m) => m,
    };
    if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > MAX_DB_BYTES {
        return Err(());
    }
    for sidecar in ["ledger.sqlite-wal", "ledger.sqlite-shm"] {
        match fs::symlink_metadata(home.join(sidecar)) {
            Ok(m) if m.file_type().is_symlink() || !m.is_file() || m.len() > MAX_DB_BYTES => {
                return Err(());
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(()),
            _ => {}
        }
    }

    let canon_home = fs::canonicalize(home).map_err(|_| ())?;
    let sqlite_path = canon_home.join("ledger.sqlite");
    let mut conn = Connection::open_with_flags(
        &sqlite_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| ())?;
    conn.busy_timeout(Duration::from_millis(50))
        .map_err(|_| ())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    conn.progress_handler(1000, Some(move || Instant::now() >= deadline))
        .map_err(|_| ())?;

    let query = if conn
        .column_exists(Some("main"), "exchanges", "failure")
        .map_err(|_| ())?
    {
        SELECT_SERVED_EXCHANGES
    } else {
        SELECT_ALL_EXCHANGES
    };

    let mut stmt = conn.prepare(query).map_err(|_| ())?;
    let mut rows = stmt
        .query([i64::try_from(MAX_ROWS + 1).map_err(|_| ())?])
        .map_err(|_| ())?;
    let mut exchanges = Vec::new();
    let text_bytes = std::cell::Cell::new(0_usize);

    while let Some(row) = rows.next().map_err(|_| ())? {
        if exchanges.len() >= MAX_ROWS || Instant::now() >= deadline {
            return Err(());
        }
        let text = |i: usize| -> Result<Option<String>, ()> {
            match row.get_ref(i).map_err(|_| ())? {
                rusqlite::types::ValueRef::Null => Ok(None),
                rusqlite::types::ValueRef::Text(bytes) if bytes.len() <= 4096 => {
                    let total = text_bytes.get().checked_add(bytes.len()).ok_or(())?;
                    if total > MAX_TEXT_TOTAL_BYTES {
                        return Err(());
                    }
                    text_bytes.set(total);
                    Ok(Some(std::str::from_utf8(bytes).map_err(|_| ())?.to_owned()))
                }
                _ => Err(()),
            }
        };
        let required = |i: usize| text(i)?.ok_or(());
        let timestamp = DateTime::parse_from_rfc3339(&required(1)?)
            .map_err(|_| ())?
            .with_timezone(&Utc);
        let cost: Option<f64> = row.get(19).map_err(|_| ())?;
        if cost.is_some_and(|c| !c.is_finite() || c < 0.0 || c * 1_000_000.0 >= u64::MAX as f64) {
            return Err(());
        }
        exchanges.push(RoutedExchange {
            id: Some(row.get(0).map_err(|_| ())?),
            started_at: timestamp,
            client_session_id: text(2)?,
            total_ms: row.get(3).map_err(|_| ())?,
            facade: required(4)?,
            path: text(5)?,
            backend: required(6)?,
            requested_model: text(7)?,
            served_model: text(8)?,
            upstream_id: text(9)?,
            request_sha256: text(10)?,
            response_sha256: text(11)?,
            body_ref: text(12)?,
            rung: required(13)?,
            attempts: row.get(14).map_err(|_| ())?,
            input_tokens: row.get(15).map_err(|_| ())?,
            cache_read_tokens: row.get(16).map_err(|_| ())?,
            cache_write_tokens: row.get(17).map_err(|_| ())?,
            output_tokens: row.get(18).map_err(|_| ())?,
            cost_usd: cost,
            status: row.get(20).map_err(|_| ())?,
            proof: text(21)?.as_deref().and_then(ProofStatus::parse),
        });
    }
    exchanges.sort_by_key(|row| (row.started_at, row.id));
    Ok(Some(exchanges))
}

/// Best-effort read of optional receipt signature columns from
/// `<home>/ledger.sqlite` for `upstream_id`, when present in IronWire's schema.
pub(crate) fn read_ledger_receipt_details(
    home: &Path,
    upstream_id: &str,
) -> Option<LedgerReceiptDetails> {
    if upstream_id.is_empty() {
        return None;
    }
    let meta = fs::symlink_metadata(home).ok()?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return None;
    }
    let db_path = home.join("ledger.sqlite");
    let db_meta = fs::symlink_metadata(&db_path).ok()?;
    if !db_meta.is_file() || db_meta.file_type().is_symlink() || db_meta.len() > MAX_DB_BYTES {
        return None;
    }
    let canon_home = fs::canonicalize(home).ok()?;
    let conn = Connection::open_with_flags(
        canon_home.join("ledger.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(50));

    let has_sig_kind = conn
        .column_exists(Some("main"), "exchanges", "signature_kind")
        .unwrap_or(false);
    let has_sig_algo = conn
        .column_exists(Some("main"), "exchanges", "signing_algo")
        .unwrap_or(false);
    let has_sig_addr = conn
        .column_exists(Some("main"), "exchanges", "signing_address")
        .unwrap_or(false);
    if !has_sig_kind && !has_sig_algo && !has_sig_addr {
        return None;
    }

    let select_kind = if has_sig_kind {
        "signature_kind"
    } else {
        "NULL"
    };
    let select_algo = if has_sig_algo { "signing_algo" } else { "NULL" };
    let select_addr = if has_sig_addr {
        "signing_address"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT {select_kind}, {select_algo}, {select_addr} FROM exchanges WHERE upstream_id = ?1 ORDER BY id DESC LIMIT 1"
    );
    conn.query_row(&sql, [upstream_id], |row| {
        Ok(LedgerReceiptDetails {
            signature_kind: row.get(0)?,
            signing_algo: row.get(1)?,
            signing_address: row.get(2)?,
        })
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed_ledger_fixture(home: &Path) {
        fs::create_dir_all(home).unwrap();
        let conn = Connection::open(home.join("ledger.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE exchanges (
                id INTEGER PRIMARY KEY,
                started_at TEXT,
                client_session_id TEXT,
                total_ms INTEGER,
                facade TEXT,
                path TEXT,
                backend TEXT,
                requested_model TEXT,
                served_model TEXT,
                upstream_id TEXT,
                request_sha256 TEXT,
                response_sha256 TEXT,
                body_ref TEXT,
                rung TEXT,
                attempts INTEGER,
                input_tokens INTEGER,
                cache_read_tokens INTEGER,
                cache_write_tokens INTEGER,
                output_tokens INTEGER,
                cost_usd REAL,
                status INTEGER,
                proof TEXT,
                failure TEXT
            );",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO exchanges (id, started_at, facade, path, backend, requested_model, served_model, upstream_id, request_sha256, response_sha256, rung, attempts, input_tokens, output_tokens, cost_usd, status, proof, failure)
             VALUES (7, '2026-12-04T12:00:00Z', 'openai', '/v1/chat/completions', 'nearai', 'Qwen/Qwen3.8-27B', 'Qwen/Qwen3.8-27B', 'chatcmpl-xyz', 'req1', 'resp1', 'native', 1, 120, 45, 0.0025, 200, 'verified', NULL)",
            [],
        )
        .unwrap();
        // Failed internal proxy row must be excluded.
        conn.execute(
            "INSERT INTO exchanges (id, started_at, facade, path, backend, rung, attempts, status, proof, failure)
             VALUES (8, '2026-12-04T12:01:00Z', 'openai', '/v1/chat/completions', 'nearai', 'native', 1, 502, 'unavailable', 'upstream_error')",
            [],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn chat_ledger_reads_sqlite_fallback_offsets_ids_and_reverses_proof_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(DAEMON_CHAT_ROUTE_DIR);
        seed_ledger_fixture(&home);

        let ledger = ChatLedger::new_at_home(home);
        // Inactive (chat never enabled): nothing is read.
        ledger.refresh().await;
        assert!(ledger.rows().is_empty());
        assert!(ledger.last_refresh_at().is_none());
        ledger.activate();
        ledger.refresh().await;

        let rows = ledger.rows();
        assert_eq!(rows.len(), 1);
        let expected_offset_id = CHAT_LEDGER_ID_OFFSET + 7;
        assert_eq!(rows[0].id, Some(expected_offset_id));
        assert_eq!(rows[0].proof, Some(ProofStatus::Verified));

        let by_id = ledger.proof_for_offset_id(expected_offset_id).unwrap();
        assert_eq!(by_id.upstream_id.as_deref(), Some("chatcmpl-xyz"));
        assert!(ledger.proof_for_offset_id(7).is_none());

        let by_upstream = ledger.lookup_by_upstream_id("chatcmpl-xyz").unwrap();
        assert_eq!(by_upstream.id, Some(expected_offset_id));

        let summary = ledger.summary(DateTime::UNIX_EPOCH).unwrap();
        assert_eq!(summary.routed.calls, 1);
        assert_eq!(summary.routed.proof.verified, 1);
    }

    /// The live ledger answers only its recent window; merging it must keep
    /// older rows loaded from the SQLite fallback, let live rows win by id,
    /// and stay sorted for `lookup_by_upstream_id`'s newest-first scan.
    #[test]
    fn live_refresh_merges_over_fallback_rows_by_id() {
        let at = |secs: i64| DateTime::<Utc>::from_timestamp(1_764_800_000 + secs, 0).unwrap();
        let row = |id: i64, secs: i64, proof: ProofStatus| RoutedExchange {
            id: Some(id),
            started_at: at(secs),
            upstream_id: Some(format!("chatcmpl-{id}")),
            proof: Some(proof),
            ..Default::default()
        };
        let mut snapshot = vec![
            row(1, 0, ProofStatus::Verified),
            row(2, 10, ProofStatus::Pending),
        ];
        merge_live_rows(
            &mut snapshot,
            vec![
                row(2, 10, ProofStatus::Verified),
                row(3, 20, ProofStatus::Pending),
            ],
        );
        let ids: Vec<_> = snapshot.iter().map(|r| (r.id, r.proof)).collect();
        assert_eq!(
            ids,
            vec![
                (Some(1), Some(ProofStatus::Verified)),
                (Some(2), Some(ProofStatus::Verified)),
                (Some(3), Some(ProofStatus::Pending)),
            ]
        );
    }

    #[test]
    fn chat_ledger_is_empty_when_no_chat_route_dir_exists() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = ChatLedger::new_at_home(dir.path().join("missing-chat-route"));
        assert!(ledger.rows().is_empty());
        assert!(ledger.summary(DateTime::UNIX_EPOCH).is_none());
    }
}
