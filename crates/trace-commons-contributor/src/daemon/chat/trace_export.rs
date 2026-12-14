//! Opt-in Letta Trajectory v1 JSONL exporter for Near AI Gateway Chat.
//!
//! Privacy invariants:
//! - `collect_trace` is strictly opt-in (`false` by default on every thread).
//! - Temporary threads are hard-rejected with
//!   [`ChatStoreError::TemporaryCannotCollect`] (`"chat-temporary-cannot-collect"`).
//! - Staged files land in `<state_dir>/<TRAJECTORY_STAGING_SUBDIR>/gateway-chat-{thread_id}.jsonl`
//!   via `config::write_atomic_0600` and are discovered by `TrajectorySource`,
//!   which the watcher always holds at `ProjectMode::NotifyOnly` (never auto-armed).
//! - Turning `collect_trace` off or deleting a thread unlinks the staged `.jsonl`
//!   and marks any still-`Pending` queue entry `Superseded`.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use super::store::{
    ChatMessageStatus, ChatMessageWithAttachments, ChatStoreError, ChatThreadSummary,
    ChatTraceExportRecord, format_user_content_with_attachments,
};
use crate::config::{ConfigStore, write_atomic_0600};
use crate::daemon::ipc::{DaemonShared, EVENT_QUEUE_CHANGED};
use crate::daemon::queue::QueueState;
use crate::source::{SOURCE_GATEWAY_CHAT, TRAJECTORY_STAGING_SUBDIR};

const STAGE_FILE_PREFIX: &str = "gateway-chat-";
const STAGE_FILE_SUFFIX: &str = ".jsonl";
const REASON_CHAT_TRACE_UNSTAGED: &str = "chat-trace-unstaged";

/// Canonical staged filename for a persistent thread: `gateway-chat-{thread_id}.jsonl`.
#[must_use]
pub fn staged_filename_for(thread_id: Uuid) -> String {
    format!("{STAGE_FILE_PREFIX}{thread_id}{STAGE_FILE_SUFFIX}")
}

/// Full path of a thread's staged trajectory file inside the state directory.
#[must_use]
pub fn staged_path_for(store: &ConfigStore, thread_id: Uuid) -> PathBuf {
    store
        .dir()
        .join(TRAJECTORY_STAGING_SUBDIR)
        .join(staged_filename_for(thread_id))
}

fn ensure_staging_dir(dir: &Path) -> Result<(), ChatStoreError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(ChatStoreError::StorageUnavailable);
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).map_err(|_| ChatStoreError::StorageUnavailable)?;
        }
        Err(_) => return Err(ChatStoreError::StorageUnavailable),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|_| ChatStoreError::StorageUnavailable)?;
    }
    Ok(())
}

/// Build Letta Trajectory v1 JSONL for completed turns in `thread`.
///
/// Includes `reasoning`, assistant `tool_calls` (`{id, name, args}`), and
/// `tool` result records, applying the same orphan-dropping rule as
/// `stream::build_openai_messages` so incomplete tool rounds never reach a
/// staged file. Returns `Ok(None)` when no exportable records exist.
/// Hard-rejects `temporary` threads.
pub fn build_trajectory_jsonl(
    thread: &ChatThreadSummary,
    messages: &[ChatMessageWithAttachments],
) -> Result<Option<(String, i64)>, ChatStoreError> {
    use std::collections::{HashMap, HashSet};

    if thread.temporary {
        return Err(ChatStoreError::TemporaryCannotCollect);
    }

    // Index all tool result rows by `tool_call_id`.
    let mut answered_call_ids: HashSet<&str> = HashSet::new();
    for entry in messages {
        if entry.message.role == "tool" {
            if let Some(tool) = entry.message.tool.as_ref() {
                answered_call_ids.insert(tool.tool_call_id.as_str());
            }
        }
    }

    // Keep only assistant tool-call rows whose calls all have matching tool rows.
    let mut kept_call_ids: HashSet<&str> = HashSet::new();
    let mut assistant_keep: HashMap<Uuid, bool> = HashMap::new();
    for entry in messages {
        if entry.message.role != "assistant" {
            continue;
        }
        if let Some(calls) = entry.message.tool_calls.as_ref().filter(|c| !c.is_empty()) {
            let status_ok = matches!(
                entry.message.status,
                ChatMessageStatus::Complete | ChatMessageStatus::Cancelled
            );
            let all_answered = calls
                .iter()
                .all(|c| answered_call_ids.contains(c.id.as_str()));
            let keep = status_ok && all_answered;
            assistant_keep.insert(entry.message.id, keep);
            if keep {
                for c in calls {
                    kept_call_ids.insert(c.id.as_str());
                }
            }
        }
    }

    let mut records: Vec<String> = Vec::new();
    let mut last_seq = 0_i64;

    for entry in messages {
        match entry.message.role.as_str() {
            "user" => {
                if entry.message.status != ChatMessageStatus::Complete {
                    continue;
                }
                let content = format_user_content_with_attachments(
                    &entry.message.content,
                    &entry.attachment_contents,
                );
                let rec = json!({
                    "role": "user",
                    "content": content,
                    "timestamp": entry.message.created_at,
                });
                records.push(
                    serde_json::to_string(&rec).map_err(|_| ChatStoreError::StorageUnavailable)?,
                );
                last_seq = last_seq.max(entry.message.seq);
            }
            "assistant" => {
                if let Some(calls) = entry.message.tool_calls.as_ref().filter(|c| !c.is_empty()) {
                    if !assistant_keep
                        .get(&entry.message.id)
                        .copied()
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    if let Some(reasoning) =
                        entry.reasoning_content.as_deref().filter(|r| !r.is_empty())
                    {
                        let r_rec = json!({
                            "role": "reasoning",
                            "content": reasoning,
                            "timestamp": entry.message.created_at,
                        });
                        records.push(
                            serde_json::to_string(&r_rec)
                                .map_err(|_| ChatStoreError::StorageUnavailable)?,
                        );
                    }
                    if !entry.message.content.is_empty() {
                        let text_rec = json!({
                            "role": "assistant",
                            "content": entry.message.content,
                            "timestamp": entry.message.created_at,
                        });
                        records.push(
                            serde_json::to_string(&text_rec)
                                .map_err(|_| ChatStoreError::StorageUnavailable)?,
                        );
                    }
                    let wire_calls: Vec<serde_json::Value> = calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "name": c.name,
                                "args": c.arguments,
                            })
                        })
                        .collect();
                    let call_rec = json!({
                        "role": "assistant",
                        "tool_calls": wire_calls,
                        "timestamp": entry.message.created_at,
                    });
                    records.push(
                        serde_json::to_string(&call_rec)
                            .map_err(|_| ChatStoreError::StorageUnavailable)?,
                    );
                    last_seq = last_seq.max(entry.message.seq);
                } else {
                    if entry.message.status != ChatMessageStatus::Complete {
                        continue;
                    }
                    if let Some(reasoning) =
                        entry.reasoning_content.as_deref().filter(|r| !r.is_empty())
                    {
                        let r_rec = json!({
                            "role": "reasoning",
                            "content": reasoning,
                            "timestamp": entry.message.created_at,
                        });
                        records.push(
                            serde_json::to_string(&r_rec)
                                .map_err(|_| ChatStoreError::StorageUnavailable)?,
                        );
                    }
                    let rec = json!({
                        "role": "assistant",
                        "content": entry.message.content,
                        "timestamp": entry.message.created_at,
                    });
                    records.push(
                        serde_json::to_string(&rec)
                            .map_err(|_| ChatStoreError::StorageUnavailable)?,
                    );
                    last_seq = last_seq.max(entry.message.seq);
                }
            }
            "tool" => {
                let Some(tool) = entry.message.tool.as_ref() else {
                    continue;
                };
                if !kept_call_ids.contains(tool.tool_call_id.as_str()) {
                    continue;
                }
                let rec = json!({
                    "role": "tool",
                    "tool_call_id": tool.tool_call_id,
                    "content": entry.message.content,
                    "timestamp": entry.message.created_at,
                });
                records.push(
                    serde_json::to_string(&rec).map_err(|_| ChatStoreError::StorageUnavailable)?,
                );
                last_seq = last_seq.max(entry.message.seq);
            }
            _ => {}
        }
    }

    if records.is_empty() {
        return Ok(None);
    }

    let meta = json!({
        "role": "meta",
        "source": SOURCE_GATEWAY_CHAT,
        "model": thread.model_id,
        "timestamp": thread.created_at,
    });
    let mut lines = Vec::with_capacity(records.len() + 1);
    lines.push(serde_json::to_string(&meta).map_err(|_| ChatStoreError::StorageUnavailable)?);
    lines.extend(records);

    let mut body = lines.join("\n");
    body.push('\n');
    Ok(Some((body, last_seq)))
}

/// Atomically write the staged trajectory JSONL file (`0600`) for a
/// non-temporary thread with completed turns.
pub fn stage_thread_file(
    store: &ConfigStore,
    thread: &ChatThreadSummary,
    messages: &[ChatMessageWithAttachments],
) -> Result<Option<(PathBuf, ChatTraceExportRecord)>, ChatStoreError> {
    if thread.temporary {
        return Err(ChatStoreError::TemporaryCannotCollect);
    }
    let Some((jsonl, last_exported_seq)) = build_trajectory_jsonl(thread, messages)? else {
        return Ok(None);
    };

    let staging_dir = store.dir().join(TRAJECTORY_STAGING_SUBDIR);
    ensure_staging_dir(&staging_dir)?;

    let staged_filename = staged_filename_for(thread.id);
    let staged_path = staging_dir.join(&staged_filename);

    // Never follow or overwrite a symlink in the staging directory.
    if let Ok(meta) = fs::symlink_metadata(&staged_path) {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(ChatStoreError::StorageUnavailable);
        }
    }

    write_atomic_0600(&staging_dir, &staged_path, jsonl.as_bytes())
        .map_err(|_| ChatStoreError::StorageUnavailable)?;

    let record = ChatTraceExportRecord {
        thread_id: thread.id,
        last_exported_seq,
        staged_filename,
        exported_at: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    };
    Ok(Some((staged_path, record)))
}

/// Remove the staged trajectory JSONL file for `thread_id`, if present.
///
/// Validates that `staged_filename` (if provided) matches the canonical
/// `gateway-chat-{thread_id}.jsonl` name and never follows symlinks.
pub fn unstage_thread_file(
    store: &ConfigStore,
    thread_id: Uuid,
    staged_filename: Option<&str>,
) -> Result<PathBuf, ChatStoreError> {
    let expected = staged_filename_for(thread_id);
    if let Some(given) = staged_filename {
        if given != expected {
            return Err(ChatStoreError::StorageUnavailable);
        }
    }
    let staging_dir = store.dir().join(TRAJECTORY_STAGING_SUBDIR);
    let staged_path = staging_dir.join(&expected);

    match fs::symlink_metadata(&staging_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(staged_path),
        Err(_) => return Err(ChatStoreError::StorageUnavailable),
        Ok(m) if !m.is_dir() || m.file_type().is_symlink() => {
            return Err(ChatStoreError::StorageUnavailable);
        }
        Ok(_) => {}
    }

    match fs::symlink_metadata(&staged_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(ChatStoreError::StorageUnavailable),
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => {
            return Err(ChatStoreError::StorageUnavailable);
        }
        Ok(_) => {
            fs::remove_file(&staged_path).map_err(|_| ChatStoreError::StorageUnavailable)?;
        }
    }

    Ok(staged_path)
}

fn run_scoped_watcher_pass(shared: &DaemonShared, staged_path: &PathBuf) {
    let fut = crate::daemon::watcher::tick_paths(
        shared,
        Utc::now(),
        std::slice::from_ref(staged_path),
        &|source, path| source.session_at(path).ok().flatten(),
    );
    // `watcher::tick_paths` executes synchronously inside `daemon::run_blocking`
    // with no inner `.await`, and its `SessionAt<'_>` parameter (`&dyn Fn`) is
    // not `Sync`, so polling it synchronously avoids holding a `!Send` value
    // across an `.await` in `serve_connection` / `run_stream`.
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut fut = std::pin::pin!(fut);
    let _ = std::future::Future::poll(fut.as_mut(), &mut cx);
}

/// Stage a non-temporary thread's completed turns and trigger a scoped
/// watcher pass so Monitor -> `Traces` discovers it (`NotifyOnly` always).
pub async fn stage_and_notify(
    shared: &DaemonShared,
    thread: &ChatThreadSummary,
    messages: &[ChatMessageWithAttachments],
) -> Result<Option<ChatTraceExportRecord>, ChatStoreError> {
    let Some((staged_path, record)) = stage_thread_file(&shared.store, thread, messages)? else {
        return Ok(None);
    };
    // Best-effort scoped watcher pass; staging has already succeeded on disk
    // and the periodic watcher pass also discovers TRAJECTORY_STAGING_SUBDIR.
    run_scoped_watcher_pass(shared, &staged_path);
    Ok(Some(record))
}

/// Remove the staged trajectory JSONL file for `thread_id` and mark any
/// still-`Pending` queue entry for that staged path `Superseded`.
///
/// Entries that the contributor already approved or uploaded are left alone
/// (already-submitted history uses the existing `withdraw` flow).
pub fn unstage_and_supersede(
    shared: &DaemonShared,
    thread_id: Uuid,
    staged_filename: Option<&str>,
) -> Result<(), ChatStoreError> {
    let staged_path = unstage_thread_file(&shared.store, thread_id, staged_filename)?;

    let decisions_before = shared.decisions_owed_value();
    let changed = {
        let mut queue = shared
            .queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pending_ids: Vec<Uuid> = queue
            .all()
            .iter()
            .filter(|e| e.state == QueueState::Pending && e.path == staged_path)
            .map(|e| e.entry_id)
            .collect();
        for entry_id in &pending_ids {
            queue.set_state(
                *entry_id,
                QueueState::Superseded,
                Some(REASON_CHAT_TRACE_UNSTAGED.to_string()),
            );
        }
        if !pending_ids.is_empty() {
            let _ = queue.save(&shared.store);
            true
        } else {
            false
        }
    };

    if changed {
        shared.publish(EVENT_QUEUE_CHANGED, json!({}));
        shared.publish_if_decisions_owed_changed(decisions_before);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::chat::store::ChatMessage;

    fn sample_thread(temporary: bool) -> ChatThreadSummary {
        ChatThreadSummary {
            id: Uuid::new_v4(),
            title: "Test thread".to_string(),
            model_id: "Qwen/Qwen3.8-27B".to_string(),
            tier: "near_ai".to_string(),
            pinned: false,
            collect_trace: !temporary,
            temporary,
            enabled_tools: Vec::new(),
            message_count: 2,
            created_at: "2026-12-04T12:00:00Z".to_string(),
            updated_at: "2026-12-04T12:01:00Z".to_string(),
            last_proof: Some("verified".to_string()),
        }
    }

    fn sample_messages() -> Vec<ChatMessageWithAttachments> {
        vec![
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 1,
                    role: "user".to_string(),
                    content: "Explain this snippet".to_string(),
                    model_id: None,
                    tier: None,
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-04T12:00:01Z".to_string(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: None,
                    tool_calls: None,
                    tool: None,
                },
                attachment_contents: vec![(
                    "lib.rs".to_string(),
                    "pub fn add(a: i32, b: i32) -> i32 { a + b }".to_string(),
                )],
                reasoning_content: None,
            },
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 2,
                    role: "assistant".to_string(),
                    content: "It sums two 32-bit integers.".to_string(),
                    model_id: Some("Qwen/Qwen3.8-27B".to_string()),
                    tier: Some("near_ai".to_string()),
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-04T12:00:05Z".to_string(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: None,
                    tool_calls: None,
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
            // Incomplete streaming turn must not be exported.
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 3,
                    role: "assistant".to_string(),
                    content: "partial...".to_string(),
                    model_id: Some("Qwen/Qwen3.8-27B".to_string()),
                    tier: Some("near_ai".to_string()),
                    status: ChatMessageStatus::Streaming,
                    error_label: None,
                    created_at: "2026-12-04T12:00:10Z".to_string(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: None,
                    tool_calls: None,
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
        ]
    }

    #[test]
    fn hard_rejects_temporary_threads_with_chat_temporary_cannot_collect() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let temp_thread = sample_thread(true);
        let msgs = sample_messages();

        let err = stage_thread_file(&store, &temp_thread, &msgs).unwrap_err();
        assert_eq!(err, ChatStoreError::TemporaryCannotCollect);
        assert_eq!(err.label(), "chat-temporary-cannot-collect");
        assert!(!store.dir().join(TRAJECTORY_STAGING_SUBDIR).exists());
    }

    #[test]
    fn stages_valid_letta_v1_jsonl_with_attachments_and_unstages_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let thread = sample_thread(false);
        let msgs = sample_messages();

        let (staged_path, record) = stage_thread_file(&store, &thread, &msgs)
            .unwrap()
            .expect("staged");
        assert_eq!(record.thread_id, thread.id);
        assert_eq!(record.last_exported_seq, 2);
        assert_eq!(record.staged_filename, staged_filename_for(thread.id));
        assert!(staged_path.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::symlink_metadata(&staged_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        // Round-trip through the real Letta Trajectory v1 parser.
        let bytes = fs::read(&staged_path).unwrap();
        let parsed = crate::source::trajectory::parse_trajectory(&bytes).unwrap();
        assert_eq!(parsed.source, SOURCE_GATEWAY_CHAT);
        assert_eq!(parsed.model.as_deref(), Some("Qwen/Qwen3.8-27B"));
        assert_eq!(parsed.events.len(), 2);
        let user_text = parsed.events[0].content.as_deref().unwrap();
        assert!(user_text.contains("Explain this snippet"));
        assert!(user_text.contains("[Attachment: lib.rs]"));
        assert!(user_text.contains("pub fn add"));
        assert_eq!(
            parsed.events[1].content.as_deref(),
            Some("It sums two 32-bit integers.")
        );

        // Unstaging deletes the file and is idempotent.
        unstage_thread_file(&store, thread.id, Some(&record.staged_filename)).unwrap();
        assert!(!staged_path.exists());
        unstage_thread_file(&store, thread.id, None).unwrap();
    }

    #[test]
    fn returns_none_when_thread_has_no_completed_turns() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let thread = sample_thread(false);
        assert!(stage_thread_file(&store, &thread, &[]).unwrap().is_none());
        assert!(!staged_path_for(&store, thread.id).exists());
    }

    #[test]
    fn exported_tool_turn_parses_with_the_trajectory_adapter() {
        use crate::daemon::chat::store::{ToolCallView, ToolResultView};
        use crate::source::SessionEventKind;

        let thread = sample_thread(false);
        let turn_id = Uuid::new_v4();
        let messages = vec![
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 1,
                    role: "user".into(),
                    content: "Read foo.txt".into(),
                    model_id: None,
                    tier: None,
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-08T00:00:01Z".into(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: Some(turn_id),
                    tool_calls: None,
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 2,
                    role: "assistant".into(),
                    content: String::new(),
                    model_id: Some("Qwen/Qwen3.8-27B".into()),
                    tier: Some("near_ai".into()),
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-08T00:00:02Z".into(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: Some(turn_id),
                    tool_calls: Some(vec![ToolCallView {
                        id: "call_1".into(),
                        name: "read_file".into(),
                        arguments: r#"{"folder":"12345678","path":"foo.txt"}"#.into(),
                    }]),
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: Some("Need to read foo.txt first.".into()),
            },
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 3,
                    role: "tool".into(),
                    content: "1: hello".into(),
                    model_id: None,
                    tier: None,
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-08T00:00:03Z".into(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: Some(turn_id),
                    tool_calls: None,
                    tool: Some(ToolResultView {
                        tool_call_id: "call_1".into(),
                        name: "read_file".into(),
                        class: "read".into(),
                        target: Some("ws".into()),
                        outcome: "ran".into(),
                    }),
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 4,
                    role: "assistant".into(),
                    content: "foo.txt says hello.".into(),
                    model_id: Some("Qwen/Qwen3.8-27B".into()),
                    tier: Some("near_ai".into()),
                    status: ChatMessageStatus::Complete,
                    error_label: None,
                    created_at: "2026-12-08T00:00:04Z".into(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: Some(turn_id),
                    tool_calls: None,
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
            // Orphaned tool call with no tool row: must be omitted.
            ChatMessageWithAttachments {
                message: ChatMessage {
                    id: Uuid::new_v4(),
                    seq: 5,
                    role: "assistant".into(),
                    content: String::new(),
                    model_id: Some("Qwen/Qwen3.8-27B".into()),
                    tier: Some("near_ai".into()),
                    status: ChatMessageStatus::Cancelled,
                    error_label: None,
                    created_at: "2026-12-08T00:00:05Z".into(),
                    attachments: vec![],
                    receipt_summary: None,
                    turn_id: Some(Uuid::new_v4()),
                    tool_calls: Some(vec![ToolCallView {
                        id: "orphan_call".into(),
                        name: "read_file".into(),
                        arguments: "{}".into(),
                    }]),
                    tool: None,
                },
                attachment_contents: vec![],
                reasoning_content: None,
            },
        ];

        let (jsonl, _) = build_trajectory_jsonl(&thread, &messages).unwrap().unwrap();
        assert!(!jsonl.contains("orphan_call"));
        let parsed = crate::source::trajectory::parse_trajectory(jsonl.as_bytes()).unwrap();
        let kinds: Vec<SessionEventKind> = parsed.events.iter().map(|e| e.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                SessionEventKind::User,
                SessionEventKind::Reasoning,
                SessionEventKind::ToolCall,
                SessionEventKind::ToolResult,
                SessionEventKind::Assistant,
            ]
        );
    }
}
