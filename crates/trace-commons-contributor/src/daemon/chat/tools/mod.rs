//! Native and connector tools for Gateway Chat.
//!
//! All tool calls execute inside the contributor daemon so macOS and Windows
//! share one confinement, approval, and persistence layer.

pub mod diff;
pub mod files;
pub mod folders;
pub mod github;
pub mod mcp;
pub mod policy;
pub mod web;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::stream::utf8_floor_boundary;

/// At most 10 model round trips per user turn.
pub const MAX_ROUND_TRIPS: usize = 10;

/// At most 8 tool calls executed per round trip.
pub const MAX_CALLS_PER_ROUND: usize = 8;

/// Cap for tool-result text sent back to the model (64 KiB).
pub const MAX_RESULT_BYTES: usize = 64 * 1024;

/// Per-call timeout for local file tools.
pub const FILE_TOOL_TIMEOUT: Duration = Duration::from_secs(10);

/// Per-call timeout for network tools (Brave Search, page fetch, GitHub MCP).
pub const NET_TOOL_TIMEOUT: Duration = Duration::from_secs(30);

/// Marker appended when a tool result is truncated at `MAX_RESULT_BYTES`.
pub const RESULT_CUT_MARKER: &str = "\n[result cut at 64 KiB]";

/// Logical tool groups toggled per chat thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolGroup {
    Files,
    Web,
    #[serde(rename = "github")]
    GitHub,
}

impl ToolGroup {
    pub const ALL: &[ToolGroup] = &[ToolGroup::Files, ToolGroup::Web, ToolGroup::GitHub];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Web => "web",
            Self::GitHub => "github",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "files" => Some(Self::Files),
            "web" => Some(Self::Web),
            "github" => Some(Self::GitHub),
            _ => None,
        }
    }
}

/// Fixed security classification for a tool (and optional action value).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolClass {
    Read,
    Write,
    AlwaysAsk,
    NotOffered,
}

impl ToolClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::AlwaysAsk => "always_ask",
            Self::NotOffered => "not_offered",
        }
    }
}

/// One tool call collected from an assistant stream chunk sequence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

/// A parsed, classified tool invocation ready for policy gating and execution.
#[derive(Clone, Debug)]
pub struct ToolInvocation {
    pub group: ToolGroup,
    pub class: ToolClass,
    pub action: Option<String>,
    /// What the user sees: a folder's display name or `owner/repo`.
    pub target: Option<String>,
    /// What a per-chat allowance is keyed on: a folder's stable id (two
    /// folders can share a display name) or `owner/repo`.
    pub grant_target: Option<String>,
    pub args: Value,
}

/// Outcome recorded on every persisted `role: "tool"` message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcome {
    Ran,
    Declined,
    Error,
    Cancelled,
}

impl ToolOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ran => "ran",
            Self::Declined => "declined",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Bounded output of executing (or declining/failing) a tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolResult {
    pub outcome: ToolOutcome,
    pub text: String,
    pub outside_content: bool,
}

/// Runtime context used to build OpenAI `tools` definitions for a round trip.
#[derive(Clone, Debug, Default)]
pub struct ToolContext {
    /// Display descriptions of user-picked folders as `(short_id, display_name)`.
    pub folders: Vec<(String, String)>,
    pub has_brave_key: bool,
    pub has_github_token: bool,
    /// Offered GitHub MCP tools (`name`, `description`, `input_schema`).
    pub github_tools: Vec<(String, String, Value)>,
}

/// UTF-8-safe truncation of tool result text at `MAX_RESULT_BYTES`.
pub fn cap_result(text: &str) -> String {
    if text.len() <= MAX_RESULT_BYTES {
        return text.to_string();
    }
    let cut = utf8_floor_boundary(text, MAX_RESULT_BYTES);
    let mut out = String::with_capacity(cut + RESULT_CUT_MARKER.len());
    out.push_str(&text[..cut]);
    out.push_str(RESULT_CUT_MARKER);
    out
}

/// Build the OpenAI Chat Completions `tools` array for the enabled groups.
pub fn tool_definitions(groups: &[ToolGroup], ctx: &ToolContext) -> Vec<Value> {
    let mut defs = Vec::new();

    if groups.contains(&ToolGroup::Files) && !ctx.folders.is_empty() {
        let folder_list = ctx
            .folders
            .iter()
            .map(|(id, name)| format!("{id} ({name})"))
            .collect::<Vec<_>>()
            .join(", ");
        let folder_desc = format!("Folder short id. Available folders: {folder_list}");

        defs.push(function_def(
            "list_directory",
            "List entries in a directory inside a picked folder, sorted by name and paged.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative path inside the folder (use '.' or '' for root)." },
                    "offset": { "type": "integer", "minimum": 0, "description": "0-based entry offset for paging." }
                },
                "required": ["folder", "path"]
            }),
        ));
        defs.push(function_def(
            "read_file",
            "Read a UTF-8 text file inside a picked folder, returning numbered lines and a next offset when paged.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative file path inside the folder." },
                    "offset": { "type": "integer", "minimum": 1, "description": "1-based first line number." },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 2000, "description": "Max lines to read (default 2000)." }
                },
                "required": ["folder", "path"]
            }),
        ));
        defs.push(function_def(
            "search_files",
            "Find files by name glob (* and ?) inside a picked folder.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative starting directory ('.' for root)." },
                    "pattern": { "type": "string", "description": "Filename glob pattern supporting * and ?." }
                },
                "required": ["folder", "path", "pattern"]
            }),
        ));
        defs.push(function_def(
            "get_file_info",
            "Return size, kind, modified time, and link count for a path inside a picked folder.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative path inside the folder." }
                },
                "required": ["folder", "path"]
            }),
        ));
        defs.push(function_def(
            "write_file",
            "Create or replace a UTF-8 text file inside a picked folder. Requires user approval.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative file path inside the folder." },
                    "content": { "type": "string", "description": "Full UTF-8 content to write." }
                },
                "required": ["folder", "path", "content"]
            }),
        ));
        defs.push(function_def(
            "edit_file",
            "Apply exact-string replacements to a UTF-8 text file inside a picked folder. Requires user approval.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative file path inside the folder." },
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "old_text": { "type": "string" },
                                "new_text": { "type": "string" }
                            },
                            "required": ["old_text", "new_text"]
                        }
                    }
                },
                "required": ["folder", "path", "edits"]
            }),
        ));
        defs.push(function_def(
            "create_directory",
            "Create a directory inside a picked folder. Requires user approval.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "path": { "type": "string", "description": "Relative directory path inside the folder." }
                },
                "required": ["folder", "path"]
            }),
        ));
        defs.push(function_def(
            "move_file",
            "Move or rename a file inside a picked folder (fails if destination exists). Requires user approval.",
            json!({
                "type": "object",
                "properties": {
                    "folder": { "type": "string", "description": folder_desc },
                    "from": { "type": "string", "description": "Source relative path." },
                    "to": { "type": "string", "description": "Destination relative path." }
                },
                "required": ["folder", "from", "to"]
            }),
        ));
    }

    if groups.contains(&ToolGroup::Web) && ctx.has_brave_key {
        defs.push(function_def(
            "web_search",
            &web::web_search_description(chrono::Datelike::year(&chrono::Local::now())),
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Search query." },
                    "count": { "type": "integer", "minimum": 1, "maximum": 10, "description": "Number of results (default 5, max 10)." }
                },
                "required": ["query"]
            }),
        ));
        defs.push(function_def(
            "fetch_page",
            "Fetch text content of a URL from a prior web_search result or user message in this thread.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "http or https URL to fetch." }
                },
                "required": ["url"]
            }),
        ));
    }

    if groups.contains(&ToolGroup::GitHub) && ctx.has_github_token {
        for (name, description, schema) in &ctx.github_tools {
            defs.push(function_def(name, description, schema.clone()));
        }
    }

    defs
}

fn function_def(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_result_cuts_on_utf8_boundary_with_marker() {
        let short = "hello world";
        assert_eq!(cap_result(short), short);

        // Multi-byte UTF-8 sequence straddling MAX_RESULT_BYTES.
        let mut big = "a".repeat(MAX_RESULT_BYTES - 1);
        big.push('€'); // 3 bytes
        big.push_str("tail");
        let capped = cap_result(&big);
        assert!(capped.ends_with(RESULT_CUT_MARKER));
        let prefix = &capped[..capped.len() - RESULT_CUT_MARKER.len()];
        assert_eq!(prefix.len(), MAX_RESULT_BYTES - 1);
        assert!(std::str::from_utf8(prefix.as_bytes()).is_ok());
    }
}
