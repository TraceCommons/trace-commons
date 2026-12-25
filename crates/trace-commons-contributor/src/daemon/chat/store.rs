//! Local persistence (`chat.sqlite`) and RAM-only storage (`EphemeralStore`)
//! for NEAR AI Gateway Chat.
//!
//! Privacy and storage invariants:
//! - Persistent threads live in `<state_dir>/chat.sqlite` (`0600` WAL,
//!   `PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;`, `SQLITE_OPEN_NOFOLLOW`
//!   plus ancestor and sidecar symlink checks).
//! - Temporary threads live solely in [`EphemeralStore`] (leaf `Mutex`, capped
//!   at [`MAX_EPHEMERAL_THREADS`]) and never touch disk.
//! - Attachments are bounded UTF-8 (`<= 256 KiB` each, `<= 1 MiB` total, at most
//!   8 per turn), opened via `open_import_file`, and store only a sanitized
//!   basename (`display_name`, never a full path).
//! - Verified quote evidence (`quote_sha256`, `mrtd`) is stored ONLY when
//!   `proof == "verified"`.
//! - Errors carry fixed content-free labels only and never wrap raw `rusqlite`,
//!   `io`, or payload strings.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::{ConfigStore, DAEMON_CHAT_DB_FILE};
use crate::daemon::chat::tools::ToolGroup;

#[path = "versions.rs"]
mod versions;
pub use versions::ChatVersionView;

/// Maximum UTF-8 byte length for a single chat attachment (256 KiB).
pub const MAX_ATTACHMENT_BYTES: usize = 256 * 1024;
/// Maximum combined UTF-8 byte length for all attachments in one turn (1 MiB).
pub const MAX_TURN_ATTACHMENTS_BYTES: usize = 1024 * 1024;
/// Maximum number of attachments in one turn.
pub const MAX_ATTACHMENTS_PER_TURN: usize = 8;
/// Maximum number of in-memory temporary threads retained simultaneously.
pub const MAX_EPHEMERAL_THREADS: usize = 16;
/// Maximum length of a derived or edited thread title in Unicode scalar values.
pub const MAX_THREAD_TITLE_CHARS: usize = 120;
/// Maximum UTF-8 byte length for a single user prompt message.
pub const MAX_CONTENT_BYTES: usize = 512 * 1024;
/// Default page size for `chat_list_threads`.
pub const DEFAULT_LIST_LIMIT: u32 = 50;
/// Maximum page size for `chat_list_threads`.
pub const MAX_LIST_LIMIT: u32 = 200;

const SCHEMA_VERSION: i64 = 2;
const DEFAULT_THREAD_TITLE: &str = "New chat";
const MAX_MEDIA_TYPE_BYTES: usize = 128;
const MAX_DISPLAY_NAME_BYTES: usize = 255;

/// Fixed content-free IPC error labels (§2.3).
pub const ERR_CHAT_SIGN_IN_REQUIRED: &str = "chat-near-ai-sign-in-required";
pub const ERR_CHAT_BALANCE_TOO_LOW: &str = "chat-near-ai-balance-too-low";
pub const ERR_CHAT_MODEL_UNAVAILABLE: &str = "chat-model-unavailable";
pub const ERR_CHAT_THREAD_NOT_FOUND: &str = "chat-thread-not-found";
pub const ERR_CHAT_STREAM_ALREADY_ACTIVE: &str = "chat-stream-already-active";
pub const ERR_CHAT_TEMPORARY_CANNOT_COLLECT: &str = "chat-temporary-cannot-collect";
pub const ERR_CHAT_ATTACHMENT_TOO_LARGE: &str = "chat-attachment-too-large";
pub const ERR_CHAT_ATTACHMENT_INVALID: &str = "chat-attachment-invalid";
pub const ERR_CHAT_STORAGE_UNAVAILABLE: &str = "chat-storage-unavailable";
pub const ERR_CHAT_UPSTREAM_FAILED: &str = "chat-upstream-failed";
pub const ERR_CHAT_UPSTREAM_RATE_LIMITED: &str = "chat-upstream-rate-limited";
pub const ERR_CHAT_UPSTREAM_TIMEOUT: &str = "chat-upstream-timeout";

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS chat_threads (
    id             TEXT PRIMARY KEY,
    title          TEXT NOT NULL,
    model_id       TEXT NOT NULL,
    pinned         INTEGER NOT NULL DEFAULT 0,
    collect_trace  INTEGER NOT NULL DEFAULT 0,
    enabled_tools  TEXT NOT NULL DEFAULT '[]',
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS chat_messages (
    id                TEXT PRIMARY KEY,
    thread_id         TEXT NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
    seq               INTEGER NOT NULL,
    role              TEXT NOT NULL,
    content           TEXT NOT NULL,
    model_id          TEXT,
    tier              TEXT,
    status            TEXT NOT NULL,
    error_label       TEXT,
    created_at        TEXT NOT NULL,
    turn_id           TEXT,
    reasoning_content TEXT,
    tool_calls_json   TEXT,
    tool_call_id      TEXT,
    tool_name         TEXT,
    tool_class        TEXT,
    tool_target       TEXT,
    tool_outcome      TEXT,
    UNIQUE(thread_id, seq)
);
CREATE TABLE IF NOT EXISTS chat_attachments (
    id             TEXT PRIMARY KEY,
    message_id     TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    display_name   TEXT NOT NULL,
    media_type     TEXT NOT NULL,
    byte_len       INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    content_text   TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS chat_receipts (
    message_id      TEXT PRIMARY KEY REFERENCES chat_messages(id) ON DELETE CASCADE,
    chat_id         TEXT,
    ledger_row_id   INTEGER,
    model_id        TEXT NOT NULL,
    tier            TEXT NOT NULL,
    proof_status    TEXT NOT NULL,
    signature_kind  TEXT,
    signing_algo    TEXT,
    signing_address TEXT,
    quote_sha256    TEXT,
    mrtd            TEXT,
    request_sha256  TEXT,
    response_sha256 TEXT,
    input_tokens    INTEGER,
    output_tokens   INTEGER,
    priced_micros   INTEGER,
    verified_at     TEXT
);
CREATE TABLE IF NOT EXISTS chat_trace_exports (
    thread_id         TEXT PRIMARY KEY REFERENCES chat_threads(id) ON DELETE CASCADE,
    last_exported_seq INTEGER NOT NULL,
    staged_filename   TEXT NOT NULL,
    exported_at       TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chat_threads_updated ON chat_threads(pinned DESC, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_chat_messages_thread_seq ON chat_messages(thread_id, seq);
"#;

/// Content-free storage and validation error enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatStoreError {
    StorageUnavailable,
    ThreadNotFound,
    MessageNotFound,
    AttachmentTooLarge,
    AttachmentInvalid,
    TemporaryCannotCollect,
    InvalidParams,
}

impl ChatStoreError {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::StorageUnavailable => ERR_CHAT_STORAGE_UNAVAILABLE,
            Self::ThreadNotFound => ERR_CHAT_THREAD_NOT_FOUND,
            Self::MessageNotFound => ERR_CHAT_THREAD_NOT_FOUND,
            Self::AttachmentTooLarge => ERR_CHAT_ATTACHMENT_TOO_LARGE,
            Self::AttachmentInvalid => ERR_CHAT_ATTACHMENT_INVALID,
            Self::TemporaryCannotCollect => ERR_CHAT_TEMPORARY_CANNOT_COLLECT,
            Self::InvalidParams => "chat-params-invalid",
        }
    }
}

impl std::fmt::Display for ChatStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl std::error::Error for ChatStoreError {}

impl From<rusqlite::Error> for ChatStoreError {
    fn from(_: rusqlite::Error) -> Self {
        Self::StorageUnavailable
    }
}

impl From<std::io::Error> for ChatStoreError {
    fn from(_: std::io::Error) -> Self {
        Self::StorageUnavailable
    }
}

/// Lifecycle state of a single chat message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMessageStatus {
    Streaming,
    Complete,
    Cancelled,
    Error,
}

impl ChatMessageStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Streaming => "streaming",
            Self::Complete => "complete",
            Self::Cancelled => "cancelled",
            Self::Error => "error",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "streaming" => Some(Self::Streaming),
            "complete" => Some(Self::Complete),
            "cancelled" => Some(Self::Cancelled),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Wire input for an attachment on `chat_send_message`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatAttachmentInput {
    pub display_name: String,
    pub media_type: String,
    #[serde(default)]
    pub content_text: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

/// Validated, bounded UTF-8 attachment ready for storage and model context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedAttachment {
    pub id: Uuid,
    pub display_name: String,
    pub media_type: String,
    pub byte_len: u64,
    pub content_sha256: String,
    pub content_text: String,
}

impl ValidatedAttachment {
    #[must_use]
    pub fn to_view(&self) -> ChatAttachmentView {
        ChatAttachmentView {
            id: self.id,
            display_name: self.display_name.clone(),
            media_type: self.media_type.clone(),
            byte_len: self.byte_len,
            content_sha256: Some(self.content_sha256.clone()),
        }
    }
}

/// Canonical wire shape for an attachment listed on `ChatMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAttachmentView {
    pub id: Uuid,
    pub display_name: String,
    pub media_type: String,
    pub byte_len: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
}

/// Compact receipt summary embedded on each assistant `ChatMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReceiptSummary {
    pub proof: String,
    pub model_id: String,
    pub tier: String,
    pub priced_micros: Option<u64>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
}

/// Full attestation receipt returned by `chat_get_receipt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatReceipt {
    pub message_id: Uuid,
    pub chat_id: Option<String>,
    pub ledger_row_id: Option<i64>,
    pub model_id: String,
    pub tier: String,
    pub proof: String,
    pub signature_kind: Option<String>,
    pub signing_algo: Option<String>,
    pub signing_address: Option<String>,
    pub quote_sha256: Option<String>,
    pub mrtd: Option<String>,
    pub request_sha256: Option<String>,
    pub response_sha256: Option<String>,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub priced_micros: Option<u64>,
    pub verified_at: Option<String>,
}

impl ChatReceipt {
    /// Enforce the fail-closed attestation invariant: quote hash and MRTD are
    /// present strictly when `proof == "verified"`.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        if self.proof != crate::routing::ProofStatus::Verified.as_str() {
            self.quote_sha256 = None;
            self.mrtd = None;
        }
        self
    }

    #[must_use]
    pub fn to_summary(&self) -> ChatReceiptSummary {
        ChatReceiptSummary {
            proof: self.proof.clone(),
            model_id: self.model_id.clone(),
            tier: self.tier.clone(),
            priced_micros: self.priced_micros,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
        }
    }
}

/// Serialized tool call requested by an assistant message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallView {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// Metadata attached to a `role: "tool"` message row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResultView {
    pub tool_call_id: String,
    pub name: String,
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub outcome: String,
}

/// Canonical wire shape for a message in `chat_get_thread`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: Uuid,
    pub seq: i64,
    pub role: String,
    pub content: String,
    pub model_id: Option<String>,
    pub tier: Option<String>,
    pub status: ChatMessageStatus,
    pub error_label: Option<String>,
    pub created_at: String,
    pub attachments: Vec<ChatAttachmentView>,
    pub receipt_summary: Option<ChatReceiptSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCallView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolResultView>,
}

/// Internal message view carrying bounded attachment text for model context
/// construction and opt-in trajectory export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessageWithAttachments {
    pub message: ChatMessage,
    pub attachment_contents: Vec<(String, String)>,
    pub reasoning_content: Option<String>,
}

/// Canonical wire shape for a thread summary across list/get/create/update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatThreadSummary {
    pub id: Uuid,
    pub title: String,
    pub model_id: String,
    pub tier: String,
    pub pinned: bool,
    pub collect_trace: bool,
    pub temporary: bool,
    #[serde(default)]
    pub enabled_tools: Vec<ToolGroup>,
    pub message_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub last_proof: Option<String>,
}

/// Tracking record in `chat_trace_exports` for staged trajectory files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTraceExportRecord {
    pub thread_id: Uuid,
    pub last_exported_seq: i64,
    pub staged_filename: String,
    pub exported_at: String,
}

/// Derive a clean single-line thread title (at most [`MAX_THREAD_TITLE_CHARS`]
/// Unicode scalar values) from the first user prompt.
#[must_use]
pub fn derive_thread_title(content: &str) -> String {
    let first_line = content
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let collapsed: String = first_line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return DEFAULT_THREAD_TITLE.to_string();
    }
    collapsed.chars().take(MAX_THREAD_TITLE_CHARS).collect()
}

/// Validate and normalize an explicit thread rename title.
pub fn validate_thread_title(raw: &str) -> Result<String, ChatStoreError> {
    let collapsed: String = raw
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if collapsed.is_empty() {
        return Err(ChatStoreError::InvalidParams);
    }
    Ok(collapsed.chars().take(MAX_THREAD_TITLE_CHARS).collect())
}

/// Extract a safe basename-only `display_name`, rejecting traversal, empty
/// names, control characters, and overly long filenames.
pub fn sanitize_display_name(raw: &str) -> Result<String, ChatStoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(ChatStoreError::AttachmentInvalid);
    }
    // Strip both Unix and Windows path separators so no directory component
    // ever reaches `chat.sqlite` or the wire.
    let base = trimmed
        .rsplit(['/', '\\'])
        .next()
        .map(str::trim)
        .unwrap_or("");
    if base.is_empty()
        || base == "."
        || base == ".."
        || base.len() > MAX_DISPLAY_NAME_BYTES
        || base.chars().any(char::is_control)
    {
        return Err(ChatStoreError::AttachmentInvalid);
    }
    Ok(base.to_string())
}

fn validate_media_type(raw: &str) -> Result<String, ChatStoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_MEDIA_TYPE_BYTES
        || !trimmed.bytes().all(|b| b.is_ascii_graphic())
        || !trimmed.contains('/')
    {
        return Err(ChatStoreError::AttachmentInvalid);
    }
    Ok(trimmed.to_string())
}

/// Validate all attachments for a single turn: bounded UTF-8, basename-only
/// `display_name`, file reads via `open_import_file`, and total-turn size cap.
pub fn validate_attachments(
    inputs: &[ChatAttachmentInput],
) -> Result<Vec<ValidatedAttachment>, ChatStoreError> {
    if inputs.len() > MAX_ATTACHMENTS_PER_TURN {
        return Err(ChatStoreError::AttachmentTooLarge);
    }
    let mut validated = Vec::with_capacity(inputs.len());
    let mut total_bytes: usize = 0;

    for input in inputs {
        let display_name = sanitize_display_name(&input.display_name)?;
        let media_type = validate_media_type(&input.media_type)?;

        let content_text = match (&input.content_text, &input.path) {
            (Some(text), None) => {
                if text.len() > MAX_ATTACHMENT_BYTES {
                    return Err(ChatStoreError::AttachmentTooLarge);
                }
                text.clone()
            }
            (None, Some(path_str)) => {
                if path_str.is_empty() || path_str.contains('\0') {
                    return Err(ChatStoreError::AttachmentInvalid);
                }
                let file = trace_commons_contributor_platform::local_files::open_import_file(
                    Path::new(path_str),
                )
                .map_err(|_| ChatStoreError::AttachmentInvalid)?;
                let meta = file
                    .metadata()
                    .map_err(|_| ChatStoreError::AttachmentInvalid)?;
                if !meta.is_file() {
                    return Err(ChatStoreError::AttachmentInvalid);
                }
                if meta.len() > MAX_ATTACHMENT_BYTES as u64 {
                    return Err(ChatStoreError::AttachmentTooLarge);
                }
                let mut buf = Vec::new();
                file.take((MAX_ATTACHMENT_BYTES + 1) as u64)
                    .read_to_end(&mut buf)
                    .map_err(|_| ChatStoreError::AttachmentInvalid)?;
                if buf.len() > MAX_ATTACHMENT_BYTES {
                    return Err(ChatStoreError::AttachmentTooLarge);
                }
                String::from_utf8(buf).map_err(|_| ChatStoreError::AttachmentInvalid)?
            }
            _ => return Err(ChatStoreError::AttachmentInvalid),
        };

        let byte_len = content_text.len();
        total_bytes = total_bytes
            .checked_add(byte_len)
            .ok_or(ChatStoreError::AttachmentTooLarge)?;
        if total_bytes > MAX_TURN_ATTACHMENTS_BYTES {
            return Err(ChatStoreError::AttachmentTooLarge);
        }

        let content_sha256 = format!("{:x}", Sha256::digest(content_text.as_bytes()));
        validated.push(ValidatedAttachment {
            id: Uuid::new_v4(),
            display_name,
            media_type,
            byte_len: byte_len as u64,
            content_sha256,
            content_text,
        });
    }

    Ok(validated)
}

/// Format user prompt content with inline attachments exactly as sent to the
/// model and exported to opt-in Letta trajectories so redaction scrubs both.
#[must_use]
pub fn format_user_content_with_attachments(
    content: &str,
    attachments: &[(String, String)],
) -> String {
    if attachments.is_empty() {
        return content.to_string();
    }
    let mut out = String::from(content);
    for (name, body) in attachments {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str("[Attachment: ");
        out.push_str(name);
        out.push_str("]\n");
        out.push_str(body);
    }
    out
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn format_cursor(pinned: bool, updated_at: &str, id: Uuid) -> String {
    format!("{}|{}|{}", i64::from(pinned), updated_at, id)
}

fn parse_cursor(raw: &str) -> Result<(i64, String, String), ChatStoreError> {
    let mut parts = raw.splitn(3, '|');
    let pinned_raw = parts.next().ok_or(ChatStoreError::InvalidParams)?;
    let updated_at = parts.next().ok_or(ChatStoreError::InvalidParams)?;
    let id_raw = parts.next().ok_or(ChatStoreError::InvalidParams)?;
    let pinned: i64 = pinned_raw
        .parse()
        .ok()
        .filter(|v| *v == 0 || *v == 1)
        .ok_or(ChatStoreError::InvalidParams)?;
    chrono::DateTime::parse_from_rfc3339(updated_at).map_err(|_| ChatStoreError::InvalidParams)?;
    let parsed_id = Uuid::parse_str(id_raw).map_err(|_| ChatStoreError::InvalidParams)?;
    Ok((pinned, updated_at.to_string(), parsed_id.to_string()))
}

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

fn check_regular_if_present(path: &Path) -> Result<bool, ChatStoreError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(ChatStoreError::StorageUnavailable),
        Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
            Err(ChatStoreError::StorageUnavailable)
        }
        Ok(_) => Ok(true),
    }
}

#[cfg(unix)]
fn set_mode_0600_if_present(path: &Path) -> Result<(), ChatStoreError> {
    use std::os::unix::fs::PermissionsExt;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(ChatStoreError::StorageUnavailable),
        Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
            Err(ChatStoreError::StorageUnavailable)
        }
        Ok(_) => fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|_| ChatStoreError::StorageUnavailable),
    }
}

#[cfg(not(unix))]
fn set_mode_0600_if_present(_path: &Path) -> Result<(), ChatStoreError> {
    Ok(())
}

/// Persistent SQLite store for Gateway Chat (`<state_dir>/chat.sqlite`).
pub struct ChatStore {
    conn: Mutex<Connection>,
    db_path: PathBuf,
}

impl std::fmt::Debug for ChatStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatStore").finish_non_exhaustive()
    }
}

impl ChatStore {
    /// Open or initialize `chat.sqlite` inside `store.dir()`.
    pub fn open(store: &ConfigStore) -> Result<Self, ChatStoreError> {
        Self::open_in_dir(store.dir())
    }

    /// Open or initialize `chat.sqlite` inside `dir`, verifying ancestor and
    /// sidecar symlink invariants and enforcing `0600` WAL mode.
    pub fn open_in_dir(dir: &Path) -> Result<Self, ChatStoreError> {
        let dir_meta = fs::symlink_metadata(dir).map_err(|_| ChatStoreError::StorageUnavailable)?;
        if !dir_meta.is_dir() || dir_meta.file_type().is_symlink() {
            return Err(ChatStoreError::StorageUnavailable);
        }

        let db_path = dir.join(DAEMON_CHAT_DB_FILE);
        let existed = check_regular_if_present(&db_path)?;
        for suffix in ["-wal", "-shm"] {
            let sidecar = dir.join(format!("{DAEMON_CHAT_DB_FILE}{suffix}"));
            let _ = check_regular_if_present(&sidecar)?;
        }

        // Canonicalize the already-validated parent directory so macOS
        // `/var -> /private/var` temp paths work with `SQLITE_OPEN_NOFOLLOW`,
        // while keeping `NOFOLLOW` on `chat.sqlite` itself.
        let canon_dir = fs::canonicalize(dir).map_err(|_| ChatStoreError::StorageUnavailable)?;
        let sqlite_path = canon_dir.join(DAEMON_CHAT_DB_FILE);

        if !existed {
            // Create the file owner-only before SQLite opens it so there is
            // never a brief world-readable window.
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            match opts.open(&sqlite_path) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let _ = check_regular_if_present(&sqlite_path)?;
                }
                Err(_) => return Err(ChatStoreError::StorageUnavailable),
            }
        }

        let mut conn = Connection::open_with_flags(
            &sqlite_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;

        // `secure_delete` zeroes freed pages so a deleted chat's text does
        // not linger in the database file; `delete_thread` also truncates the
        // WAL, which would otherwise keep the pre-delete frames.
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000; PRAGMA secure_delete=ON;",
        )?;

        set_mode_0600_if_present(&sqlite_path)?;
        set_mode_0600_if_present(&canon_dir.join(format!("{DAEMON_CHAT_DB_FILE}-wal")))?;
        set_mode_0600_if_present(&canon_dir.join(format!("{DAEMON_CHAT_DB_FILE}-shm")))?;

        let user_version: i64 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        match user_version {
            0 => {
                conn.execute_batch(SCHEMA_SQL)?;
                conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            1 => {
                let tx = conn.transaction()?;
                tx.execute_batch(
                    "ALTER TABLE chat_threads  ADD COLUMN enabled_tools TEXT NOT NULL DEFAULT '[]';
                     ALTER TABLE chat_messages ADD COLUMN turn_id TEXT;
                     ALTER TABLE chat_messages ADD COLUMN reasoning_content TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_calls_json TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_call_id TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_name TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_class TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_target TEXT;
                     ALTER TABLE chat_messages ADD COLUMN tool_outcome TEXT;",
                )?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tx.commit()?;
            }
            SCHEMA_VERSION => {}
            _ => return Err(ChatStoreError::StorageUnavailable),
        }
        conn.execute_batch(versions::VERSIONS_SQL)?;

        set_mode_0600_if_present(&canon_dir.join(format!("{DAEMON_CHAT_DB_FILE}-wal")))?;
        set_mode_0600_if_present(&canon_dir.join(format!("{DAEMON_CHAT_DB_FILE}-shm")))?;

        Ok(Self {
            conn: Mutex::new(conn),
            db_path: sqlite_path,
        })
    }

    #[must_use]
    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ChatStoreError> {
        self.conn
            .lock()
            .map_err(|_| ChatStoreError::StorageUnavailable)
    }

    /// Mark any assistant messages left in `'streaming'` state from a previous
    /// crash or abrupt shutdown as `'cancelled'`, and show again what an
    /// unfinished regenerate was replacing.
    pub fn mark_orphaned_streaming_cancelled(&self) -> Result<usize, ChatStoreError> {
        let updated = self.lock()?.execute(
            "UPDATE chat_messages SET status = 'cancelled' WHERE status = 'streaming'",
            [],
        )?;
        self.restore_all_unfinished()?;
        Ok(updated)
    }

    /// Create a persistent thread. `collect_trace` is strictly opt-in.
    pub fn create_thread(
        &self,
        model_id: &str,
        tier: &str,
        collect_trace: bool,
    ) -> Result<ChatThreadSummary, ChatStoreError> {
        let conn = self.lock()?;
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        conn.execute(
            "INSERT INTO chat_threads (id, title, model_id, pinned, collect_trace, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?5, ?6)",
            params![
                id.to_string(),
                DEFAULT_THREAD_TITLE,
                model_id,
                i64::from(collect_trace),
                &now,
                &now,
            ],
        )?;
        Ok(ChatThreadSummary {
            id,
            title: DEFAULT_THREAD_TITLE.to_string(),
            model_id: model_id.to_string(),
            tier: tier.to_string(),
            pinned: false,
            collect_trace,
            temporary: false,
            enabled_tools: Vec::new(),
            message_count: 0,
            created_at: now.clone(),
            updated_at: now,
            last_proof: None,
        })
    }

    /// Fetch a single thread summary by id.
    pub fn get_thread_summary(
        &self,
        thread_id: Uuid,
        tier_for_model: &dyn Fn(&str) -> String,
    ) -> Result<Option<ChatThreadSummary>, ChatStoreError> {
        let conn = self.lock()?;
        read_thread_summary(&conn, thread_id, tier_for_model)
    }

    /// Fetch a persistent thread with all its ordered messages, attachments,
    /// and receipt summaries.
    pub fn get_thread(
        &self,
        thread_id: Uuid,
        tier_for_model: &dyn Fn(&str) -> String,
    ) -> Result<Option<(ChatThreadSummary, Vec<ChatMessage>)>, ChatStoreError> {
        let conn = self.lock()?;
        let Some(summary) = read_thread_summary(&conn, thread_id, tier_for_model)? else {
            return Ok(None);
        };
        let with_contents = read_thread_messages_with_attachments(&conn, thread_id)?;
        let messages = with_contents.into_iter().map(|m| m.message).collect();
        Ok(Some((summary, messages)))
    }

    /// Fetch a persistent thread and its messages together with bounded
    /// attachment content (for model context and trajectory export).
    pub fn get_thread_with_attachment_contents(
        &self,
        thread_id: Uuid,
        tier_for_model: &dyn Fn(&str) -> String,
    ) -> Result<Option<(ChatThreadSummary, Vec<ChatMessageWithAttachments>)>, ChatStoreError> {
        let conn = self.lock()?;
        let Some(summary) = read_thread_summary(&conn, thread_id, tier_for_model)? else {
            return Ok(None);
        };
        let messages = read_thread_messages_with_attachments(&conn, thread_id)?;
        Ok(Some((summary, messages)))
    }

    /// List persistent threads ordered by `(pinned DESC, updated_at DESC, id DESC)`
    /// with optional substring search and opaque cursor pagination.
    pub fn list_threads(
        &self,
        query: Option<&str>,
        limit: u32,
        cursor: Option<&str>,
        tier_for_model: &dyn Fn(&str) -> String,
    ) -> Result<(Vec<ChatThreadSummary>, Option<String>), ChatStoreError> {
        if limit == 0 || limit > MAX_LIST_LIMIT {
            return Err(ChatStoreError::InvalidParams);
        }
        let parsed_cursor = match cursor {
            Some(c) if !c.is_empty() => Some(parse_cursor(c)?),
            _ => None,
        };
        let search = query.map(str::trim).filter(|q| !q.is_empty());

        let conn = self.lock()?;
        let fetch_limit = i64::from(limit) + 1;

        let mut sql = String::from(
            "SELECT t.id, t.title, t.model_id, t.pinned, t.collect_trace, t.created_at, t.updated_at,
                    (SELECT COUNT(*) FROM chat_messages m WHERE m.thread_id = t.id) AS message_count,
                    (SELECT r.proof_status
                     FROM chat_messages m
                     JOIN chat_receipts r ON r.message_id = m.id
                     WHERE m.thread_id = t.id
                     ORDER BY m.seq DESC
                     LIMIT 1) AS last_proof,
                    t.enabled_tools
             FROM chat_threads t
             WHERE 1=1",
        );

        let mut param_values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(q) = search {
            let pattern = format!("%{}%", escape_like(q));
            sql.push_str(
                " AND (t.title LIKE ? ESCAPE '\\' OR EXISTS (
                    SELECT 1 FROM chat_messages m
                    WHERE m.thread_id = t.id AND m.content LIKE ? ESCAPE '\\'
                ))",
            );
            param_values.push(rusqlite::types::Value::Text(pattern.clone()));
            param_values.push(rusqlite::types::Value::Text(pattern));
        }
        if let Some((c_pinned, c_updated, c_id)) = parsed_cursor {
            sql.push_str(
                " AND (t.pinned < ? OR (t.pinned = ? AND t.updated_at < ?) OR (t.pinned = ? AND t.updated_at = ? AND t.id < ?))",
            );
            param_values.push(rusqlite::types::Value::Integer(c_pinned));
            param_values.push(rusqlite::types::Value::Integer(c_pinned));
            param_values.push(rusqlite::types::Value::Text(c_updated.clone()));
            param_values.push(rusqlite::types::Value::Integer(c_pinned));
            param_values.push(rusqlite::types::Value::Text(c_updated));
            param_values.push(rusqlite::types::Value::Text(c_id));
        }
        sql.push_str(" ORDER BY t.pinned DESC, t.updated_at DESC, t.id DESC LIMIT ?");
        param_values.push(rusqlite::types::Value::Integer(fetch_limit));

        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(param_values))?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            items.push(row_to_thread_summary(row, tier_for_model)?);
        }

        let has_more = items.len() > limit as usize;
        if has_more {
            items.truncate(limit as usize);
        }
        let next_cursor = if has_more {
            items
                .last()
                .map(|last| format_cursor(last.pinned, &last.updated_at, last.id))
        } else {
            None
        };
        Ok((items, next_cursor))
    }

    /// Update mutable thread fields (`title`, `model_id`, `pinned`, `collect_trace`).
    pub fn update_thread(
        &self,
        thread_id: Uuid,
        title: Option<&str>,
        model_id: Option<&str>,
        pinned: Option<bool>,
        collect_trace: Option<bool>,
        tier_for_model: &dyn Fn(&str) -> String,
    ) -> Result<Option<ChatThreadSummary>, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let existing: Option<(String, String, i64, i64)> = tx
            .query_row(
                "SELECT title, model_id, pinned, collect_trace FROM chat_threads WHERE id = ?1",
                params![thread_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((cur_title, cur_model, cur_pinned, cur_collect)) = existing else {
            return Ok(None);
        };
        let next_title = match title {
            Some(t) => validate_thread_title(t)?,
            None => cur_title,
        };
        let next_model = model_id.unwrap_or(&cur_model);
        let next_pinned = pinned.map_or(cur_pinned, i64::from);
        let next_collect = collect_trace.map_or(cur_collect, i64::from);
        let now = now_rfc3339();
        tx.execute(
            "UPDATE chat_threads
             SET title = ?1, model_id = ?2, pinned = ?3, collect_trace = ?4, updated_at = ?5
             WHERE id = ?6",
            params![
                next_title,
                next_model,
                next_pinned,
                next_collect,
                now,
                thread_id.to_string(),
            ],
        )?;
        let updated = read_thread_summary(&tx, thread_id, tier_for_model)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Delete a persistent thread (cascading messages, attachments, receipts,
    /// and trace export markers). Returns `Some(staged_filename)` if a thread
    /// existed and was deleted, or `None` if not found.
    pub fn delete_thread(&self, thread_id: Uuid) -> Result<Option<Option<String>>, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let staged: Option<String> = tx
            .query_row(
                "SELECT staged_filename FROM chat_trace_exports WHERE thread_id = ?1",
                params![thread_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let removed = tx.execute(
            "DELETE FROM chat_threads WHERE id = ?1",
            params![thread_id.to_string()],
        )?;
        tx.commit()?;
        if removed > 0 {
            // Best effort: a busy reader only delays the truncation to the
            // next checkpoint; the delete itself has committed.
            let _ = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |_| Ok(()));
        }
        if removed == 0 {
            Ok(None)
        } else {
            Ok(Some(staged))
        }
    }

    /// Append a new user message (plus validated attachments) and an initial
    /// `'streaming'` assistant placeholder message in a single transaction.
    pub fn append_turn(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        user_content: &str,
        attachments: &[ValidatedAttachment],
        model_id: &str,
        tier: &str,
    ) -> Result<(Uuid, Uuid), ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let existing: Option<(String,)> = tx
            .query_row(
                "SELECT title FROM chat_threads WHERE id = ?1",
                params![thread_id.to_string()],
                |row| Ok((row.get(0)?,)),
            )
            .optional()?;
        let Some((current_title,)) = existing else {
            return Err(ChatStoreError::ThreadNotFound);
        };

        let max_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM chat_messages WHERE thread_id = ?1",
            params![thread_id.to_string()],
            |row| row.get(0),
        )?;
        let user_seq = max_seq + 1;
        let assistant_seq = max_seq + 2;
        let user_id = Uuid::new_v4();
        let assistant_id = Uuid::new_v4();
        let now = now_rfc3339();

        tx.execute(
            "INSERT INTO chat_messages (id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at, turn_id)
             VALUES (?1, ?2, ?3, 'user', ?4, NULL, NULL, 'complete', NULL, ?5, ?6)",
            params![
                user_id.to_string(),
                thread_id.to_string(),
                user_seq,
                user_content,
                &now,
                turn_id.to_string(),
            ],
        )?;

        for att in attachments {
            tx.execute(
                "INSERT INTO chat_attachments (id, message_id, display_name, media_type, byte_len, content_sha256, content_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    att.id.to_string(),
                    user_id.to_string(),
                    &att.display_name,
                    &att.media_type,
                    att.byte_len as i64,
                    &att.content_sha256,
                    &att.content_text,
                ],
            )?;
        }

        tx.execute(
            "INSERT INTO chat_messages (id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at, turn_id)
             VALUES (?1, ?2, ?3, 'assistant', '', ?4, ?5, 'streaming', NULL, ?6, ?7)",
            params![
                assistant_id.to_string(),
                thread_id.to_string(),
                assistant_seq,
                model_id,
                tier,
                &now,
                turn_id.to_string(),
            ],
        )?;

        let next_title = if max_seq == 0 && current_title == DEFAULT_THREAD_TITLE {
            let source = if !user_content.trim().is_empty() {
                user_content
            } else {
                attachments
                    .first()
                    .map(|a| a.display_name.as_str())
                    .unwrap_or("")
            };
            derive_thread_title(source)
        } else {
            current_title
        };

        tx.execute(
            "UPDATE chat_threads SET title = ?1, model_id = ?2, updated_at = ?3 WHERE id = ?4",
            params![next_title, model_id, &now, thread_id.to_string()],
        )?;

        tx.commit()?;
        Ok((user_id, assistant_id))
    }

    /// Put a fresh `'streaming'` placeholder where an assistant message was.
    /// That message and any after it become an earlier version of the chat
    /// ([`versions`]).
    pub fn prepare_regenerate(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        regenerate_message_id: Uuid,
        model_id: &str,
        tier: &str,
    ) -> Result<(Uuid, Uuid), ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;

        let target: Option<(i64, String)> = tx
            .query_row(
                "SELECT seq, role FROM chat_messages WHERE id = ?1 AND thread_id = ?2",
                params![regenerate_message_id.to_string(), thread_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((target_seq, role)) = target else {
            return Err(ChatStoreError::MessageNotFound);
        };
        if role != "assistant" {
            return Err(ChatStoreError::InvalidParams);
        }

        let preceding_user: Option<String> = tx
            .query_row(
                "SELECT id FROM chat_messages
                 WHERE thread_id = ?1 AND seq < ?2 AND role = 'user'
                 ORDER BY seq DESC LIMIT 1",
                params![thread_id.to_string(), target_seq],
                |row| row.get(0),
            )
            .optional()?;
        let user_id = preceding_user
            .and_then(|s| Uuid::parse_str(&s).ok())
            .ok_or(ChatStoreError::InvalidParams)?;

        versions::begin_regenerate(&tx, thread_id, target_seq)?;

        let assistant_id = Uuid::new_v4();
        let now = now_rfc3339();
        tx.execute(
            "INSERT INTO chat_messages (id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at, turn_id)
             VALUES (?1, ?2, ?3, 'assistant', '', ?4, ?5, 'streaming', NULL, ?6, ?7)",
            params![
                assistant_id.to_string(),
                thread_id.to_string(),
                target_seq,
                model_id,
                tier,
                &now,
                turn_id.to_string(),
            ],
        )?;
        tx.execute(
            "UPDATE chat_threads SET model_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![model_id, &now, thread_id.to_string()],
        )?;

        tx.commit()?;
        Ok((user_id, assistant_id))
    }

    /// Finalize an assistant message after streaming completes, cancels, or errors.
    pub fn finalize_assistant_message(
        &self,
        thread_id: Uuid,
        message_id: Uuid,
        content: &str,
        status: ChatMessageStatus,
        error_label: Option<&str>,
    ) -> Result<bool, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let updated = tx.execute(
            "UPDATE chat_messages
             SET content = ?1, status = ?2, error_label = ?3
             WHERE id = ?4 AND thread_id = ?5",
            params![
                content,
                status.as_str(),
                error_label,
                message_id.to_string(),
                thread_id.to_string(),
            ],
        )?;
        if updated > 0 {
            if status == ChatMessageStatus::Complete {
                versions::keep_regenerated(&tx, thread_id)?;
            }
            let now = now_rfc3339();
            tx.execute(
                "UPDATE chat_threads SET updated_at = ?1 WHERE id = ?2",
                params![now, thread_id.to_string()],
            )?;
        }
        tx.commit()?;
        Ok(updated > 0)
    }

    /// Finalize an assistant message that requested tool calls (plus optional
    /// `reasoning_content`).
    pub fn finalize_assistant_tool_calls(
        &self,
        message_id: Uuid,
        content: &str,
        reasoning: Option<&str>,
        calls: &[ToolCallView],
    ) -> Result<(), ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let calls_json =
            serde_json::to_string(calls).map_err(|_| ChatStoreError::StorageUnavailable)?;
        let thread_id: Option<String> = tx
            .query_row(
                "SELECT thread_id FROM chat_messages WHERE id = ?1",
                params![message_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(tid) = thread_id else {
            return Err(ChatStoreError::MessageNotFound);
        };
        tx.execute(
            "UPDATE chat_messages
             SET content = ?1, reasoning_content = ?2, tool_calls_json = ?3, status = 'complete', error_label = NULL
             WHERE id = ?4",
            params![content, reasoning, calls_json, message_id.to_string()],
        )?;
        let now = now_rfc3339();
        tx.execute(
            "UPDATE chat_threads SET updated_at = ?1 WHERE id = ?2",
            params![now, tid],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Append a `role: "tool"` message row for a completed, declined, failed,
    /// or cancelled tool call.
    pub fn append_tool_result(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        view: &ToolResultView,
        content: &str,
    ) -> Result<ChatMessage, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM chat_threads WHERE id = ?1",
                params![thread_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(ChatStoreError::ThreadNotFound);
        }
        let max_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM chat_messages WHERE thread_id = ?1",
            params![thread_id.to_string()],
            |row| row.get(0),
        )?;
        let seq = max_seq + 1;
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        tx.execute(
            "INSERT INTO chat_messages (
                id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at,
                turn_id, tool_call_id, tool_name, tool_class, tool_target, tool_outcome
             ) VALUES (?1, ?2, ?3, 'tool', ?4, NULL, NULL, 'complete', NULL, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id.to_string(),
                thread_id.to_string(),
                seq,
                content,
                &now,
                turn_id.to_string(),
                &view.tool_call_id,
                &view.name,
                &view.class,
                &view.target,
                &view.outcome,
            ],
        )?;
        tx.execute(
            "UPDATE chat_threads SET updated_at = ?1 WHERE id = ?2",
            params![&now, thread_id.to_string()],
        )?;
        tx.commit()?;
        Ok(ChatMessage {
            id,
            seq,
            role: "tool".to_string(),
            content: content.to_string(),
            model_id: None,
            tier: None,
            status: ChatMessageStatus::Complete,
            error_label: None,
            created_at: now,
            attachments: Vec::new(),
            receipt_summary: None,
            turn_id: Some(turn_id),
            tool_calls: None,
            tool: Some(view.clone()),
        })
    }

    /// Append a fresh `'streaming'` assistant placeholder row for the next
    /// round trip within the same turn.
    pub fn append_assistant_placeholder(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        model_id: &str,
        tier: &str,
    ) -> Result<Uuid, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM chat_threads WHERE id = ?1",
                params![thread_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(ChatStoreError::ThreadNotFound);
        }
        let max_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM chat_messages WHERE thread_id = ?1",
            params![thread_id.to_string()],
            |row| row.get(0),
        )?;
        let seq = max_seq + 1;
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        tx.execute(
            "INSERT INTO chat_messages (
                id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at, turn_id
             ) VALUES (?1, ?2, ?3, 'assistant', '', ?4, ?5, 'streaming', NULL, ?6, ?7)",
            params![
                id.to_string(),
                thread_id.to_string(),
                seq,
                model_id,
                tier,
                &now,
                turn_id.to_string(),
            ],
        )?;
        tx.execute(
            "UPDATE chat_threads SET updated_at = ?1 WHERE id = ?2",
            params![&now, thread_id.to_string()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Replace the enabled tool groups for a persistent thread.
    pub fn set_enabled_tools(
        &self,
        thread_id: Uuid,
        groups: &[ToolGroup],
    ) -> Result<(), ChatStoreError> {
        let conn = self.lock()?;
        let json = serde_json::to_string(groups).map_err(|_| ChatStoreError::StorageUnavailable)?;
        let now = now_rfc3339();
        let updated = conn.execute(
            "UPDATE chat_threads SET enabled_tools = ?1, updated_at = ?2 WHERE id = ?3",
            params![json, now, thread_id.to_string()],
        )?;
        if updated == 0 {
            return Err(ChatStoreError::ThreadNotFound);
        }
        Ok(())
    }

    /// Return receipt summaries for earlier assistant round trips that share
    /// the same `turn_id` as `message_id`, oldest first.
    pub fn get_turn_earlier_receipts(
        &self,
        message_id: Uuid,
    ) -> Result<Vec<ChatReceiptSummary>, ChatStoreError> {
        let conn = self.lock()?;
        let meta: Option<(String, Option<String>, i64)> = conn
            .query_row(
                "SELECT thread_id, turn_id, seq FROM chat_messages WHERE id = ?1",
                params![message_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((thread_id, Some(turn_id), seq)) = meta else {
            return Ok(Vec::new());
        };
        let mut stmt = conn.prepare(
            "SELECT r.proof_status, r.model_id, r.tier, r.priced_micros, r.input_tokens, r.output_tokens
             FROM chat_messages m
             JOIN chat_receipts r ON r.message_id = m.id
             WHERE m.thread_id = ?1 AND m.turn_id = ?2 AND m.role = 'assistant' AND m.seq < ?3
             ORDER BY m.seq ASC",
        )?;
        let mut rows = stmt.query(params![thread_id, turn_id, seq])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let priced_raw: Option<i64> = row.get(3)?;
            out.push(ChatReceiptSummary {
                proof: row.get(0)?,
                model_id: row.get(1)?,
                tier: row.get(2)?,
                priced_micros: priced_raw.and_then(|v| u64::try_from(v).ok()),
                input_tokens: row.get(4)?,
                output_tokens: row.get(5)?,
            });
        }
        Ok(out)
    }

    /// Persist (insert or replace) an attestation receipt for a message.
    /// Strips `quote_sha256` and `mrtd` unless `proof == "verified"`. One that
    /// settles after its message was replaced goes with that version.
    pub fn save_receipt(&self, receipt: &ChatReceipt) -> Result<(), ChatStoreError> {
        let clean = receipt.clone().sanitized();
        let message_id = clean.message_id.to_string();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let shown: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE id = ?1)",
            params![message_id],
            |row| row.get(0),
        )?;
        let insert = |tx: &rusqlite::Transaction<'_>| Self::insert_receipt(tx, &clean);
        if shown || !versions::park_receipt(&tx, &message_id, insert)? {
            insert(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn insert_receipt(conn: &Connection, clean: &ChatReceipt) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO chat_receipts (
                message_id, chat_id, ledger_row_id, model_id, tier, proof_status,
                signature_kind, signing_algo, signing_address, quote_sha256, mrtd,
                request_sha256, response_sha256, input_tokens, output_tokens,
                priced_micros, verified_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                clean.message_id.to_string(),
                clean.chat_id,
                clean.ledger_row_id,
                clean.model_id,
                clean.tier,
                clean.proof,
                clean.signature_kind,
                clean.signing_algo,
                clean.signing_address,
                clean.quote_sha256,
                clean.mrtd,
                clean.request_sha256,
                clean.response_sha256,
                clean.input_tokens,
                clean.output_tokens,
                clean.priced_micros.and_then(|v| i64::try_from(v).ok()),
                clean.verified_at,
            ],
        )?;
        Ok(())
    }

    /// Look up a persisted receipt by `message_id`.
    pub fn get_receipt(&self, message_id: Uuid) -> Result<Option<ChatReceipt>, ChatStoreError> {
        let conn = self.lock()?;
        let receipt = conn
            .query_row(
                "SELECT message_id, chat_id, ledger_row_id, model_id, tier, proof_status,
                        signature_kind, signing_algo, signing_address, quote_sha256, mrtd,
                        request_sha256, response_sha256, input_tokens, output_tokens,
                        priced_micros, verified_at
                 FROM chat_receipts WHERE message_id = ?1",
                params![message_id.to_string()],
                row_to_receipt,
            )
            .optional()?;
        Ok(receipt.map(ChatReceipt::sanitized))
    }

    /// Read the trace export tracking record for a thread.
    pub fn get_trace_export(
        &self,
        thread_id: Uuid,
    ) -> Result<Option<ChatTraceExportRecord>, ChatStoreError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT thread_id, last_exported_seq, staged_filename, exported_at
                 FROM chat_trace_exports WHERE thread_id = ?1",
                params![thread_id.to_string()],
                |row| {
                    let tid: String = row.get(0)?;
                    let parsed = Uuid::parse_str(&tid).map_err(|_| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Text,
                            Box::new(ChatStoreError::StorageUnavailable),
                        )
                    })?;
                    Ok(ChatTraceExportRecord {
                        thread_id: parsed,
                        last_exported_seq: row.get(1)?,
                        staged_filename: row.get(2)?,
                        exported_at: row.get(3)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Upsert the trace export tracking record for a thread.
    pub fn upsert_trace_export(
        &self,
        record: &ChatTraceExportRecord,
    ) -> Result<(), ChatStoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT OR REPLACE INTO chat_trace_exports (thread_id, last_exported_seq, staged_filename, exported_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                record.thread_id.to_string(),
                record.last_exported_seq,
                &record.staged_filename,
                &record.exported_at,
            ],
        )?;
        Ok(())
    }

    /// Delete the trace export tracking record for a thread, returning its
    /// previously staged filename if one existed.
    pub fn delete_trace_export(&self, thread_id: Uuid) -> Result<Option<String>, ChatStoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let existing: Option<String> = tx
            .query_row(
                "SELECT staged_filename FROM chat_trace_exports WHERE thread_id = ?1",
                params![thread_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        tx.execute(
            "DELETE FROM chat_trace_exports WHERE thread_id = ?1",
            params![thread_id.to_string()],
        )?;
        tx.commit()?;
        Ok(existing)
    }
}

fn read_thread_summary(
    conn: &Connection,
    thread_id: Uuid,
    tier_for_model: &dyn Fn(&str) -> String,
) -> Result<Option<ChatThreadSummary>, ChatStoreError> {
    let row = conn
        .query_row(
            "SELECT t.id, t.title, t.model_id, t.pinned, t.collect_trace, t.created_at, t.updated_at,
                    (SELECT COUNT(*) FROM chat_messages m WHERE m.thread_id = t.id) AS message_count,
                    (SELECT r.proof_status
                     FROM chat_messages m
                     JOIN chat_receipts r ON r.message_id = m.id
                     WHERE m.thread_id = t.id
                     ORDER BY m.seq DESC
                     LIMIT 1) AS last_proof,
                    t.enabled_tools
             FROM chat_threads t
             WHERE t.id = ?1",
            params![thread_id.to_string()],
            |row| row_to_thread_summary(row, tier_for_model),
        )
        .optional()?;
    Ok(row)
}

fn row_to_thread_summary(
    row: &rusqlite::Row<'_>,
    tier_for_model: &dyn Fn(&str) -> String,
) -> rusqlite::Result<ChatThreadSummary> {
    let id_str: String = row.get(0)?;
    let id = Uuid::parse_str(&id_str).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(ChatStoreError::StorageUnavailable),
        )
    })?;
    let model_id: String = row.get(2)?;
    let tier = tier_for_model(&model_id);
    let enabled_raw: String = row.get(9)?;
    let enabled_tools: Vec<ToolGroup> = serde_json::from_str(&enabled_raw).unwrap_or_default();
    Ok(ChatThreadSummary {
        id,
        title: row.get(1)?,
        model_id,
        tier,
        pinned: row.get::<_, i64>(3)? != 0,
        collect_trace: row.get::<_, i64>(4)? != 0,
        temporary: false,
        enabled_tools,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
        message_count: row.get(7)?,
        last_proof: row.get(8)?,
    })
}

fn row_to_receipt(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatReceipt> {
    let id_str: String = row.get(0)?;
    let message_id = Uuid::parse_str(&id_str).map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(ChatStoreError::StorageUnavailable),
        )
    })?;
    let priced_raw: Option<i64> = row.get(15)?;
    let priced_micros = priced_raw.and_then(|v| u64::try_from(v).ok());
    Ok(ChatReceipt {
        message_id,
        chat_id: row.get(1)?,
        ledger_row_id: row.get(2)?,
        model_id: row.get(3)?,
        tier: row.get(4)?,
        proof: row.get(5)?,
        signature_kind: row.get(6)?,
        signing_algo: row.get(7)?,
        signing_address: row.get(8)?,
        quote_sha256: row.get(9)?,
        mrtd: row.get(10)?,
        request_sha256: row.get(11)?,
        response_sha256: row.get(12)?,
        input_tokens: row.get(13)?,
        output_tokens: row.get(14)?,
        priced_micros,
        verified_at: row.get(16)?,
    })
}

fn read_thread_messages_with_attachments(
    conn: &Connection,
    thread_id: Uuid,
) -> Result<Vec<ChatMessageWithAttachments>, ChatStoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.seq, m.role, m.content, m.model_id, m.tier, m.status, m.error_label, m.created_at,
                r.proof_status, r.model_id, r.tier, r.priced_micros, r.input_tokens, r.output_tokens,
                m.turn_id, m.reasoning_content, m.tool_calls_json,
                m.tool_call_id, m.tool_name, m.tool_class, m.tool_target, m.tool_outcome
         FROM chat_messages m
         LEFT JOIN chat_receipts r ON r.message_id = m.id
         WHERE m.thread_id = ?1
         ORDER BY m.seq ASC",
    )?;
    let mut att_stmt = conn.prepare(
        "SELECT id, display_name, media_type, byte_len, content_sha256, content_text
         FROM chat_attachments
         WHERE message_id = ?1
         ORDER BY rowid ASC",
    )?;

    let mut rows = stmt.query(params![thread_id.to_string()])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let id_str: String = row.get(0)?;
        let id = Uuid::parse_str(&id_str).map_err(|_| ChatStoreError::StorageUnavailable)?;
        let status_str: String = row.get(6)?;
        let status =
            ChatMessageStatus::parse(&status_str).ok_or(ChatStoreError::StorageUnavailable)?;

        let receipt_summary = match row.get::<_, Option<String>>(9)? {
            Some(proof) => {
                let priced_raw: Option<i64> = row.get(12)?;
                Some(ChatReceiptSummary {
                    proof,
                    model_id: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                    tier: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                    priced_micros: priced_raw.and_then(|v| u64::try_from(v).ok()),
                    input_tokens: row.get(13)?,
                    output_tokens: row.get(14)?,
                })
            }
            None => None,
        };

        let turn_id_raw: Option<String> = row.get(15)?;
        let turn_id = turn_id_raw.and_then(|s| Uuid::parse_str(&s).ok());
        let reasoning_content: Option<String> = row.get(16)?;
        let tool_calls_raw: Option<String> = row.get(17)?;
        let tool_calls: Option<Vec<ToolCallView>> = tool_calls_raw
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok());
        let tool_call_id: Option<String> = row.get(18)?;
        let tool = match tool_call_id {
            Some(call_id) => Some(ToolResultView {
                tool_call_id: call_id,
                name: row.get::<_, Option<String>>(19)?.unwrap_or_default(),
                class: row.get::<_, Option<String>>(20)?.unwrap_or_default(),
                target: row.get(21)?,
                outcome: row.get::<_, Option<String>>(22)?.unwrap_or_default(),
            }),
            None => None,
        };

        let mut attachments = Vec::new();
        let mut attachment_contents = Vec::new();
        let mut att_rows = att_stmt.query(params![id.to_string()])?;
        while let Some(att_row) = att_rows.next()? {
            let att_id_str: String = att_row.get(0)?;
            let att_id =
                Uuid::parse_str(&att_id_str).map_err(|_| ChatStoreError::StorageUnavailable)?;
            let display_name: String = att_row.get(1)?;
            let media_type: String = att_row.get(2)?;
            let byte_len_raw: i64 = att_row.get(3)?;
            let content_sha256: String = att_row.get(4)?;
            let content_text: String = att_row.get(5)?;
            attachments.push(ChatAttachmentView {
                id: att_id,
                display_name: display_name.clone(),
                media_type,
                byte_len: u64::try_from(byte_len_raw).unwrap_or(0),
                content_sha256: Some(content_sha256),
            });
            attachment_contents.push((display_name, content_text));
        }

        out.push(ChatMessageWithAttachments {
            message: ChatMessage {
                id,
                seq: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                model_id: row.get(4)?,
                tier: row.get(5)?,
                status,
                error_label: row.get(7)?,
                created_at: row.get(8)?,
                attachments,
                receipt_summary,
                turn_id,
                tool_calls,
                tool,
            },
            attachment_contents,
            reasoning_content,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone)]
struct EphemeralMessage {
    id: Uuid,
    seq: i64,
    role: String,
    content: String,
    model_id: Option<String>,
    tier: Option<String>,
    status: ChatMessageStatus,
    error_label: Option<String>,
    created_at: String,
    attachments: Vec<ValidatedAttachment>,
    receipt: Option<ChatReceipt>,
    turn_id: Option<Uuid>,
    reasoning_content: Option<String>,
    tool_calls: Option<Vec<ToolCallView>>,
    tool: Option<ToolResultView>,
}

#[derive(Debug, Clone)]
struct EphemeralThread {
    id: Uuid,
    title: String,
    model_id: String,
    tier: String,
    pinned: bool,
    enabled_tools: Vec<ToolGroup>,
    created_at: String,
    updated_at: String,
    next_seq: i64,
    messages: Vec<EphemeralMessage>,
    versions: Vec<versions::EphemeralVersion>,
}

impl EphemeralThread {
    fn summary(&self) -> ChatThreadSummary {
        let last_proof = self
            .messages
            .iter()
            .rev()
            .find_map(|m| m.receipt.as_ref().map(|r| r.proof.clone()));
        ChatThreadSummary {
            id: self.id,
            title: self.title.clone(),
            model_id: self.model_id.clone(),
            tier: self.tier.clone(),
            pinned: self.pinned,
            collect_trace: false,
            temporary: true,
            enabled_tools: self.enabled_tools.clone(),
            message_count: self.messages.len() as i64,
            created_at: self.created_at.clone(),
            updated_at: self.updated_at.clone(),
            last_proof,
        }
    }

    fn messages_with_attachments(&self) -> Vec<ChatMessageWithAttachments> {
        self.messages
            .iter()
            .map(|m| ChatMessageWithAttachments {
                message: ChatMessage {
                    id: m.id,
                    seq: m.seq,
                    role: m.role.clone(),
                    content: m.content.clone(),
                    model_id: m.model_id.clone(),
                    tier: m.tier.clone(),
                    status: m.status,
                    error_label: m.error_label.clone(),
                    created_at: m.created_at.clone(),
                    attachments: m
                        .attachments
                        .iter()
                        .map(ValidatedAttachment::to_view)
                        .collect(),
                    receipt_summary: m.receipt.as_ref().map(ChatReceipt::to_summary),
                    turn_id: m.turn_id,
                    tool_calls: m.tool_calls.clone(),
                    tool: m.tool.clone(),
                },
                attachment_contents: m
                    .attachments
                    .iter()
                    .map(|a| (a.display_name.clone(), a.content_text.clone()))
                    .collect(),
                reasoning_content: m.reasoning_content.clone(),
            })
            .collect()
    }
}

/// RAM-only store for `temporary: true` chat threads.
///
/// Leaf lock (`std::sync::Mutex`), capped at [`MAX_EPHEMERAL_THREADS`], never
/// writes to disk, and rejects `collect_trace: true`.
#[derive(Default)]
pub struct EphemeralStore {
    threads: Mutex<HashMap<String, EphemeralThread>>,
}

impl std::fmt::Debug for EphemeralStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EphemeralStore").finish_non_exhaustive()
    }
}

impl EphemeralStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, EphemeralThread>> {
        self.threads
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Create an in-memory temporary thread. At [`MAX_EPHEMERAL_THREADS`]
    /// evicts the least recently updated thread that is idle: never one
    /// `is_streaming` reports active, nor one holding a `'streaming'`
    /// message. Returns `None` (create refused) when every thread is busy.
    pub fn create_thread(
        &self,
        model_id: &str,
        tier: &str,
        is_streaming: &dyn Fn(Uuid) -> bool,
    ) -> Option<ChatThreadSummary> {
        let mut map = self.lock();
        if map.len() >= MAX_EPHEMERAL_THREADS {
            let oldest_idle = map
                .iter()
                .filter(|(_, t)| {
                    !is_streaming(t.id)
                        && !t
                            .messages
                            .iter()
                            .any(|m| m.status == ChatMessageStatus::Streaming)
                })
                .min_by(|(_, a), (_, b)| a.updated_at.cmp(&b.updated_at))
                .map(|(k, _)| k.clone());
            map.remove(&oldest_idle?);
        }
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        let thread = EphemeralThread {
            id,
            title: DEFAULT_THREAD_TITLE.to_string(),
            model_id: model_id.to_string(),
            tier: tier.to_string(),
            pinned: false,
            enabled_tools: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
            next_seq: 1,
            messages: Vec::new(),
            versions: Vec::new(),
        };
        let summary = thread.summary();
        map.insert(id.to_string(), thread);
        Some(summary)
    }

    #[must_use]
    pub fn contains_thread(&self, thread_id: Uuid) -> bool {
        self.lock().contains_key(&thread_id.to_string())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    #[must_use]
    pub fn get_thread_summary(&self, thread_id: Uuid) -> Option<ChatThreadSummary> {
        self.lock()
            .get(&thread_id.to_string())
            .map(EphemeralThread::summary)
    }

    #[must_use]
    pub fn get_thread(&self, thread_id: Uuid) -> Option<(ChatThreadSummary, Vec<ChatMessage>)> {
        let map = self.lock();
        let thread = map.get(&thread_id.to_string())?;
        let messages = thread
            .messages_with_attachments()
            .into_iter()
            .map(|m| m.message)
            .collect();
        Some((thread.summary(), messages))
    }

    #[must_use]
    pub fn get_thread_with_attachment_contents(
        &self,
        thread_id: Uuid,
    ) -> Option<(ChatThreadSummary, Vec<ChatMessageWithAttachments>)> {
        let map = self.lock();
        let thread = map.get(&thread_id.to_string())?;
        Some((thread.summary(), thread.messages_with_attachments()))
    }

    /// Update an ephemeral thread. Hard-rejects `collect_trace == Some(true)`.
    pub fn update_thread(
        &self,
        thread_id: Uuid,
        title: Option<&str>,
        model_id: Option<&str>,
        tier: Option<&str>,
        pinned: Option<bool>,
        collect_trace: Option<bool>,
    ) -> Result<Option<ChatThreadSummary>, ChatStoreError> {
        if collect_trace == Some(true) {
            return Err(ChatStoreError::TemporaryCannotCollect);
        }
        let mut map = self.lock();
        let Some(thread) = map.get_mut(&thread_id.to_string()) else {
            return Ok(None);
        };
        if let Some(raw_title) = title {
            thread.title = validate_thread_title(raw_title)?;
        }
        if let Some(model) = model_id {
            thread.model_id = model.to_string();
        }
        if let Some(next_tier) = tier {
            thread.tier = next_tier.to_string();
        }
        if let Some(pin) = pinned {
            thread.pinned = pin;
        }
        thread.updated_at = now_rfc3339();
        Ok(Some(thread.summary()))
    }

    pub fn delete_thread(&self, thread_id: Uuid) -> bool {
        self.lock().remove(&thread_id.to_string()).is_some()
    }

    pub fn append_turn(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        user_content: &str,
        attachments: &[ValidatedAttachment],
        model_id: &str,
        tier: &str,
    ) -> Result<(Uuid, Uuid), ChatStoreError> {
        let mut map = self.lock();
        let thread = map
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?;
        let now = now_rfc3339();
        let is_first = thread.messages.is_empty();
        let user_id = Uuid::new_v4();
        let assistant_id = Uuid::new_v4();
        let user_seq = thread.next_seq;
        let assistant_seq = user_seq + 1;
        thread.next_seq = assistant_seq + 1;

        thread.messages.push(EphemeralMessage {
            id: user_id,
            seq: user_seq,
            role: "user".to_string(),
            content: user_content.to_string(),
            model_id: None,
            tier: None,
            status: ChatMessageStatus::Complete,
            error_label: None,
            created_at: now.clone(),
            attachments: attachments.to_vec(),
            receipt: None,
            turn_id: Some(turn_id),
            reasoning_content: None,
            tool_calls: None,
            tool: None,
        });
        thread.messages.push(EphemeralMessage {
            id: assistant_id,
            seq: assistant_seq,
            role: "assistant".to_string(),
            content: String::new(),
            model_id: Some(model_id.to_string()),
            tier: Some(tier.to_string()),
            status: ChatMessageStatus::Streaming,
            error_label: None,
            created_at: now.clone(),
            attachments: Vec::new(),
            receipt: None,
            turn_id: Some(turn_id),
            reasoning_content: None,
            tool_calls: None,
            tool: None,
        });

        if is_first && thread.title == DEFAULT_THREAD_TITLE {
            let source = if !user_content.trim().is_empty() {
                user_content
            } else {
                attachments
                    .first()
                    .map(|a| a.display_name.as_str())
                    .unwrap_or("")
            };
            thread.title = derive_thread_title(source);
        }
        thread.model_id = model_id.to_string();
        thread.tier = tier.to_string();
        thread.updated_at = now;
        Ok((user_id, assistant_id))
    }

    pub fn prepare_regenerate(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        regenerate_message_id: Uuid,
        model_id: &str,
        tier: &str,
    ) -> Result<(Uuid, Uuid), ChatStoreError> {
        let mut map = self.lock();
        let thread = map
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?;
        let Some(pos) = thread
            .messages
            .iter()
            .position(|m| m.id == regenerate_message_id)
        else {
            return Err(ChatStoreError::MessageNotFound);
        };
        if thread.messages[pos].role != "assistant" {
            return Err(ChatStoreError::InvalidParams);
        }
        let target_seq = thread.messages[pos].seq;
        let user_id = thread.messages[..pos]
            .iter()
            .rev()
            .find(|m| m.role == "user")
            .map(|m| m.id)
            .ok_or(ChatStoreError::InvalidParams)?;

        thread.begin_regenerate(pos);
        let assistant_id = Uuid::new_v4();
        let now = now_rfc3339();
        thread.messages.push(EphemeralMessage {
            id: assistant_id,
            seq: target_seq,
            role: "assistant".to_string(),
            content: String::new(),
            model_id: Some(model_id.to_string()),
            tier: Some(tier.to_string()),
            status: ChatMessageStatus::Streaming,
            error_label: None,
            created_at: now.clone(),
            attachments: Vec::new(),
            receipt: None,
            turn_id: Some(turn_id),
            reasoning_content: None,
            tool_calls: None,
            tool: None,
        });
        thread.next_seq = target_seq + 1;
        thread.model_id = model_id.to_string();
        thread.tier = tier.to_string();
        thread.updated_at = now;
        Ok((user_id, assistant_id))
    }

    pub fn finalize_assistant_message(
        &self,
        thread_id: Uuid,
        message_id: Uuid,
        content: &str,
        status: ChatMessageStatus,
        error_label: Option<&str>,
    ) -> bool {
        let mut map = self.lock();
        let Some(thread) = map.get_mut(&thread_id.to_string()) else {
            return false;
        };
        let Some(msg) = thread.messages.iter_mut().find(|m| m.id == message_id) else {
            return false;
        };
        msg.content = content.to_string();
        msg.status = status;
        msg.error_label = error_label.map(str::to_string);
        if status == ChatMessageStatus::Complete {
            thread.keep_regenerated();
        }
        thread.updated_at = now_rfc3339();
        true
    }

    pub fn finalize_assistant_tool_calls(
        &self,
        message_id: Uuid,
        content: &str,
        reasoning: Option<&str>,
        calls: &[ToolCallView],
    ) -> Result<(), ChatStoreError> {
        let mut map = self.lock();
        for thread in map.values_mut() {
            if let Some(msg) = thread.messages.iter_mut().find(|m| m.id == message_id) {
                msg.content = content.to_string();
                msg.reasoning_content = reasoning.map(str::to_string);
                msg.tool_calls = Some(calls.to_vec());
                msg.status = ChatMessageStatus::Complete;
                msg.error_label = None;
                thread.updated_at = now_rfc3339();
                return Ok(());
            }
        }
        Err(ChatStoreError::MessageNotFound)
    }

    pub fn append_tool_result(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        view: &ToolResultView,
        content: &str,
    ) -> Result<ChatMessage, ChatStoreError> {
        let mut map = self.lock();
        let thread = map
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?;
        let seq = thread.next_seq;
        thread.next_seq = seq + 1;
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        thread.messages.push(EphemeralMessage {
            id,
            seq,
            role: "tool".to_string(),
            content: content.to_string(),
            model_id: None,
            tier: None,
            status: ChatMessageStatus::Complete,
            error_label: None,
            created_at: now.clone(),
            attachments: Vec::new(),
            receipt: None,
            turn_id: Some(turn_id),
            reasoning_content: None,
            tool_calls: None,
            tool: Some(view.clone()),
        });
        thread.updated_at = now.clone();
        Ok(ChatMessage {
            id,
            seq,
            role: "tool".to_string(),
            content: content.to_string(),
            model_id: None,
            tier: None,
            status: ChatMessageStatus::Complete,
            error_label: None,
            created_at: now,
            attachments: Vec::new(),
            receipt_summary: None,
            turn_id: Some(turn_id),
            tool_calls: None,
            tool: Some(view.clone()),
        })
    }

    pub fn append_assistant_placeholder(
        &self,
        thread_id: Uuid,
        turn_id: Uuid,
        model_id: &str,
        tier: &str,
    ) -> Result<Uuid, ChatStoreError> {
        let mut map = self.lock();
        let thread = map
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?;
        let seq = thread.next_seq;
        thread.next_seq = seq + 1;
        let id = Uuid::new_v4();
        let now = now_rfc3339();
        thread.messages.push(EphemeralMessage {
            id,
            seq,
            role: "assistant".to_string(),
            content: String::new(),
            model_id: Some(model_id.to_string()),
            tier: Some(tier.to_string()),
            status: ChatMessageStatus::Streaming,
            error_label: None,
            created_at: now.clone(),
            attachments: Vec::new(),
            receipt: None,
            turn_id: Some(turn_id),
            reasoning_content: None,
            tool_calls: None,
            tool: None,
        });
        thread.updated_at = now;
        Ok(id)
    }

    pub fn set_enabled_tools(
        &self,
        thread_id: Uuid,
        groups: &[ToolGroup],
    ) -> Result<(), ChatStoreError> {
        let mut map = self.lock();
        let thread = map
            .get_mut(&thread_id.to_string())
            .ok_or(ChatStoreError::ThreadNotFound)?;
        thread.enabled_tools = groups.to_vec();
        thread.updated_at = now_rfc3339();
        Ok(())
    }

    #[must_use]
    pub fn get_turn_earlier_receipts(&self, message_id: Uuid) -> Vec<ChatReceiptSummary> {
        let map = self.lock();
        for thread in map.values() {
            if let Some(target) = thread.messages.iter().find(|m| m.id == message_id) {
                let Some(turn_id) = target.turn_id else {
                    return Vec::new();
                };
                return thread
                    .messages
                    .iter()
                    .filter(|m| {
                        m.turn_id == Some(turn_id) && m.role == "assistant" && m.seq < target.seq
                    })
                    .filter_map(|m| m.receipt.as_ref().map(ChatReceipt::to_summary))
                    .collect();
            }
        }
        Vec::new()
    }

    pub fn save_receipt(&self, thread_id: Uuid, receipt: &ChatReceipt) -> bool {
        let clean = receipt.clone().sanitized();
        let mut map = self.lock();
        let Some(thread) = map.get_mut(&thread_id.to_string()) else {
            return false;
        };
        let shown = thread
            .messages
            .iter()
            .position(|m| m.id == clean.message_id);
        let msg = match shown {
            Some(at) => Some(&mut thread.messages[at]),
            None => thread.parked_message(clean.message_id),
        };
        let Some(msg) = msg else {
            return false;
        };
        msg.receipt = Some(clean);
        true
    }

    #[must_use]
    pub fn get_receipt(&self, message_id: Uuid) -> Option<ChatReceipt> {
        let map = self.lock();
        for thread in map.values() {
            if let Some(msg) = thread.messages.iter().find(|m| m.id == message_id) {
                if let Some(receipt) = &msg.receipt {
                    return Some(receipt.clone().sanitized());
                }
            }
        }
        None
    }

    /// Drop every ephemeral thread immediately (e.g. on daemon shutdown).
    pub fn clear(&self) {
        self.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tier_lookup(_model: &str) -> String {
        "near_ai".to_string()
    }

    #[test]
    fn opens_sqlite_with_wal_0600_foreign_keys_and_user_version_1() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir.path()).unwrap();

        let conn = store.lock().unwrap();
        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1);

        let user_version: i64 = conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))
            .unwrap();
        assert_eq!(user_version, SCHEMA_VERSION);

        for table in [
            "chat_threads",
            "chat_messages",
            "chat_attachments",
            "chat_receipts",
            "chat_trace_exports",
        ] {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 1, "missing table {table}");
        }
        for index in ["idx_chat_threads_updated", "idx_chat_messages_thread_seq"] {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    [index],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 1, "missing index {index}");
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::symlink_metadata(store.db_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_db_or_sidecar() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere.sqlite");
        fs::write(&target, b"").unwrap();
        symlink(&target, dir.path().join(DAEMON_CHAT_DB_FILE)).unwrap();
        assert_eq!(
            ChatStore::open_in_dir(dir.path()).unwrap_err(),
            ChatStoreError::StorageUnavailable
        );

        let dir2 = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir2.path()).unwrap();
        drop(store);
        let wal_target = dir2.path().join("other-wal");
        fs::write(&wal_target, b"").unwrap();
        let wal_path = dir2.path().join(format!("{DAEMON_CHAT_DB_FILE}-wal"));
        let _ = fs::remove_file(&wal_path);
        symlink(&wal_target, &wal_path).unwrap();
        assert_eq!(
            ChatStore::open_in_dir(dir2.path()).unwrap_err(),
            ChatStoreError::StorageUnavailable
        );
    }

    #[test]
    fn refuses_unknown_newer_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = ChatStore::open_in_dir(dir.path()).unwrap();
            let conn = store.lock().unwrap();
            conn.pragma_update(None, "user_version", 99).unwrap();
        }
        assert_eq!(
            ChatStore::open_in_dir(dir.path()).unwrap_err(),
            ChatStoreError::StorageUnavailable
        );
    }

    #[test]
    fn persistent_thread_crud_pagination_search_and_cascade_delete() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir.path()).unwrap();

        let t1 = store
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let t2 = store
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let t3 = store
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();

        assert!(!t1.collect_trace);
        assert!(!t1.temporary);
        assert_eq!(t1.title, "New chat");

        let att = validate_attachments(&[ChatAttachmentInput {
            display_name: "/Users/alice/secret/notes.txt".to_string(),
            media_type: "text/plain".to_string(),
            content_text: Some("hello attachment".to_string()),
            path: None,
        }])
        .unwrap();
        assert_eq!(att[0].display_name, "notes.txt");

        let (_u1, a1) = store
            .append_turn(
                t1.id,
                Uuid::new_v4(),
                "First line title for quantum widget\nsecond line",
                &att,
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        assert!(
            store
                .finalize_assistant_message(
                    t1.id,
                    a1,
                    "Quantum answer body",
                    ChatMessageStatus::Complete,
                    None,
                )
                .unwrap()
        );

        store
            .update_thread(
                t2.id,
                Some("Pinned chat"),
                None,
                Some(true),
                None,
                &tier_lookup,
            )
            .unwrap();
        store
            .update_thread(t3.id, Some("Third chat"), None, None, None, &tier_lookup)
            .unwrap();

        // Pinned thread sorts first, cursor pagination advances without overlap.
        let (page1, cursor1) = store.list_threads(None, 2, None, &tier_lookup).unwrap();
        assert_eq!(page1.len(), 2);
        assert_eq!(page1[0].id, t2.id);
        assert!(cursor1.is_some());

        let (page2, cursor2) = store
            .list_threads(None, 2, cursor1.as_deref(), &tier_lookup)
            .unwrap();
        assert_eq!(page2.len(), 1);
        assert!(cursor2.is_none());
        let listed_ids: Vec<Uuid> = page1.iter().chain(page2.iter()).map(|t| t.id).collect();
        assert!(listed_ids.contains(&t1.id));
        assert!(listed_ids.contains(&t2.id));
        assert!(listed_ids.contains(&t3.id));

        // Search matches both title and message content.
        let (found_title, _) = store
            .list_threads(Some("quantum widget"), 10, None, &tier_lookup)
            .unwrap();
        assert_eq!(found_title.len(), 1);
        assert_eq!(found_title[0].id, t1.id);

        let (found_body, _) = store
            .list_threads(Some("Quantum answer"), 10, None, &tier_lookup)
            .unwrap();
        assert_eq!(found_body.len(), 1);
        assert_eq!(found_body[0].id, t1.id);

        // Receipt sanitization: non-verified proof strips quote_sha256 & mrtd.
        let gateway_receipt = ChatReceipt {
            message_id: a1,
            chat_id: Some("chatcmpl-1".to_string()),
            ledger_row_id: Some((1_i64 << 48) + 7),
            model_id: "Qwen/Qwen3.8-27B".to_string(),
            tier: "near_ai".to_string(),
            proof: "gateway_only".to_string(),
            signature_kind: Some("gateway".to_string()),
            signing_algo: Some("ed25519".to_string()),
            signing_address: None,
            quote_sha256: Some("deadbeef".to_string()),
            mrtd: Some("cafebabe".to_string()),
            request_sha256: Some("reqhash".to_string()),
            response_sha256: Some("resphash".to_string()),
            input_tokens: Some(10),
            output_tokens: Some(20),
            priced_micros: Some(500),
            verified_at: None,
        };
        store.save_receipt(&gateway_receipt).unwrap();
        let read_gw = store.get_receipt(a1).unwrap().unwrap();
        assert!(read_gw.quote_sha256.is_none());
        assert!(read_gw.mrtd.is_none());

        // Verified proof preserves quote_sha256 & mrtd.
        let mut verified_receipt = gateway_receipt;
        verified_receipt.proof = "verified".to_string();
        verified_receipt.signature_kind = Some("provider_tee".to_string());
        store.save_receipt(&verified_receipt).unwrap();
        let read_v = store.get_receipt(a1).unwrap().unwrap();
        assert_eq!(read_v.quote_sha256.as_deref(), Some("deadbeef"));
        assert_eq!(read_v.mrtd.as_deref(), Some("cafebabe"));

        // Regenerate truncates and replaces the assistant message.
        let (_u_prev, a2) = store
            .prepare_regenerate(t1.id, Uuid::new_v4(), a1, "Qwen/Qwen3.8-27B", "near_ai")
            .unwrap();
        assert_ne!(a1, a2);
        assert!(store.get_receipt(a1).unwrap().is_none());

        // Delete cascades cleanly.
        assert!(store.delete_thread(t1.id).unwrap().is_some());
        assert!(store.get_thread(t1.id, &tier_lookup).unwrap().is_none());
        assert!(store.delete_thread(t1.id).unwrap().is_none());
    }

    /// A deleted chat's text must not survive on disk in freed pages or in
    /// the WAL (`secure_delete` plus a truncating checkpoint).
    #[test]
    fn deleted_thread_text_leaves_no_bytes_in_db_or_wal() {
        let dir = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir.path()).unwrap();
        let marker = "zq-deleted-chat-marker-7f3a9c";
        let t = store
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let (_u, a) = store
            .append_turn(
                t.id,
                Uuid::new_v4(),
                marker,
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        store
            .finalize_assistant_message(t.id, a, marker, ChatMessageStatus::Complete, None)
            .unwrap();
        assert!(store.delete_thread(t.id).unwrap().is_some());

        for name in [
            DAEMON_CHAT_DB_FILE.to_string(),
            format!("{DAEMON_CHAT_DB_FILE}-wal"),
        ] {
            let bytes = fs::read(dir.path().join(&name)).unwrap_or_default();
            assert!(
                !bytes.windows(marker.len()).any(|w| w == marker.as_bytes()),
                "deleted chat text survived in {name}"
            );
        }
    }

    #[test]
    fn ephemeral_store_writes_zero_files_caps_at_16_and_refuses_collect_trace() {
        let dir = tempfile::tempdir().unwrap();
        let ephemeral = EphemeralStore::new();

        let idle = |_: Uuid| false;
        let t = ephemeral
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", &idle)
            .unwrap();
        assert!(t.temporary);
        assert!(!t.collect_trace);

        assert_eq!(
            ephemeral
                .update_thread(t.id, None, None, None, None, Some(true))
                .unwrap_err(),
            ChatStoreError::TemporaryCannotCollect
        );

        let (_u, a) = ephemeral
            .append_turn(
                t.id,
                Uuid::new_v4(),
                "Secret temporary prompt",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        assert!(ephemeral.finalize_assistant_message(
            t.id,
            a,
            "Secret temporary reply",
            ChatMessageStatus::Complete,
            None,
        ));

        let receipt = ChatReceipt {
            message_id: a,
            chat_id: Some("chatcmpl-temp".to_string()),
            ledger_row_id: Some((1_i64 << 48) + 1),
            model_id: "Qwen/Qwen3.8-27B".to_string(),
            tier: "near_ai".to_string(),
            proof: "verified".to_string(),
            signature_kind: Some("provider_tee".to_string()),
            signing_algo: Some("ed25519".to_string()),
            signing_address: None,
            quote_sha256: Some("abc".to_string()),
            mrtd: Some("def".to_string()),
            request_sha256: None,
            response_sha256: None,
            input_tokens: Some(5),
            output_tokens: Some(7),
            priced_micros: Some(12),
            verified_at: None,
        };
        assert!(ephemeral.save_receipt(t.id, &receipt));
        assert_eq!(ephemeral.get_receipt(a).unwrap().proof, "verified");

        // A thread mid-stream (its assistant message still 'streaming') is
        // the oldest, yet is never evicted by the cap.
        let streaming = ephemeral
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", &idle)
            .unwrap();
        ephemeral
            .append_turn(
                streaming.id,
                Uuid::new_v4(),
                "in flight",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();

        // Cap at MAX_EPHEMERAL_THREADS.
        for _ in 0..(MAX_EPHEMERAL_THREADS + 5) {
            ephemeral
                .create_thread("Qwen/Qwen3.8-27B", "near_ai", &idle)
                .unwrap();
        }
        assert_eq!(ephemeral.len(), MAX_EPHEMERAL_THREADS);
        assert!(ephemeral.contains_thread(streaming.id));

        // Every thread reported streaming: create is refused, nothing evicted.
        assert!(
            ephemeral
                .create_thread("Qwen/Qwen3.8-27B", "near_ai", &|_| true)
                .is_none()
        );
        assert_eq!(ephemeral.len(), MAX_EPHEMERAL_THREADS);

        // Zero disk writes anywhere in state dir.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn attachment_validation_enforces_size_count_basename_and_file_safety() {
        // Basename sanitization strips directories and rejects traversal/control chars.
        assert_eq!(sanitize_display_name("/etc/passwd").unwrap(), "passwd");
        assert_eq!(
            sanitize_display_name(r"C:\Users\bob\file.rs").unwrap(),
            "file.rs"
        );
        assert_eq!(
            sanitize_display_name("..").unwrap_err(),
            ChatStoreError::AttachmentInvalid
        );
        assert_eq!(
            sanitize_display_name("bad\nname.txt").unwrap_err(),
            ChatStoreError::AttachmentInvalid
        );

        // Single attachment over 256 KiB rejected.
        let oversized = "x".repeat(MAX_ATTACHMENT_BYTES + 1);
        assert_eq!(
            validate_attachments(&[ChatAttachmentInput {
                display_name: "big.txt".to_string(),
                media_type: "text/plain".to_string(),
                content_text: Some(oversized),
                path: None,
            }])
            .unwrap_err(),
            ChatStoreError::AttachmentTooLarge
        );

        // Total turn attachments over 1 MiB rejected (5 x 220 KiB > 1 MiB).
        let chunk = "a".repeat(220 * 1024);
        let five: Vec<ChatAttachmentInput> = (0..5)
            .map(|i| ChatAttachmentInput {
                display_name: format!("part-{i}.txt"),
                media_type: "text/plain".to_string(),
                content_text: Some(chunk.clone()),
                path: None,
            })
            .collect();
        assert_eq!(
            validate_attachments(&five).unwrap_err(),
            ChatStoreError::AttachmentTooLarge
        );

        // More than 8 attachments rejected.
        let nine: Vec<ChatAttachmentInput> = (0..9)
            .map(|i| ChatAttachmentInput {
                display_name: format!("f{i}.txt"),
                media_type: "text/plain".to_string(),
                content_text: Some("ok".to_string()),
                path: None,
            })
            .collect();
        assert_eq!(
            validate_attachments(&nine).unwrap_err(),
            ChatStoreError::AttachmentTooLarge
        );

        // Reading a real UTF-8 file via `open_import_file` works; symlinks & non-UTF-8 fail.
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("sample.rs");
        fs::write(&good, b"fn main() {}\n").unwrap();
        let ok = validate_attachments(&[ChatAttachmentInput {
            display_name: good.to_string_lossy().into_owned(),
            media_type: "text/plain".to_string(),
            content_text: None,
            path: Some(good.to_string_lossy().into_owned()),
        }])
        .unwrap();
        assert_eq!(ok[0].display_name, "sample.rs");
        assert_eq!(ok[0].content_text, "fn main() {}\n");

        let binary = dir.path().join("bin.dat");
        fs::write(&binary, [0xff_u8, 0xfe, 0x00]).unwrap();
        assert_eq!(
            validate_attachments(&[ChatAttachmentInput {
                display_name: "bin.dat".to_string(),
                media_type: "text/plain".to_string(),
                content_text: None,
                path: Some(binary.to_string_lossy().into_owned()),
            }])
            .unwrap_err(),
            ChatStoreError::AttachmentInvalid
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = dir.path().join("link.rs");
            symlink(&good, &link).unwrap();
            assert_eq!(
                validate_attachments(&[ChatAttachmentInput {
                    display_name: "link.rs".to_string(),
                    media_type: "text/plain".to_string(),
                    content_text: None,
                    path: Some(link.to_string_lossy().into_owned()),
                }])
                .unwrap_err(),
                ChatStoreError::AttachmentInvalid
            );
        }
    }

    #[test]
    fn migrates_v1_database_to_v2_keeping_rows() {
        const V1_SCHEMA: &str = r#"
CREATE TABLE chat_threads (
    id             TEXT PRIMARY KEY,
    title          TEXT NOT NULL,
    model_id       TEXT NOT NULL,
    pinned         INTEGER NOT NULL DEFAULT 0,
    collect_trace  INTEGER NOT NULL DEFAULT 0,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE TABLE chat_messages (
    id             TEXT PRIMARY KEY,
    thread_id      TEXT NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
    seq            INTEGER NOT NULL,
    role           TEXT NOT NULL,
    content        TEXT NOT NULL,
    model_id       TEXT,
    tier           TEXT,
    status         TEXT NOT NULL,
    error_label    TEXT,
    created_at     TEXT NOT NULL,
    UNIQUE(thread_id, seq)
);
CREATE TABLE chat_attachments (
    id             TEXT PRIMARY KEY,
    message_id     TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    display_name   TEXT NOT NULL,
    media_type     TEXT NOT NULL,
    byte_len       INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    content_text   TEXT NOT NULL
);
CREATE TABLE chat_receipts (
    message_id      TEXT PRIMARY KEY REFERENCES chat_messages(id) ON DELETE CASCADE,
    chat_id         TEXT,
    ledger_row_id   INTEGER,
    model_id        TEXT NOT NULL,
    tier            TEXT NOT NULL,
    proof_status    TEXT NOT NULL,
    signature_kind  TEXT,
    signing_algo    TEXT,
    signing_address TEXT,
    quote_sha256    TEXT,
    mrtd            TEXT,
    request_sha256  TEXT,
    response_sha256 TEXT,
    input_tokens    INTEGER,
    output_tokens   INTEGER,
    priced_micros   INTEGER,
    verified_at     TEXT
);
CREATE TABLE chat_trace_exports (
    thread_id         TEXT PRIMARY KEY REFERENCES chat_threads(id) ON DELETE CASCADE,
    last_exported_seq INTEGER NOT NULL,
    staged_filename   TEXT NOT NULL,
    exported_at       TEXT NOT NULL
);
"#;
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join(DAEMON_CHAT_DB_FILE);
        let thread_id = Uuid::new_v4();
        let u_id = Uuid::new_v4();
        let a_id = Uuid::new_v4();
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(V1_SCHEMA).unwrap();
            conn.pragma_update(None, "user_version", 1_i64).unwrap();
            conn.execute(
                "INSERT INTO chat_threads (id, title, model_id, pinned, collect_trace, created_at, updated_at)
                 VALUES (?1, 'Legacy chat', 'Qwen/Qwen3.8-27B', 0, 0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
                params![thread_id.to_string()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO chat_messages (id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at)
                 VALUES (?1, ?2, 1, 'user', 'hi', NULL, NULL, 'complete', NULL, '2026-12-01T00:00:01Z')",
                params![u_id.to_string(), thread_id.to_string()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO chat_messages (id, thread_id, seq, role, content, model_id, tier, status, error_label, created_at)
                 VALUES (?1, ?2, 2, 'assistant', 'hello', 'Qwen/Qwen3.8-27B', 'near_ai', 'complete', NULL, '2026-12-01T00:00:02Z')",
                params![a_id.to_string(), thread_id.to_string()],
            )
            .unwrap();
        }

        let store = ChatStore::open_in_dir(dir.path()).unwrap();
        {
            let conn = store.lock().unwrap();
            let uv: i64 = conn
                .query_row("PRAGMA user_version;", [], |r| r.get(0))
                .unwrap();
            assert_eq!(uv, 2);
        }
        let (summary, msgs) = store.get_thread(thread_id, &tier_lookup).unwrap().unwrap();
        assert_eq!(summary.title, "Legacy chat");
        assert!(summary.enabled_tools.is_empty());
        assert_eq!(msgs.len(), 2);
        assert!(msgs[0].turn_id.is_none());
        assert!(msgs[1].turn_id.is_none());
        assert_eq!(msgs[0].content, "hi");
        assert_eq!(msgs[1].content, "hello");
    }

    #[test]
    fn replay_drops_tool_calls_without_results_and_keeps_complete_rounds() {
        use crate::daemon::chat::stream::build_openai_messages;

        let dir = tempfile::tempdir().unwrap();
        let store = ChatStore::open_in_dir(dir.path()).unwrap();
        let t = store
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();

        // Case 1: Complete round with 2 calls + reasoning + 2 tool rows.
        let turn1 = Uuid::new_v4();
        let (_u1, a1) = store
            .append_turn(
                t.id,
                turn1,
                "check files",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        store
            .finalize_assistant_tool_calls(
                a1,
                "",
                Some("Let me inspect both files."),
                &[
                    ToolCallView {
                        id: "call_1".into(),
                        name: "read_file".into(),
                        arguments: r#"{"folder":"abcd1234","path":"a.txt"}"#.into(),
                    },
                    ToolCallView {
                        id: "call_2".into(),
                        name: "read_file".into(),
                        arguments: r#"{"folder":"abcd1234","path":"b.txt"}"#.into(),
                    },
                ],
            )
            .unwrap();
        store
            .append_tool_result(
                t.id,
                turn1,
                &ToolResultView {
                    tool_call_id: "call_1".into(),
                    name: "read_file".into(),
                    class: "read".into(),
                    target: Some("proj".into()),
                    outcome: "ran".into(),
                },
                "1: alpha",
            )
            .unwrap();
        store
            .append_tool_result(
                t.id,
                turn1,
                &ToolResultView {
                    tool_call_id: "call_2".into(),
                    name: "read_file".into(),
                    class: "read".into(),
                    target: Some("proj".into()),
                    outcome: "cancelled".into(),
                },
                "The call was cancelled.",
            )
            .unwrap();

        // Case 2: Orphaned round with 2 calls but only 1 tool row (dropped).
        let turn2 = Uuid::new_v4();
        let (_u2, a2) = store
            .append_turn(t.id, turn2, "do more", &[], "Qwen/Qwen3.8-27B", "near_ai")
            .unwrap();
        store
            .finalize_assistant_tool_calls(
                a2,
                "",
                None,
                &[
                    ToolCallView {
                        id: "orphan_1".into(),
                        name: "read_file".into(),
                        arguments: "{}".into(),
                    },
                    ToolCallView {
                        id: "orphan_2".into(),
                        name: "read_file".into(),
                        arguments: "{}".into(),
                    },
                ],
            )
            .unwrap();
        store
            .append_tool_result(
                t.id,
                turn2,
                &ToolResultView {
                    tool_call_id: "orphan_1".into(),
                    name: "read_file".into(),
                    class: "read".into(),
                    target: None,
                    outcome: "ran".into(),
                },
                "partial",
            )
            .unwrap();

        let (_, history) = store
            .get_thread_with_attachment_contents(t.id, &tier_lookup)
            .unwrap()
            .unwrap();
        let replayed = build_openai_messages(&history, Uuid::nil());

        // Expect: user1, assistant1 (with reasoning + 2 tool_calls), tool(call_1), tool(call_2), user2.
        // assistant2 and orphan_1 must be dropped.
        assert_eq!(replayed.len(), 5);
        assert_eq!(replayed[0]["role"], "user");
        assert_eq!(replayed[1]["role"], "assistant");
        assert_eq!(
            replayed[1]["reasoning_content"],
            "Let me inspect both files."
        );
        assert_eq!(replayed[1]["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(replayed[1]["tool_calls"][0]["type"], "function");
        assert_eq!(
            replayed[1]["tool_calls"][0]["function"]["name"],
            "read_file"
        );
        assert_eq!(replayed[2]["role"], "tool");
        assert_eq!(replayed[2]["tool_call_id"], "call_1");
        assert_eq!(replayed[3]["role"], "tool");
        assert_eq!(replayed[3]["tool_call_id"], "call_2");
        assert_eq!(replayed[3]["content"], "The call was cancelled.");
        assert_eq!(replayed[4]["role"], "user");
        assert_eq!(replayed[4]["content"], "do more");
    }
}
