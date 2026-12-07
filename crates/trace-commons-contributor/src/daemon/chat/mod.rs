//! Near AI Gateway Chat daemon subsystem.
//!
//! Coordinates persistent (`ChatStore`) and temporary (`EphemeralStore`) chat
//! threads, lazy embedded IronWire routing (`ChatRoute` + `ChatLedger`),
//! SSE streaming + post-turn attestation receipt binding (`stream`), opt-in
//! Letta Trajectory v1 staging (`trace_export`), and the 9 canonical IPC
//! methods (`handle_async`).

pub mod route;
pub mod store;
pub mod stream;
pub mod trace_export;

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

pub use route::{CHAT_LEDGER_ID_OFFSET, ChatLedger, ChatRoute};
pub use store::{
    ChatAttachmentInput, ChatAttachmentView, ChatMessage, ChatMessageStatus, ChatReceipt,
    ChatReceiptSummary, ChatStore, ChatStoreError, ChatThreadSummary, DEFAULT_LIST_LIMIT,
    ERR_CHAT_ATTACHMENT_INVALID, ERR_CHAT_ATTACHMENT_TOO_LARGE, ERR_CHAT_BALANCE_TOO_LOW,
    ERR_CHAT_MODEL_UNAVAILABLE, ERR_CHAT_SIGN_IN_REQUIRED, ERR_CHAT_STORAGE_UNAVAILABLE,
    ERR_CHAT_STREAM_ALREADY_ACTIVE, ERR_CHAT_TEMPORARY_CANNOT_COLLECT, ERR_CHAT_THREAD_NOT_FOUND,
    ERR_CHAT_UPSTREAM_FAILED, ERR_CHAT_UPSTREAM_RATE_LIMITED, ERR_CHAT_UPSTREAM_TIMEOUT,
    EphemeralStore, MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS_PER_TURN, MAX_CONTENT_BYTES,
    MAX_EPHEMERAL_THREADS, MAX_LIST_LIMIT, MAX_TURN_ATTACHMENTS_BYTES,
};

use crate::config::ConfigStore;
use crate::daemon::ipc::{
    DaemonShared, ERR_BAD_PARAMS, ERR_BUSY, ERR_DEV_DRY_RUN, ERR_NOT_AUTHORIZED, ERR_UNAVAILABLE,
    ERR_UNKNOWN_METHOD, Event, IpcError,
};
use crate::daemon::nearai_credential::balance::BalanceReport;
use crate::managed::catalogue_cache::Lookup;
use crate::managed::models::{self, ChatModel, ModelTier};

/// Opt-in chat streaming & lifecycle event names (isolated on
/// `DaemonShared::chat_events`).
pub const EVENT_CHAT_STREAM_DELTA: &str = "chat_stream_delta";
pub const EVENT_CHAT_STREAM_DONE: &str = "chat_stream_done";
pub const EVENT_CHAT_STREAM_ERROR: &str = "chat_stream_error";
pub const EVENT_CHAT_RECEIPT_UPDATED: &str = "chat_receipt_updated";
pub const EVENT_CHAT_THREADS_CHANGED: &str = "chat_threads_changed";

/// All 5 opt-in chat events registered in `ipc::OPT_IN_EVENTS`.
pub const CHAT_OPT_IN_EVENTS: &[&str] = &[
    EVENT_CHAT_STREAM_DELTA,
    EVENT_CHAT_STREAM_DONE,
    EVENT_CHAT_STREAM_ERROR,
    EVENT_CHAT_RECEIPT_UPDATED,
    EVENT_CHAT_THREADS_CHANGED,
];

/// All 9 canonical chat IPC methods (§2.3).
pub const CHAT_METHODS: &[&str] = &[
    "chat_list_models",
    "chat_list_threads",
    "chat_get_thread",
    "chat_create_thread",
    "chat_update_thread",
    "chat_send_message",
    "chat_cancel_stream",
    "chat_delete_thread",
    "chat_get_receipt",
];

/// The 8 chat IPC methods safe under `TC_DEV_DRY_RUN` (`chat_send_message`
/// reaches NEAR AI over the network and is intentionally excluded).
pub const CHAT_DRY_RUN_LOCAL_METHODS: &[&str] = &[
    "chat_list_models",
    "chat_list_threads",
    "chat_get_thread",
    "chat_create_thread",
    "chat_update_thread",
    "chat_cancel_stream",
    "chat_delete_thread",
    "chat_get_receipt",
];

/// Minimum known NEAR AI balance ($0.10 in nano-dollars) before refusing a
/// chat turn, matching `daemon::managed::MIN_LAUNCH_BALANCE_NANOS`.
const MIN_CHAT_BALANCE_NANOS: i64 = 100_000_000;
const FUNDS_CHECK_WITHIN: Duration = Duration::from_secs(5);
const CATALOGUE_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Registry id of the rollout flag gating every `chat_*` IPC method. Off
/// (the registry default), the methods refuse with
/// [`ERR_CHAT_FEATURE_DISABLED`] and `chat.sqlite` is never opened.
pub const CHAT_MAIN_EXPERIENCE_FLAG: &str = "chat_main_experience";
/// Fixed refusal label for a `chat_*` method while
/// [`CHAT_MAIN_EXPERIENCE_FLAG`] is off.
pub const ERR_CHAT_FEATURE_DISABLED: &str = "chat-feature-disabled";

/// Combined cap on the inline bytes of one `chat_send_message` request
/// (`content` plus every inline `content_text`), measured as JSON-escaped
/// string length so the request always fits one `ipc::MAX_LINE_BYTES` socket
/// frame with room for the envelope. Path-backed attachments are read by the
/// daemon and do not count.
pub const MAX_INLINE_REQUEST_BYTES: usize = 768 * 1024;

tokio::task_local! {
    /// Set by the socket reader around a request: the frame limit
    /// (`ipc::MAX_LINE_BYTES`) binds only a request that arrived on a socket.
    /// The in-process FFI path has no frame, so the bounds below do not apply
    /// to it and its client gets whole threads and whole attachments.
    pub(crate) static SOCKET_FRAMED: bool;
}

/// Whether the current request came over the framed socket.
fn socket_framed() -> bool {
    SOCKET_FRAMED.try_with(|framed| *framed).unwrap_or(false)
}

/// Daemon-owned coordinator for Gateway Chat state, routing, and streaming.
pub struct ChatService {
    /// State directory `chat.sqlite` lives in; opened lazily on the first
    /// `chat_*` call while [`CHAT_MAIN_EXPERIENCE_FLAG`] is on.
    state_dir: std::path::PathBuf,
    persistent: std::sync::OnceLock<Result<ChatStore, ChatStoreError>>,
    pub(crate) ephemeral: EphemeralStore,
    route: ChatRoute,
    ledger: Arc<ChatLedger>,
    pub(crate) streams: stream::ActiveStreams,
    /// Serializes trajectory staging against thread deletion and
    /// `collect_trace` turning off, so a staged transcript can never appear
    /// after its thread was deleted or collection was switched off. Held
    /// across the re-check of the thread, the file write, and the export
    /// record (staging), or across the delete/update plus unstage.
    pub(crate) trace_export_lock: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for ChatService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatService").finish_non_exhaustive()
    }
}

impl ChatService {
    /// Prepare the idle `ChatRoute` + `ChatLedger` without touching disk.
    ///
    /// `chat.sqlite` is opened, and the ledger's SQLite fallback loaded, only
    /// by [`ChatService::activate`] on the first `chat_*` call while
    /// [`CHAT_MAIN_EXPERIENCE_FLAG`] is on. Until then every ledger read is
    /// empty, so Monitor, Menu Bar and Insights merge nothing from Chat.
    #[must_use]
    pub fn open(store: &ConfigStore) -> Self {
        let ledger = Arc::new(ChatLedger::new(store));
        let route = ChatRoute::new(store, Arc::clone(&ledger));
        Self {
            state_dir: store.dir().to_path_buf(),
            persistent: std::sync::OnceLock::new(),
            ephemeral: EphemeralStore::new(),
            route,
            ledger,
            streams: stream::ActiveStreams::new(),
            trace_export_lock: tokio::sync::Mutex::new(()),
        }
    }

    /// Enable Gateway Chat for this daemon run: arms the ledger (its first
    /// refresh loads the SQLite fallback off the async thread) and opens
    /// `chat.sqlite` (fail-soft: a corrupt chat DB makes persistence methods
    /// refuse with `chat-storage-unavailable`). Idempotent.
    fn activate(&self) {
        self.ledger.activate();
        let _ = self.persistent_store();
    }

    /// Arm the ledger for a background read path (network summary, Insights,
    /// inference map) when Gateway Chat is enabled, so history on disk shows
    /// even when no `chat_*` call has been made in this daemon run.
    pub(crate) fn arm_ledger_if_enabled(&self, shared: &DaemonShared) {
        if chat_enabled(shared) {
            self.ledger.activate_and_load();
        }
    }

    #[must_use]
    pub fn ledger(&self) -> &Arc<ChatLedger> {
        &self.ledger
    }

    #[must_use]
    pub fn route(&self) -> &ChatRoute {
        &self.route
    }

    pub(crate) fn persistent_store(&self) -> Result<&ChatStore, ChatStoreError> {
        self.persistent
            .get_or_init(|| {
                let opened = ChatStore::open_in_dir(&self.state_dir);
                if let Ok(ref db) = opened {
                    let _ = db.mark_orphaned_streaming_cancelled();
                }
                opened
            })
            .as_ref()
            .map_err(|err| *err)
    }

    /// The already-opened persistent store, never opening it. Used by
    /// background paths that must stay a no-op when chat was never enabled.
    pub(crate) fn opened_store(&self) -> Option<&ChatStore> {
        self.persistent.get().and_then(|r| r.as_ref().ok())
    }

    /// Synchronous, non-blocking teardown hook for `EmbeddedDaemon::close`.
    /// Cancels all active streams, drops RAM-only ephemeral threads, and
    /// signals the embedded IronWire proxy to stop accepting.
    pub fn request_shutdown(&self) {
        self.streams.cancel_all();
        self.ephemeral.clear();
        self.route.request_shutdown();
    }

    /// Graceful async shutdown cancelling streams, dropping ephemeral threads,
    /// and draining the embedded IronWire proxy.
    pub async fn shutdown(&self) {
        self.streams.cancel_all();
        self.ephemeral.clear();
        self.route.shutdown().await;
    }

    /// Resolve a model's privacy tier wire label from the daemon's cached
    /// model catalogue, falling back to `"unknown"` when absent.
    pub(crate) fn tier_label_for_model(&self, shared: &DaemonShared, model_id: &str) -> String {
        let tier = shared.model_catalogue.peek().and_then(|models| {
            models
                .into_iter()
                .find(|m| m.id == model_id)
                .and_then(|m| m.tier)
        });
        model_tier_str(tier).to_string()
    }
}

fn model_tier_str(tier: Option<ModelTier>) -> &'static str {
    match tier {
        Some(ModelTier::NearAi) => "near_ai",
        Some(ModelTier::External) => "external",
        Some(ModelTier::Incognito) => "incognito",
        Some(ModelTier::Unknown) | None => "unknown",
    }
}

fn ipc_err(code: &str, message: &str) -> IpcError {
    IpcError {
        code: code.to_string(),
        message: message.to_string(),
    }
}

fn map_store_error(err: ChatStoreError) -> IpcError {
    let code = match err {
        ChatStoreError::StorageUnavailable => ERR_UNAVAILABLE,
        ChatStoreError::ThreadNotFound
        | ChatStoreError::MessageNotFound
        | ChatStoreError::AttachmentTooLarge
        | ChatStoreError::AttachmentInvalid
        | ChatStoreError::TemporaryCannotCollect
        | ChatStoreError::InvalidParams => ERR_BAD_PARAMS,
    };
    ipc_err(code, err.label())
}

fn parse_params<T: DeserializeOwned>(params: Value) -> Result<T, IpcError> {
    let normalized = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(normalized).map_err(|_| ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"))
}

fn publish_threads_changed(shared: &DaemonShared, thread_id: Uuid, reason: &'static str) {
    let _ = shared.chat_events.send(Event {
        event: EVENT_CHAT_THREADS_CHANGED.to_string(),
        data: json!({
            "thread_id": thread_id,
            "reason": reason,
        }),
    });
}

async fn fetch_catalogue_models() -> Option<Vec<ChatModel>> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(CATALOGUE_FETCH_TIMEOUT)
        .build()
        .ok()?;
    models::fetch(&client, crate::managed::route::near_ai_base_url()).await
}

async fn refresh_catalogue(shared: &DaemonShared) -> Option<Vec<ChatModel>> {
    match fetch_catalogue_models()
        .await
        .filter(|models| !models.is_empty())
    {
        Some(models) => {
            shared
                .model_catalogue
                .store(models.clone(), std::time::SystemTime::now());
            Some(models)
        }
        None => {
            shared.model_catalogue.refresh_failed();
            None
        }
    }
}

async fn load_catalogue(shared: &DaemonShared, cache_only: bool) -> Option<Vec<ChatModel>> {
    if cache_only || shared.dev_dry_run {
        return shared.model_catalogue.peek();
    }
    match shared.model_catalogue.lookup(std::time::SystemTime::now()) {
        Lookup::Fresh(models) | Lookup::StaleRefreshing(models) => Some(models),
        Lookup::Stale(models) => {
            if shared
                .spawn_detached(|owned| async move {
                    let _ = refresh_catalogue(&owned).await;
                })
                .is_none()
            {
                return Some(refresh_catalogue(shared).await.unwrap_or(models));
            }
            Some(models)
        }
        Lookup::Empty => refresh_catalogue(shared).await,
    }
}

fn favorite_models(shared: &DaemonShared) -> Vec<String> {
    shared
        .settings
        .lock()
        .map(|s| s.managed_favorite_models.clone())
        .unwrap_or_default()
}

/// Read the active NEAR AI inference key via `nearai_credential::session::runtime_snapshot`.
fn read_near_ai_key(shared: &DaemonShared) -> Result<String, IpcError> {
    let locks = crate::daemon::nearai_credential::session::coordination(shared.store.dir())
        .map_err(|_| ipc_err(ERR_NOT_AUTHORIZED, ERR_CHAT_SIGN_IN_REQUIRED))?;
    let commit = locks
        .commit
        .lock()
        .map_err(|_| ipc_err(ERR_NOT_AUTHORIZED, ERR_CHAT_SIGN_IN_REQUIRED))?;
    let snapshot = crate::daemon::nearai_credential::session::runtime_snapshot(shared, &commit)
        .map_err(|_| ipc_err(ERR_NOT_AUTHORIZED, ERR_CHAT_SIGN_IN_REQUIRED))?;
    snapshot
        .near_ai_inference
        .map(|cred| cred.key)
        .filter(|key| !key.is_empty())
        .ok_or_else(|| ipc_err(ERR_NOT_AUTHORIZED, ERR_CHAT_SIGN_IN_REQUIRED))
}

fn balance_report_too_low(report: &BalanceReport) -> bool {
    matches!(
        report,
        BalanceReport::Known(reading)
            if reading
                .remaining_nanos
                .is_some_and(|remaining| remaining < MIN_CHAT_BALANCE_NANOS)
    )
}

/// Reuse `managed::read_balance` with the same fail-open semantics as
/// `managed::funds_for_first_calls`: refuse ONLY when a fresh read confirms
/// a known balance strictly below `$0.10` (`100_000_000` nanos). Uncapped
/// (`null`) or `Unavailable` never falsely refuses.
async fn check_chat_balance(shared: &DaemonShared) -> Result<(), IpcError> {
    let deadline = tokio::time::Instant::now() + FUNDS_CHECK_WITHIN;
    let cached = tokio::time::timeout_at(
        deadline,
        crate::daemon::managed::read_balance(shared, false),
    )
    .await
    .unwrap_or(BalanceReport::Unavailable);
    if !balance_report_too_low(&cached) {
        return Ok(());
    }
    let fresh =
        tokio::time::timeout_at(deadline, crate::daemon::managed::read_balance(shared, true))
            .await
            .unwrap_or(BalanceReport::Unavailable);
    if !balance_report_too_low(&fresh) {
        return Ok(());
    }
    Err(ipc_err(ERR_UNAVAILABLE, ERR_CHAT_BALANCE_TOO_LOW))
}

/// Whether the `chat_main_experience` rollout flag is on for this daemon.
pub(crate) fn chat_enabled(shared: &DaemonShared) -> bool {
    shared.feature_flags.is_enabled(CHAT_MAIN_EXPERIENCE_FLAG)
}

/// Dispatch all 9 canonical `chat_*` IPC methods (§2.3).
pub async fn handle_async(
    shared: &DaemonShared,
    method: &str,
    params: Value,
) -> Result<Value, IpcError> {
    if !CHAT_METHODS.contains(&method) {
        return Err(ipc_err(ERR_UNKNOWN_METHOD, "unknown-method"));
    }
    if !chat_enabled(shared) {
        return Err(ipc_err(ERR_UNAVAILABLE, ERR_CHAT_FEATURE_DISABLED));
    }
    shared.chat.activate();
    match method {
        "chat_list_models" => handle_list_models(shared, params).await,
        "chat_list_threads" => handle_list_threads(shared, params),
        "chat_get_thread" => handle_get_thread(shared, params),
        "chat_create_thread" => handle_create_thread(shared, params).await,
        "chat_update_thread" => handle_update_thread(shared, params).await,
        "chat_send_message" => handle_send_message(shared, params).await,
        "chat_cancel_stream" => handle_cancel_stream(shared, params),
        "chat_delete_thread" => handle_delete_thread(shared, params).await,
        "chat_get_receipt" => handle_get_receipt(shared, params),
        _ => Err(ipc_err(ERR_UNKNOWN_METHOD, "unknown-method")),
    }
}

async fn handle_list_models(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        #[serde(default)]
        cache_only: bool,
    }
    let p: Params = parse_params(params)?;
    let listed = load_catalogue(shared, p.cache_only)
        .await
        .filter(|m| !m.is_empty())
        .ok_or_else(|| ipc_err(ERR_UNAVAILABLE, ERR_CHAT_MODEL_UNAVAILABLE))?;

    let default = models::default_for_chat(&listed).map(|m| m.id.clone());
    let starred = favorite_models(shared);
    let favorites: Vec<&str> = listed
        .iter()
        .map(|m| m.id.as_str())
        .filter(|id| starred.iter().any(|s| s == id))
        .collect();
    let deployment_verified_at_unix: std::collections::BTreeMap<_, _> = listed
        .iter()
        .filter(|m| matches!(m.tier, Some(ModelTier::NearAi | ModelTier::External)))
        .filter_map(|m| {
            let evidence = shared.chat.route().verified_evidence(&m.id)?;
            Some((m.id.as_str(), evidence.verified_at_unix))
        })
        .collect();

    Ok(json!({
        "models": listed,
        "default": default,
        "tier_order": ModelTier::ORDER,
        "favorites": favorites,
        "deployment_verified_at_unix": deployment_verified_at_unix,
    }))
}

fn handle_list_threads(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        #[serde(default)]
        query: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        cursor: Option<String>,
    }
    let p: Params = parse_params(params)?;
    let limit = p.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    let store = shared.chat.persistent_store().map_err(map_store_error)?;
    let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
    let (threads, next_cursor) = store
        .list_threads(p.query.as_deref(), limit, p.cursor.as_deref(), &tier_fn)
        .map_err(map_store_error)?;
    Ok(json!({
        "threads": threads,
        "next_cursor": next_cursor,
    }))
}

/// Serialized-size budget for the `messages` array of one `chat_get_thread`
/// answer, leaving the rest of the 1 MiB `ipc::MAX_LINE_BYTES` frame for the
/// thread summary and the envelope.
const MAX_THREAD_MESSAGES_BYTES: usize = 768 * 1024;
/// Room reserved for the truncation marker fields on a cut message.
const TRUNCATION_MARKER_BYTES: usize = 96;

fn utf8_floor(s: &str, max_bytes: usize) -> usize {
    if max_bytes >= s.len() {
        return s.len();
    }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Longest char-boundary prefix of `content` whose JSON-escaped form is at
/// most `budget` bytes.
fn prefix_within_escaped(content: &str, budget: usize) -> &str {
    let mut n = utf8_floor(content, budget);
    loop {
        let escaped = escaped_len(&content[..n]);
        if escaped <= budget || n == 0 {
            return &content[..n];
        }
        // Each raw byte escapes to at least one byte, so dropping the excess
        // in raw bytes always makes progress.
        n = utf8_floor(content, n.saturating_sub((escaped - budget).max(1)));
    }
}

/// Bound a thread's messages to [`MAX_THREAD_MESSAGES_BYTES`] serialized.
///
/// A thread that fits is returned exactly as before. Otherwise the newest
/// messages are kept whole while they fit; the first that does not is cut at
/// a char boundary and marked `content_truncated: true` with
/// `content_total_bytes` (fetch the rest with `message_id` + `offset`); older
/// messages that no longer fit even without content are omitted and counted
/// (fetch them with `before_seq` set to the oldest returned `seq`).
fn bound_thread_messages(messages: &[ChatMessage]) -> Result<(Vec<Value>, usize), IpcError> {
    let encode_err = |_| ipc_err(ERR_UNAVAILABLE, ERR_CHAT_STORAGE_UNAVAILABLE);
    let mut values = Vec::with_capacity(messages.len());
    let mut sizes = Vec::with_capacity(messages.len());
    for message in messages {
        let value = serde_json::to_value(message).map_err(encode_err)?;
        sizes.push(serde_json::to_vec(&value).map_err(encode_err)?.len() + 1);
        values.push(value);
    }
    if sizes.iter().sum::<usize>() <= MAX_THREAD_MESSAGES_BYTES {
        return Ok((values, 0));
    }
    let mut remaining = MAX_THREAD_MESSAGES_BYTES;
    let mut kept_from = values.len();
    for idx in (0..values.len()).rev() {
        if sizes[idx] <= remaining {
            remaining -= sizes[idx];
            kept_from = idx;
            continue;
        }
        let content = values[idx]["content"].as_str().unwrap_or("").to_owned();
        let meta = sizes[idx].saturating_sub(escaped_len(&content)) + TRUNCATION_MARKER_BYTES;
        if meta > remaining {
            break;
        }
        let cut = prefix_within_escaped(&content, remaining - meta);
        let used = meta + escaped_len(cut);
        values[idx]["content"] = json!(cut);
        values[idx]["content_truncated"] = json!(true);
        values[idx]["content_total_bytes"] = json!(content.len());
        remaining = remaining.saturating_sub(used);
        kept_from = idx;
    }
    let omitted = kept_from;
    Ok((values.split_off(kept_from), omitted))
}

/// One page of a message body for a client that got `content_truncated`.
fn message_page(content: &str, offset: usize) -> Result<Value, IpcError> {
    if offset > content.len() || !content.is_char_boundary(offset) {
        return Err(ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"));
    }
    let rest = &content[offset..];
    let take = utf8_floor(rest, crate::daemon::ipc::MAX_PREVIEW_BODY_CHUNK_BYTES);
    let end = offset + take;
    Ok(json!({
        "chunk": &rest[..take],
        "offset": offset,
        "next_offset": (end < content.len()).then_some(end),
        "total_bytes": content.len(),
    }))
}

fn handle_get_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        thread_id: Uuid,
        /// Page mode: return one message's body from `offset` instead of
        /// the thread (for a message marked `content_truncated`).
        #[serde(default)]
        message_id: Option<Uuid>,
        #[serde(default)]
        offset: Option<usize>,
        /// Older-history mode: only messages with `seq < before_seq`, for a
        /// client that got `messages_omitted` and walks back from the oldest
        /// message it holds.
        #[serde(default)]
        before_seq: Option<i64>,
    }
    let p: Params = parse_params(params)?;
    if (p.offset.is_some() && p.message_id.is_none())
        || (p.message_id.is_some() && p.before_seq.is_some())
    {
        return Err(ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"));
    }
    let (thread, messages) = match shared.chat.ephemeral.get_thread(p.thread_id) {
        Some(found) => found,
        None => {
            let store = shared.chat.persistent_store().map_err(map_store_error)?;
            let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
            store
                .get_thread(p.thread_id, &tier_fn)
                .map_err(map_store_error)?
                .ok_or_else(|| ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND))?
        }
    };
    if let Some(message_id) = p.message_id {
        let message = messages
            .iter()
            .find(|m| m.id == message_id)
            .ok_or_else(|| map_store_error(ChatStoreError::MessageNotFound))?;
        let mut page = message_page(&message.content, p.offset.unwrap_or(0))?;
        page["thread_id"] = json!(p.thread_id);
        page["message_id"] = json!(message_id);
        return Ok(page);
    }
    let messages: Vec<ChatMessage> = match p.before_seq {
        Some(before) => messages.into_iter().filter(|m| m.seq < before).collect(),
        None => messages,
    };
    let (bounded, omitted) = if socket_framed() {
        bound_thread_messages(&messages)?
    } else {
        let all = messages
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ipc_err(ERR_UNAVAILABLE, ERR_CHAT_STORAGE_UNAVAILABLE))?;
        (all, 0)
    };
    let mut out = json!({
        "thread": thread,
        "messages": bounded,
    });
    if omitted > 0 {
        out["messages_omitted"] = json!(omitted);
    }
    Ok(out)
}

/// Whether one send's inline bytes fit [`MAX_INLINE_REQUEST_BYTES`].
fn inline_request_fits(content: &str, attachments: &[ChatAttachmentInput]) -> bool {
    let mut total = escaped_len(content);
    for attachment in attachments {
        if let Some(text) = attachment.content_text.as_deref() {
            total = total.saturating_add(escaped_len(text));
        }
    }
    total <= MAX_INLINE_REQUEST_BYTES
}

async fn resolve_chat_model(
    shared: &DaemonShared,
    requested: Option<&str>,
) -> Result<(String, String), IpcError> {
    let catalogue = load_catalogue(shared, false)
        .await
        .filter(|m| !m.is_empty())
        .ok_or_else(|| ipc_err(ERR_UNAVAILABLE, ERR_CHAT_MODEL_UNAVAILABLE))?;
    let selected = models::select_for_chat(requested, &catalogue)
        .map_err(|_| ipc_err(ERR_UNAVAILABLE, ERR_CHAT_MODEL_UNAVAILABLE))?;
    Ok((
        selected.id.clone(),
        model_tier_str(selected.tier).to_string(),
    ))
}

async fn handle_create_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        #[serde(default)]
        model_id: Option<String>,
        #[serde(default)]
        temporary: bool,
        #[serde(default)]
        collect_trace: bool,
    }
    let p: Params = parse_params(params)?;
    if p.temporary && p.collect_trace {
        return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_TEMPORARY_CANNOT_COLLECT));
    }

    let (model_id, tier) = resolve_chat_model(shared, p.model_id.as_deref()).await?;

    let thread = if p.temporary {
        shared
            .chat
            .ephemeral
            .create_thread(&model_id, &tier, &|id| {
                shared.chat.streams.is_thread_active(id)
            })
            .ok_or_else(|| ipc_err(ERR_BUSY, ERR_CHAT_STREAM_ALREADY_ACTIVE))?
    } else {
        let store = shared.chat.persistent_store().map_err(map_store_error)?;
        store
            .create_thread(&model_id, &tier, p.collect_trace)
            .map_err(map_store_error)?
    };

    publish_threads_changed(shared, thread.id, "created");
    Ok(json!({ "thread": thread }))
}

async fn handle_update_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        thread_id: Uuid,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        model_id: Option<String>,
        #[serde(default)]
        pinned: Option<bool>,
        #[serde(default)]
        collect_trace: Option<bool>,
    }
    let p: Params = parse_params(params)?;

    let validated_model = match p.model_id.as_deref() {
        Some(req_id) => Some(resolve_chat_model(shared, Some(req_id)).await?),
        None => None,
    };

    if shared.chat.ephemeral.contains_thread(p.thread_id) {
        let updated = shared
            .chat
            .ephemeral
            .update_thread(
                p.thread_id,
                p.title.as_deref(),
                validated_model.as_ref().map(|(id, _)| id.as_str()),
                validated_model.as_ref().map(|(_, tier)| tier.as_str()),
                p.pinned,
                p.collect_trace,
            )
            .map_err(map_store_error)?
            .ok_or_else(|| ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND))?;
        publish_threads_changed(shared, updated.id, "updated");
        return Ok(json!({ "thread": updated }));
    }

    let store = shared.chat.persistent_store().map_err(map_store_error)?;
    let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
    // Held across the read, the update, and any stage/unstage so a turn's
    // post-stream staging can never interleave with collection turning off.
    let held = shared.chat.trace_export_lock.lock().await;
    let previous = store
        .get_thread_summary(p.thread_id, &tier_fn)
        .map_err(map_store_error)?
        .ok_or_else(|| ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND))?;

    let updated = store
        .update_thread(
            p.thread_id,
            p.title.as_deref(),
            validated_model.as_ref().map(|(id, _)| id.as_str()),
            p.pinned,
            p.collect_trace,
            &tier_fn,
        )
        .map_err(map_store_error)?
        .ok_or_else(|| ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND))?;

    if p.collect_trace == Some(true) && !previous.collect_trace {
        stage_thread_locked(shared, store, p.thread_id).await;
    } else if p.collect_trace == Some(false) && previous.collect_trace {
        unstage_thread_locked(shared, store, p.thread_id)?;
    }
    drop(held);

    publish_threads_changed(shared, updated.id, "updated");
    Ok(json!({ "thread": updated }))
}

/// Stage `thread_id`'s completed turns iff the thread still exists, is
/// persistent, and still collects. Takes `trace_export_lock`, so the
/// re-check, the file write and the export record are atomic with respect to
/// thread deletion and `collect_trace` turning off. A no-op when chat storage
/// was never opened.
pub(crate) async fn stage_thread_if_collecting(shared: &DaemonShared, thread_id: Uuid) {
    let _held = shared.chat.trace_export_lock.lock().await;
    let Some(store) = shared.chat.opened_store() else {
        return;
    };
    stage_thread_locked(shared, store, thread_id).await;
}

/// [`stage_thread_if_collecting`] for a caller already holding
/// `trace_export_lock`.
async fn stage_thread_locked(shared: &DaemonShared, store: &ChatStore, thread_id: Uuid) {
    let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
    let Ok(Some((thread, msgs))) = store.get_thread_with_attachment_contents(thread_id, &tier_fn)
    else {
        return;
    };
    if !thread.collect_trace || thread.temporary {
        return;
    }
    if let Ok(Some(record)) = trace_export::stage_and_notify(shared, &thread, &msgs).await {
        let _ = store.upsert_trace_export(&record);
    }
}

/// Drop the export record and unlink the staged transcript (superseding a
/// still-pending queue entry). Caller holds `trace_export_lock`.
fn unstage_thread_locked(
    shared: &DaemonShared,
    store: &ChatStore,
    thread_id: Uuid,
) -> Result<(), IpcError> {
    let staged_name = store
        .delete_trace_export(thread_id)
        .map_err(map_store_error)?;
    trace_export::unstage_and_supersede(shared, thread_id, staged_name.as_deref())
        .map_err(map_store_error)
}

/// Stop Gateway Chat's loopback proxy once NEAR AI sign-in is gone.
///
/// The chat route is an unauthenticated loopback listener holding the NEAR
/// AI key (IronWire's data plane has no inbound bearer at the pinned
/// revision), so it must not outlive the sign-in. Called beside
/// `managed::close_routes_without_sign_in` from
/// `DaemonShared::reconcile_private_inference`, which `disconnect` runs.
/// Streams are cancelled first: the proxy's shutdown drains accepted streams
/// with no timeout.
pub(crate) async fn close_route_without_sign_in(shared: &DaemonShared) {
    let signed_in = shared
        .settings
        .lock()
        .is_ok_and(|s| s.near_ai_inference.is_some());
    if signed_in || !shared.chat.route.is_running() {
        return;
    }
    shared.chat.streams.cancel_all();
    shared.chat.route.shutdown().await;
}

/// JSON-escaped length of `text` as it travels inside a request line.
fn escaped_len(text: &str) -> usize {
    serde_json::to_string(text).map_or(usize::MAX, |escaped| escaped.len())
}

/// Releases a reserved stream slot unless the stream task took it over.
struct StreamSlot<'a> {
    shared: &'a DaemonShared,
    stream_id: Uuid,
    armed: bool,
}

impl StreamSlot<'_> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for StreamSlot<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.shared.chat.streams.unregister(self.stream_id);
        }
    }
}

async fn handle_send_message(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    if shared.dev_dry_run {
        return Err(ipc_err(ERR_UNAVAILABLE, ERR_DEV_DRY_RUN));
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        #[serde(default)]
        thread_id: Option<Uuid>,
        #[serde(default)]
        model_id: Option<String>,
        #[serde(default)]
        temporary: Option<bool>,
        #[serde(default)]
        collect_trace: Option<bool>,
        #[serde(default)]
        content: String,
        #[serde(default)]
        attachments: Vec<ChatAttachmentInput>,
        #[serde(default)]
        regenerate_message_id: Option<Uuid>,
    }
    let p: Params = parse_params(params)?;

    if p.content.len() > MAX_CONTENT_BYTES {
        return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_ATTACHMENT_TOO_LARGE));
    }
    if socket_framed() && !inline_request_fits(&p.content, &p.attachments) {
        return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_ATTACHMENT_TOO_LARGE));
    }
    if p.regenerate_message_id.is_none() && p.content.trim().is_empty() && p.attachments.is_empty()
    {
        return Err(ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"));
    }
    if p.regenerate_message_id.is_some() && !p.attachments.is_empty() {
        return Err(ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"));
    }

    let validated_attachments =
        store::validate_attachments(&p.attachments).map_err(map_store_error)?;

    // Preflight 1: absorb any recent credential ceremony and confirm sign-in.
    shared.absorb_near_ai_credential_change().await;
    let api_key = read_near_ai_key(shared)?;

    // Preflight 2: fresh balance check (never falsely blocks on uncapped/unavailable).
    check_chat_balance(shared).await?;

    // Resolve or validate existing thread + temporary/collect_trace invariants.
    let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
    let existing_thread = match p.thread_id {
        Some(tid) => {
            if let Some(t) = shared.chat.ephemeral.get_thread_summary(tid) {
                Some(t)
            } else {
                let store = shared.chat.persistent_store().map_err(map_store_error)?;
                let found = store
                    .get_thread_summary(tid, &tier_fn)
                    .map_err(map_store_error)?;
                if found.is_none() {
                    return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND));
                }
                found
            }
        }
        None => {
            if p.regenerate_message_id.is_some() {
                return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND));
            }
            None
        }
    };

    if let Some(ref existing) = existing_thread {
        if let Some(req_temp) = p.temporary {
            if req_temp != existing.temporary {
                return Err(ipc_err(ERR_BAD_PARAMS, "chat-params-invalid"));
            }
        }
        if existing.temporary && p.collect_trace == Some(true) {
            return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_TEMPORARY_CANNOT_COLLECT));
        }
    } else if p.temporary.unwrap_or(false) && p.collect_trace.unwrap_or(false) {
        return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_TEMPORARY_CANNOT_COLLECT));
    }

    let requested_model = p
        .model_id
        .as_deref()
        .or_else(|| existing_thread.as_ref().map(|t| t.model_id.as_str()));
    let (model_id, tier) = resolve_chat_model(shared, requested_model).await?;

    // Ensure embedded IronWire ChatRoute is running and pinned to NEAR AI.
    let active_route = shared
        .chat
        .route
        .ensure_ready(shared, &api_key, !shared.chat.streams.is_idle())
        .await
        .map_err(|err| match err {
            route::ChatRouteError::SignInRequired => {
                ipc_err(ERR_NOT_AUTHORIZED, ERR_CHAT_SIGN_IN_REQUIRED)
            }
            route::ChatRouteError::StorageUnavailable => {
                ipc_err(ERR_UNAVAILABLE, ERR_CHAT_STORAGE_UNAVAILABLE)
            }
            route::ChatRouteError::StartFailed => {
                ipc_err(ERR_UNAVAILABLE, ERR_CHAT_UPSTREAM_FAILED)
            }
            route::ChatRouteError::Busy => ipc_err(ERR_BUSY, ERR_CHAT_STREAM_ALREADY_ACTIVE),
        })?;

    // Reserve the thread's single stream slot BEFORE any mutation, so a
    // refused second send never flips `collect_trace` or unstages a
    // transcript. The guard releases it on every early return below.
    let stream_id = Uuid::new_v4();
    let busy = || ipc_err(ERR_BUSY, ERR_CHAT_STREAM_ALREADY_ACTIVE);
    let created_new = existing_thread.is_none();
    let (thread_id, temporary, cancel_rx, slot) = match existing_thread {
        Some(existing) => {
            let cancel_rx = shared
                .chat
                .streams
                .try_register(existing.id, stream_id)
                .map_err(|_| busy())?;
            let slot = StreamSlot {
                shared,
                stream_id,
                armed: true,
            };
            if let Some(req_collect) = p.collect_trace {
                if !existing.temporary && req_collect != existing.collect_trace {
                    let store = shared.chat.persistent_store().map_err(map_store_error)?;
                    let held = shared.chat.trace_export_lock.lock().await;
                    let _ = store
                        .update_thread(existing.id, None, None, None, Some(req_collect), &tier_fn)
                        .map_err(map_store_error)?;
                    if !req_collect {
                        unstage_thread_locked(shared, store, existing.id)?;
                    }
                    drop(held);
                }
            }
            (existing.id, existing.temporary, cancel_rx, slot)
        }
        None => {
            let temp = p.temporary.unwrap_or(false);
            let collect = p.collect_trace.unwrap_or(false);
            let summary = if temp {
                shared
                    .chat
                    .ephemeral
                    .create_thread(&model_id, &tier, &|id| {
                        shared.chat.streams.is_thread_active(id)
                    })
                    .ok_or_else(busy)?
            } else {
                let store = shared.chat.persistent_store().map_err(map_store_error)?;
                store
                    .create_thread(&model_id, &tier, collect)
                    .map_err(map_store_error)?
            };
            let cancel_rx = shared
                .chat
                .streams
                .try_register(summary.id, stream_id)
                .map_err(|_| busy())?;
            let slot = StreamSlot {
                shared,
                stream_id,
                armed: true,
            };
            (summary.id, temp, cancel_rx, slot)
        }
    };

    let turn_res = if let Some(regen_id) = p.regenerate_message_id {
        if temporary {
            shared
                .chat
                .ephemeral
                .prepare_regenerate(thread_id, regen_id, &model_id, &tier)
        } else {
            shared
                .chat
                .persistent_store()
                .and_then(|s| s.prepare_regenerate(thread_id, regen_id, &model_id, &tier))
        }
    } else if temporary {
        shared.chat.ephemeral.append_turn(
            thread_id,
            &p.content,
            &validated_attachments,
            &model_id,
            &tier,
        )
    } else {
        shared.chat.persistent_store().and_then(|s| {
            s.append_turn(
                thread_id,
                &p.content,
                &validated_attachments,
                &model_id,
                &tier,
            )
        })
    };

    let (user_message_id, assistant_message_id) = turn_res.map_err(map_store_error)?;

    let history_res = if temporary {
        shared
            .chat
            .ephemeral
            .get_thread_with_attachment_contents(thread_id)
            .map(|(_, msgs)| msgs)
            .ok_or(ChatStoreError::ThreadNotFound)
    } else {
        shared
            .chat
            .persistent_store()
            .and_then(|s| s.get_thread_with_attachment_contents(thread_id, &tier_fn))
            .and_then(|opt| {
                opt.map(|(_, msgs)| msgs)
                    .ok_or(ChatStoreError::ThreadNotFound)
            })
    };

    let history = history_res.map_err(map_store_error)?;

    let openai_messages = stream::build_openai_messages(&history, assistant_message_id);
    let job = stream::StreamJob {
        stream_id,
        thread_id,
        assistant_message_id,
        temporary,
        model_id: model_id.clone(),
        tier: tier.clone(),
        route: active_route,
        messages: openai_messages,
        cancel_rx,
    };

    if shared
        .spawn_detached(move |owned| stream::run_stream(owned, job))
        .is_none()
    {
        drop(slot);
        if temporary {
            shared.chat.ephemeral.finalize_assistant_message(
                thread_id,
                assistant_message_id,
                "",
                ChatMessageStatus::Error,
                Some(ERR_CHAT_UPSTREAM_FAILED),
            );
        } else if let Ok(store) = shared.chat.persistent_store() {
            let _ = store.finalize_assistant_message(
                thread_id,
                assistant_message_id,
                "",
                ChatMessageStatus::Error,
                Some(ERR_CHAT_UPSTREAM_FAILED),
            );
        }
        return Err(ipc_err(ERR_UNAVAILABLE, ERR_CHAT_UPSTREAM_FAILED));
    }

    // The stream task owns the slot now (its `StreamGuard` unregisters).
    slot.disarm();

    publish_threads_changed(
        shared,
        thread_id,
        if created_new { "created" } else { "updated" },
    );

    Ok(json!({
        "thread_id": thread_id,
        "user_message_id": user_message_id,
        "assistant_message_id": assistant_message_id,
        "stream_id": stream_id,
        "model_id": model_id,
        "tier": tier,
    }))
}

fn handle_cancel_stream(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        stream_id: Uuid,
    }
    let p: Params = parse_params(params)?;
    let cancelled = shared.chat.streams.cancel_stream(p.stream_id);
    Ok(json!({ "cancelled": cancelled }))
}

async fn handle_delete_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        thread_id: Uuid,
    }
    let p: Params = parse_params(params)?;
    let _ = shared.chat.streams.cancel_thread(p.thread_id);

    if shared.chat.ephemeral.delete_thread(p.thread_id) {
        publish_threads_changed(shared, p.thread_id, "deleted");
        return Ok(json!({ "deleted": true }));
    }

    let store = shared.chat.persistent_store().map_err(map_store_error)?;
    // Held across the delete and the unstage so a concurrent post-stream
    // staging either finished before (and is unstaged here) or re-checks
    // after and finds no thread.
    let held = shared.chat.trace_export_lock.lock().await;
    let deleted_staged = store.delete_thread(p.thread_id).map_err(map_store_error)?;
    if let Some(staged_filename) = deleted_staged {
        trace_export::unstage_and_supersede(shared, p.thread_id, staged_filename.as_deref())
            .map_err(map_store_error)?;
        drop(held);
        publish_threads_changed(shared, p.thread_id, "deleted");
        Ok(json!({ "deleted": true }))
    } else {
        Ok(json!({ "deleted": false }))
    }
}

fn handle_get_receipt(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        message_id: Uuid,
    }
    let p: Params = parse_params(params)?;
    if let Some(receipt) = shared.chat.ephemeral.get_receipt(p.message_id) {
        return Ok(json!({
            "found": true,
            "receipt": receipt,
        }));
    }
    let store = shared.chat.persistent_store().map_err(map_store_error)?;
    let receipt = store.get_receipt(p.message_id).map_err(map_store_error)?;
    Ok(json!({
        "found": receipt.is_some(),
        "receipt": receipt,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared() -> (tempfile::TempDir, DaemonShared) {
        let (dir, store) = crate::config::tests_support::temp_store();
        (dir, DaemonShared::load(store).unwrap())
    }

    /// The frame bound applies to a socket request only: the in-process
    /// client has no frame and must get the whole thread, never a cut copy.
    #[tokio::test]
    async fn thread_bound_applies_on_the_socket_and_not_in_process() {
        let (_dir, s) = shared();
        let db = s.chat.persistent_store().unwrap();
        let t = db.create_thread("m", "near_ai", false).unwrap();
        let big = "x".repeat(300 * 1024);
        for _ in 0..4 {
            let (_u, a) = db.append_turn(t.id, "q", &[], "m", "near_ai").unwrap();
            db.finalize_assistant_message(t.id, a, &big, ChatMessageStatus::Complete, None)
                .unwrap();
        }
        let params = json!({ "thread_id": t.id });
        let whole = handle_get_thread(&s, params.clone()).unwrap();
        assert!(whole.get("messages_omitted").is_none());
        assert!(
            whole["messages"]
                .as_array()
                .unwrap()
                .iter()
                .all(|m| m.get("content_truncated").is_none())
        );
        let framed = SOCKET_FRAMED
            .scope(true, async { handle_get_thread(&s, params) })
            .await
            .unwrap();
        assert!(
            framed.get("messages_omitted").is_some()
                || framed["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["content_truncated"] == true)
        );
    }

    /// With `chat_main_experience` off (the registry default) every chat
    /// method refuses with a fixed label and `chat.sqlite` is never created.
    #[tokio::test]
    async fn chat_methods_refuse_and_touch_no_disk_while_the_flag_is_off() {
        let (_dir, s) = shared();
        assert!(!chat_enabled(&s));
        for method in CHAT_METHODS {
            let err = handle_async(&s, method, json!({})).await.unwrap_err();
            assert_eq!(err.message, ERR_CHAT_FEATURE_DISABLED, "{method}");
        }
        assert!(
            !s.store
                .dir()
                .join(crate::config::DAEMON_CHAT_DB_FILE)
                .exists()
        );
        assert!(s.chat.opened_store().is_none());
    }

    /// Staging re-checks, under the lock delete and collect-off take, that
    /// the thread still exists and still collects.
    #[tokio::test]
    async fn staging_skips_a_thread_deleted_or_no_longer_collecting() {
        let (_dir, s) = shared();
        let tier = |_: &str| "near_ai".to_string();
        let db = s.chat.persistent_store().unwrap();
        let t = db.create_thread("m", "near_ai", true).unwrap();
        let (_u, a) = db.append_turn(t.id, "hello", &[], "m", "near_ai").unwrap();
        db.finalize_assistant_message(t.id, a, "reply", ChatMessageStatus::Complete, None)
            .unwrap();
        let staged = trace_export::staged_path_for(&s.store, t.id);

        // Positive control: collecting and present stages a transcript.
        stage_thread_if_collecting(&s, t.id).await;
        assert!(staged.exists());
        std::fs::remove_file(&staged).unwrap();

        db.update_thread(t.id, None, None, None, Some(false), &tier)
            .unwrap();
        stage_thread_if_collecting(&s, t.id).await;
        assert!(!staged.exists(), "staged after collect_trace turned off");

        db.update_thread(t.id, None, None, None, Some(true), &tier)
            .unwrap();
        db.delete_thread(t.id).unwrap();
        stage_thread_if_collecting(&s, t.id).await;
        assert!(!staged.exists(), "staged after the thread was deleted");
    }

    fn message(seq: i64, content: String) -> ChatMessage {
        ChatMessage {
            id: Uuid::new_v4(),
            seq,
            role: "assistant".to_string(),
            content,
            model_id: None,
            tier: None,
            status: ChatMessageStatus::Complete,
            error_label: None,
            created_at: "2026-12-06T00:00:00Z".to_string(),
            attachments: Vec::new(),
            receipt_summary: None,
        }
    }

    /// `chat_get_thread` stays inside one socket frame: a small thread is
    /// unchanged; an oversized one keeps the newest messages, marks the cut
    /// one, and the cut body pages back exactly. Control bytes (6x escape)
    /// are measured, not assumed away.
    #[test]
    fn thread_answer_is_bounded_and_cut_bodies_page_back_exactly() {
        let small = vec![
            message(1, "hi".to_string()),
            message(2, "there".to_string()),
        ];
        let (values, omitted) = bound_thread_messages(&small).unwrap();
        assert_eq!(omitted, 0);
        assert_eq!(
            values,
            vec![
                serde_json::to_value(&small[0]).unwrap(),
                serde_json::to_value(&small[1]).unwrap(),
            ]
        );

        let body = format!("{}{}", "\u{1}".repeat(200 * 1024), "é".repeat(100 * 1024));
        let big: Vec<ChatMessage> = (1..=4).map(|seq| message(seq, body.clone())).collect();
        let (values, omitted) = bound_thread_messages(&big).unwrap();
        let encoded = serde_json::to_vec(&values).unwrap();
        assert!(encoded.len() <= MAX_THREAD_MESSAGES_BYTES + values.len());
        assert_eq!(omitted + values.len(), big.len());
        let newest = values.last().unwrap();
        assert_eq!(newest["seq"], 4);
        let cut = values
            .iter()
            .find(|v| v["content_truncated"] == true)
            .expect("an oversized thread marks the cut message");
        assert_eq!(cut["content_total_bytes"], body.len());

        // Walking back with `before_seq` (the filter the handler applies)
        // reaches every message: none is left unreachable behind the count.
        let mut seen = values.len();
        let mut oldest = values[0]["seq"].as_i64().unwrap();
        let mut remaining_omitted = omitted;
        while remaining_omitted > 0 {
            let older: Vec<ChatMessage> = big.iter().filter(|m| m.seq < oldest).cloned().collect();
            let (page, still_omitted) = bound_thread_messages(&older).unwrap();
            assert!(!page.is_empty(), "walking back makes progress");
            seen += page.len();
            oldest = page[0]["seq"].as_i64().unwrap();
            remaining_omitted = still_omitted;
        }
        assert_eq!(seen, big.len());

        let mut rebuilt = String::new();
        let mut offset = Some(0_usize);
        while let Some(at) = offset {
            let page = message_page(&body, at).unwrap();
            rebuilt.push_str(page["chunk"].as_str().unwrap());
            offset = page["next_offset"].as_u64().map(|n| n as usize);
        }
        assert_eq!(rebuilt, body);
        assert!(message_page(&body, body.len() + 1).is_err());
    }
}
