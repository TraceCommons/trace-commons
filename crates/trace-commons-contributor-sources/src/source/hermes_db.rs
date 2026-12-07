//! Bounded, read-only reader for Hermes Agent's SQLite `state.db`.
//!
//! Only `sessions` and `messages` tables are queried; `.env`, platform tokens,
//! and memory stores are never opened. By default (`ChannelPolicy::CliOnly`),
//! personal messaging gateway sessions (Telegram, Discord, Slack, WhatsApp,
//! Signal, cron) are excluded so private chats are never collected unless
//! explicitly opted in.

use super::{
    SOURCE_HERMES, SessionEvent, SessionEventKind, SessionRef, SessionTooLarge, SessionTranscript,
    TraceSource,
};
use anyhow::{Result, anyhow, bail};
use chrono::DateTime;
use rusqlite::{Connection, OpenFlags, Transaction};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime},
};

const BYTE_BUDGET: u64 = 16 * 1024 * 1024;
const RECORD_BUDGET: u64 = 100_000;
const SESSION_BUDGET: usize = 65_536;
const DB: &str = "state.db";
/// Progress callbacks (one per 1000 VM instructions) allowed per session.
const WORK_BUDGET: u32 = 10_000;

/// Controls which Hermes session `source` channels may be discovered and loaded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChannelPolicy {
    /// Default privacy boundary: only local interactive CLI/TUI sessions.
    /// Excludes messaging gateways (`telegram`, `discord`, `slack`, `whatsapp`,
    /// `signal`, `gateway`, `cron`, etc.).
    #[default]
    CliOnly,
    /// Explicit channel allowlist (case-insensitive, e.g. `["cli", "discord"]`).
    AllowChannels(Vec<String>),
}

impl ChannelPolicy {
    pub fn allows(&self, source: &str) -> bool {
        let normalized = source.trim().to_ascii_lowercase();
        match self {
            Self::CliOnly => matches!(normalized.as_str(), "" | "cli" | "terminal" | "tui"),
            Self::AllowChannels(allowed) => allowed
                .iter()
                .any(|item| item.trim().eq_ignore_ascii_case(&normalized)),
        }
    }
}

pub fn conventional_root(home: &Path, env: impl Fn(&str) -> Option<String>) -> PathBuf {
    if let Some(p) = env("HERMES_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return p;
    }
    #[cfg(windows)]
    {
        if let Some(local) = env("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            let candidate = local.join("hermes");
            if candidate.is_dir() || !home.join(".hermes").is_dir() {
                return candidate;
            }
        }
    }
    home.join(".hermes")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b':')
}

pub fn accepts_path(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root.join(DB).as_path())
        && path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(valid_id)
}

fn sql<T>(result: rusqlite::Result<T>) -> Result<T> {
    result.map_err(|_| anyhow!("hermes-database-unreadable"))
}

fn checked_file(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => bail!("hermes-database-unsafe-path"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => bail!("hermes-database-unreadable"),
    }
}

fn sidecars(root: &Path) -> Result<bool> {
    let wal = checked_file(&root.join("state.db-wal"))?;
    let shm = checked_file(&root.join("state.db-shm"))?;
    if wal.as_ref().is_some_and(|m| m.len() > 0) && shm.is_none() {
        bail!("hermes-database-wal-unavailable");
    }
    Ok(wal.is_some() || shm.is_some())
}

fn immutable_uri(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    #[cfg(windows)]
    let text = {
        let text = text.strip_prefix(r"\\?\").unwrap_or(text);
        if text.starts_with(r"\\") || text.starts_with("UNC\\") {
            return None;
        }
        format!("/{}", text.replace('\\', "/"))
    };
    let mut uri = String::from("file:");
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri.push_str("?immutable=1");
    Some(uri)
}

struct Reader {
    conn: Connection,
    work: Arc<AtomicU32>,
    snapshot: Option<(PathBuf, u64, SystemTime)>,
}

impl Reader {
    fn finish(self) -> Result<()> {
        drop(self.conn);
        if let Some((path, len, modified)) = self.snapshot {
            let now = checked_file(&path)?.ok_or_else(|| anyhow!("hermes-database-busy"))?;
            if now.len() != len || now.modified().ok() != Some(modified) {
                bail!("hermes-database-busy");
            }
        }
        Ok(())
    }
}

fn open(root: &Path) -> Result<Option<Reader>> {
    let path = root.join(DB);
    let Some(before) = checked_file(&path)? else {
        return Ok(None);
    };
    let has_sidecars = sidecars(root)?;
    let (mut conn, snapshot) = if !has_sidecars && let Some(uri) = immutable_uri(&path) {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI;
        let conn = sql(Connection::open_with_flags(uri, flags))?;
        let modified = before
            .modified()
            .map_err(|_| anyhow!("hermes-database-unreadable"))?;
        (conn, Some((path, before.len(), modified)))
    } else {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = sql(Connection::open_with_flags(&path, flags))?;
        (conn, None)
    };
    sql(conn.busy_timeout(Duration::from_millis(250)))?;
    sql(conn.pragma_update(None, "query_only", "ON"))?;
    let work = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&work);
    sql(conn.progress_handler(
        1000,
        Some(move || counter.fetch_add(1, Ordering::Relaxed) >= WORK_BUDGET),
    ))?;
    Ok(Some(Reader {
        conn,
        work,
        snapshot,
    }))
}

fn schema(tx: &Transaction<'_>) -> Result<()> {
    for table in ["sessions", "messages"] {
        let exists: i64 = sql(tx.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |r| r.get(0),
        ))?;
        if exists == 0 {
            bail!("hermes-database-schema-unsupported");
        }
    }
    Ok(())
}

fn epoch_to_datetime(seconds: f64) -> Option<DateTime<chrono::Utc>> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let secs = seconds.trunc() as i64;
    let nanos = ((seconds.fract()) * 1_000_000_000.0).round() as u32;
    DateTime::from_timestamp(secs, nanos.min(999_999_999))
}

fn bounds(tx: &Transaction<'_>, id: &str) -> Result<(u64, u64)> {
    let (bytes, count): (i64, i64) = sql(tx.query_row(
        "SELECT COALESCE(SUM(
            COALESCE(length(CAST(content AS BLOB)), 0)
            + COALESCE(length(CAST(tool_calls AS BLOB)), 0)
            + COALESCE(length(CAST(reasoning AS BLOB)), 0)
            + COALESCE(length(CAST(reasoning_content AS BLOB)), 0)
        ), 0), count(*) FROM messages WHERE session_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    ))?;
    Ok((bytes.max(0) as u64, count.max(0) as u64))
}

fn reference(
    tx: &Transaction<'_>,
    root: &Path,
    id: &str,
    policy: &ChannelPolicy,
) -> Result<Option<SessionRef>> {
    let (source_channel, started_at, ended_at, last_msg_ts): (
        String,
        f64,
        Option<f64>,
        Option<f64>,
    ) = sql(tx.query_row(
        "SELECT COALESCE(source, ''), started_at, ended_at,
                (SELECT max(timestamp) FROM messages WHERE session_id=?1)
             FROM sessions WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ))?;
    if !policy.allows(&source_channel) {
        return Ok(None);
    }
    let (bytes, _count) = bounds(tx, id)?;
    let started = epoch_to_datetime(started_at)
        .ok_or_else(|| anyhow!("hermes-database-invalid-timestamp"))?;
    let modified = last_msg_ts
        .or(ended_at)
        .and_then(epoch_to_datetime)
        .unwrap_or(started);
    Ok(Some(SessionRef {
        source: SOURCE_HERMES,
        declared_source: None,
        path: root.join(DB).join(id),
        project: Some("hermes".to_owned()),
        cwd: None,
        started_at: Some(started),
        size_bytes: bytes,
        group_modified_at: Some(modified),
        group_member_count: 0,
    }))
}

pub fn discover(root: &Path, policy: &ChannelPolicy) -> Result<Vec<SessionRef>> {
    let Some(mut reader) = open(root)? else {
        return Ok(Vec::new());
    };
    let work = Arc::clone(&reader.work);
    let refs = {
        let tx = sql(reader.conn.transaction())?;
        schema(&tx)?;
        let count: u64 = sql(tx.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0)))?;
        if count > SESSION_BUDGET as u64 {
            bail!("hermes-database-session-budget");
        }
        let ids: Vec<String> = {
            let mut stmt = sql(tx.prepare(
                "SELECT id FROM sessions WHERE typeof(id)='text' AND length(CAST(id AS BLOB))<=256 ORDER BY id",
            ))?;
            let rows = sql(stmt.query_map([], |r| r.get::<_, String>(0)))?;
            sql(rows.collect::<rusqlite::Result<_>>())?
        };
        let mut refs = Vec::new();
        for id in ids.iter().filter(|id| valid_id(id)) {
            work.store(0, Ordering::Relaxed);
            if let Ok(Some(found)) = reference(&tx, root, id, policy) {
                refs.push(found);
            }
        }
        refs
    };
    reader.finish()?;
    Ok(refs)
}

pub fn load(
    root: &Path,
    reference: &SessionRef,
    policy: &ChannelPolicy,
) -> Result<SessionTranscript> {
    if reference.source != SOURCE_HERMES || !accepts_path(root, &reference.path) {
        bail!("hermes-database-outside-root");
    }
    let id = reference
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| anyhow!("hermes-database-invalid-id"))?;
    let mut reader = open(root)?.ok_or_else(|| anyhow!("hermes-database-unavailable"))?;
    let transcript = read_session(&mut reader.conn, root, id, policy)?;
    reader.finish()?;
    Ok(transcript)
}

fn read_session(
    conn: &mut Connection,
    root: &Path,
    id: &str,
    policy: &ChannelPolicy,
) -> Result<SessionTranscript> {
    let tx = sql(conn.transaction())?;
    schema(&tx)?;
    let (source_channel, model, started_at): (String, Option<String>, f64) = sql(tx.query_row(
        "SELECT COALESCE(source, ''), model, started_at FROM sessions WHERE id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ))?;
    if !policy.allows(&source_channel) {
        bail!("hermes-database-channel-excluded");
    }
    let (bytes, count) = bounds(&tx, id)?;
    if count > RECORD_BUDGET {
        bail!("hermes-database-record-budget");
    }
    if bytes > BYTE_BUDGET {
        return Err(SessionTooLarge {
            label: "hermes-database-too-large",
            declared_bytes: bytes,
            budget_bytes: BYTE_BUDGET,
        }
        .into());
    }
    let _current = self::reference(&tx, root, id, policy)?
        .ok_or_else(|| anyhow!("hermes-database-channel-excluded"))?;

    let mut hasher = Sha256::new();
    hasher.update(b"hermes-state-db-v1\0");
    hasher.update(id.as_bytes());
    hasher.update(b"\0");
    hasher.update(source_channel.as_bytes());
    hasher.update(b"\0");

    let mut events = Vec::new();
    let mut stmt = sql(tx.prepare(
        "SELECT role, content, tool_call_id, tool_calls, tool_name, timestamp, reasoning, reasoning_content
         FROM messages WHERE session_id=?1 ORDER BY timestamp, id",
    ))?;
    let rows = sql(stmt.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, f64>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    }))?;

    for row in rows {
        let (role, content, tool_call_id, tool_calls, tool_name, ts, reasoning, reasoning_content) =
            sql(row)?;
        let timestamp = epoch_to_datetime(ts);
        hasher.update(role.as_bytes());
        hasher.update(b"\0");
        if let Some(c) = &content {
            hasher.update(c.as_bytes());
        }
        hasher.update(b"\0");
        if let Some(tc) = &tool_calls {
            hasher.update(tc.as_bytes());
        }
        hasher.update(b"\n");

        match role.as_str() {
            "system" => {
                // Skip system prompts (may carry SOUL.md or private memory).
            }
            "user" => {
                events.push(SessionEvent {
                    kind: SessionEventKind::User,
                    timestamp,
                    content,
                    ..Default::default()
                });
            }
            "assistant" => {
                let thought = reasoning
                    .filter(|s| !s.is_empty())
                    .or_else(|| reasoning_content.filter(|s| !s.is_empty()));
                if let Some(thought) = thought {
                    events.push(SessionEvent {
                        kind: SessionEventKind::Reasoning,
                        timestamp,
                        content: Some(thought),
                        ..Default::default()
                    });
                }
                if let Some(text) = content.filter(|s| !s.is_empty()) {
                    events.push(SessionEvent {
                        kind: SessionEventKind::Assistant,
                        timestamp,
                        content: Some(text),
                        ..Default::default()
                    });
                }
                if let Some(raw_calls) = tool_calls
                    && let Ok(Value::Array(calls)) = serde_json::from_str::<Value>(&raw_calls)
                {
                    for call in calls {
                        let call_id = call.get("id").and_then(Value::as_str).map(str::to_owned);
                        let function = call.get("function");
                        let name = function
                            .and_then(|f| f.get("name"))
                            .or_else(|| call.get("name"))
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        let args = function
                            .and_then(|f| f.get("arguments"))
                            .or_else(|| call.get("arguments"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        events.push(SessionEvent {
                            kind: SessionEventKind::ToolCall,
                            timestamp,
                            tool_name: name,
                            tool_call_id: call_id,
                            structured: args,
                            ..Default::default()
                        });
                    }
                }
            }
            "tool" => {
                events.push(SessionEvent {
                    kind: SessionEventKind::ToolResult,
                    timestamp,
                    content,
                    tool_name,
                    tool_call_id,
                    ..Default::default()
                });
            }
            _ => {
                events.push(SessionEvent {
                    kind: SessionEventKind::Opaque,
                    timestamp,
                    content,
                    ..Default::default()
                });
            }
        }
    }

    Ok(SessionTranscript {
        source: Cow::Borrowed(SOURCE_HERMES),
        agent_version: None,
        model,
        project: Some("hermes".to_owned()),
        cwd: None,
        started_at: epoch_to_datetime(started_at),
        session_hash: format!("sha256:{}", hex::encode(hasher.finalize())),
        conversation_id: Some(id.to_owned()),
        source_session: None,
        events,
        subagent_count: 0,
        subagents_dropped: 0,
        routing: Vec::new(),
        attested_call: None,
        attested_refusal: None,
    })
}

/// Native `TraceSource` for Hermes Agent's local `state.db`.
#[derive(Debug, Clone)]
pub struct HermesSource {
    root: PathBuf,
    policy: ChannelPolicy,
}

impl HermesSource {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            policy: ChannelPolicy::CliOnly,
        }
    }

    pub fn with_policy(root: PathBuf, policy: ChannelPolicy) -> Self {
        Self { root, policy }
    }

    pub fn default_root() -> PathBuf {
        super::conventional_root_on_this_machine(conventional_root)
    }
}

impl TraceSource for HermesSource {
    fn name(&self) -> &'static str {
        SOURCE_HERMES
    }

    fn discover(&self) -> Result<Vec<SessionRef>> {
        discover(&self.root, &self.policy)
    }

    fn discover_unopened(&self) -> Result<Vec<SessionRef>> {
        discover(&self.root, &self.policy)
    }

    fn load(&self, r: &SessionRef) -> Result<SessionTranscript> {
        load(&self.root, r, &self.policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_sample_db(root: &Path) -> Connection {
        let conn = Connection::open(root.join(DB)).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                source TEXT NOT NULL,
                user_id TEXT,
                model TEXT,
                started_at REAL NOT NULL,
                ended_at REAL
            );
            CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL,
                role TEXT NOT NULL,
                content TEXT,
                tool_call_id TEXT,
                tool_calls TEXT,
                tool_name TEXT,
                timestamp REAL NOT NULL,
                reasoning TEXT,
                reasoning_content TEXT
            );",
        )
        .unwrap();
        conn
    }

    #[test]
    fn cli_only_policy_discovers_cli_and_excludes_messaging_gateways() {
        let dir = tempfile::tempdir().unwrap();
        let conn = create_sample_db(dir.path());
        conn.execute(
            "INSERT INTO sessions (id, source, model, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            ("sess_cli_1", "cli", "deepseek-ai/DeepSeek-V3.1", 1730000000.0, 1730000100.0),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, source, model, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            ("sess_tg_1", "telegram", "deepseek-ai/DeepSeek-V3.1", 1730000200.0, 1730000300.0),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, source, model, started_at, ended_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            ("sess_dc_1", "discord", "deepseek-ai/DeepSeek-V3.1", 1730000400.0, 1730000500.0),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (session_id, role, content, timestamp) VALUES (?1, 'system', 'secret soul', 1730000001.0)",
            ["sess_cli_1"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (session_id, role, content, timestamp) VALUES (?1, 'user', 'fix the build', 1730000002.0)",
            ["sess_cli_1"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (session_id, role, content, tool_calls, timestamp, reasoning) VALUES (?1, 'assistant', 'Running tests', ?2, 1730000003.0, 'checking cargo')",
            (
                "sess_cli_1",
                r#"[{"id":"call_1","function":{"name":"bash","arguments":"{\"cmd\":\"cargo test\"}"}}]"#,
            ),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages (session_id, role, content, tool_call_id, tool_name, timestamp) VALUES (?1, 'tool', 'ok', 'call_1', 'bash', 1730000004.0)",
            ["sess_cli_1"],
        )
        .unwrap();
        drop(conn);

        let src = HermesSource::new(dir.path().to_path_buf());
        let refs = src.discover().unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].path, dir.path().join("state.db").join("sess_cli_1"));

        let transcript = src.load(&refs[0]).unwrap();
        assert_eq!(transcript.source, SOURCE_HERMES);
        assert_eq!(
            transcript.model.as_deref(),
            Some("deepseek-ai/DeepSeek-V3.1")
        );
        assert_eq!(transcript.conversation_id.as_deref(), Some("sess_cli_1"));
        // system prompt skipped; user + reasoning + assistant + tool_call + tool_result = 5 events
        assert_eq!(transcript.events.len(), 5);
        assert_eq!(transcript.events[0].kind, SessionEventKind::User);
        assert_eq!(transcript.events[1].kind, SessionEventKind::Reasoning);
        assert_eq!(transcript.events[2].kind, SessionEventKind::Assistant);
        assert_eq!(transcript.events[3].kind, SessionEventKind::ToolCall);
        assert_eq!(transcript.events[3].tool_name.as_deref(), Some("bash"));
        assert_eq!(transcript.events[3].tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(transcript.events[4].kind, SessionEventKind::ToolResult);
        assert_eq!(transcript.events[4].tool_call_id.as_deref(), Some("call_1"));

        // Explicit opt-in allows telegram without allowing discord.
        let opted = HermesSource::with_policy(
            dir.path().to_path_buf(),
            ChannelPolicy::AllowChannels(vec!["cli".into(), "telegram".into()]),
        );
        let opted_refs = opted.discover().unwrap();
        assert_eq!(opted_refs.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_state_db_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.db");
        std::fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join(DB)).unwrap();

        let err = discover(dir.path(), &ChannelPolicy::CliOnly).unwrap_err();
        assert!(err.to_string().contains("hermes-database-unsafe-path"));
    }
}
