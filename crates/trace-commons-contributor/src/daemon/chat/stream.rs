//! OpenAI Chat Completions SSE streaming, delta coalescing, cancellation, and
//! post-turn attestation receipt binding for Near AI Gateway Chat.
//!
//! Privacy invariants (§4.1, §4.2):
//! - Never logs prompt/response text, attachment content, or raw `reqwest` /
//!   `rusqlite` / `serde_json` errors. Only hashed IDs, fixed error labels,
//!   HTTP status codes, latency, token counts, and `ProofStatus` labels are logged.
//! - Streams emit exclusively on the isolated `DaemonShared::chat_events` bus
//!   (never on `DaemonShared::events`).
//! - `quote_sha256` and `mrtd` are attached to `ChatReceipt` and
//!   `chat_receipt_updated` STRICTLY when `proof == ProofStatus::Verified`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use uuid::Uuid;

use super::route::{ActiveChatRoute, ChatLedger, read_ledger_receipt_details};
use super::store::{
    ChatMessageStatus, ChatMessageWithAttachments, ChatReceipt, ERR_CHAT_BALANCE_TOO_LOW,
    ERR_CHAT_SIGN_IN_REQUIRED, ERR_CHAT_UPSTREAM_FAILED, ERR_CHAT_UPSTREAM_RATE_LIMITED,
    ERR_CHAT_UPSTREAM_TIMEOUT, format_user_content_with_attachments,
};
use super::trace_export;
use super::{
    EVENT_CHAT_RECEIPT_UPDATED, EVENT_CHAT_STREAM_DELTA, EVENT_CHAT_STREAM_DONE,
    EVENT_CHAT_STREAM_ERROR,
};
use crate::daemon::inference_map::{PROOF_UNRECORDED, model_label};
use crate::daemon::ipc::{
    DaemonShared, EVENT_INFERENCE_CALL_ADDED, EVENT_STATUS_CHANGED, EVENT_USAGE_CHANGED, Event,
};
use crate::routing::proof_attestor::VerifiedModelEvidence;
use crate::routing::{ProofStatus, RoutedExchange};
use crate::source::SOURCE_GATEWAY_CHAT;

/// Coalesce SSE deltas at least every 30 ms.
pub const DELTA_COALESCE_INTERVAL: Duration = Duration::from_millis(30);
/// Or whenever the buffered delta reaches 256 bytes.
pub const DELTA_COALESCE_BYTES: usize = 256;
/// Upper bound per emitted delta frame so JSON escaping stays well under
/// `ipc::MAX_LINE_BYTES` (1 MiB).
const MAX_SINGLE_DELTA_BYTES: usize = 16 * 1024;

const STREAM_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const STREAM_CHUNK_TIMEOUT: Duration = Duration::from_secs(90);
const RECEIPT_SETTLE_TIMEOUT: Duration = Duration::from_secs(6);
const RECEIPT_SETTLE_POLL_INTERVAL: Duration = Duration::from_millis(250);
const MAX_SSE_LINE_BYTES: usize = 512 * 1024;

#[derive(Default)]
struct ActiveStreamState {
    by_thread: HashMap<Uuid, Uuid>,
    by_stream: HashMap<Uuid, (Uuid, watch::Sender<bool>)>,
}

/// Thread-safe registry of active chat streams (at most one per thread).
#[derive(Default)]
pub struct ActiveStreams {
    state: Mutex<ActiveStreamState>,
}

impl std::fmt::Debug for ActiveStreams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveStreams").finish_non_exhaustive()
    }
}

/// Returned by [`ActiveStreams::try_register`] when a thread already has a
/// stream in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamAlreadyActive;

impl std::fmt::Display for StreamAlreadyActive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("chat stream already active for thread")
    }
}

impl std::error::Error for StreamAlreadyActive {}

impl ActiveStreams {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ActiveStreamState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reserve `stream_id` for `thread_id`. Returns `Err(StreamAlreadyActive)`
    /// if `thread_id` already has a stream in flight.
    pub fn try_register(
        &self,
        thread_id: Uuid,
        stream_id: Uuid,
    ) -> Result<watch::Receiver<bool>, StreamAlreadyActive> {
        let mut guard = self.lock();
        if guard.by_thread.contains_key(&thread_id) {
            return Err(StreamAlreadyActive);
        }
        let (tx, rx) = watch::channel(false);
        guard.by_thread.insert(thread_id, stream_id);
        guard.by_stream.insert(stream_id, (thread_id, tx));
        Ok(rx)
    }

    /// Request cancellation of a stream by `stream_id`.
    pub fn cancel_stream(&self, stream_id: Uuid) -> bool {
        let guard = self.lock();
        if let Some((_, tx)) = guard.by_stream.get(&stream_id) {
            tx.send_replace(true);
            true
        } else {
            false
        }
    }

    /// Request cancellation of any active stream belonging to `thread_id`.
    pub fn cancel_thread(&self, thread_id: Uuid) -> bool {
        let guard = self.lock();
        if let Some(stream_id) = guard.by_thread.get(&thread_id).copied() {
            if let Some((_, tx)) = guard.by_stream.get(&stream_id) {
                tx.send_replace(true);
                return true;
            }
        }
        false
    }

    /// Cancel every in-flight stream (used on daemon shutdown).
    pub fn cancel_all(&self) {
        let guard = self.lock();
        for (_, tx) in guard.by_stream.values() {
            tx.send_replace(true);
        }
    }

    /// Remove a finished stream from the active registry.
    pub fn unregister(&self, stream_id: Uuid) {
        let mut guard = self.lock();
        if let Some((thread_id, _)) = guard.by_stream.remove(&stream_id) {
            if guard.by_thread.get(&thread_id) == Some(&stream_id) {
                guard.by_thread.remove(&thread_id);
            }
        }
    }
}

/// Context passed into the spawned streaming task.
pub(crate) struct StreamJob {
    pub stream_id: Uuid,
    pub thread_id: Uuid,
    pub assistant_message_id: Uuid,
    pub temporary: bool,
    pub collect_trace: bool,
    pub model_id: String,
    pub tier: String,
    pub route: ActiveChatRoute,
    pub messages: Vec<Value>,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Build the OpenAI `messages` array from thread history up to the current
/// user turn (excluding the empty `'streaming'` assistant placeholder).
#[must_use]
pub fn build_openai_messages(
    history: &[ChatMessageWithAttachments],
    exclude_message_id: Uuid,
) -> Vec<Value> {
    let mut out = Vec::new();
    for entry in history {
        if entry.message.id == exclude_message_id {
            continue;
        }
        let include = match entry.message.status {
            ChatMessageStatus::Complete => true,
            ChatMessageStatus::Cancelled => !entry.message.content.is_empty(),
            ChatMessageStatus::Streaming | ChatMessageStatus::Error => false,
        };
        if !include {
            continue;
        }
        if entry.message.role == "user" {
            let content = format_user_content_with_attachments(
                &entry.message.content,
                &entry.attachment_contents,
            );
            out.push(json!({ "role": "user", "content": content }));
        } else if entry.message.role == "assistant" {
            out.push(json!({ "role": "assistant", "content": entry.message.content }));
        }
    }
    out
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct SseUsage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SseEvent {
    Done,
    Chunk {
        chat_id: Option<String>,
        delta: Option<String>,
        usage: Option<SseUsage>,
    },
}

/// Incremental line-based SSE parser resilient to arbitrary chunk and UTF-8
/// byte boundaries.
#[derive(Default)]
struct SseDecoder {
    buf: Vec<u8>,
}

impl SseDecoder {
    fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        let mut events = Vec::new();
        for &b in bytes {
            if b == b'\n' {
                let mut line_bytes = std::mem::take(&mut self.buf);
                if line_bytes.last() == Some(&b'\r') {
                    line_bytes.pop();
                }
                if let Ok(line) = std::str::from_utf8(&line_bytes) {
                    if let Some(ev) = parse_sse_line(line) {
                        events.push(ev);
                    }
                }
            } else if self.buf.len() < MAX_SSE_LINE_BYTES {
                self.buf.push(b);
            }
        }
        events
    }

    fn finish(&mut self) -> Vec<SseEvent> {
        if self.buf.is_empty() {
            return Vec::new();
        }
        let mut line_bytes = std::mem::take(&mut self.buf);
        if line_bytes.last() == Some(&b'\r') {
            line_bytes.pop();
        }
        if let Ok(line) = std::str::from_utf8(&line_bytes) {
            if let Some(ev) = parse_sse_line(line) {
                return vec![ev];
            }
        }
        Vec::new()
    }
}

fn parse_sse_line(line: &str) -> Option<SseEvent> {
    let payload = line.strip_prefix("data:")?;
    let payload = payload.strip_prefix(' ').unwrap_or(payload).trim();
    if payload.is_empty() {
        return None;
    }
    if payload == "[DONE]" {
        return Some(SseEvent::Done);
    }
    let val: Value = serde_json::from_str(payload).ok()?;
    let chat_id = val
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let delta = val
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|choice| choice.get("delta"))
        .and_then(|delta| delta.get("content"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let usage = val.get("usage").and_then(|u| {
        if !u.is_object() {
            return None;
        }
        let input_tokens = u.get("prompt_tokens").and_then(Value::as_i64);
        let output_tokens = u.get("completion_tokens").and_then(Value::as_i64);
        if input_tokens.is_some() || output_tokens.is_some() {
            Some(SseUsage {
                input_tokens,
                output_tokens,
            })
        } else {
            None
        }
    });
    if chat_id.is_some() || delta.is_some() || usage.is_some() {
        Some(SseEvent::Chunk {
            chat_id,
            delta,
            usage,
        })
    } else {
        None
    }
}

/// Find the largest byte index `<= max_bytes` that falls on a UTF-8 char
/// boundary of `s`.
#[must_use]
fn utf8_floor_boundary(s: &str, max_bytes: usize) -> usize {
    if max_bytes >= s.len() {
        return s.len();
    }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Split `text` into non-empty chunks each `<= max_bytes` bytes on UTF-8 char
/// boundaries.
#[must_use]
fn split_utf8_chunks(mut text: &str, max_bytes: usize) -> Vec<String> {
    let mut out = Vec::new();
    while !text.is_empty() {
        let mut split_at = utf8_floor_boundary(text, max_bytes);
        if split_at == 0 {
            // Single character wider than max_bytes: advance by one full char.
            split_at = text.chars().next().map_or(text.len(), char::len_utf8);
        }
        out.push(text[..split_at].to_string());
        text = &text[split_at..];
    }
    out
}

fn hash_id(id: Uuid) -> String {
    let digest = format!("{:x}", Sha256::digest(id.as_bytes()));
    digest[..16].to_string()
}

fn publish_chat_event(shared: &DaemonShared, event: &str, data: Value) {
    let _ = shared.chat_events.send(Event {
        event: event.to_string(),
        data,
    });
}

fn priced_micros(row: &RoutedExchange) -> Option<u64> {
    let usd = row.cost_usd?;
    if !usd.is_finite() || usd < 0.0 {
        return None;
    }
    let micros = (usd * 1_000_000.0).round();
    if micros > u64::MAX as f64 {
        return None;
    }
    Some(micros as u64)
}

/// Inputs for constructing a [`ChatReceipt`] from a settled ledger row and
/// optional verified TDX quote evidence.
pub(crate) struct ReceiptBuildInput<'a> {
    pub(crate) message_id: Uuid,
    pub(crate) chat_id: Option<String>,
    pub(crate) model_id: &'a str,
    pub(crate) tier: &'a str,
    pub(crate) row: Option<&'a RoutedExchange>,
    pub(crate) details: Option<&'a super::route::LedgerReceiptDetails>,
    pub(crate) evidence: Option<&'a VerifiedModelEvidence>,
    pub(crate) fallback_usage: Option<(Option<i64>, Option<i64>)>,
}

/// Construct a [`ChatReceipt`] from a settled ledger row and optional verified
/// TDX quote evidence. Enforces the strict invariant that `quote_sha256` and
/// `mrtd` are populated ONLY when `proof == ProofStatus::Verified`.
#[must_use]
pub(crate) fn build_receipt(input: ReceiptBuildInput<'_>) -> ChatReceipt {
    let ReceiptBuildInput {
        message_id,
        chat_id,
        model_id,
        tier,
        row,
        details,
        evidence,
        fallback_usage,
    } = input;
    let proof_status = row.and_then(|r| r.proof);
    let proof_str = proof_status
        .map_or(PROOF_UNRECORDED, ProofStatus::as_str)
        .to_string();
    let is_verified = proof_status == Some(ProofStatus::Verified);

    let (quote_sha256, mrtd, verified_at) = if is_verified {
        match evidence {
            Some(ev) => {
                let ts = DateTime::<Utc>::from_timestamp(ev.verified_at_unix as i64, 0)
                    .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
                (Some(ev.quote_sha256.clone()), Some(ev.mrtd.clone()), ts)
            }
            None => (None, None, None),
        }
    } else {
        (None, None, None)
    };

    let signature_kind =
        details
            .and_then(|d| d.signature_kind.clone())
            .or_else(|| match proof_status {
                Some(ProofStatus::Verified) => Some("provider_tee".to_string()),
                Some(ProofStatus::GatewayOnly) => Some("gateway".to_string()),
                _ => None,
            });
    let signing_algo =
        details
            .and_then(|d| d.signing_algo.clone())
            .or_else(|| match proof_status {
                Some(ProofStatus::Verified | ProofStatus::GatewayOnly) => {
                    Some("ed25519".to_string())
                }
                _ => None,
            });
    let signing_address = details.and_then(|d| d.signing_address.clone());

    let (fallback_in, fallback_out) = fallback_usage.unwrap_or((None, None));
    ChatReceipt {
        message_id,
        chat_id: row.and_then(|r| r.upstream_id.clone()).or(chat_id),
        ledger_row_id: row.and_then(|r| r.id),
        model_id: row
            .and_then(|r| r.served_model.clone())
            .unwrap_or_else(|| model_id.to_string()),
        tier: tier.to_string(),
        proof: proof_str,
        signature_kind,
        signing_algo,
        signing_address,
        quote_sha256,
        mrtd,
        request_sha256: row.and_then(|r| r.request_sha256.clone()),
        response_sha256: row.and_then(|r| r.response_sha256.clone()),
        input_tokens: row.and_then(|r| r.input_tokens).or(fallback_in),
        output_tokens: row.and_then(|r| r.output_tokens).or(fallback_out),
        priced_micros: row.and_then(priced_micros),
        verified_at,
    }
    .sanitized()
}

struct StreamGuard {
    shared: Arc<DaemonShared>,
    stream_id: Uuid,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        self.shared.chat.streams.unregister(self.stream_id);
    }
}

fn map_http_status_to_error(status: reqwest::StatusCode) -> &'static str {
    match status.as_u16() {
        429 => ERR_CHAT_UPSTREAM_RATE_LIMITED,
        401 | 403 => ERR_CHAT_SIGN_IN_REQUIRED,
        402 => ERR_CHAT_BALANCE_TOO_LOW,
        408 | 504 => ERR_CHAT_UPSTREAM_TIMEOUT,
        _ => ERR_CHAT_UPSTREAM_FAILED,
    }
}

fn emit_pending_delta(shared: &DaemonShared, job: &StreamJob, pending: &mut String, seq: &mut u64) {
    if pending.is_empty() {
        return;
    }
    let buffered = std::mem::take(pending);
    for piece in split_utf8_chunks(&buffered, MAX_SINGLE_DELTA_BYTES) {
        *seq += 1;
        publish_chat_event(
            shared,
            EVENT_CHAT_STREAM_DELTA,
            json!({
                "stream_id": job.stream_id,
                "thread_id": job.thread_id,
                "message_id": job.assistant_message_id,
                "seq": *seq,
                "delta": piece,
            }),
        );
    }
}

fn finalize_message(
    shared: &DaemonShared,
    job: &StreamJob,
    content: &str,
    status: ChatMessageStatus,
    error_label: Option<&str>,
) {
    if job.temporary {
        shared.chat.ephemeral.finalize_assistant_message(
            job.thread_id,
            job.assistant_message_id,
            content,
            status,
            error_label,
        );
    } else if let Ok(store) = shared.chat.persistent_store() {
        let _ = store.finalize_assistant_message(
            job.thread_id,
            job.assistant_message_id,
            content,
            status,
            error_label,
        );
    }
}

fn save_receipt_for_job(shared: &DaemonShared, job: &StreamJob, receipt: &ChatReceipt) {
    if job.temporary {
        shared.chat.ephemeral.save_receipt(job.thread_id, receipt);
    } else if let Ok(store) = shared.chat.persistent_store() {
        let _ = store.save_receipt(receipt);
    }
}

fn publish_ledger_notifications(
    shared: &DaemonShared,
    row: Option<&RoutedExchange>,
    published_call_id: &mut Option<i64>,
) {
    if let Some(row) = row {
        if let Some(id) = row.id {
            if *published_call_id != Some(id) {
                *published_call_id = Some(id);
                shared.publish(
                    EVENT_INFERENCE_CALL_ADDED,
                    json!({
                        "id": id,
                        "tool": SOURCE_GATEWAY_CHAT,
                        "model": model_label(
                            row.served_model
                                .as_deref()
                                .or(row.requested_model.as_deref()),
                        ),
                        "proof": row.proof.map_or(PROOF_UNRECORDED, ProofStatus::as_str),
                    }),
                );
            }
        }
    }
    shared.publish(EVENT_USAGE_CHANGED, json!({}));
    shared.publish(EVENT_STATUS_CHANGED, json!({}));
}

/// Execute one OpenAI Chat Completions SSE stream, finalize persistence,
/// optionally stage the opt-in trajectory, bind the post-turn attestation
/// receipt, and notify both chat and Monitor/Menu Bar/Insights event buses.
pub(crate) async fn run_stream(shared: Arc<DaemonShared>, mut job: StreamJob) {
    let guard = StreamGuard {
        shared: Arc::clone(&shared),
        stream_id: job.stream_id,
    };

    let started = Instant::now();
    let thread_hash = hash_id(job.thread_id);
    let msg_hash = hash_id(job.assistant_message_id);

    let client = match reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(STREAM_CONNECT_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            finish_with_error(&shared, &job, "", ERR_CHAT_UPSTREAM_FAILED);
            return;
        }
    };

    let url = format!(
        "http://127.0.0.1:{}/openai/v1/chat/completions",
        job.route.port
    );
    let body = json!({
        "model": job.model_id,
        "messages": job.messages,
        "stream": true,
        "stream_options": { "include_usage": true },
    });

    if *job.cancel_rx.borrow() {
        finish_cancelled(&shared, &job, "");
        return;
    }

    let send_fut = client.post(&url).json(&body).send();
    let response = tokio::select! {
        biased;
        _ = job.cancel_rx.changed() => {
            finish_cancelled(&shared, &job, "");
            return;
        }
        res = tokio::time::timeout(STREAM_CONNECT_TIMEOUT, send_fut) => {
            match res {
                Ok(Ok(resp)) => resp,
                Ok(Err(err)) => {
                    let label = if err.is_timeout() {
                        ERR_CHAT_UPSTREAM_TIMEOUT
                    } else {
                        ERR_CHAT_UPSTREAM_FAILED
                    };
                    tracing::warn!(
                        thread = %thread_hash,
                        message = %msg_hash,
                        reason = label,
                        "chat stream request failed"
                    );
                    finish_with_error(&shared, &job, "", label);
                    return;
                }
                Err(_) => {
                    tracing::warn!(
                        thread = %thread_hash,
                        message = %msg_hash,
                        reason = ERR_CHAT_UPSTREAM_TIMEOUT,
                        "chat stream request timed out"
                    );
                    finish_with_error(&shared, &job, "", ERR_CHAT_UPSTREAM_TIMEOUT);
                    return;
                }
            }
        }
    };

    let status = response.status();
    if !status.is_success() {
        let label = map_http_status_to_error(status);
        tracing::warn!(
            thread = %thread_hash,
            message = %msg_hash,
            http_status = status.as_u16(),
            reason = label,
            "chat upstream returned error status"
        );
        finish_with_error(&shared, &job, "", label);
        return;
    }

    let mut response = response;
    let mut decoder = SseDecoder::default();
    let mut accumulated = String::new();
    let mut pending_delta = String::new();
    let mut flush_deadline: Option<tokio::time::Instant> = None;
    let mut delta_seq: u64 = 0;
    let mut chat_id: Option<String> = None;
    let mut usage = SseUsage::default();
    let mut cancelled = false;
    let mut stream_error: Option<&'static str> = None;
    let mut done_seen = false;

    loop {
        if *job.cancel_rx.borrow() {
            cancelled = true;
            break;
        }

        let sleep_fut = async {
            match flush_deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending::<()>().await,
            }
        };

        tokio::select! {
            biased;
            _ = job.cancel_rx.changed() => {
                if *job.cancel_rx.borrow() {
                    cancelled = true;
                    break;
                }
            }
            _ = sleep_fut => {
                emit_pending_delta(&shared, &job, &mut pending_delta, &mut delta_seq);
                flush_deadline = None;
            }
            chunk_res = tokio::time::timeout(STREAM_CHUNK_TIMEOUT, response.chunk()) => {
                match chunk_res {
                    Ok(Ok(Some(bytes))) => {
                        for event in decoder.push(&bytes) {
                            match event {
                                SseEvent::Done => {
                                    done_seen = true;
                                }
                                SseEvent::Chunk {
                                    chat_id: cid,
                                    delta,
                                    usage: ev_usage,
                                } => {
                                    if chat_id.is_none() && cid.is_some() {
                                        chat_id = cid;
                                    }
                                    if let Some(u) = ev_usage {
                                        if u.input_tokens.is_some() {
                                            usage.input_tokens = u.input_tokens;
                                        }
                                        if u.output_tokens.is_some() {
                                            usage.output_tokens = u.output_tokens;
                                        }
                                    }
                                    if let Some(text) = delta {
                                        accumulated.push_str(&text);
                                        pending_delta.push_str(&text);
                                        if pending_delta.len() >= DELTA_COALESCE_BYTES {
                                            emit_pending_delta(
                                                &shared,
                                                &job,
                                                &mut pending_delta,
                                                &mut delta_seq,
                                            );
                                            flush_deadline = None;
                                        } else if flush_deadline.is_none() {
                                            flush_deadline = Some(
                                                tokio::time::Instant::now() + DELTA_COALESCE_INTERVAL,
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        if done_seen {
                            break;
                        }
                    }
                    Ok(Ok(None)) => {
                        for event in decoder.finish() {
                            if let SseEvent::Chunk {
                                chat_id: cid,
                                delta,
                                usage: ev_usage,
                            } = event
                            {
                                if chat_id.is_none() && cid.is_some() {
                                    chat_id = cid;
                                }
                                if let Some(u) = ev_usage {
                                    if u.input_tokens.is_some() {
                                        usage.input_tokens = u.input_tokens;
                                    }
                                    if u.output_tokens.is_some() {
                                        usage.output_tokens = u.output_tokens;
                                    }
                                }
                                if let Some(text) = delta {
                                    accumulated.push_str(&text);
                                    pending_delta.push_str(&text);
                                }
                            }
                        }
                        break;
                    }
                    Ok(Err(err)) => {
                        stream_error = Some(if err.is_timeout() {
                            ERR_CHAT_UPSTREAM_TIMEOUT
                        } else {
                            ERR_CHAT_UPSTREAM_FAILED
                        });
                        break;
                    }
                    Err(_) => {
                        stream_error = Some(ERR_CHAT_UPSTREAM_TIMEOUT);
                        break;
                    }
                }
            }
        }
    }

    emit_pending_delta(&shared, &job, &mut pending_delta, &mut delta_seq);

    if cancelled {
        tracing::debug!(
            thread = %thread_hash,
            message = %msg_hash,
            latency_ms = started.elapsed().as_millis() as u64,
            "chat stream cancelled"
        );
        finish_cancelled(&shared, &job, &accumulated);
        return;
    }

    if let Some(label) = stream_error {
        tracing::warn!(
            thread = %thread_hash,
            message = %msg_hash,
            latency_ms = started.elapsed().as_millis() as u64,
            reason = label,
            "chat stream interrupted"
        );
        finish_with_error(&shared, &job, &accumulated, label);
        return;
    }

    // Stream completed normally: finalize assistant message first.
    finalize_message(
        &shared,
        &job,
        &accumulated,
        ChatMessageStatus::Complete,
        None,
    );

    // Refresh ChatLedger immediately to grab initial proof / usage / cost.
    let ledger: &Arc<ChatLedger> = shared.chat.ledger();
    ledger.refresh().await;
    let mut matched_row = chat_id
        .as_deref()
        .and_then(|cid| ledger.lookup_by_upstream_id(cid));

    let initial_proof = matched_row
        .as_ref()
        .and_then(|r| r.proof)
        .map_or("pending", ProofStatus::as_str);
    let initial_input = matched_row
        .as_ref()
        .and_then(|r| r.input_tokens)
        .or(usage.input_tokens);
    let initial_output = matched_row
        .as_ref()
        .and_then(|r| r.output_tokens)
        .or(usage.output_tokens);
    let initial_cost = matched_row.as_ref().and_then(priced_micros);

    // Release the thread's active-stream reservation before announcing
    // completion so an immediate follow-up turn is never rejected while
    // post-turn receipt settlement runs asynchronously.
    drop(guard);

    publish_chat_event(
        &shared,
        EVENT_CHAT_STREAM_DONE,
        json!({
            "stream_id": job.stream_id,
            "thread_id": job.thread_id,
            "message_id": job.assistant_message_id,
            "status": "complete",
            "model_id": job.model_id,
            "tier": job.tier,
            "proof": initial_proof,
            "input_tokens": initial_input,
            "output_tokens": initial_output,
            "priced_micros": initial_cost,
        }),
    );

    let mut published_call_id = None;
    publish_ledger_notifications(&shared, matched_row.as_ref(), &mut published_call_id);

    // Stage opt-in trajectory when enabled on a non-temporary thread.
    if job.collect_trace && !job.temporary {
        let fetched = {
            let tier_fn = |m: &str| shared.chat.tier_label_for_model(&shared, m);
            shared.chat.persistent_store().ok().and_then(|store| {
                store
                    .get_thread_with_attachment_contents(job.thread_id, &tier_fn)
                    .ok()
                    .flatten()
            })
        };
        if let Some((thread, msgs)) = fetched {
            if thread.collect_trace && !thread.temporary {
                if let Ok(Some(export_rec)) =
                    trace_export::stage_and_notify(&shared, &thread, &msgs).await
                {
                    if let Ok(store) = shared.chat.persistent_store() {
                        let _ = store.upsert_trace_export(&export_rec);
                    }
                }
            }
        }
    }

    // Wait briefly for IronWire's background proof worker to settle off
    // `pending` (or record the exchange row) before writing the final receipt.
    if let Some(cid) = chat_id.as_deref() {
        let settle_deadline = tokio::time::Instant::now() + RECEIPT_SETTLE_TIMEOUT;
        while matched_row.is_none()
            || matched_row.as_ref().and_then(|r| r.proof) == Some(ProofStatus::Pending)
        {
            if tokio::time::Instant::now() >= settle_deadline {
                break;
            }
            tokio::time::sleep(RECEIPT_SETTLE_POLL_INTERVAL).await;
            ledger.refresh().await;
            matched_row = ledger.lookup_by_upstream_id(cid);
        }
    }

    let details = chat_id.as_deref().and_then(|cid| {
        let home = job.route.home.clone();
        let cid_owned = cid.to_owned();
        // Small bounded read on local sqlite file.
        read_ledger_receipt_details(&home, &cid_owned)
    });

    let effective_model = matched_row
        .as_ref()
        .and_then(|r| r.served_model.as_deref())
        .unwrap_or(&job.model_id);
    let evidence = if matched_row.as_ref().and_then(|r| r.proof) == Some(ProofStatus::Verified) {
        job.route
            .attestor
            .as_ref()
            .and_then(|a| a.verified_evidence(effective_model))
            .or_else(|| {
                job.route
                    .attestor
                    .as_ref()
                    .and_then(|a| a.verified_evidence(&job.model_id))
            })
    } else {
        None
    };

    let receipt = build_receipt(ReceiptBuildInput {
        message_id: job.assistant_message_id,
        chat_id,
        model_id: &job.model_id,
        tier: &job.tier,
        row: matched_row.as_ref(),
        details: details.as_ref(),
        evidence: evidence.as_ref(),
        fallback_usage: Some((usage.input_tokens, usage.output_tokens)),
    });

    save_receipt_for_job(&shared, &job, &receipt);

    let mut receipt_event = json!({
        "thread_id": job.thread_id,
        "message_id": job.assistant_message_id,
        "proof": receipt.proof,
        "tier": receipt.tier,
        "model_id": receipt.model_id,
        "ledger_row_id": receipt.ledger_row_id,
    });
    if let Some(ref q) = receipt.quote_sha256 {
        receipt_event["quote_sha256"] = json!(q);
    }
    if let Some(ref m) = receipt.mrtd {
        receipt_event["mrtd"] = json!(m);
    }
    publish_chat_event(&shared, EVENT_CHAT_RECEIPT_UPDATED, receipt_event);

    // Notify Monitor / Menu Bar / Insights again with settled receipt.
    publish_ledger_notifications(&shared, matched_row.as_ref(), &mut published_call_id);

    tracing::debug!(
        thread = %thread_hash,
        message = %msg_hash,
        tier = %job.tier,
        proof = %receipt.proof,
        latency_ms = started.elapsed().as_millis() as u64,
        input_tokens = ?receipt.input_tokens,
        output_tokens = ?receipt.output_tokens,
        "chat turn complete"
    );
}

fn finish_cancelled(shared: &DaemonShared, job: &StreamJob, partial: &str) {
    finalize_message(shared, job, partial, ChatMessageStatus::Cancelled, None);
    shared.chat.streams.unregister(job.stream_id);
    publish_chat_event(
        shared,
        EVENT_CHAT_STREAM_DONE,
        json!({
            "stream_id": job.stream_id,
            "thread_id": job.thread_id,
            "message_id": job.assistant_message_id,
            "status": "cancelled",
            "model_id": job.model_id,
            "tier": job.tier,
            "proof": PROOF_UNRECORDED,
            "input_tokens": Value::Null,
            "output_tokens": Value::Null,
            "priced_micros": Value::Null,
        }),
    );
}

fn finish_with_error(shared: &DaemonShared, job: &StreamJob, partial: &str, label: &'static str) {
    finalize_message(shared, job, partial, ChatMessageStatus::Error, Some(label));
    shared.chat.streams.unregister(job.stream_id);
    publish_chat_event(
        shared,
        EVENT_CHAT_STREAM_ERROR,
        json!({
            "stream_id": job.stream_id,
            "thread_id": job.thread_id,
            "message_id": job.assistant_message_id,
            "error_label": label,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_decoder_handles_fragmented_utf8_usage_and_done() {
        let mut decoder = SseDecoder::default();
        let line1 = "data: {\"id\":\"chatcmpl-123\",\"choices\":[{\"delta\":{\"content\":\"Hello 🦀\"}}]}\n\n";
        let line2 = "data: {\"id\":\"chatcmpl-123\",\"choices\":[{\"delta\":{\"content\":\" world\"}}],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":4}}\r\n";
        let line3 = "data: [DONE]\n";
        let all = format!("{line1}{line2}{line3}");
        let bytes = all.as_bytes();

        // Feed 3 bytes at a time to split across multi-byte UTF-8 and line endings.
        let mut events = Vec::new();
        for chunk in bytes.chunks(3) {
            events.extend(decoder.push(chunk));
        }
        events.extend(decoder.finish());

        assert_eq!(events.len(), 3);
        assert_eq!(
            events[0],
            SseEvent::Chunk {
                chat_id: Some("chatcmpl-123".to_string()),
                delta: Some("Hello 🦀".to_string()),
                usage: None,
            }
        );
        assert_eq!(
            events[1],
            SseEvent::Chunk {
                chat_id: Some("chatcmpl-123".to_string()),
                delta: Some(" world".to_string()),
                usage: Some(SseUsage {
                    input_tokens: Some(12),
                    output_tokens: Some(4),
                }),
            }
        );
        assert_eq!(events[2], SseEvent::Done);
    }

    #[test]
    fn split_utf8_chunks_never_splits_multibyte_codepoints() {
        let s = "a🦀b日本語c";
        let chunks = split_utf8_chunks(s, 4);
        assert_eq!(chunks.concat(), s);
        for chunk in &chunks {
            assert!(chunk.len() <= 4);
        }
    }

    #[test]
    fn build_receipt_attaches_quote_and_mrtd_only_when_verified() {
        let msg_id = Uuid::new_v4();
        let evidence = VerifiedModelEvidence {
            quote_sha256: "quote_hex".to_string(),
            mrtd: "mrtd_hex".to_string(),
            verified_at_unix: 1_764_800_000,
        };

        for status in ProofStatus::ALL {
            let row = RoutedExchange {
                id: Some((1_i64 << 48) + 9),
                upstream_id: Some("chatcmpl-1".to_string()),
                served_model: Some("Qwen/Qwen3.8-27B".to_string()),
                request_sha256: Some("req".to_string()),
                response_sha256: Some("resp".to_string()),
                input_tokens: Some(10),
                output_tokens: Some(20),
                cost_usd: Some(0.001),
                proof: Some(status),
                ..Default::default()
            };
            let receipt = build_receipt(ReceiptBuildInput {
                message_id: msg_id,
                chat_id: Some("chatcmpl-1".to_string()),
                model_id: "Qwen/Qwen3.8-27B",
                tier: "near_ai",
                row: Some(&row),
                details: None,
                evidence: Some(&evidence),
                fallback_usage: None,
            });
            assert_eq!(receipt.proof, status.as_str());
            if status == ProofStatus::Verified {
                assert_eq!(receipt.quote_sha256.as_deref(), Some("quote_hex"));
                assert_eq!(receipt.mrtd.as_deref(), Some("mrtd_hex"));
                assert_eq!(receipt.signature_kind.as_deref(), Some("provider_tee"));
            } else {
                assert!(
                    receipt.quote_sha256.is_none(),
                    "quote_sha256 must be None for {status:?}"
                );
                assert!(receipt.mrtd.is_none(), "mrtd must be None for {status:?}");
            }
        }
    }

    #[test]
    fn active_streams_enforces_single_stream_per_thread_and_cancels() {
        let streams = ActiveStreams::new();
        let t1 = Uuid::new_v4();
        let s1 = Uuid::new_v4();
        let s2 = Uuid::new_v4();

        let rx = streams.try_register(t1, s1).unwrap();
        assert!(streams.try_register(t1, s2).is_err());
        assert!(!*rx.borrow());

        assert!(streams.cancel_stream(s1));
        assert!(*rx.borrow());

        streams.unregister(s1);
        assert!(!streams.cancel_stream(s1));
        assert!(streams.try_register(t1, s2).is_ok());
    }
}
