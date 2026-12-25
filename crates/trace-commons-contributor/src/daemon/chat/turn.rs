//! Multi-round tool execution loop for Gateway Chat.
//!
//! Coordinates OpenAI Chat Completions streaming (`stream::run_round_trip`),
//! tool classification & write approvals (`tools::policy`), native `cap-std`
//! file tools (`tools::files`), Brave web search/fetch (`tools::web`), and the
//! GitHub hosted MCP client (`tools::mcp` + `tools::github`).

use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use uuid::Uuid;

use super::store::{ToolCallView, ToolResultView};
use super::stream::{
    RoundOutcome, StreamGuard, StreamJob, build_openai_messages, finish_cancelled_round,
    finish_error_round, publish_chat_event, run_round_trip, settle_final_round,
    spawn_round_receipt_binding,
};
use super::tools::files::{self, FILE_READ_TOOLS, FILE_WRITE_TOOLS, FilePreview};
use super::tools::folders::{self, ChatToolFolder};
use super::tools::github::{self, GITHUB_MCP_ENDPOINT, GITHUB_TOOLSETS};
use super::tools::mcp::McpSession;
use super::tools::policy::{APPROVAL_WAIT, Decision, Gate, GrantKey};
use super::tools::web;
use super::tools::{
    FILE_TOOL_TIMEOUT, MAX_CALLS_PER_ROUND, MAX_ROUND_TRIPS, NET_TOOL_TIMEOUT, ToolCallRequest,
    ToolClass, ToolContext, ToolGroup, ToolInvocation, ToolOutcome, ToolResult, cap_result,
    tool_definitions,
};
use super::{
    EVENT_CHAT_TOOL_APPROVAL_REQUESTED, EVENT_CHAT_TOOL_CALL_FINISHED, EVENT_CHAT_TOOL_CALL_STARTED,
};
use crate::daemon::ipc::DaemonShared;

/// Fixed content-free error label when upstream rejects `tools` for a model.
pub const ERR_CHAT_MODEL_NO_TOOLS: &str = "chat-model-no-tools";
/// Fixed content-free error label when a turn hits `MAX_ROUND_TRIPS`.
pub const ERR_CHAT_TOOL_ROUNDS_EXCEEDED: &str = "chat-tool-rounds-exceeded";
/// Fixed content-free error label when the OS credential store is unavailable.
pub const ERR_CHAT_TOOL_CREDENTIAL_UNAVAILABLE: &str = "chat-tool-credential-unavailable";

/// Run a full user turn: up to `MAX_ROUND_TRIPS` model round trips with
/// in-between tool execution and write approval waits.
pub(crate) async fn run_turn(shared: Arc<DaemonShared>, mut job: StreamJob) {
    let started = Instant::now();
    let guard = StreamGuard {
        shared: Arc::clone(&shared),
        stream_id: job.stream_id,
    };

    let mut github_session: Option<McpSession> = None;
    let mut github_tools_cache: Vec<(String, String, Value)> = Vec::new();

    for round in 0..MAX_ROUND_TRIPS {
        let folders = shared
            .settings
            .lock()
            .map(|s| s.chat_tool_folders.clone())
            .unwrap_or_default();
        let brave_key = if job.enabled_tools.contains(&ToolGroup::Web) {
            shared.chat.read_brave_key()
        } else {
            None
        };
        let github_token = if job.enabled_tools.contains(&ToolGroup::GitHub) {
            shared.chat.read_github_token()
        } else {
            None
        };

        // Lazily connect to GitHub MCP when enabled and a token is configured.
        if job.enabled_tools.contains(&ToolGroup::GitHub)
            && github_token.is_some()
            && github_session.is_none()
        {
            if let Some(tok) = github_token.as_deref() {
                if let Ok(mut sess) = McpSession::connect(
                    GITHUB_MCP_ENDPOINT,
                    tok,
                    &[("X-MCP-Toolsets", GITHUB_TOOLSETS)],
                )
                .await
                {
                    if let Ok(all_tools) = sess.list_tools().await {
                        github_tools_cache = github::offered(&all_tools)
                            .into_iter()
                            .map(|t| (t.name, t.description, t.input_schema))
                            .collect();
                        // A tool left out of the offer cannot be called by
                        // naming it either.
                        sess.restrict_tools(
                            github_tools_cache.iter().map(|(name, _, _)| name.clone()),
                        );
                        github_session = Some(sess);
                    }
                }
            }
        }

        let tools = if job.enabled_tools.is_empty() || shared.chat.is_model_no_tools(&job.model_id)
        {
            Vec::new()
        } else {
            let ctx = ToolContext {
                folders: folders
                    .iter()
                    .map(|f| (folders::short_id(f.id), f.display_name.clone()))
                    .collect(),
                has_brave_key: brave_key.is_some(),
                has_github_token: github_token.is_some() && !github_tools_cache.is_empty(),
                github_tools: github_tools_cache.clone(),
            };
            tool_definitions(&job.enabled_tools, &ctx)
        };

        match run_round_trip(&shared, &mut job, &tools, round == 0).await {
            RoundOutcome::Final {
                content,
                reasoning: _,
                chat_id,
                usage,
            } => {
                settle_final_round(shared, job, guard, content, chat_id, usage, started).await;
                return;
            }
            RoundOutcome::Cancelled { partial_content } => {
                finish_cancelled_round(&shared, &job, &partial_content);
                return;
            }
            RoundOutcome::Failed {
                partial_content,
                label,
            } => {
                finish_error_round(&shared, &job, &partial_content, label);
                return;
            }
            RoundOutcome::ToolCalls {
                content,
                calls,
                reasoning,
                chat_id,
                usage,
            } => {
                let views: Vec<ToolCallView> = calls
                    .iter()
                    .map(|c| ToolCallView {
                        id: c.id.clone(),
                        name: c.name.clone(),
                        arguments: c.arguments.clone(),
                    })
                    .collect();
                let reasoning_opt = (!reasoning.is_empty()).then_some(reasoning.as_str());
                persist_assistant_tool_calls(
                    &shared,
                    job.temporary,
                    job.assistant_message_id,
                    &content,
                    reasoning_opt,
                    &views,
                );

                // Bind this intermediate round's receipt asynchronously.
                spawn_round_receipt_binding(
                    Arc::clone(&shared),
                    job.thread_id,
                    job.assistant_message_id,
                    job.temporary,
                    job.model_id.clone(),
                    job.tier.clone(),
                    job.route.clone(),
                    chat_id,
                    usage,
                );

                // If this was the 10th round (index 9), do not start round 11:
                // persist cancelled results for all calls so history remains
                // replayable, then report `chat-tool-rounds-exceeded`.
                if round + 1 >= MAX_ROUND_TRIPS {
                    persist_cancelled_for_remaining(&shared, &job, &calls);
                    // Without a new placeholder the error lands on the
                    // tool-call row: keep its text.
                    let partial = match append_placeholder(&shared, &job) {
                        Some(placeholder_id) => {
                            job.assistant_message_id = placeholder_id;
                            ""
                        }
                        None => content.as_str(),
                    };
                    finish_error_round(&shared, &job, partial, ERR_CHAT_TOOL_ROUNDS_EXCEEDED);
                    return;
                }

                // Execute each tool call in order.
                for (idx, req) in calls.iter().enumerate() {
                    if *job.cancel_rx.borrow() {
                        persist_cancelled_for_remaining(&shared, &job, &calls[idx..]);
                        // The tool-call row is still current: keep its text.
                        finish_cancelled_round(&shared, &job, &content);
                        return;
                    }

                    let call_uuid = Uuid::new_v4();
                    if idx >= MAX_CALLS_PER_ROUND {
                        let view = ToolResultView {
                            tool_call_id: req.id.clone(),
                            name: req.name.clone(),
                            class: "not_offered".to_string(),
                            target: None,
                            outcome: ToolOutcome::Error.as_str().to_string(),
                        };
                        let text = "too many tool calls in one step".to_string();
                        if let Some(msg_id) = persist_tool_result(&shared, &job, &view, &text) {
                            emit_tool_finished(
                                &shared,
                                &job,
                                call_uuid,
                                &req.name,
                                ToolOutcome::Error,
                                msg_id,
                            );
                        }
                        continue;
                    }

                    let outcome = execute_one_call(
                        &shared,
                        &mut job,
                        call_uuid,
                        req,
                        &folders,
                        brave_key.as_deref(),
                        &mut github_session,
                    )
                    .await;

                    match outcome {
                        CallStep::Done => {}
                        CallStep::Cancelled => {
                            persist_cancelled_for_remaining(&shared, &job, &calls[idx + 1..]);
                            finish_cancelled_round(&shared, &job, &content);
                            return;
                        }
                    }
                }

                // Prepare the next assistant placeholder and rebuild history.
                let Some(next_assistant_id) = append_placeholder(&shared, &job) else {
                    finish_error_round(
                        &shared,
                        &job,
                        &content,
                        super::store::ERR_CHAT_STORAGE_UNAVAILABLE,
                    );
                    return;
                };
                job.assistant_message_id = next_assistant_id;
                let history = load_history(&shared, job.thread_id, job.temporary);
                job.messages = build_openai_messages(&history, next_assistant_id);
            }
        }
    }
}

enum CallStep {
    Done,
    Cancelled,
}

async fn execute_one_call(
    shared: &DaemonShared,
    job: &mut StreamJob,
    call_uuid: Uuid,
    req: &ToolCallRequest,
    folders: &[ChatToolFolder],
    brave_key: Option<&str>,
    github_session: &mut Option<McpSession>,
) -> CallStep {
    let args: Value = match serde_json::from_str::<Value>(&req.arguments) {
        Ok(v) if v.is_object() => v,
        _ => {
            let view = ToolResultView {
                tool_call_id: req.id.clone(),
                name: req.name.clone(),
                class: "not_offered".to_string(),
                target: None,
                outcome: ToolOutcome::Error.as_str().to_string(),
            };
            let text = "invalid-tool-arguments: expected JSON object".to_string();
            if let Some(msg_id) = persist_tool_result(shared, job, &view, &text) {
                emit_tool_finished(
                    shared,
                    job,
                    call_uuid,
                    &req.name,
                    ToolOutcome::Error,
                    msg_id,
                );
            }
            return CallStep::Done;
        }
    };

    let inv = classify_call(&req.name, &args, folders);

    emit_tool_started(shared, job, call_uuid, &req.name, &inv);

    if inv.class == ToolClass::NotOffered || !job.enabled_tools.contains(&inv.group) {
        let view = ToolResultView {
            tool_call_id: req.id.clone(),
            name: req.name.clone(),
            class: inv.class.as_str().to_string(),
            target: inv.target.clone(),
            outcome: ToolOutcome::Error.as_str().to_string(),
        };
        let text = format!("tool-not-offered: `{}` is not available", req.name);
        if let Some(msg_id) = persist_tool_result(shared, job, &view, &text) {
            emit_tool_finished(
                shared,
                job,
                call_uuid,
                &req.name,
                ToolOutcome::Error,
                msg_id,
            );
        }
        return CallStep::Done;
    }

    // Build write approval preview (and fail fast if invalid before asking).
    let mut file_preview: Option<FilePreview> = None;
    let approval_preview_json: Option<Value> =
        if matches!(inv.class, ToolClass::Write | ToolClass::AlwaysAsk) {
            match inv.group {
                ToolGroup::Files => {
                    let folder_short = inv.args.get("folder").and_then(Value::as_str).unwrap_or("");
                    let Some(folder) = folders::resolve(folders, folder_short) else {
                        return finish_tool_error(
                            shared,
                            job,
                            call_uuid,
                            req,
                            &inv,
                            "unknown-folder-id".to_string(),
                        );
                    };
                    match files::preview(folder, &req.name, &inv.args) {
                        Ok(prev) => {
                            let wire = prev.to_wire_json();
                            file_preview = Some(prev);
                            Some(wire)
                        }
                        Err(err) => {
                            return finish_tool_error(
                                shared,
                                job,
                                call_uuid,
                                req,
                                &inv,
                                err.to_tool_message(),
                            );
                        }
                    }
                }
                ToolGroup::GitHub => Some(github::approval_fields_preview(&inv.args)),
                ToolGroup::Web => None,
            }
        } else {
            None
        };

    // Gate writes / always-ask calls through `ToolSessions`.
    let gate = shared
        .chat
        .tool_sessions
        .gate(job.thread_id, &req.name, &inv);
    if let Gate::Ask {
        offer_allow_for_chat,
    } = gate
    {
        let rx = shared
            .chat
            .tool_sessions
            .register_pending(job.thread_id, call_uuid);
        publish_chat_event(
            shared,
            EVENT_CHAT_TOOL_APPROVAL_REQUESTED,
            json!({
                "stream_id": job.stream_id,
                "thread_id": job.thread_id,
                "call_id": call_uuid,
                "tool": req.name,
                "action": inv.action,
                "class": inv.class.as_str(),
                "target": inv.target,
                "offer_allow_for_chat": offer_allow_for_chat,
                "preview": approval_preview_json.unwrap_or_else(|| json!({ "kind": "fields", "fields": [] })),
            }),
        );

        let decision = tokio::select! {
            biased;
            _ = job.cancel_rx.changed() => {
                shared.chat.tool_sessions.remove_pending(call_uuid);
                let view = ToolResultView {
                    tool_call_id: req.id.clone(),
                    name: req.name.clone(),
                    class: inv.class.as_str().to_string(),
                    target: inv.target.clone(),
                    outcome: ToolOutcome::Cancelled.as_str().to_string(),
                };
                let text = "The call was cancelled.".to_string();
                if let Some(msg_id) = persist_tool_result(shared, job, &view, &text) {
                    emit_tool_finished(shared, job, call_uuid, &req.name, ToolOutcome::Cancelled, msg_id);
                }
                return CallStep::Cancelled;
            }
            res = tokio::time::timeout(APPROVAL_WAIT, rx) => {
                shared.chat.tool_sessions.remove_pending(call_uuid);
                match res {
                    Ok(Ok(d)) => d,
                    _ => Decision::Deny { feedback: None },
                }
            }
        };

        match &decision {
            Decision::Deny { feedback } => {
                let text = match feedback.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    Some(fb) => format!("The user declined this call and said: {fb}"),
                    None => "The user declined this call.".to_string(),
                };
                let view = ToolResultView {
                    tool_call_id: req.id.clone(),
                    name: req.name.clone(),
                    class: inv.class.as_str().to_string(),
                    target: inv.target.clone(),
                    outcome: ToolOutcome::Declined.as_str().to_string(),
                };
                if let Some(msg_id) = persist_tool_result(shared, job, &view, &text) {
                    emit_tool_finished(
                        shared,
                        job,
                        call_uuid,
                        &req.name,
                        ToolOutcome::Declined,
                        msg_id,
                    );
                }
                return CallStep::Done;
            }
            Decision::Allow | Decision::AllowForChat => {
                if let Some(key) = GrantKey::for_invocation(&req.name, &inv) {
                    shared
                        .chat
                        .tool_sessions
                        .record_decision(job.thread_id, &key, &decision);
                }
            }
        }
    }

    // Run the tool under its group timeout, respecting cancellation.
    let timeout = match inv.group {
        ToolGroup::Files => FILE_TOOL_TIMEOUT,
        ToolGroup::Web | ToolGroup::GitHub => NET_TOOL_TIMEOUT,
    };

    let run_fut = run_classified_tool(
        shared,
        job.thread_id,
        job.temporary,
        &req.name,
        &inv,
        folders,
        file_preview.as_ref(),
        brave_key,
        github_session,
    );

    let result = tokio::select! {
        biased;
        _ = job.cancel_rx.changed() => {
            let view = ToolResultView {
                tool_call_id: req.id.clone(),
                name: req.name.clone(),
                class: inv.class.as_str().to_string(),
                target: inv.target.clone(),
                outcome: ToolOutcome::Cancelled.as_str().to_string(),
            };
            let text = "The call was cancelled.".to_string();
            if let Some(msg_id) = persist_tool_result(shared, job, &view, &text) {
                emit_tool_finished(shared, job, call_uuid, &req.name, ToolOutcome::Cancelled, msg_id);
            }
            return CallStep::Cancelled;
        }
        res = tokio::time::timeout(timeout, run_fut) => {
            match res {
                Ok(r) => r,
                Err(_) => ToolResult {
                    outcome: ToolOutcome::Error,
                    text: "tool-call-timed-out".to_string(),
                    outside_content: false,
                },
            }
        }
    };

    let capped_text = cap_result(&result.text);
    let view = ToolResultView {
        tool_call_id: req.id.clone(),
        name: req.name.clone(),
        class: inv.class.as_str().to_string(),
        target: inv.target.clone(),
        outcome: result.outcome.as_str().to_string(),
    };
    if let Some(msg_id) = persist_tool_result(shared, job, &view, &capped_text) {
        emit_tool_finished(shared, job, call_uuid, &req.name, result.outcome, msg_id);
    }
    if result.outside_content {
        shared
            .chat
            .tool_sessions
            .note_outside_content(job.thread_id);
    }
    CallStep::Done
}

fn finish_tool_error(
    shared: &DaemonShared,
    job: &StreamJob,
    call_uuid: Uuid,
    req: &ToolCallRequest,
    inv: &ToolInvocation,
    text: String,
) -> CallStep {
    let view = ToolResultView {
        tool_call_id: req.id.clone(),
        name: req.name.clone(),
        class: inv.class.as_str().to_string(),
        target: inv.target.clone(),
        outcome: ToolOutcome::Error.as_str().to_string(),
    };
    if let Some(msg_id) = persist_tool_result(shared, job, &view, &cap_result(&text)) {
        emit_tool_finished(
            shared,
            job,
            call_uuid,
            &req.name,
            ToolOutcome::Error,
            msg_id,
        );
    }
    CallStep::Done
}

fn classify_call(name: &str, args: &Value, folders: &[ChatToolFolder]) -> ToolInvocation {
    if FILE_READ_TOOLS.contains(&name) || FILE_WRITE_TOOLS.contains(&name) {
        let folder = args
            .get("folder")
            .and_then(Value::as_str)
            .and_then(|short| folders::resolve(folders, short));
        return ToolInvocation {
            group: ToolGroup::Files,
            class: files::classify(name),
            action: None,
            target: folder.map(|f| f.display_name.clone()),
            grant_target: folder.map(|f| f.id.to_string()),
            args: args.clone(),
        };
    }
    if matches!(name, "web_search" | "fetch_page") {
        return ToolInvocation {
            group: ToolGroup::Web,
            class: ToolClass::Read,
            action: None,
            target: None,
            grant_target: None,
            args: args.clone(),
        };
    }
    let gh_class = github::classify(name, args);
    if gh_class != ToolClass::NotOffered || github::is_offered_name(name) {
        return ToolInvocation {
            group: ToolGroup::GitHub,
            class: gh_class,
            action: github::action_of(name, args),
            target: github::target_of(args),
            grant_target: github::target_of(args),
            args: args.clone(),
        };
    }
    ToolInvocation {
        group: ToolGroup::Files,
        class: ToolClass::NotOffered,
        action: None,
        target: None,
        grant_target: None,
        args: args.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_classified_tool(
    shared: &DaemonShared,
    thread_id: Uuid,
    temporary: bool,
    name: &str,
    inv: &ToolInvocation,
    folders: &[ChatToolFolder],
    file_preview: Option<&FilePreview>,
    brave_key: Option<&str>,
    github_session: &mut Option<McpSession>,
) -> ToolResult {
    match inv.group {
        ToolGroup::Files => {
            let folder_short = inv.args.get("folder").and_then(Value::as_str).unwrap_or("");
            let Some(folder) = folders::resolve(folders, folder_short).cloned() else {
                return ToolResult {
                    outcome: ToolOutcome::Error,
                    text: "unknown-folder-id".to_string(),
                    outside_content: false,
                };
            };
            let tool_name = name.to_string();
            let args_owned = inv.args.clone();
            let preview_owned = file_preview.cloned();
            let res = tokio::task::spawn_blocking(move || {
                files::run(&folder, &tool_name, &args_owned, preview_owned.as_ref())
            })
            .await;
            match res {
                Ok(Ok(text)) => ToolResult {
                    outcome: ToolOutcome::Ran,
                    text,
                    outside_content: false,
                },
                Ok(Err(err)) => ToolResult {
                    outcome: ToolOutcome::Error,
                    text: err.to_tool_message(),
                    outside_content: false,
                },
                Err(_) => ToolResult {
                    outcome: ToolOutcome::Error,
                    text: "file-tool-task-failed".to_string(),
                    outside_content: false,
                },
            }
        }
        ToolGroup::Web => match name {
            "web_search" => {
                let Some(key) = brave_key else {
                    return ToolResult {
                        outcome: ToolOutcome::Error,
                        text: web::WebError::MissingKey.to_tool_message(),
                        outside_content: false,
                    };
                };
                let query = inv.args.get("query").and_then(Value::as_str).unwrap_or("");
                let count = inv
                    .args
                    .get("count")
                    .and_then(Value::as_u64)
                    .unwrap_or(5)
                    .min(255) as u8;
                match web::web_search(key, query, count, &shared.chat.brave_cooldown).await {
                    Ok(text) => ToolResult {
                        outcome: ToolOutcome::Ran,
                        text,
                        outside_content: true,
                    },
                    // Fixed text from the status code; no Brave text is in it.
                    Err(e) => ToolResult {
                        outcome: ToolOutcome::Error,
                        text: e.to_tool_message(),
                        outside_content: false,
                    },
                }
            }
            "fetch_page" => {
                let url = inv.args.get("url").and_then(Value::as_str).unwrap_or("");
                let history = load_history(shared, thread_id, temporary);
                let allowed = web::allowed_urls(&history);
                match web::fetch_page(url, &allowed).await {
                    Ok(text) => ToolResult {
                        outcome: ToolOutcome::Ran,
                        text,
                        outside_content: true,
                    },
                    Err(e) => ToolResult {
                        outcome: ToolOutcome::Error,
                        text: e.to_tool_message(),
                        outside_content: true,
                    },
                }
            }
            _ => ToolResult {
                outcome: ToolOutcome::Error,
                text: "unknown-web-tool".to_string(),
                outside_content: false,
            },
        },
        ToolGroup::GitHub => {
            let outside = github::carries_outside_content(name);
            let Some(sess) = github_session.as_mut() else {
                return ToolResult {
                    outcome: ToolOutcome::Error,
                    text: "github-session-unavailable".to_string(),
                    outside_content: false,
                };
            };
            match sess.call_tool(name, &inv.args).await {
                Ok(res) => ToolResult {
                    outcome: if res.is_error {
                        ToolOutcome::Error
                    } else {
                        ToolOutcome::Ran
                    },
                    text: res.text,
                    outside_content: outside,
                },
                Err(err) => {
                    if matches!(
                        err,
                        super::tools::mcp::McpError::Unauthorized
                            | super::tools::mcp::McpError::SessionExpired
                    ) {
                        *github_session = None;
                    }
                    ToolResult {
                        outcome: ToolOutcome::Error,
                        text: err.to_tool_message(),
                        outside_content: outside,
                    }
                }
            }
        }
    }
}

fn persist_assistant_tool_calls(
    shared: &DaemonShared,
    temporary: bool,
    message_id: Uuid,
    content: &str,
    reasoning: Option<&str>,
    calls: &[ToolCallView],
) {
    if temporary {
        let _ = shared
            .chat
            .ephemeral
            .finalize_assistant_tool_calls(message_id, content, reasoning, calls);
    } else if let Ok(store) = shared.chat.persistent_store() {
        let _ = store.finalize_assistant_tool_calls(message_id, content, reasoning, calls);
    }
}

fn persist_tool_result(
    shared: &DaemonShared,
    job: &StreamJob,
    view: &ToolResultView,
    content: &str,
) -> Option<Uuid> {
    let res = if job.temporary {
        shared
            .chat
            .ephemeral
            .append_tool_result(job.thread_id, job.turn_id, view, content)
    } else {
        shared
            .chat
            .persistent_store()
            .and_then(|s| s.append_tool_result(job.thread_id, job.turn_id, view, content))
    };
    res.ok().map(|m| m.id)
}

fn persist_cancelled_for_remaining(
    shared: &DaemonShared,
    job: &StreamJob,
    remaining: &[ToolCallRequest],
) {
    for req in remaining {
        let view = ToolResultView {
            tool_call_id: req.id.clone(),
            name: req.name.clone(),
            class: "cancelled".to_string(),
            target: None,
            outcome: ToolOutcome::Cancelled.as_str().to_string(),
        };
        let _ = persist_tool_result(shared, job, &view, "The call was cancelled.");
    }
}

fn append_placeholder(shared: &DaemonShared, job: &StreamJob) -> Option<Uuid> {
    let res = if job.temporary {
        shared.chat.ephemeral.append_assistant_placeholder(
            job.thread_id,
            job.turn_id,
            &job.model_id,
            &job.tier,
        )
    } else {
        shared.chat.persistent_store().and_then(|s| {
            s.append_assistant_placeholder(job.thread_id, job.turn_id, &job.model_id, &job.tier)
        })
    };
    res.ok()
}

fn load_history(
    shared: &DaemonShared,
    thread_id: Uuid,
    temporary: bool,
) -> Vec<super::store::ChatMessageWithAttachments> {
    if temporary {
        shared
            .chat
            .ephemeral
            .get_thread_with_attachment_contents(thread_id)
            .map(|(_, msgs)| msgs)
            .unwrap_or_default()
    } else {
        let tier_fn = |m: &str| shared.chat.tier_label_for_model(shared, m);
        shared
            .chat
            .persistent_store()
            .ok()
            .and_then(|s| {
                s.get_thread_with_attachment_contents(thread_id, &tier_fn)
                    .ok()
                    .flatten()
            })
            .map(|(_, msgs)| msgs)
            .unwrap_or_default()
    }
}

fn emit_tool_started(
    shared: &DaemonShared,
    job: &StreamJob,
    call_id: Uuid,
    tool: &str,
    inv: &ToolInvocation,
) {
    publish_chat_event(
        shared,
        EVENT_CHAT_TOOL_CALL_STARTED,
        json!({
            "stream_id": job.stream_id,
            "thread_id": job.thread_id,
            "message_id": job.assistant_message_id,
            "call_id": call_id,
            "tool": tool,
            "group": inv.group.as_str(),
            "class": inv.class.as_str(),
            "target": inv.target,
        }),
    );
}

fn emit_tool_finished(
    shared: &DaemonShared,
    job: &StreamJob,
    call_id: Uuid,
    tool: &str,
    outcome: ToolOutcome,
    tool_message_id: Uuid,
) {
    publish_chat_event(
        shared,
        EVENT_CHAT_TOOL_CALL_FINISHED,
        json!({
            "stream_id": job.stream_id,
            "thread_id": job.thread_id,
            "call_id": call_id,
            "tool": tool,
            "outcome": outcome.as_str(),
            "tool_message_id": tool_message_id,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::watch;

    use crate::config::ConfigStore;
    use crate::daemon::chat::route::ActiveChatRoute;
    use crate::daemon::ipc::DaemonShared;

    async fn spawn_fake_upstream(responses: Vec<(u16, String)>) -> (u16, Arc<Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
        let cap_bg = Arc::clone(&captured);

        tokio::spawn(async move {
            let mut idx = 0usize;
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = vec![0u8; 64 * 1024];
                let mut total = 0usize;
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = stream.read(&mut buf[total..]).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    total += n;
                    if header_end.is_none() {
                        if let Some(pos) = buf[..total].windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if total >= he + content_len {
                            let body = &buf[he..he + content_len];
                            if let Ok(v) = serde_json::from_slice::<Value>(body) {
                                cap_bg.lock().unwrap().push(v);
                            }
                            break;
                        }
                    }
                }

                let (status, body) = responses
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| (200, "data: [DONE]\n\n".to_string()));
                idx += 1;
                let ct = if status == 200 {
                    "text/event-stream"
                } else {
                    "application/json"
                };
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });

        (port, captured)
    }

    fn make_shared() -> (tempfile::TempDir, Arc<DaemonShared>) {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let shared = Arc::new(DaemonShared::load(store).unwrap());
        (dir, shared)
    }

    fn sse_tool_call(
        call_id: &str,
        name: &str,
        args_json: &str,
        reasoning: Option<&str>,
    ) -> String {
        let mut s = String::new();
        if let Some(r) = reasoning {
            let chunk = json!({
                "id": "chatcmpl-r1",
                "choices": [{ "delta": { "reasoning_content": r }, "finish_reason": null }]
            });
            s.push_str(&format!("data: {chunk}\n\n"));
        }
        let c1 = json!({
            "id": "chatcmpl-r1",
            "choices": [{
                "delta": {
                    "tool_calls": [{
                        "index": 0,
                        "id": call_id,
                        "type": "function",
                        "function": { "name": name, "arguments": args_json }
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        });
        s.push_str(&format!("data: {c1}\n\ndata: [DONE]\n\n"));
        s
    }

    fn sse_text(text: &str) -> String {
        let c = json!({
            "choices": [{ "delta": { "content": text }, "finish_reason": "stop" }]
        });
        format!("data: {c}\n\ndata: [DONE]\n\n")
    }

    /// Two picked folders can share a display name (`/a/src`, `/b/src`). An
    /// allowance for one must not cover the other, while the user still sees
    /// the display name.
    #[test]
    fn file_allowance_is_keyed_on_the_folder_not_its_name() {
        let a = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "src".into(),
            path: std::path::PathBuf::from("/a/src"),
        };
        let b = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "src".into(),
            path: std::path::PathBuf::from("/b/src"),
        };
        let folders = vec![a.clone(), b.clone()];
        let call = |f: &ChatToolFolder| {
            classify_call(
                "write_file",
                &json!({ "folder": folders::short_id(f.id), "path": "x", "content": "y" }),
                &folders,
            )
        };
        let (inv_a, inv_b) = (call(&a), call(&b));
        assert_eq!(inv_a.target.as_deref(), Some("src"));
        assert_eq!(inv_b.target.as_deref(), Some("src"));

        let sessions = super::super::tools::policy::ToolSessions::new();
        let thread = Uuid::new_v4();
        let key_a = GrantKey::for_invocation("write_file", &inv_a).unwrap();
        sessions.record_decision(thread, &key_a, &Decision::AllowForChat);
        assert_eq!(sessions.gate(thread, "write_file", &inv_a), Gate::RunNow);
        assert_eq!(
            sessions.gate(thread, "write_file", &inv_b),
            Gate::Ask {
                offer_allow_for_chat: false
            }
        );
    }

    #[tokio::test]
    async fn turn_loop_runs_files_tool_then_answers() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("hello.txt"), "hi from disk\n").unwrap();
        let folder = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "ws".into(),
            path: workspace.path().to_path_buf(),
        };
        let short = folders::short_id(folder.id);
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(folder);

        let args = json!({ "folder": short, "path": "hello.txt" }).to_string();
        let (port, captured) = spawn_fake_upstream(vec![
            (
                200,
                sse_tool_call("tc_1", "read_file", &args, Some("Checking file.")),
            ),
            (200, sse_text("done")),
        ])
        .await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(
                thread.id,
                turn_id,
                "read hello.txt",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();

        let mut rx_ev = shared.chat_events.subscribe();
        let (_tx_c, cancel_rx) = watch::channel(false);
        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3.8-27B".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;

        let (_, msgs) = db
            .get_thread(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        // user + assistant1(tool_calls) + tool(read_file) + assistant2("done")
        assert_eq!(msgs.len(), 4);
        assert!(msgs.iter().all(|m| m.turn_id == Some(turn_id)));
        assert_eq!(msgs[2].role, "tool");
        assert!(msgs[2].content.contains("hi from disk"));
        assert_eq!(msgs[3].content, "done");

        let reqs = captured.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        let r2_msgs = reqs[1]["messages"].as_array().unwrap();
        assert!(
            r2_msgs
                .iter()
                .any(|m| m["role"] == "tool" && m["tool_call_id"] == "tc_1")
        );
        assert!(
            r2_msgs
                .iter()
                .any(|m| m["role"] == "assistant" && m["reasoning_content"] == "Checking file.")
        );

        let mut ev_names = Vec::new();
        while let Ok(ev) = rx_ev.try_recv() {
            ev_names.push(ev.event);
        }
        let started_pos = ev_names
            .iter()
            .position(|e| e == EVENT_CHAT_TOOL_CALL_STARTED)
            .unwrap();
        let finished_pos = ev_names
            .iter()
            .position(|e| e == EVENT_CHAT_TOOL_CALL_FINISHED)
            .unwrap();
        assert!(started_pos < finished_pos);
    }

    #[tokio::test]
    async fn turn_loop_write_waits_for_approval_and_deny_continues() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        let folder = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "ws".into(),
            path: workspace.path().to_path_buf(),
        };
        let short = folders::short_id(folder.id);
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(folder);

        let args = json!({ "folder": short, "path": "out.txt", "content": "hi" }).to_string();
        let (port, captured) = spawn_fake_upstream(vec![
            (200, sse_tool_call("tc_w1", "write_file", &args, None)),
            (200, sse_text("ok, will use notes.md")),
        ])
        .await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(
                thread.id,
                turn_id,
                "write out.txt",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();

        let mut rx_ev = shared.chat_events.subscribe();
        let shared_bg = Arc::clone(&shared);
        let resolver = tokio::spawn(async move {
            while let Ok(ev) = rx_ev.recv().await {
                if ev.event == EVENT_CHAT_TOOL_APPROVAL_REQUESTED {
                    assert_eq!(ev.data["preview"]["kind"], "file_new");
                    let cid = Uuid::parse_str(ev.data["call_id"].as_str().unwrap()).unwrap();
                    assert!(shared_bg.chat.tool_sessions.resolve_pending(
                        cid,
                        Decision::Deny {
                            feedback: Some("use notes.md".into()),
                        },
                    ));
                    break;
                }
            }
        });

        let (_tx_c, cancel_rx) = watch::channel(false);
        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3.8-27B".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;
        resolver.await.unwrap();

        assert!(!workspace.path().join("out.txt").exists());
        let (_, msgs) = db
            .get_thread(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        assert_eq!(msgs[2].tool.as_ref().unwrap().outcome, "declined");
        assert!(msgs[2].content.contains("use notes.md"));
        assert_eq!(captured.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_failed_regenerate_shows_the_old_reply_again_and_says_so() {
        assert_restored((500, String::new()), None).await;
    }

    #[tokio::test]
    async fn an_empty_completed_stream_is_not_a_new_version() {
        assert_restored((200, "data: [DONE]\n\n".into()), None).await;
        assert_restored((200, sse_text(" \n\t")), None).await;
    }

    #[tokio::test]
    async fn a_storage_failure_cannot_commit_a_regeneration() {
        // Refuse the final text, then independently refuse the write that
        // would discard the fallback. Neither may report success.
        for trigger in [
            "BEFORE UPDATE OF status ON chat_messages WHEN NEW.status = 'complete'",
            "BEFORE UPDATE OF restores ON chat_versions
             WHEN OLD.restores IS NOT NULL AND NEW.restores IS NULL AND NEW.parked IS NULL",
        ] {
            assert_restored((200, sse_text("new reply")), Some(trigger)).await;
        }
    }

    async fn assert_restored(response: (u16, String), reject_write: Option<&str>) {
        let (dir, shared) = make_shared();
        let (port, _) = spawn_fake_upstream(vec![response]).await;
        let model = "Qwen/Qwen3.8-27B";
        let db = shared.chat.persistent_store().unwrap();
        let thread = db.create_thread(model, "near_ai", false).unwrap();
        let (_, reply) = db
            .append_turn(thread.id, Uuid::new_v4(), "q", &[], model, "near_ai")
            .unwrap();
        db.finalize_assistant_message(
            thread.id,
            reply,
            "old reply",
            super::super::store::ChatMessageStatus::Complete,
            None,
        )
        .unwrap();
        let turn_id = Uuid::new_v4();
        let (_, new) = db
            .prepare_regenerate(thread.id, turn_id, reply, model, "near_ai")
            .unwrap();
        if let Some(trigger) = reject_write {
            rusqlite::Connection::open(dir.path().join(crate::config::DAEMON_CHAT_DB_FILE))
                .unwrap()
                .execute_batch(&format!(
                    "CREATE TRIGGER reject_write {trigger} BEGIN SELECT RAISE(ABORT, 'test'); END;"
                ))
                .unwrap();
        }
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        let (_tx, cancel_rx) = watch::channel(false);
        let mut events = shared.chat_events.subscribe();
        run_turn(
            Arc::clone(&shared),
            StreamJob {
                stream_id: Uuid::new_v4(),
                thread_id: thread.id,
                turn_id,
                assistant_message_id: new,
                temporary: false,
                model_id: model.into(),
                tier: "near_ai".into(),
                enabled_tools: Vec::new(),
                route: ActiveChatRoute {
                    port,
                    attestor: None,
                    home: std::path::PathBuf::new(),
                },
                messages: build_openai_messages(&history, new),
                cancel_rx,
            },
        )
        .await;
        let ended = loop {
            let event = events.try_recv().unwrap();
            assert_ne!(event.event, super::super::EVENT_CHAT_STREAM_DONE);
            if event.event == super::super::EVENT_CHAT_STREAM_ERROR {
                break event.data;
            }
        };
        assert_eq!(ended["restored"], true);
        let (_, shown) = db
            .get_thread(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        assert_eq!(shown[1].id, reply);
        assert_eq!(shown[1].content, "old reply");
        if reject_write.is_some() {
            assert_eq!(
                ended["error_label"],
                super::super::store::ERR_CHAT_STORAGE_UNAVAILABLE
            );
            // The error write can still retain the streamed text as a
            // partial version, without making it the shown reply.
            db.select_version(thread.id, reply, 2).unwrap();
            let (_, partial) = db
                .get_thread(thread.id, &|_| "near_ai".into())
                .unwrap()
                .unwrap();
            assert_eq!(partial[1].content, "new reply");
            assert_eq!(
                partial[1].status,
                super::super::store::ChatMessageStatus::Error
            );
        } else {
            assert_eq!(
                ended["error_label"],
                super::super::store::ERR_CHAT_UPSTREAM_FAILED
            );
            assert!(db.versions(thread.id).unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn cancel_mid_round_leaves_replayable_history() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        let folder = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "ws".into(),
            path: workspace.path().to_path_buf(),
        };
        let short = folders::short_id(folder.id);
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(folder);

        let a1_args = json!({ "folder": short, "path": "a.txt", "content": "a" }).to_string();
        let a2_args = json!({ "folder": short, "path": "b.txt", "content": "b" }).to_string();
        let two_calls = format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({
                "id": "chatcmpl-c",
                "choices": [{ "delta": { "content": "I'll write both files." }, "finish_reason": null }]
            }),
            json!({
                "id": "chatcmpl-c",
                "choices": [{
                    "delta": {
                        "tool_calls": [
                            { "index": 0, "id": "c_1", "type": "function", "function": { "name": "write_file", "arguments": a1_args } },
                            { "index": 1, "id": "c_2", "type": "function", "function": { "name": "write_file", "arguments": a2_args } }
                        ]
                    },
                    "finish_reason": "tool_calls"
                }]
            })
        );
        let (port, _) = spawn_fake_upstream(vec![(200, two_calls)]).await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(
                thread.id,
                turn_id,
                "write two",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();

        let (tx_c, cancel_rx) = watch::channel(false);
        let mut rx_ev = shared.chat_events.subscribe();
        let canceller = tokio::spawn(async move {
            while let Ok(ev) = rx_ev.recv().await {
                if ev.event == EVENT_CHAT_TOOL_APPROVAL_REQUESTED {
                    let _ = tx_c.send(true);
                    break;
                }
            }
        });

        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3.8-27B".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;
        canceller.await.unwrap();

        let (_, full) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        // The text the user saw streamed before the calls survives the cancel.
        let call_row = full.iter().find(|m| m.message.id == a1).unwrap();
        assert_eq!(call_row.message.content, "I'll write both files.");
        let tool_rows: Vec<_> = full.iter().filter(|m| m.message.role == "tool").collect();
        assert_eq!(tool_rows.len(), 2);
        assert!(
            tool_rows
                .iter()
                .all(|m| m.message.tool.as_ref().unwrap().outcome == "cancelled")
        );
        let replayed = build_openai_messages(&full, Uuid::nil());
        assert!(
            replayed
                .iter()
                .any(|m| m["role"] == "tool" && m["tool_call_id"] == "c_1")
        );
        assert!(
            replayed
                .iter()
                .any(|m| m["role"] == "tool" && m["tool_call_id"] == "c_2")
        );
    }

    #[tokio::test]
    async fn tools_rejected_marks_model() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(ChatToolFolder {
                id: Uuid::new_v4(),
                display_name: "ws".into(),
                path: workspace.path().to_path_buf(),
            });
        let (port, _) = spawn_fake_upstream(vec![(
            400,
            r#"{"error":{"message":"model does not support tools"}}"#.to_string(),
        )])
        .await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db.create_thread("Qwen/Qwen3-VL", "near_ai", false).unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(thread.id, turn_id, "hi", &[], "Qwen/Qwen3-VL", "near_ai")
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        let (_tx_c, cancel_rx) = watch::channel(false);
        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3-VL".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;

        assert!(shared.chat.is_model_no_tools("Qwen/Qwen3-VL"));
        let (_, msgs) = db
            .get_thread(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        assert_eq!(
            msgs[1].error_label.as_deref(),
            Some(ERR_CHAT_MODEL_NO_TOOLS)
        );
    }

    /// A 400 on a later round trip is about the request (the tool history it
    /// now carries), not the model: the model accepted tools one round ago.
    #[tokio::test]
    async fn later_round_400_does_not_mark_model_no_tools() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("a.txt"), "ok\n").unwrap();
        let folder = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "ws".into(),
            path: workspace.path().to_path_buf(),
        };
        let short = folders::short_id(folder.id);
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(folder);
        let args = json!({ "folder": short, "path": "a.txt" }).to_string();
        let (port, _) = spawn_fake_upstream(vec![
            (200, sse_tool_call("c_1", "read_file", &args, None)),
            (
                400,
                r#"{"error":{"message":"model does not support tools in this message history"}}"#
                    .to_string(),
            ),
        ])
        .await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(
                thread.id,
                turn_id,
                "read",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        let (_tx_c, cancel_rx) = watch::channel(false);
        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3.8-27B".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;

        assert!(!shared.chat.is_model_no_tools("Qwen/Qwen3.8-27B"));
        let (_, msgs) = db
            .get_thread(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        let last = msgs.last().unwrap();
        assert!(last.error_label.is_some());
        assert_ne!(last.error_label.as_deref(), Some(ERR_CHAT_MODEL_NO_TOOLS));
    }

    #[tokio::test]
    async fn round_cap_stops_at_ten() {
        let (_dir, shared) = make_shared();
        let workspace = tempfile::tempdir().unwrap();
        std::fs::write(workspace.path().join("a.txt"), "ok\n").unwrap();
        let folder = ChatToolFolder {
            id: Uuid::new_v4(),
            display_name: "ws".into(),
            path: workspace.path().to_path_buf(),
        };
        let short = folders::short_id(folder.id);
        shared
            .settings
            .lock()
            .unwrap()
            .chat_tool_folders
            .push(folder);

        let args = json!({ "folder": short, "path": "a.txt" }).to_string();
        let responses: Vec<(u16, String)> = (0..12)
            .map(|i| {
                (
                    200,
                    sse_tool_call(&format!("c_{i}"), "read_file", &args, None),
                )
            })
            .collect();
        let (port, captured) = spawn_fake_upstream(responses).await;

        let db = shared.chat.persistent_store().unwrap();
        let thread = db
            .create_thread("Qwen/Qwen3.8-27B", "near_ai", false)
            .unwrap();
        let turn_id = Uuid::new_v4();
        let (_u, a1) = db
            .append_turn(
                thread.id,
                turn_id,
                "loop",
                &[],
                "Qwen/Qwen3.8-27B",
                "near_ai",
            )
            .unwrap();
        let (_, history) = db
            .get_thread_with_attachment_contents(thread.id, &|_| "near_ai".into())
            .unwrap()
            .unwrap();
        let (_tx_c, cancel_rx) = watch::channel(false);
        let job = StreamJob {
            stream_id: Uuid::new_v4(),
            thread_id: thread.id,
            turn_id,
            assistant_message_id: a1,
            temporary: false,
            model_id: "Qwen/Qwen3.8-27B".into(),
            tier: "near_ai".into(),
            enabled_tools: vec![ToolGroup::Files],
            route: ActiveChatRoute {
                port,
                attestor: None,
                home: std::path::PathBuf::new(),
            },
            messages: build_openai_messages(&history, a1),
            cancel_rx,
        };
        run_turn(Arc::clone(&shared), job).await;

        assert_eq!(captured.lock().unwrap().len(), MAX_ROUND_TRIPS);
    }
}
