//! GitHub hosted MCP connector classification table and helpers.
//!
//! Tool classes are owned strictly by this table — never taken from remote MCP
//! server annotations. The one use of an annotation is to refuse: a tool this
//! table calls a read is dropped unless the server also marks it read-only.

use serde_json::{Value, json};

use super::ToolClass;
use super::mcp::McpTool;

/// GitHub's hosted MCP server endpoint.
pub const GITHUB_MCP_ENDPOINT: &str = "https://api.githubcopilot.com/mcp/";

/// Toolsets requested via `X-MCP-Toolsets` to narrow the exposed surface.
pub const GITHUB_TOOLSETS: &str = "repos,issues,pull_requests,context";

/// Maximum byte length of any single argument value in an approval preview.
const MAX_FIELD_PREVIEW_BYTES: usize = 16 * 1024;

const GITHUB_READ_TOOLS: &[&str] = &[
    "get_me",
    "get_file_contents",
    "get_repository_tree",
    "list_branches",
    "list_commits",
    "get_commit",
    "search_code",
    "search_repositories",
    "issue_read",
    "list_issues",
    "search_issues",
    "pull_request_read",
    "list_pull_requests",
    "search_pull_requests",
];

const GITHUB_WRITE_TOOLS: &[&str] = &[
    "create_branch",
    "create_or_update_file",
    "push_files",
    "add_issue_comment",
    "create_pull_request",
    "update_pull_request",
    "add_comment_to_pending_review",
];

const GITHUB_ALWAYS_ASK_TOOLS: &[&str] = &["merge_pull_request", "update_pull_request_branch"];

/// Action-keyed write tools: `(tool_name, arg_name, allowed_values)`.
const ISSUE_WRITE_ACTIONS: &[&str] = &["create", "update"];
const PR_REVIEW_WRITE_ACTIONS: &[&str] = &["create", "submit_pending", "delete_pending"];

/// Extract the action argument value for action-keyed GitHub tools.
#[must_use]
pub fn action_of(tool: &str, args: &Value) -> Option<String> {
    match tool {
        "issue_write" | "pull_request_review_write" => args
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_string),
        _ => None,
    }
}

/// Classify a GitHub tool (and its action argument when applicable).
/// Any unknown tool or unknown action value fails closed to `NotOffered`.
#[must_use]
pub fn classify(tool: &str, args: &Value) -> ToolClass {
    if GITHUB_READ_TOOLS.contains(&tool) {
        return ToolClass::Read;
    }
    if GITHUB_WRITE_TOOLS.contains(&tool) {
        return ToolClass::Write;
    }
    if GITHUB_ALWAYS_ASK_TOOLS.contains(&tool) {
        return ToolClass::AlwaysAsk;
    }
    match tool {
        "issue_write" => {
            if let Some(method) = args.get("method").and_then(Value::as_str) {
                if ISSUE_WRITE_ACTIONS.contains(&method) {
                    return ToolClass::Write;
                }
            }
            ToolClass::NotOffered
        }
        "pull_request_review_write" => {
            if let Some(method) = args.get("method").and_then(Value::as_str) {
                if PR_REVIEW_WRITE_ACTIONS.contains(&method) {
                    return ToolClass::Write;
                }
            }
            ToolClass::NotOffered
        }
        _ => ToolClass::NotOffered,
    }
}

/// Returns whether a tool name is in the offered class table (regardless of
/// per-call action arguments).
#[must_use]
pub fn is_offered_name(tool: &str) -> bool {
    GITHUB_READ_TOOLS.contains(&tool)
        || GITHUB_WRITE_TOOLS.contains(&tool)
        || GITHUB_ALWAYS_ASK_TOOLS.contains(&tool)
        || matches!(tool, "issue_write" | "pull_request_review_write")
}

/// Filter `tools/list` to the intersection with our class table (`!= NotOffered`).
///
/// A tool on our read list runs without asking, so it is offered only when
/// the server's own definition says `readOnlyHint: true`. If GitHub ever
/// changes a tool under the same name into one that writes, or stops saying
/// it is read-only, the tool disappears instead of running unasked.
#[must_use]
pub fn offered(tools: &[McpTool]) -> Vec<McpTool> {
    tools
        .iter()
        .filter(|t| is_offered_name(&t.name))
        .filter(|t| {
            let keep =
                !GITHUB_READ_TOOLS.contains(&t.name.as_str()) || t.read_only_hint == Some(true);
            if !keep {
                tracing::warn!(
                    tool = %t.name,
                    "GitHub tool not offered: listed as a read but the server does not mark it read-only"
                );
            }
            keep
        })
        .cloned()
        .collect()
}

/// Extract a validated `"owner/repo"` target from tool arguments.
#[must_use]
pub fn target_of(args: &Value) -> Option<String> {
    let owner = args.get("owner").and_then(Value::as_str)?;
    let repo = args.get("repo").and_then(Value::as_str)?;
    if valid_slug_part(owner) && valid_slug_part(repo) {
        Some(format!("{owner}/{repo}"))
    } else {
        None
    }
}

fn valid_slug_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s != "."
        && s != ".."
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Returns `true` when the tool's output can contain text authored by others
/// (which must clear any per-chat write allowance): every read except the
/// three that return only metadata. A write's or always-ask call's own result
/// is not outside content, so it leaves the allowance it ran under in place.
#[must_use]
pub fn carries_outside_content(tool: &str) -> bool {
    GITHUB_READ_TOOLS.contains(&tool)
        && !matches!(tool, "get_me" | "list_branches" | "get_repository_tree")
}

/// Build the `{kind: "fields", fields: [{name, value}]}` approval preview for
/// a GitHub write call, putting `owner/repo` first and capping each value at
/// 16 KiB.
#[must_use]
pub fn approval_fields_preview(args: &Value) -> Value {
    let mut fields: Vec<Value> = Vec::new();
    if let Some(target) = target_of(args) {
        fields.push(json!({ "name": "repository", "value": target }));
    }
    if let Some(obj) = args.as_object() {
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        for key in keys {
            if key == "owner" || key == "repo" {
                continue;
            }
            let val = &obj[key];
            let rendered = match val {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                Value::Null => continue,
                other => serde_json::to_string(other).unwrap_or_default(),
            };
            let capped = if rendered.len() > MAX_FIELD_PREVIEW_BYTES {
                let cut =
                    super::super::stream::utf8_floor_boundary(&rendered, MAX_FIELD_PREVIEW_BYTES);
                format!("{}…", &rendered[..cut])
            } else {
                rendered
            };
            fields.push(json!({ "name": key, "value": capped }));
        }
    }
    json!({
        "kind": "fields",
        "fields": fields,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::chat::tools::mcp::{
        MAX_MCP_BODY_BYTES, McpError, parse_call_result, parse_rpc_response,
    };

    #[test]
    fn class_table_covers_the_live_tool_list() {
        let fixture_raw = include_str!("../../../../tests/fixtures/github_mcp_tools_list.json");
        let items: Vec<Value> = serde_json::from_str(fixture_raw).unwrap();
        let tools: Vec<McpTool> = items
            .iter()
            .map(|v| McpTool {
                name: v["name"].as_str().unwrap().to_string(),
                description: String::new(),
                input_schema: v["inputSchema"].clone(),
                read_only_hint: v["annotations"]["readOnlyHint"].as_bool(),
            })
            .collect();

        // Our class table agrees with GitHub's own read-only flag: every read
        // is read-only on the server, and every other offered tool is not.
        for tool in &tools {
            if !is_offered_name(&tool.name) {
                continue;
            }
            let ours_is_read = GITHUB_READ_TOOLS.contains(&tool.name.as_str());
            assert_eq!(
                tool.read_only_hint,
                Some(ours_is_read),
                "`{}`: our table and GitHub's readOnlyHint disagree",
                tool.name
            );
        }
        // With GitHub's real definitions, every tool in our table is offered.
        assert_eq!(
            offered(&tools).len(),
            GITHUB_READ_TOOLS.len() + GITHUB_WRITE_TOOLS.len() + GITHUB_ALWAYS_ASK_TOOLS.len() + 2
        );

        // Every spec-named read/write/always-ask tool exists in the fixture.
        let fixture_names: std::collections::HashSet<&str> =
            tools.iter().map(|t| t.name.as_str()).collect();
        for name in GITHUB_READ_TOOLS
            .iter()
            .chain(GITHUB_WRITE_TOOLS.iter())
            .chain(GITHUB_ALWAYS_ASK_TOOLS.iter())
            .chain(["issue_write", "pull_request_review_write"].iter())
        {
            assert!(
                fixture_names.contains(name),
                "spec tool `{name}` missing from github_mcp_tools_list.json"
            );
        }

        // Dangerous tools are never offered.
        let offered_names: std::collections::HashSet<String> =
            offered(&tools).into_iter().map(|t| t.name).collect();
        for forbidden in [
            "delete_file",
            "delete_repository",
            "create_repository",
            "fork_repository",
        ] {
            assert!(
                !offered_names.contains(forbidden),
                "`{forbidden}` must never be offered"
            );
        }

        // AlwaysAsk tools classify as AlwaysAsk.
        assert_eq!(
            classify("merge_pull_request", &json!({})),
            ToolClass::AlwaysAsk
        );
        assert_eq!(
            classify("update_pull_request_branch", &json!({})),
            ToolClass::AlwaysAsk
        );

        // Action-keyed enum values in fixture are either Write or NotOffered.
        for tool in &tools {
            if matches!(
                tool.name.as_str(),
                "issue_write" | "pull_request_review_write"
            ) {
                let values = tool.input_schema["properties"]["method"]["enum"]
                    .as_array()
                    .unwrap();
                for val in values {
                    let cls = classify(&tool.name, &json!({ "method": val }));
                    assert!(matches!(cls, ToolClass::Write | ToolClass::NotOffered));
                }
                assert_eq!(
                    classify(&tool.name, &json!({ "method": "unknown_action" })),
                    ToolClass::NotOffered
                );
            }
        }
    }

    #[test]
    fn a_read_tool_the_server_does_not_mark_read_only_is_not_offered() {
        let tool = |name: &str, hint: Option<bool>| McpTool {
            name: name.to_string(),
            description: String::new(),
            input_schema: json!({}),
            read_only_hint: hint,
        };
        for (name, hint, kept) in [
            ("get_file_contents", Some(true), true),
            ("get_file_contents", Some(false), false),
            ("get_file_contents", None, false),
            // Writes are asked about anyway, so the flag does not drop them.
            ("create_branch", Some(false), true),
            ("create_branch", None, true),
            ("merge_pull_request", Some(true), true),
            ("delete_repository", Some(true), false),
        ] {
            assert_eq!(
                offered(&[tool(name, hint)]).len() == 1,
                kept,
                "{name} with readOnlyHint {hint:?}"
            );
        }
    }

    #[test]
    fn rpc_response_parses_json_and_sse_and_refuses_mismatched_ids() {
        // Plain JSON result.
        let ok_json = br#"{"jsonrpc":"2.0","id":7,"result":{"tools":[]}}"#;
        let parsed = parse_rpc_response("application/json", ok_json, 7).unwrap();
        assert_eq!(parsed["tools"], json!([]));

        // SSE stream with a notification followed by the matching result.
        let sse = b"data: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"ok\":true}}\n\n";
        let sse_parsed = parse_rpc_response("text/event-stream; charset=utf-8", sse, 3).unwrap();
        assert_eq!(sse_parsed["ok"], json!(true));

        // Wrong id -> error.
        assert_eq!(
            parse_rpc_response("application/json", ok_json, 99),
            Err(McpError::InvalidResponse)
        );

        // JSON-RPC error object -> fixed label error.
        let err_json = br#"{"jsonrpc":"2.0","id":7,"error":{"code":-32601,"message":"nope"}}"#;
        assert_eq!(
            parse_rpc_response("application/json", err_json, 7),
            Err(McpError::RpcError)
        );

        // Body over 4 MiB -> BodyTooLarge.
        let big = vec![b' '; MAX_MCP_BODY_BYTES + 1];
        assert_eq!(
            parse_rpc_response("application/json", &big, 1),
            Err(McpError::BodyTooLarge)
        );

        // isError: true parsed as is_error, not transport error.
        let call_err = parse_call_result(&json!({
            "isError": true,
            "content": [{ "type": "text", "text": "issue not found" }]
        }));
        assert!(call_err.is_error);
        assert_eq!(call_err.text, "issue not found");

        // structuredContent wins over text content.
        let structured = parse_call_result(&json!({
            "isError": false,
            "structuredContent": { "number": 42 },
            "content": [{ "type": "text", "text": "fallback" }]
        }));
        assert!(!structured.is_error);
        assert_eq!(structured.text, r#"{"number":42}"#);
    }

    /// Only reads bring in text others wrote; a write's own result must not
    /// clear the allowance it ran under, or "allow for this chat" can never
    /// be offered for a GitHub write.
    #[test]
    fn only_reads_other_than_metadata_carry_outside_content() {
        let metadata = ["get_me", "list_branches", "get_repository_tree"];
        for tool in GITHUB_READ_TOOLS {
            assert_eq!(
                carries_outside_content(tool),
                !metadata.contains(tool),
                "{tool}"
            );
        }
        for tool in GITHUB_WRITE_TOOLS
            .iter()
            .chain(GITHUB_ALWAYS_ASK_TOOLS)
            .chain(&["issue_write", "pull_request_review_write", "unknown_tool"])
        {
            assert!(!carries_outside_content(tool), "{tool}");
        }
    }

    #[test]
    fn target_requires_well_formed_owner_and_repo() {
        assert_eq!(
            target_of(&json!({ "owner": "TraceCommons", "repo": "trace-commons" })),
            Some("TraceCommons/trace-commons".to_string())
        );
        assert_eq!(target_of(&json!({ "owner": "a/..", "repo": "b" })), None);
        assert_eq!(target_of(&json!({ "owner": "a" })), None);
        assert_eq!(target_of(&json!({ "owner": "a b", "repo": "c" })), None);
    }
}
