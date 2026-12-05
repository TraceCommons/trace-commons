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

/// Daemon-owned coordinator for Gateway Chat state, routing, and streaming.
pub struct ChatService {
    persistent: Result<ChatStore, ChatStoreError>,
    pub(crate) ephemeral: EphemeralStore,
    route: ChatRoute,
    ledger: Arc<ChatLedger>,
    pub(crate) streams: stream::ActiveStreams,
}

impl std::fmt::Debug for ChatService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatService").finish_non_exhaustive()
    }
}

impl ChatService {
    /// Open `chat.sqlite` (fail-soft so a corrupt chat DB never blocks daemon
    /// startup; chat persistence methods refuse with `chat-storage-unavailable`)
    /// and prepare the idle `ChatRoute` + `ChatLedger`.
    #[must_use]
    pub fn open(store: &ConfigStore) -> Self {
        let persistent = ChatStore::open(store);
        if let Ok(ref db) = persistent {
            let _ = db.mark_orphaned_streaming_cancelled();
        }
        let ledger = Arc::new(ChatLedger::new(store));
        let route = ChatRoute::new(store, Arc::clone(&ledger));
        Self {
            persistent,
            ephemeral: EphemeralStore::new(),
            route,
            ledger,
            streams: stream::ActiveStreams::new(),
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
        self.persistent.as_ref().map_err(|err| *err)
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

/// Dispatch all 9 canonical `chat_*` IPC methods (§2.3).
pub async fn handle_async(
    shared: &DaemonShared,
    method: &str,
    params: Value,
) -> Result<Value, IpcError> {
    match method {
        "chat_list_models" => handle_list_models(shared, params).await,
        "chat_list_threads" => handle_list_threads(shared, params),
        "chat_get_thread" => handle_get_thread(shared, params),
        "chat_create_thread" => handle_create_thread(shared, params).await,
        "chat_update_thread" => handle_update_thread(shared, params).await,
        "chat_send_message" => handle_send_message(shared, params).await,
        "chat_cancel_stream" => handle_cancel_stream(shared, params),
        "chat_delete_thread" => handle_delete_thread(shared, params),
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

fn handle_get_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Params {
        thread_id: Uuid,
    }
    let p: Params = parse_params(params)?;
    if let Some((thread, messages)) = shared.chat.ephemeral.get_thread(p.thread_id) {
        return Ok(json!({
            "thread": thread,
            "messages": messages,
        }));
    }
    let store = shared.chat.persistent_store().map_err(map_store_error)?;
    let tier_fn = |model_id: &str| shared.chat.tier_label_for_model(shared, model_id);
    let Some((thread, messages)) = store
        .get_thread(p.thread_id, &tier_fn)
        .map_err(map_store_error)?
    else {
        return Err(ipc_err(ERR_BAD_PARAMS, ERR_CHAT_THREAD_NOT_FOUND));
    };
    Ok(json!({
        "thread": thread,
        "messages": messages,
    }))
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
        shared.chat.ephemeral.create_thread(&model_id, &tier)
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
        let fetched = store
            .get_thread_with_attachment_contents(p.thread_id, &tier_fn)
            .ok()
            .flatten();
        if let Some((thread, msgs)) = fetched {
            if let Ok(Some(record)) = trace_export::stage_and_notify(shared, &thread, &msgs).await {
                let _ = store.upsert_trace_export(&record);
            }
        }
    } else if p.collect_trace == Some(false) && previous.collect_trace {
        let staged_name = store
            .delete_trace_export(p.thread_id)
            .map_err(map_store_error)?;
        trace_export::unstage_and_supersede(shared, p.thread_id, staged_name.as_deref())
            .map_err(map_store_error)?;
    }

    publish_threads_changed(shared, updated.id, "updated");
    Ok(json!({ "thread": updated }))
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
        .ensure_ready(shared, &api_key)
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
        })?;

    let created_new = existing_thread.is_none();
    let (thread_id, temporary, collect_trace) = match existing_thread {
        Some(existing) => {
            let mut next_collect = existing.collect_trace;
            if let Some(req_collect) = p.collect_trace {
                if !existing.temporary && req_collect != existing.collect_trace {
                    let store = shared.chat.persistent_store().map_err(map_store_error)?;
                    let _ = store
                        .update_thread(existing.id, None, None, None, Some(req_collect), &tier_fn)
                        .map_err(map_store_error)?;
                    if !req_collect {
                        let staged_name = store
                            .delete_trace_export(existing.id)
                            .map_err(map_store_error)?;
                        trace_export::unstage_and_supersede(
                            shared,
                            existing.id,
                            staged_name.as_deref(),
                        )
                        .map_err(map_store_error)?;
                    }
                    next_collect = req_collect;
                }
            }
            (existing.id, existing.temporary, next_collect)
        }
        None => {
            let temp = p.temporary.unwrap_or(false);
            let collect = p.collect_trace.unwrap_or(false);
            let summary = if temp {
                shared.chat.ephemeral.create_thread(&model_id, &tier)
            } else {
                let store = shared.chat.persistent_store().map_err(map_store_error)?;
                store
                    .create_thread(&model_id, &tier, collect)
                    .map_err(map_store_error)?
            };
            (summary.id, temp, collect)
        }
    };

    // Reserve single active stream slot on this thread before persisting turn.
    let stream_id = Uuid::new_v4();
    let cancel_rx = shared
        .chat
        .streams
        .try_register(thread_id, stream_id)
        .map_err(|_| ipc_err(ERR_BUSY, ERR_CHAT_STREAM_ALREADY_ACTIVE))?;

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

    let (user_message_id, assistant_message_id) = match turn_res {
        Ok(pair) => pair,
        Err(err) => {
            shared.chat.streams.unregister(stream_id);
            return Err(map_store_error(err));
        }
    };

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

    let history = match history_res {
        Ok(msgs) => msgs,
        Err(err) => {
            shared.chat.streams.unregister(stream_id);
            return Err(map_store_error(err));
        }
    };

    let openai_messages = stream::build_openai_messages(&history, assistant_message_id);
    let job = stream::StreamJob {
        stream_id,
        thread_id,
        assistant_message_id,
        temporary,
        collect_trace,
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
        shared.chat.streams.unregister(stream_id);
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

fn handle_delete_thread(shared: &DaemonShared, params: Value) -> Result<Value, IpcError> {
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
    let deleted_staged = store.delete_thread(p.thread_id).map_err(map_store_error)?;
    if let Some(staged_filename) = deleted_staged {
        trace_export::unstage_and_supersede(shared, p.thread_id, staged_filename.as_deref())
            .map_err(map_store_error)?;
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
