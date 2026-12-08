//! Brave Search API and SSRF-hardened `fetch_page` tool for Gateway Chat.
//!
//! Security invariants:
//! - `fetch_page` opens ONLY URLs that appeared in a prior `web_search` result
//!   in this thread or that the user typed in one of their own messages.
//! - Rejects URLs with userinfo (`user@host`, ported from opencode's
//!   `permission.ts`, MIT), non-http(s) schemes, and non-public IPs (including
//!   IPv4-mapped IPv6 and NAT64 prefixes) both as literals and after DNS.
//! - Follows at most 3 redirects, checking every hop.
//! - Sends a markdown-first `Accept` header (ported from opencode's
//!   `tool/plugin/webfetch.ts`, MIT), no cookies, `.no_proxy()`, and caps the
//!   body at 2 MiB.
//! - All results carry `outside_content: true`.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::redirect::Policy;
use serde_json::{Value, json};

use super::NET_TOOL_TIMEOUT;
use crate::daemon::chat::store::ChatMessageWithAttachments;

/// Brave Web Search API v1 endpoint.
pub const BRAVE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";

/// Maximum search results returned per `web_search` call.
pub const MAX_SEARCH_COUNT: u8 = 10;

/// Maximum redirects followed by `fetch_page`.
pub const MAX_REDIRECTS: usize = 3;

/// Maximum response body bytes read by `fetch_page` (2 MiB).
pub const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;

/// Markdown-first `Accept` header (from opencode's `tool/plugin/webfetch.ts`, MIT).
const FETCH_ACCEPT_HEADER: &str =
    "text/markdown;q=1.0, text/plain;q=0.9, text/html;q=0.8, application/xhtml+xml;q=0.7";

/// Content-free error returned by web tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebError {
    MissingKey,
    InvalidQuery,
    InvalidUrl,
    UrlHasUserinfo,
    UrlNotAllowed,
    PrivateHost,
    TooManyRedirects,
    UnsupportedContentType,
    BodyTooLarge,
    HttpStatus(u16),
    Network,
    InvalidResponse,
}

impl WebError {
    #[must_use]
    pub fn to_tool_message(self) -> String {
        match self {
            Self::MissingKey => "web-search-key-missing".to_string(),
            Self::InvalidQuery => "web-search-invalid-query".to_string(),
            Self::InvalidUrl => "fetch-page-invalid-url".to_string(),
            Self::UrlHasUserinfo => "fetch-page-userinfo-refused".to_string(),
            Self::UrlNotAllowed => {
                "fetch-page-url-not-allowed: URL must appear in a web_search result or a user message in this chat".to_string()
            }
            Self::PrivateHost => "fetch-page-private-host-refused".to_string(),
            Self::TooManyRedirects => "fetch-page-too-many-redirects".to_string(),
            Self::UnsupportedContentType => "fetch-page-unsupported-content-type".to_string(),
            Self::BodyTooLarge => "fetch-page-body-too-large".to_string(),
            Self::HttpStatus(code) => format!("web-http-error-{code}"),
            Self::Network => "web-network-error".to_string(),
            Self::InvalidResponse => "web-invalid-response".to_string(),
        }
    }
}

/// Canonical URL key: lowercased scheme and host, default port dropped,
/// fragment dropped, path and query preserved verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NormalizedUrl(String);

impl NormalizedUrl {
    /// Parse and normalize an http(s) URL, rejecting any URL with userinfo.
    pub fn parse(raw: &str) -> Result<Self, WebError> {
        let mut parsed = Url::parse(raw.trim()).map_err(|_| WebError::InvalidUrl)?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(WebError::InvalidUrl);
        }
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(WebError::UrlHasUserinfo);
        }
        if parsed.host_str().is_none() {
            return Err(WebError::InvalidUrl);
        }
        parsed.set_fragment(None);
        // `url::Url` already lowercases scheme and host and drops default ports
        // (80 for http, 443 for https) in `as_str()`.
        Ok(Self(parsed.as_str().to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Returns `true` iff `ip` is a globally routable public IP address.
///
/// Refuses loopback, RFC1918 private, link-local, CGNAT (100.64.0.0/10),
/// 0.0.0.0/8, unspecified, broadcast, multicast, documentation ranges,
/// ULA (`fc00::/7`), IPv6 link-local (`fe80::/10`), and IPv4-mapped or NAT64
/// (`64:ff9b::/96`, `64:ff9b:1::/48`) representations of any of these.
#[must_use]
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_ipv4(v4),
        IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    if ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_unspecified()
    {
        return false;
    }
    // 0.0.0.0/8 ("this network")
    if o[0] == 0 {
        return false;
    }
    // 100.64.0.0/10 (CGNAT / shared address space)
    if o[0] == 100 && (o[1] & 0b1100_0000) == 64 {
        return false;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if o[0] == 192 && o[1] == 0 && o[2] == 0 {
        return false;
    }
    // 192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24 (TEST-NET documentation)
    if (o[0] == 192 && o[1] == 0 && o[2] == 2)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
    {
        return false;
    }
    // 198.18.0.0/15 (benchmarking)
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    // 240.0.0.0/4 (reserved)
    if o[0] >= 240 {
        return false;
    }
    true
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return false;
    }
    // IPv4-mapped (`::ffff:a.b.c.d`) or IPv4-compatible.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let seg = ip.segments();
    // NAT64 well-known prefix `64:ff9b::/96` and local-use `64:ff9b:1::/48`.
    if seg[0] == 0x0064 && seg[1] == 0xff9b {
        let embedded = Ipv4Addr::new(
            (seg[6] >> 8) as u8,
            (seg[6] & 0xff) as u8,
            (seg[7] >> 8) as u8,
            (seg[7] & 0xff) as u8,
        );
        if seg[2] == 0 && seg[3] == 0 && seg[4] == 0 && seg[5] == 0 {
            return is_public_ipv4(embedded);
        }
        return false;
    }
    // ULA `fc00::/7`
    if (seg[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // Link-local `fe80::/10`
    if (seg[0] & 0xffc0) == 0xfe80 {
        return false;
    }
    // Site-local deprecated `fec0::/10`
    if (seg[0] & 0xffc0) == 0xfec0 {
        return false;
    }
    // Documentation `2001:db8::/32`
    if seg[0] == 0x2001 && seg[1] == 0x0db8 {
        return false;
    }
    // Discard-only `100::/64`
    if seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0 {
        return false;
    }
    true
}

/// Check an IP literal host before any network request is made.
fn check_host_not_private_literal(url: &Url) -> Result<(), WebError> {
    match url.host() {
        Some(url::Host::Ipv4(v4)) => {
            if !is_public_ipv4(v4) {
                return Err(WebError::PrivateHost);
            }
            Ok(())
        }
        Some(url::Host::Ipv6(v6)) => {
            if !is_public_ipv6(v6) {
                return Err(WebError::PrivateHost);
            }
            Ok(())
        }
        Some(url::Host::Domain(d)) => {
            let lower = d.to_ascii_lowercase();
            if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
                return Err(WebError::PrivateHost);
            }
            Ok(())
        }
        None => Err(WebError::InvalidUrl),
    }
}

/// Collect the set of normalized URLs that `fetch_page` is allowed to open in
/// this thread: ONLY URLs from prior `web_search` tool results or from the
/// user's own messages.
#[must_use]
pub fn allowed_urls(history: &[ChatMessageWithAttachments]) -> HashSet<NormalizedUrl> {
    let mut allowed = HashSet::new();
    for entry in history {
        if entry.message.role == "user" {
            for token in entry.message.content.split_whitespace() {
                let trimmed = token.trim_matches(|c: char| {
                    matches!(
                        c,
                        '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';'
                    )
                });
                let cleaned = trimmed.trim_end_matches('.');
                if cleaned.starts_with("http://") || cleaned.starts_with("https://") {
                    if let Ok(norm) = NormalizedUrl::parse(cleaned) {
                        allowed.insert(norm);
                    }
                }
            }
        } else if entry.message.role == "tool" {
            if let Some(tool) = entry.message.tool.as_ref() {
                if tool.name == "web_search" {
                    if let Ok(Value::Array(items)) =
                        serde_json::from_str::<Value>(&entry.message.content)
                    {
                        for item in items {
                            if let Some(u) = item.get("url").and_then(Value::as_str) {
                                if let Ok(norm) = NormalizedUrl::parse(u) {
                                    allowed.insert(norm);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    allowed
}

/// Evaluate whether a redirect hop from `prev` to `next` is permitted.
#[must_use]
pub fn redirect_allowed(
    prev: &Url,
    next: &Url,
    hops: usize,
    allowed: &HashSet<NormalizedUrl>,
) -> bool {
    if hops > MAX_REDIRECTS {
        return false;
    }
    let Ok(next_norm) = NormalizedUrl::parse(next.as_str()) else {
        return false;
    };
    if check_host_not_private_literal(next).is_err() {
        return false;
    }
    let same_host = prev
        .host_str()
        .zip(next.host_str())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    same_host || allowed.contains(&next_norm)
}

/// Custom DNS resolver that filters out every non-public IP address.
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let public: Vec<SocketAddr> = addrs.filter(|addr| is_public_ip(addr.ip())).collect();
            if public.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "no public addresses",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            let iter: Addrs = Box::new(public.into_iter());
            Ok(iter)
        })
    }
}

/// Query Brave Web Search API with the user's own subscription token.
pub async fn web_search(key: &str, query: &str, count: u8) -> Result<String, WebError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(WebError::MissingKey);
    }
    let query = query.trim();
    if query.is_empty() || query.len() > 1000 {
        return Err(WebError::InvalidQuery);
    }
    let clamped = count.clamp(1, MAX_SEARCH_COUNT);

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(NET_TOOL_TIMEOUT)
        .redirect(Policy::none())
        .build()
        .map_err(|_| WebError::Network)?;

    let resp = client
        .get(BRAVE_ENDPOINT)
        .query(&[("q", query), ("count", &clamped.to_string())])
        .header("X-Subscription-Token", key)
        .header(ACCEPT, "application/json")
        .send()
        .await
        .map_err(|_| WebError::Network)?;

    let status = resp.status();
    if !status.is_success() {
        return Err(WebError::HttpStatus(status.as_u16()));
    }

    let body: Value = resp.json().await.map_err(|_| WebError::InvalidResponse)?;
    let results = body
        .get("web")
        .and_then(|w| w.get("results"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let compact: Vec<Value> = results
        .into_iter()
        .take(clamped as usize)
        .filter_map(|item| {
            let title = item.get("title").and_then(Value::as_str)?.to_string();
            let url = item.get("url").and_then(Value::as_str)?.to_string();
            let snippet = item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Some(json!({
                "title": title,
                "url": url,
                "snippet": snippet,
            }))
        })
        .collect();

    serde_json::to_string(&compact).map_err(|_| WebError::InvalidResponse)
}

/// Fetch a web page from `allowed` with SSRF protection, redirect hop checks,
/// markdown-first `Accept`, and a 2 MiB body cap.
pub async fn fetch_page(url: &str, allowed: &HashSet<NormalizedUrl>) -> Result<String, WebError> {
    let norm = NormalizedUrl::parse(url)?;
    let parsed = Url::parse(norm.as_str()).map_err(|_| WebError::InvalidUrl)?;
    check_host_not_private_literal(&parsed)?;
    if !allowed.contains(&norm) {
        return Err(WebError::UrlNotAllowed);
    }

    let allowed_arc = Arc::new(allowed.clone());
    let policy = Policy::custom(move |attempt| {
        let hops = attempt.previous().len();
        if hops > MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        let Some(prev) = attempt.previous().last() else {
            return attempt.error("missing previous url");
        };
        if redirect_allowed(prev, attempt.url(), hops, &allowed_arc) {
            attempt.follow()
        } else {
            attempt.error("redirect refused")
        }
    });

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(NET_TOOL_TIMEOUT)
        .redirect(policy)
        .dns_resolver(Arc::new(PublicOnlyResolver))
        .build()
        .map_err(|_| WebError::Network)?;

    let resp = client
        .get(parsed)
        .header(ACCEPT, FETCH_ACCEPT_HEADER)
        .send()
        .await
        .map_err(|_| WebError::Network)?;

    let status = resp.status();
    if !status.is_success() {
        return Err(WebError::HttpStatus(status.as_u16()));
    }

    let ct = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("text/plain")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let is_html = matches!(ct.as_str(), "text/html" | "application/xhtml+xml");
    let is_plain_or_md = matches!(
        ct.as_str(),
        "text/markdown" | "text/x-markdown" | "text/plain"
    );
    if !is_html && !is_plain_or_md {
        return Err(WebError::UnsupportedContentType);
    }

    let mut resp = resp;
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| WebError::Network)? {
        if bytes.len() + chunk.len() > MAX_PAGE_BYTES {
            let take = MAX_PAGE_BYTES - bytes.len();
            bytes.extend_from_slice(&chunk[..take]);
            break;
        }
        bytes.extend_from_slice(&chunk);
    }

    let text = String::from_utf8_lossy(&bytes).into_owned();
    if is_html {
        Ok(html_to_text(&text))
    } else {
        Ok(text)
    }
}

/// Minimal HTML-to-text stripper (no external crate): drops `<script>`,
/// `<style>`, `<noscript>`, and `<template>` contents; turns block tags into
/// newlines; decodes common HTML entities and numeric character references;
/// collapses redundant whitespace.
#[must_use]
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let bytes = html.as_bytes();
    let mut i = 0;
    let mut skip_tag: Option<&'static str> = None;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(rel_end) = html[i..].find('>') else {
                break;
            };
            let tag_inner = html[i + 1..i + rel_end].trim();
            i += rel_end + 1;

            let is_close = tag_inner.starts_with('/');
            let name_src = if is_close { &tag_inner[1..] } else { tag_inner };
            let tag_name: String = name_src
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_lowercase())
                .collect();

            if let Some(active) = skip_tag {
                if is_close && tag_name == active {
                    skip_tag = None;
                }
                continue;
            }

            if !is_close {
                match tag_name.as_str() {
                    "script" => {
                        skip_tag = Some("script");
                        continue;
                    }
                    "style" => {
                        skip_tag = Some("style");
                        continue;
                    }
                    "noscript" => {
                        skip_tag = Some("noscript");
                        continue;
                    }
                    "template" => {
                        skip_tag = Some("template");
                        continue;
                    }
                    _ => {}
                }
            }

            if matches!(
                tag_name.as_str(),
                "p" | "div"
                    | "br"
                    | "li"
                    | "tr"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "blockquote"
                    | "pre"
                    | "section"
                    | "article"
                    | "header"
                    | "footer"
            ) {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        } else if skip_tag.is_some() {
            i += 1;
        } else {
            let next_lt = html[i..].find('<').map_or(bytes.len(), |p| i + p);
            out.push_str(&decode_entities(&html[i..next_lt]));
            i = next_lt;
        }
    }

    // Collapse runs of horizontal whitespace and excessive blank lines.
    let mut cleaned = String::with_capacity(out.len());
    let mut prev_blank = false;
    for line in out.lines() {
        let collapsed: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if !prev_blank && !cleaned.is_empty() {
                cleaned.push('\n');
                prev_blank = true;
            }
        } else {
            if !cleaned.is_empty() && !cleaned.ends_with('\n') {
                cleaned.push('\n');
            }
            cleaned.push_str(&collapsed);
            cleaned.push('\n');
            prev_blank = false;
        }
    }
    cleaned.trim().to_string()
}

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';').filter(|&p| p <= 12) {
            let entity = &after[..semi];
            let decoded = match entity {
                "amp" => Some("&".to_string()),
                "lt" => Some("<".to_string()),
                "gt" => Some(">".to_string()),
                "quot" => Some("\"".to_string()),
                "apos" | "#39" | "#x27" => Some("'".to_string()),
                "nbsp" => Some(" ".to_string()),
                other if other.starts_with("#x") || other.starts_with("#X") => {
                    u32::from_str_radix(&other[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                }
                other if other.starts_with('#') => other[1..]
                    .parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string()),
                _ => None,
            };
            if let Some(val) = decoded {
                out.push_str(&val);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
