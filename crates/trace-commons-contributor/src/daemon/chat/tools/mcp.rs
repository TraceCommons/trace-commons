//! Minimal streamable-HTTP JSON-RPC 2.0 MCP client for Gateway Chat's GitHub
//! connector.
//!
//! Result extraction (`structuredContent` preference and `isError` handling) is
//! ported in behaviour from opencode's `tool/mcp.ts` (MIT).

use reqwest::Url;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use reqwest::redirect::Policy;
use serde_json::{Value, json};

use super::NET_TOOL_TIMEOUT;

/// Maximum MCP HTTP response body size (4 MiB).
pub const MAX_MCP_BODY_BYTES: usize = 4 * 1024 * 1024;
/// Maximum `tools/list` pagination pages followed.
const MAX_TOOL_PAGES: usize = 10;
/// MCP protocol version advertised during `initialize`.
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

/// Content-free error returned by [`McpSession`]. Never contains response bodies
/// or bearer tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpError {
    InvalidEndpoint,
    MissingToken,
    Unauthorized,
    SessionExpired,
    HttpStatus(u16),
    BodyTooLarge,
    InvalidResponse,
    RpcError,
    Network,
    /// The tool was not in the set this session was restricted to.
    ToolNotOffered,
}

impl McpError {
    #[must_use]
    pub fn to_tool_message(self) -> String {
        match self {
            Self::InvalidEndpoint => "mcp-invalid-endpoint".to_string(),
            Self::MissingToken => "mcp-missing-token".to_string(),
            Self::Unauthorized => "mcp-unauthorized".to_string(),
            Self::SessionExpired => "mcp-session-expired".to_string(),
            Self::HttpStatus(code) => format!("mcp-http-error-{code}"),
            Self::BodyTooLarge => "mcp-response-too-large".to_string(),
            Self::InvalidResponse => "mcp-invalid-response".to_string(),
            Self::RpcError => "mcp-rpc-error".to_string(),
            Self::Network => "mcp-network-error".to_string(),
            Self::ToolNotOffered => "mcp-tool-not-offered".to_string(),
        }
    }
}

/// One tool advertised by an MCP server's `tools/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    /// The server's `annotations.readOnlyHint`, when it sent a boolean.
    /// Never used to grant a class; only to refuse a tool our own table
    /// calls a read when the server says it changes something.
    pub read_only_hint: Option<bool>,
}

/// Parsed output of `tools/call`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpCallResult {
    pub is_error: bool,
    pub text: String,
}

/// Stateful streamable-HTTP MCP session.
///
/// `token` is intentionally omitted from `Debug` output.
pub struct McpSession {
    endpoint: Url,
    token: String,
    extra_headers: Vec<(String, String)>,
    session_id: Option<String>,
    protocol_version: String,
    next_id: u64,
    client: reqwest::Client,
    /// When set, `call_tool` refuses every name outside it.
    allowed_tools: Option<std::collections::HashSet<String>>,
}

impl std::fmt::Debug for McpSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSession")
            .field("endpoint", &self.endpoint.host_str())
            .field("has_session_id", &self.session_id.is_some())
            .field("protocol_version", &self.protocol_version)
            .finish_non_exhaustive()
    }
}

impl McpSession {
    /// Connect to `endpoint`, perform `initialize` and `notifications/initialized`.
    pub async fn connect(
        endpoint: &str,
        token: &str,
        extra_headers: &[(&str, &str)],
    ) -> Result<Self, McpError> {
        let parsed = Url::parse(endpoint).map_err(|_| McpError::InvalidEndpoint)?;
        if parsed.scheme() != "https" && !is_loopback_test_url(&parsed) {
            return Err(McpError::InvalidEndpoint);
        }
        let token = token.trim().to_string();
        if token.is_empty() {
            return Err(McpError::MissingToken);
        }

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(NET_TOOL_TIMEOUT)
            .redirect(Policy::none())
            .build()
            .map_err(|_| McpError::Network)?;

        let mut session = Self {
            endpoint: parsed,
            token,
            extra_headers: extra_headers
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
            session_id: None,
            protocol_version: MCP_PROTOCOL_VERSION.to_string(),
            next_id: 1,
            client,
            allowed_tools: None,
        };

        let init_result = session
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {
                        "name": "near-ai-gateway",
                        "version": env!("CARGO_PKG_VERSION"),
                    }
                }),
            )
            .await?;

        if let Some(pv) = init_result.get("protocolVersion").and_then(Value::as_str) {
            session.protocol_version = pv.to_string();
        }

        // Best-effort `notifications/initialized`.
        let _ = session.notify("notifications/initialized", json!({})).await;
        Ok(session)
    }

    /// List tools from the MCP server, following `nextCursor` up to 10 pages.
    pub async fn list_tools(&mut self) -> Result<Vec<McpTool>, McpError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_TOOL_PAGES {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let res = self.rpc("tools/list", params).await?;
            if let Some(arr) = res.get("tools").and_then(Value::as_array) {
                for item in arr {
                    let Some(name) = item.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let input_schema = item
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
                    let read_only_hint = item
                        .get("annotations")
                        .and_then(|a| a.get("readOnlyHint"))
                        .and_then(Value::as_bool);
                    all.push(McpTool {
                        name: name.to_string(),
                        description,
                        input_schema,
                        read_only_hint,
                    });
                }
            }
            match res
                .get("nextCursor")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(next) if cursor.as_deref() != Some(next) => cursor = Some(next.to_string()),
                _ => break,
            }
        }
        Ok(all)
    }

    /// Restrict `call_tool` to these names. A call naming any other tool
    /// fails with [`McpError::ToolNotOffered`] before anything is sent.
    pub fn restrict_tools(&mut self, names: impl IntoIterator<Item = String>) {
        self.allowed_tools = Some(names.into_iter().collect());
    }

    /// Invoke one tool via `tools/call`.
    pub async fn call_tool(&mut self, name: &str, args: &Value) -> Result<McpCallResult, McpError> {
        if self
            .allowed_tools
            .as_ref()
            .is_some_and(|allowed| !allowed.contains(name))
        {
            return Err(McpError::ToolNotOffered);
        }
        let res = self
            .rpc(
                "tools/call",
                json!({
                    "name": name,
                    "arguments": args,
                }),
            )
            .await?;
        Ok(parse_call_result(&res))
    }

    fn build_headers(&self) -> Result<HeaderMap, McpError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/json, text/event-stream"),
        );
        let auth = HeaderValue::from_str(&format!("Bearer {}", self.token))
            .map_err(|_| McpError::MissingToken)?;
        headers.insert(AUTHORIZATION, auth);
        if let Some(sid) = &self.session_id {
            if let Ok(val) = HeaderValue::from_str(sid) {
                headers.insert(HeaderName::from_static("mcp-session-id"), val);
            }
        }
        if let Ok(val) = HeaderValue::from_str(&self.protocol_version) {
            headers.insert(HeaderName::from_static("mcp-protocol-version"), val);
        }
        for (k, v) in &self.extra_headers {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                headers.insert(name, val);
            }
        }
        Ok(headers)
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        let headers = self.build_headers()?;
        let body = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let _ = self
            .client
            .post(self.endpoint.clone())
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|_| McpError::Network)?;
        Ok(())
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Result<Value, McpError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);

        let headers = self.build_headers()?;
        let body = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let resp = self
            .client
            .post(self.endpoint.clone())
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|_| McpError::Network)?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(McpError::Unauthorized);
        }
        if status.as_u16() == 404 {
            return Err(McpError::SessionExpired);
        }
        if !status.is_success() {
            return Err(McpError::HttpStatus(status.as_u16()));
        }

        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session_id = Some(sid.to_string());
        }

        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/json")
            .to_string();

        let bytes = resp.bytes().await.map_err(|_| McpError::Network)?;
        parse_rpc_response(&content_type, &bytes, id)
    }
}

fn is_loopback_test_url(url: &Url) -> bool {
    cfg!(test)
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

/// Parse a JSON-RPC 2.0 response from either `application/json` or
/// `text/event-stream`, enforcing the 4 MiB cap and matching `id`.
pub fn parse_rpc_response(content_type: &str, body: &[u8], id: u64) -> Result<Value, McpError> {
    if body.len() > MAX_MCP_BODY_BYTES {
        return Err(McpError::BodyTooLarge);
    }
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if ct == "text/event-stream" {
        let text = std::str::from_utf8(body).map_err(|_| McpError::InvalidResponse)?;
        let mut data_buf = String::new();
        for line in text.lines() {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() {
                if !data_buf.is_empty() {
                    if let Some(res) = try_extract_rpc_frame(&data_buf, id)? {
                        return Ok(res);
                    }
                    data_buf.clear();
                }
            } else if let Some(rest) = trimmed.strip_prefix("data:") {
                if !data_buf.is_empty() {
                    data_buf.push('\n');
                }
                data_buf.push_str(rest.trim_start());
            }
        }
        if !data_buf.is_empty() {
            if let Some(res) = try_extract_rpc_frame(&data_buf, id)? {
                return Ok(res);
            }
        }
        return Err(McpError::InvalidResponse);
    }

    let frame: Value = serde_json::from_slice(body).map_err(|_| McpError::InvalidResponse)?;
    extract_rpc_value(&frame, id)
}

fn try_extract_rpc_frame(raw: &str, id: u64) -> Result<Option<Value>, McpError> {
    let frame: Value = serde_json::from_str(raw).map_err(|_| McpError::InvalidResponse)?;
    // Skip JSON-RPC notifications (frames without an `id`).
    if frame.get("id").is_none() || frame.get("id") == Some(&Value::Null) {
        return Ok(None);
    }
    extract_rpc_value(&frame, id).map(Some)
}

fn extract_rpc_value(frame: &Value, expected_id: u64) -> Result<Value, McpError> {
    if frame.get("id").and_then(Value::as_u64) != Some(expected_id) {
        return Err(McpError::InvalidResponse);
    }
    if frame.get("error").is_some() {
        return Err(McpError::RpcError);
    }
    frame
        .get("result")
        .cloned()
        .ok_or(McpError::InvalidResponse)
}

/// Extract text and `isError` from an MCP `tools/call` result object
/// (ported in behaviour from opencode's `tool/mcp.ts`, MIT).
#[must_use]
pub fn parse_call_result(result: &Value) -> McpCallResult {
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    if let Some(structured) = result.get("structuredContent") {
        if !structured.is_null() {
            let text = serde_json::to_string(structured).unwrap_or_default();
            return McpCallResult { is_error, text };
        }
    }

    let mut parts: Vec<String> = Vec::new();
    let mut dropped_non_text = false;
    if let Some(content) = result.get("content").and_then(Value::as_array) {
        for item in content {
            let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
            if kind == "text" {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    parts.push(t.to_string());
                }
            } else {
                dropped_non_text = true;
            }
        }
    }
    if dropped_non_text {
        parts.push("[non-text content omitted]".to_string());
    }
    McpCallResult {
        is_error,
        text: parts.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_restricted_session_refuses_other_tools_before_sending() {
        // Port 9 on loopback: any request that went out would fail as Network.
        let mut session = McpSession {
            endpoint: Url::parse("http://127.0.0.1:9/mcp/").unwrap(),
            token: "t".to_string(),
            extra_headers: Vec::new(),
            session_id: None,
            protocol_version: MCP_PROTOCOL_VERSION.to_string(),
            next_id: 1,
            client: reqwest::Client::new(),
            allowed_tools: None,
        };
        session.restrict_tools(["get_me".to_string()]);
        assert_eq!(
            session.call_tool("get_file_contents", &json!({})).await,
            Err(McpError::ToolNotOffered)
        );
        assert_eq!(
            session.call_tool("get_me", &json!({})).await,
            Err(McpError::Network)
        );
    }
}
