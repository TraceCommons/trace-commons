//! Read-only Gemini OAuth usage collector.
//!
//! Reads `$GEMINI_CLI_HOME/oauth_creds.json` (or `~/.gemini/oauth_creds.json`)
//! without modifying or renewing tokens, checks optional `settings.json` for
//! non-OAuth auth modes, and queries Google Cloud Code Assist's
//! `loadCodeAssist` + `retrieveUserQuota` endpoints using the bearer token.
//!
//! When Gemini CLI has no usable sign-in, a pressed Refresh on macOS reads
//! Antigravity's Gemini sign-in instead: the one Keychain item Antigravity
//! keeps with go-keyring (service "gemini", account "antigravity"). It is
//! read only on that Refresh, never written, and its token is never renewed;
//! the same two Cloud Code endpoints answer for it (both are in Antigravity's
//! own `agy` client).
//!
//! Credentials, raw emails/account IDs, raw project IDs, and raw HTTP error
//! bodies never leave this module.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::OwnedSemaphorePermit;
use trace_commons_contributor_platform::external_claude_credentials::{
    self as external, SecretBytes,
};

use super::providers::{
    HTTP_TIMEOUT, bounded_json, failure, fingerprint, native_read, request_error, usage_client,
};
use super::{Identity, LoginSpec, ProbeFailure, Reading, ReadingSource, Window, file_revision};

const MAX_BYTES: usize = 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const REREADS: usize = 2;
const REREAD_DELAY: Duration = Duration::from_millis(50);
const EXPIRY_MARGIN_SECONDS: i64 = 60;
const DAILY_WINDOW_MINS: u64 = 24 * 60;
const MILLIS_THRESHOLD: i64 = 10_000_000_000;
/// A Keychain read may wait on the macOS prompt; Claude's reader allows the same.
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(180);
/// go-keyring on macOS stores a value as this prefix and its base64.
const KEYRING_BASE64_PREFIX: &[u8] = b"go-keyring-base64:";

const LOAD_CODE_ASSIST_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
const RETRIEVE_USER_QUOTA_URL: &str =
    "https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota";
const ANTIGRAVITY_USER_AGENT: &str = "antigravity";

/// Detection without reading credential contents: Gemini CLI's files, or
/// Antigravity's CLI folder existing. `~/.gemini/antigravity-ide` alone is
/// not a detection.
pub(super) fn is_detected(root: &Path) -> bool {
    root.join("oauth_creds.json").is_file()
        || root.join("settings.json").is_file()
        || antigravity_present(root)
}

/// Whether `<root>/antigravity-cli` exists as a directory (the root being
/// `$GEMINI_CLI_HOME` or `~/.gemini`). One stat, nothing in it is read or
/// listed (owner, 2026-12-07).
fn antigravity_present(root: &Path) -> bool {
    root.join("antigravity-cli").is_dir()
}

/// Credential-free invalidation revision using file metadata only. For
/// Antigravity only its folder's presence counts: the folder changes all the
/// time while Antigravity runs, so its times are never part of it.
pub(super) fn metadata_revision(root: &Path) -> String {
    format!(
        "{}|{}|{}",
        file_revision(&root.join("oauth_creds.json")),
        file_revision(&root.join("settings.json")),
        antigravity_present(root)
    )
}

/// Antigravity's Keychain item, behind a seam so a test never reaches the
/// real one. Read-only: there is no write, renew or delete here.
pub(super) trait AntigravityKeychain: Send + Sync {
    /// Whether this platform keeps the item at all (macOS only).
    fn supported(&self) -> bool;
    /// The item's payload. With `allow_ui` false the query refuses to show a
    /// dialog and reports `external::INTERACTION_REQUIRED` when one is needed.
    fn read(&self, allow_ui: bool) -> Result<Option<SecretBytes>, &'static str>;
}

struct AntigravityItem;
impl AntigravityKeychain for AntigravityItem {
    fn supported(&self) -> bool {
        cfg!(target_os = "macos")
    }
    fn read(&self, allow_ui: bool) -> Result<Option<SecretBytes>, &'static str> {
        external::read_antigravity(allow_ui)
    }
}

pub(super) struct Target {
    client: reqwest::Client,
    /// Test-only endpoint base override; `None` in production.
    base: Option<reqwest::Url>,
    keychain: Arc<dyn AntigravityKeychain>,
}

impl Target {
    pub(super) fn production() -> Result<Self, &'static str> {
        Ok(Self {
            client: usage_client()?,
            base: None,
            keychain: Arc::new(AntigravityItem),
        })
    }

    fn load_code_assist_url(&self) -> Result<reqwest::Url, &'static str> {
        match &self.base {
            Some(base) => reqwest::Url::parse(&format!(
                "{}/v1internal:loadCodeAssist",
                base.as_str().trim_end_matches('/')
            ))
            .map_err(|_| "base_url_refused"),
            None => reqwest::Url::parse(LOAD_CODE_ASSIST_URL).map_err(|_| "base_url_refused"),
        }
    }

    fn retrieve_user_quota_url(&self) -> Result<reqwest::Url, &'static str> {
        match &self.base {
            Some(base) => reqwest::Url::parse(&format!(
                "{}/v1internal:retrieveUserQuota",
                base.as_str().trim_end_matches('/')
            ))
            .map_err(|_| "base_url_refused"),
            None => reqwest::Url::parse(RETRIEVE_USER_QUOTA_URL).map_err(|_| "base_url_refused"),
        }
    }
}

struct Credential {
    token: SecretBytes,
    identity: Identity,
    file_identity: String,
    expired: bool,
}

#[derive(Deserialize)]
struct OAuthDocument<'a> {
    #[serde(borrow, default)]
    access_token: Option<Cow<'a, str>>,
    #[serde(default)]
    expiry_date: Option<Value>,
    #[serde(borrow, default)]
    id_token: Option<Cow<'a, str>>,
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

fn header_safe(value: &str) -> bool {
    value.len() <= 16 * 1024 && !value.chars().any(char::is_control)
}

fn jwt_payload(token: &str) -> Option<Value> {
    let parts: Vec<_> = token.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let engine = base64::engine::GeneralPurpose::new(
        &base64::alphabet::URL_SAFE,
        base64::engine::GeneralPurposeConfig::new()
            .with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    let bytes = engine.decode(parts[1]).ok()?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
}

fn parse_expiry(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let raw = match value? {
        Value::Number(num) => {
            if let Some(i) = num.as_i64() {
                i
            } else {
                let f = num.as_f64().filter(|f| f.is_finite() && *f > 0.0)?;
                f.trunc() as i64
            }
        }
        _ => return None,
    };
    if raw <= 0 {
        return None;
    }
    if raw >= MILLIS_THRESHOLD {
        DateTime::from_timestamp_millis(raw)
    } else {
        DateTime::from_timestamp(raw, 0)
    }
}

fn read_bounded_secret(
    path: &Path,
    missing_reason: &'static str,
) -> Result<SecretBytes, &'static str> {
    let file =
        trace_commons_contributor_platform::local_files::open_import_file(path).map_err(|_| {
            if path.exists() {
                "unavailable"
            } else {
                missing_reason
            }
        })?;
    let mut bytes = Vec::new();
    let result = file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes);
    let bytes = SecretBytes::new(bytes);
    result.map_err(|_| "unavailable")?;
    if bytes.len() > MAX_BYTES {
        return Err("invalid_response");
    }
    Ok(bytes)
}

fn check_settings_auth_mode(root: &Path) -> Result<(), &'static str> {
    let path = root.join("settings.json");
    if !path.exists() {
        return Ok(());
    }
    let bytes = read_bounded_secret(&path, "auth_missing")?;
    let Ok(root_val) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(());
    };
    let selected = root_val
        .pointer("/security/auth/selectedType")
        .or_else(|| root_val.get("selectedAuthType"))
        .and_then(Value::as_str)
        .map(str::trim);
    if matches!(
        selected,
        Some("gemini-api-key" | "vertex-ai" | "api-key" | "compute-default-credentials")
    ) {
        return Err("auth_missing");
    }
    Ok(())
}

fn parse_credential(bytes: &[u8], now: DateTime<Utc>) -> Result<Credential, &'static str> {
    let document: OAuthDocument = serde_json::from_slice(bytes).map_err(|_| "auth_missing")?;
    let access = non_empty(document.access_token.as_deref())
        .filter(|token| header_safe(token))
        .ok_or("auth_missing")?;
    let expired = parse_expiry(document.expiry_date.as_ref())
        .is_some_and(|expiry| (expiry - now).num_seconds() <= EXPIRY_MARGIN_SECONDS);
    let claims = document.id_token.as_deref().and_then(jwt_payload);
    let sub = claims
        .as_ref()
        .and_then(|c| non_empty(c.get("sub").and_then(Value::as_str)))
        .map(str::to_owned);
    let email = claims
        .as_ref()
        .and_then(|c| non_empty(c.get("email").and_then(Value::as_str)))
        .map(str::to_owned);
    let account_fp = sub.as_deref().map(|v| fingerprint(v.as_bytes()));
    let email_fp = email.as_deref().map(|v| fingerprint(v.as_bytes()));
    let file_identity = sub
        .as_deref()
        .or(email.as_deref())
        .map(|v| fingerprint(v.as_bytes()))
        .unwrap_or_else(|| fingerprint(access.as_bytes()));
    let identity = Identity {
        account: account_fp.or_else(|| {
            if email_fp.is_none() {
                Some(fingerprint(access.as_bytes()))
            } else {
                None
            }
        }),
        email: email_fp,
        organization: None,
    };
    Ok(Credential {
        token: SecretBytes::new(access.as_bytes().to_vec()),
        identity,
        file_identity,
        expired,
    })
}

fn read_credential(root: &Path, now: DateTime<Utc>) -> Result<Credential, &'static str> {
    check_settings_auth_mode(root)?;
    let bytes = read_bounded_secret(&root.join("oauth_creds.json"), "auth_missing")?;
    parse_credential(&bytes, now)
}

async fn load(root: &Path, lease: &Arc<OwnedSemaphorePermit>) -> Result<Credential, ProbeFailure> {
    let mut rereads = REREADS;
    loop {
        let attempt_root = root.to_path_buf();
        let attempt = tokio::time::timeout(
            READ_TIMEOUT,
            native_read(Arc::clone(lease), move || {
                read_credential(&attempt_root, Utc::now())
            }),
        )
        .await
        .map_err(|_| failure("timeout", None))?
        .map_err(|reason| failure(reason, None))?;
        let settled = attempt.as_ref().is_ok_and(|cred| !cred.expired);
        if settled || rereads == 0 {
            return match attempt {
                Ok(cred) if cred.expired => Err(failure("auth_expired", Some(cred.identity))),
                Ok(cred) => Ok(cred),
                Err(reason) => Err(failure(reason, None)),
            };
        }
        rereads -= 1;
        tokio::time::sleep(REREAD_DELAY).await;
    }
}

#[derive(Deserialize)]
struct AntigravityNestedToken<'a> {
    #[serde(borrow, default)]
    access_token: Option<Cow<'a, str>>,
    #[serde(default)]
    expiry: Option<Value>,
}

#[derive(Deserialize)]
struct AntigravityToken<'a> {
    #[serde(borrow, default)]
    access_token: Option<Cow<'a, str>>,
    #[serde(default)]
    expiry: Option<Value>,
    #[serde(borrow, default)]
    token: Option<AntigravityNestedToken<'a>>,
    #[serde(borrow, default)]
    id_token_email: Option<Cow<'a, str>>,
}

/// An `oauth2.Token`'s `expiry`: RFC 3339, where Go's zero time means none.
/// Epoch seconds or milliseconds are read as Gemini CLI's file has them.
fn parse_token_expiry(value: Option<&Value>) -> Option<DateTime<Utc>> {
    match value? {
        Value::String(raw) => DateTime::parse_from_rfc3339(raw.trim())
            .ok()
            .map(|at| at.with_timezone(&Utc))
            .filter(|at| at.timestamp() > 0),
        other => parse_expiry(Some(other)),
    }
}

/// Antigravity's Keychain payload, untrusted: go-keyring's base64 form or
/// plain JSON, holding either Antigravity's wrapped envelope (`{"token":
/// {"access_token", "expiry"}, "id_token_email": ...}`) or a flat Go
/// `oauth2.Token`. Any other shape is `invalid_response`, never guessed at.
/// Only the access token, its expiry, and optional email fingerprint are read;
/// the refresh token is never materialized.
fn parse_antigravity(bytes: &[u8], now: DateTime<Utc>) -> Result<Credential, &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err("invalid_response");
    }
    let trimmed = bytes.trim_ascii();
    let decoded;
    let json: &[u8] = match trimmed.strip_prefix(KEYRING_BASE64_PREFIX) {
        Some(encoded) => {
            decoded = SecretBytes::new(
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| "invalid_response")?,
            );
            &decoded
        }
        None => trimmed,
    };
    let document: AntigravityToken =
        serde_json::from_slice(json).map_err(|_| "invalid_response")?;
    let (raw_access, raw_expiry) = if non_empty(document.access_token.as_deref()).is_some() {
        (document.access_token.as_deref(), document.expiry.as_ref())
    } else if let Some(nested) = document.token.as_ref() {
        (nested.access_token.as_deref(), nested.expiry.as_ref())
    } else {
        (None, None)
    };
    let access = non_empty(raw_access)
        .filter(|token| header_safe(token))
        .ok_or("auth_missing")?;
    let expired = parse_token_expiry(raw_expiry)
        .is_some_and(|expiry| (expiry - now).num_seconds() <= EXPIRY_MARGIN_SECONDS);
    let (identity, file_identity) = match non_empty(document.id_token_email.as_deref()) {
        Some(email) => {
            let email_fp = fingerprint(email.as_bytes());
            (
                Identity {
                    account: None,
                    email: Some(email_fp.clone()),
                    organization: None,
                },
                email_fp,
            )
        }
        None => {
            // Flat oauth2.Token payloads carry no email: the token fingerprint
            // is the only account evidence.
            let token_fingerprint = fingerprint(access.as_bytes());
            (
                Identity {
                    account: Some(token_fingerprint.clone()),
                    email: None,
                    organization: None,
                },
                token_fingerprint,
            )
        }
    };
    Ok(Credential {
        token: SecretBytes::new(access.as_bytes().to_vec()),
        identity,
        file_identity,
        expired,
    })
}

/// Silent first: the Security query itself refuses to show a dialog. Only an
/// interaction-required answer earns a second read that may prompt; a Deny is
/// final, so it is never followed by another dialog. Called only on a pressed
/// Refresh.
fn read_antigravity_item(
    keychain: &dyn AntigravityKeychain,
) -> Result<Option<SecretBytes>, &'static str> {
    match keychain.read(false) {
        Err(reason) if reason == external::INTERACTION_REQUIRED => {
            keychain.read(true).map_err(|reason| {
                if reason == external::INTERACTION_REQUIRED {
                    "keychain_needs_permission"
                } else {
                    reason
                }
            })
        }
        other => other,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    GeminiCli,
    Antigravity,
}

/// Gemini CLI's file first; then, on a pressed Refresh only, Antigravity's
/// Keychain item. A silent read never queries the Keychain.
async fn load_any(
    root: &Path,
    interactive: bool,
    lease: &Arc<OwnedSemaphorePermit>,
    keychain: &Arc<dyn AntigravityKeychain>,
) -> Result<(Credential, Source), ProbeFailure> {
    let cli = match load(root, lease).await {
        Ok(credential) => return Ok((credential, Source::GeminiCli)),
        Err(failure) => failure,
    };
    if !keychain.supported() || !matches!(cli.reason, "auth_missing" | "auth_expired") {
        return Err(cli);
    }
    if !interactive {
        // With Antigravity present this is not a sign-in problem yet: its
        // item waits for Refresh, and an earlier Antigravity reading must not
        // be cleared by a read that never looked at it. Without it, Gemini
        // CLI's own reason stands.
        return Err(
            if cli.reason == "auth_missing" && antigravity_present(root) {
                failure("keychain_needs_permission", None)
            } else {
                cli
            },
        );
    }
    let keychain = Arc::clone(keychain);
    let read = tokio::time::timeout(
        KEYCHAIN_TIMEOUT,
        native_read(Arc::clone(lease), move || {
            read_antigravity_item(keychain.as_ref())?
                .map(|bytes| parse_antigravity(&bytes, Utc::now()))
                .transpose()
        }),
    )
    .await
    .map_err(|_| failure("credential_read_timeout", None))?
    .map_err(|reason| failure(reason, None))?;
    match read {
        Err(reason) => Err(failure(reason, None)),
        // No Antigravity item either: Gemini CLI's own reason stands.
        Ok(None) => Err(cli),
        // Never renewed: Antigravity renews its own token when it runs.
        Ok(Some(credential)) if credential.expired => {
            Err(failure("auth_expired", Some(credential.identity)))
        }
        Ok(Some(credential)) => Ok((credential, Source::Antigravity)),
    }
}

fn map_http_status(status: u16) -> Result<(), &'static str> {
    match status {
        200..=299 => Ok(()),
        401 => Err("auth_expired"),
        403 => Err("scope_missing"),
        429 => Err("rate_limited"),
        _ => Err("unavailable"),
    }
}

fn extract_project(value: &Value) -> Option<String> {
    let field = value.get("cloudaicompanionProject")?;
    if let Some(s) = field.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(s.to_owned());
    }
    field
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn model_group(model_id: &str) -> String {
    let lower = model_id.to_ascii_lowercase();
    if lower.contains("pro") {
        "Pro".to_owned()
    } else if lower.contains("flash") {
        "Flash".to_owned()
    } else if lower.contains("claude") {
        "Claude".to_owned()
    } else {
        model_id.to_owned()
    }
}

fn group_rank(label: &str) -> (u8, &str) {
    match label {
        "Pro" => (0, label),
        "Flash" => (1, label),
        "Claude" => (2, label),
        other => (3, other),
    }
}

fn parse_quota_response(value: &Value) -> Result<Vec<Window>, &'static str> {
    let buckets = value
        .get("buckets")
        .and_then(Value::as_array)
        .ok_or("invalid_response")?;
    struct Best {
        used_permille: u16,
        resets_at: Option<DateTime<Utc>>,
    }
    let mut grouped: BTreeMap<String, Best> = BTreeMap::new();
    for bucket in buckets {
        let Some(obj) = bucket.as_object() else {
            continue;
        };
        let Some(fraction) = obj
            .get("remainingFraction")
            .and_then(Value::as_f64)
            .filter(|f| f.is_finite() && (0.0..=1.0).contains(f))
        else {
            continue;
        };
        let Some(model_id) = obj
            .get("modelId")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let used_permille = ((1.0 - fraction) * 1000.0).round().clamp(0.0, 1000.0) as u16;
        let resets_at = obj
            .get("resetTime")
            .and_then(Value::as_str)
            .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
            .map(|dt| dt.with_timezone(&Utc));
        let group = model_group(model_id);
        let replace = match grouped.get(&group) {
            None => true,
            Some(prev) => {
                if used_permille != prev.used_permille {
                    used_permille > prev.used_permille
                } else {
                    match (resets_at, prev.resets_at) {
                        (Some(a), Some(b)) => a < b,
                        (Some(_), None) => true,
                        _ => false,
                    }
                }
            }
        };
        if replace {
            grouped.insert(
                group,
                Best {
                    used_permille,
                    resets_at,
                },
            );
        }
    }
    let mut entries: Vec<(String, Best)> = grouped.into_iter().collect();
    entries.sort_by(|(a, _), (b, _)| group_rank(a).cmp(&group_rank(b)));
    Ok(entries
        .into_iter()
        .map(|(label, best)| Window {
            lane: "model".into(),
            label: Some(label),
            duration_mins: Some(DAILY_WINDOW_MINS),
            used_permille: Some(best.used_permille),
            resets_at: best.resets_at,
        })
        .collect())
}

pub(super) async fn collect(
    login: &LoginSpec,
    interactive: bool,
    lease: &Arc<OwnedSemaphorePermit>,
) -> Result<Reading, ProbeFailure> {
    let target = Target::production().map_err(|reason| failure(reason, None))?;
    collect_via(login, interactive, lease, &target).await
}

pub(super) async fn collect_via(
    login: &LoginSpec,
    interactive: bool,
    lease: &Arc<OwnedSemaphorePermit>,
    target: &Target,
) -> Result<Reading, ProbeFailure> {
    let load_url = target
        .load_code_assist_url()
        .map_err(|reason| failure(reason, None))?;
    let quota_url = target
        .retrieve_user_quota_url()
        .map_err(|reason| failure(reason, None))?;
    let (cred, source) = load_any(&login.root, interactive, lease, &target.keychain).await?;
    let identity = cred.identity.clone();
    let token = std::str::from_utf8(&cred.token)
        .map_err(|_| failure("auth_missing", Some(identity.clone())))?;

    let deadline = tokio::time::Instant::now() + HTTP_TIMEOUT;

    // Step A: loadCodeAssist (best effort on non-auth errors, matching CodexBar).
    let ide_type = match source {
        Source::GeminiCli => "IDE_UNSPECIFIED",
        Source::Antigravity => "ANTIGRAVITY",
    };
    let load_body = json!({
        "metadata": {
            "ideType": ide_type,
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI"
        }
    });
    let mut load_req = target
        .client
        .post(load_url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .json(&load_body)
        .timeout(HTTP_TIMEOUT);
    if source == Source::Antigravity {
        load_req = load_req.header(reqwest::header::USER_AGENT, ANTIGRAVITY_USER_AGENT);
    }
    let load_resp = load_req.send().await;
    let project: Option<String> = match load_resp {
        Ok(resp) => {
            let code = resp.status().as_u16();
            if matches!(code, 401 | 403 | 429) {
                if let Err(reason) = map_http_status(code) {
                    return Err(failure(reason, Some(identity)));
                }
                None
            } else if (200..=299).contains(&code) {
                bounded_json(resp)
                    .await
                    .ok()
                    .and_then(|v| extract_project(&v))
            } else {
                None
            }
        }
        Err(err) => {
            if err.is_timeout() {
                return Err(failure("request_timeout", Some(identity)));
            }
            None
        }
    };

    // Step B: retrieveUserQuota within the remaining HTTP budget.
    let remaining_budget = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining_budget.is_zero() {
        return Err(failure("request_timeout", Some(identity)));
    }
    let quota_body = match project {
        Some(project) => json!({ "project": project }),
        None => json!({}),
    };
    let mut quota_req = target
        .client
        .post(quota_url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .json(&quota_body)
        .timeout(remaining_budget);
    if source == Source::Antigravity {
        quota_req = quota_req.header(reqwest::header::USER_AGENT, ANTIGRAVITY_USER_AGENT);
    }
    let quota_resp = quota_req
        .send()
        .await
        .map_err(|err| failure(request_error(err), Some(identity.clone())))?;
    map_http_status(quota_resp.status().as_u16())
        .map_err(|reason| failure(reason, Some(identity.clone())))?;
    let quota_json = bounded_json(quota_resp)
        .await
        .map_err(|reason| failure(reason, Some(identity.clone())))?;
    let windows = parse_quota_response(&quota_json)
        .map_err(|reason| failure(reason, Some(identity.clone())))?;

    // Post-read witness: ensure oauth_creds.json wasn't swapped or deleted
    // mid-read. Antigravity's item is not read again (that could prompt a
    // second time); Gemini CLI's files must still be as they were, so a
    // sign-in that appeared meanwhile is a change.
    let witness_root = login.root.clone();
    let expected_id = cred.file_identity.clone();
    let revision = tokio::time::timeout(
        READ_TIMEOUT,
        native_read(Arc::clone(lease), move || {
            if source == Source::GeminiCli {
                let current = read_credential(&witness_root, Utc::now())?;
                if current.file_identity != expected_id {
                    return Err("auth_changed");
                }
            }
            Ok(metadata_revision(&witness_root))
        }),
    )
    .await
    .map_err(|_| failure("timeout", Some(identity.clone())))?
    .map_err(|reason| failure(reason, Some(identity.clone())))?
    .map_err(|reason| failure(reason, Some(identity.clone())))?;

    Ok(Reading {
        windows,
        banked_resets: None,
        identity,
        native_revision: Some(revision),
        source: ReadingSource::Api,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::subscription_usage::Provider;
    use std::sync::Mutex;

    const TOKEN: &str = "fixture-gemini-access-token-never-logged";

    fn jwt(payload: Value) -> String {
        let encode = |value: &Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(serde_json::to_vec(value).unwrap())
        };
        format!(
            "{}.{}.signature",
            encode(&json!({"alg":"none"})),
            encode(&payload)
        )
    }

    fn write_creds(root: &Path, expiry_ms: i64, sub: &str, email: &str, token: &str) {
        let creds = json!({
            "access_token": token,
            "refresh_token": "fixture-refresh-token-never-used",
            "id_token": jwt(json!({ "sub": sub, "email": email })),
            "expiry_date": expiry_ms,
        });
        std::fs::write(
            root.join("oauth_creds.json"),
            serde_json::to_vec(&creds).unwrap(),
        )
        .unwrap();
    }

    fn test_login(root: &Path) -> LoginSpec {
        LoginSpec {
            provider: Provider::Gemini,
            root: root.to_path_buf(),
            id: "gemini-default".into(),
            label: "Gemini".into(),
            default_login: true,
            native_executable: None,
            config_dir: None,
            secure_storage_dir: None,
            metadata_revision: None,
            native_revision: Some(metadata_revision(root)),
        }
    }

    #[derive(Clone, Debug)]
    struct SeenRequest {
        path: String,
        authorization: Option<String>,
        user_agent: Option<String>,
        body: Value,
    }

    struct FakeServer {
        base: reqwest::Url,
        seen: Arc<Mutex<Vec<SeenRequest>>>,
    }

    async fn spawn_server(
        load_status: u16,
        load_body: Value,
        quota_status: u16,
        quota_body: Value,
        on_quota: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> FakeServer {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&seen);
        let app = axum::Router::new().fallback(
            move |uri: axum::http::Uri,
                  headers: axum::http::HeaderMap,
                  axum::Json(body): axum::Json<Value>| {
                let record = Arc::clone(&record);
                let load_body = load_body.clone();
                let quota_body = quota_body.clone();
                let on_quota = on_quota.clone();
                async move {
                    let auth = headers
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    let user_agent = headers
                        .get("user-agent")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    let path = uri.path().to_owned();
                    record.lock().unwrap().push(SeenRequest {
                        path: path.clone(),
                        authorization: auth,
                        user_agent,
                        body,
                    });
                    if path.ends_with("loadCodeAssist") {
                        (
                            axum::http::StatusCode::from_u16(load_status).unwrap(),
                            axum::Json(load_body),
                        )
                    } else {
                        if let Some(cb) = on_quota {
                            cb();
                        }
                        (
                            axum::http::StatusCode::from_u16(quota_status).unwrap(),
                            axum::Json(quota_body),
                        )
                    }
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        FakeServer {
            base: reqwest::Url::parse(&format!("http://{addr}/")).unwrap(),
            seen,
        }
    }

    fn test_target(base: reqwest::Url) -> Target {
        target_with(base, FakeAntigravity::absent())
    }

    fn target_with(base: reqwest::Url, keychain: Arc<FakeAntigravity>) -> Target {
        Target {
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            base: Some(base),
            keychain,
        }
    }

    /// A stand-in for Antigravity's Keychain item. Records each read's
    /// `allow_ui`; it has no write, so nothing can be renewed through it.
    struct FakeAntigravity {
        supported: bool,
        silent: Result<Option<Vec<u8>>, &'static str>,
        with_ui: Result<Option<Vec<u8>>, &'static str>,
        reads: Mutex<Vec<bool>>,
    }

    impl FakeAntigravity {
        fn new(
            silent: Result<Option<Vec<u8>>, &'static str>,
            with_ui: Result<Option<Vec<u8>>, &'static str>,
        ) -> Arc<Self> {
            Arc::new(Self {
                supported: true,
                silent,
                with_ui,
                reads: Mutex::new(Vec::new()),
            })
        }
        /// Off macOS: there is no item to read.
        fn absent() -> Arc<Self> {
            Arc::new(Self {
                supported: false,
                silent: Err("unexpected"),
                with_ui: Err("unexpected"),
                reads: Mutex::new(Vec::new()),
            })
        }
        fn reads(&self) -> Vec<bool> {
            self.reads.lock().unwrap().clone()
        }
    }

    impl AntigravityKeychain for FakeAntigravity {
        fn supported(&self) -> bool {
            self.supported
        }
        fn read(&self, allow_ui: bool) -> Result<Option<SecretBytes>, &'static str> {
            self.reads.lock().unwrap().push(allow_ui);
            let answer = if allow_ui {
                &self.with_ui
            } else {
                &self.silent
            };
            answer.clone().map(|bytes| bytes.map(SecretBytes::new))
        }
    }

    #[tokio::test]
    async fn collects_pro_and_flash_windows_with_most_constrained_bucket_per_group() {
        let dir = tempfile::tempdir().unwrap();
        let future_ms = (Utc::now() + chrono::Duration::hours(1)).timestamp_millis();
        write_creds(
            dir.path(),
            future_ms,
            "google-sub-secret-123",
            "user@example.test",
            TOKEN,
        );
        let server = spawn_server(
            200,
            json!({ "cloudaicompanionProject": { "id": "secret-gcp-project-id" } }),
            200,
            json!({
                "buckets": [
                    { "modelId": "gemini-2.5-flash", "remainingFraction": 0.90, "resetTime": "2026-12-08T12:00:00Z" },
                    { "modelId": "gemini-2.5-pro", "remainingFraction": 0.75, "resetTime": "2026-12-08T10:00:00Z" },
                    { "modelId": "gemini-3.5-pro", "remainingFraction": 0.40, "resetTime": "2026-12-08T08:00:00Z" },
                    { "modelId": "gemini-2.5-flash-lite", "remainingFraction": 0.65, "resetTime": "2026-12-08T09:00:00Z" }
                ]
            }),
            None,
        )
        .await;

        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());
        let reading = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base),
        )
        .await
        .unwrap();

        assert_eq!(reading.source, ReadingSource::Api);
        assert!(reading.native_revision.is_some());
        assert_eq!(reading.windows.len(), 2);
        assert_eq!(reading.windows[0].lane, "model");
        assert_eq!(reading.windows[0].label.as_deref(), Some("Pro"));
        assert_eq!(reading.windows[0].used_permille, Some(600));
        assert_eq!(reading.windows[0].duration_mins, Some(1440));
        assert_eq!(
            reading.windows[0].resets_at,
            Some(
                DateTime::parse_from_rfc3339("2026-12-08T08:00:00Z")
                    .unwrap()
                    .with_timezone(&Utc)
            )
        );
        assert_eq!(reading.windows[1].lane, "model");
        assert_eq!(reading.windows[1].label.as_deref(), Some("Flash"));
        assert_eq!(reading.windows[1].used_permille, Some(350));
        assert_eq!(reading.windows[1].duration_mins, Some(1440));

        // Identity stores fingerprints only, never raw email/sub/token.
        assert_eq!(
            reading.identity.account,
            Some(fingerprint(b"google-sub-secret-123"))
        );
        assert_eq!(
            reading.identity.email,
            Some(fingerprint(b"user@example.test"))
        );

        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].path, "/v1internal:loadCodeAssist");
        assert_eq!(
            seen[0].authorization.as_deref(),
            Some("Bearer fixture-gemini-access-token-never-logged")
        );
        assert_eq!(seen[1].path, "/v1internal:retrieveUserQuota");
        assert_eq!(seen[1].body, json!({ "project": "secret-gcp-project-id" }));
    }

    #[tokio::test]
    async fn load_code_assist_500_falls_back_to_empty_quota_request() {
        let dir = tempfile::tempdir().unwrap();
        let future_s = (Utc::now() + chrono::Duration::hours(1)).timestamp();
        write_creds(dir.path(), future_s, "sub-1", "u@example.test", TOKEN);
        let server = spawn_server(
            500,
            json!({ "error": "internal" }),
            200,
            json!({ "buckets": [{ "modelId": "gemini-2.5-pro", "remainingFraction": 0.5 }] }),
            None,
        )
        .await;

        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());
        let reading = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base),
        )
        .await
        .unwrap();
        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].used_permille, Some(500));
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen[1].body, json!({}));
    }

    #[tokio::test]
    async fn expired_tokens_and_api_key_settings_fail_without_http() {
        let dir = tempfile::tempdir().unwrap();
        let server = spawn_server(200, json!({}), 200, json!({ "buckets": [] }), None).await;
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());

        // Expired in milliseconds and seconds.
        let past_ms = (Utc::now() - chrono::Duration::minutes(5)).timestamp_millis();
        write_creds(dir.path(), past_ms, "sub-1", "u@example.test", TOKEN);
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base.clone()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_expired");

        let past_s = (Utc::now() - chrono::Duration::minutes(5)).timestamp();
        write_creds(dir.path(), past_s, "sub-1", "u@example.test", TOKEN);
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base.clone()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_expired");

        // Non-OAuth auth mode in settings.json.
        let future_ms = (Utc::now() + chrono::Duration::hours(1)).timestamp_millis();
        write_creds(dir.path(), future_ms, "sub-1", "u@example.test", TOKEN);
        for mode in ["gemini-api-key", "vertex-ai"] {
            std::fs::write(
                dir.path().join("settings.json"),
                serde_json::to_vec(&json!({ "security": { "auth": { "selectedType": mode } } }))
                    .unwrap(),
            )
            .unwrap();
            let err = collect_via(
                &test_login(dir.path()),
                true,
                &lease,
                &test_target(server.base.clone()),
            )
            .await
            .unwrap_err();
            assert_eq!(err.reason, "auth_missing");
        }
        assert!(server.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn maps_http_errors_and_malformed_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let future_ms = (Utc::now() + chrono::Duration::hours(1)).timestamp_millis();
        write_creds(dir.path(), future_ms, "sub-1", "u@example.test", TOKEN);
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());

        for (code, expected) in [
            (401, "auth_expired"),
            (403, "scope_missing"),
            (429, "rate_limited"),
        ] {
            let server = spawn_server(
                200,
                json!({ "cloudaicompanionProject": "proj-1" }),
                code,
                json!({}),
                None,
            )
            .await;
            let err = collect_via(
                &test_login(dir.path()),
                true,
                &lease,
                &test_target(server.base),
            )
            .await
            .unwrap_err();
            assert_eq!(err.reason, expected);
        }

        let server = spawn_server(200, json!({}), 200, json!({ "unexpected": [] }), None).await;
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "invalid_response");
    }

    #[tokio::test]
    async fn credential_swap_mid_request_returns_auth_changed() {
        let dir = tempfile::tempdir().unwrap();
        let future_ms = (Utc::now() + chrono::Duration::hours(1)).timestamp_millis();
        write_creds(dir.path(), future_ms, "sub-before", "a@example.test", TOKEN);

        let swap_dir = dir.path().to_path_buf();
        let server = spawn_server(
            200,
            json!({}),
            200,
            json!({ "buckets": [{ "modelId": "gemini-2.5-pro", "remainingFraction": 0.9 }] }),
            Some(Arc::new(move || {
                write_creds(&swap_dir, future_ms, "sub-after", "b@example.test", TOKEN);
            })),
        )
        .await;

        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &test_target(server.base),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_changed");
    }

    const AGY_TOKEN: &str = "fixture-antigravity-access-token-never-logged";

    fn agy_doc(token: &str, expiry: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "access_token": token,
            "token_type": "Bearer",
            "refresh_token": "fixture-antigravity-refresh-token-never-used",
            "expiry": expiry,
        }))
        .unwrap()
    }

    fn wrapped_agy_doc(token: &str, expiry: Value, email: Option<&str>) -> Vec<u8> {
        let mut doc = json!({
            "auth_method": "consumer",
            "token": {
                "access_token": token,
                "expires_in": 3599,
                "expiry": expiry,
                "refresh_token": "fixture-antigravity-refresh-token-never-used",
                "token_type": "Bearer",
            }
        });
        if let Some(email) = email {
            doc["id_token_email"] = Value::String(email.to_owned());
        }
        serde_json::to_vec(&doc).unwrap()
    }

    fn rfc3339(at: DateTime<Utc>) -> Value {
        Value::String(at.to_rfc3339())
    }

    /// Antigravity's Keychain payload is untrusted input: every shape below
    /// is either the token with its expiry, or a reason, never a panic.
    #[test]
    fn antigravity_payload_parses_to_a_token_or_a_reason() {
        let now = Utc::now();
        let hour = chrono::Duration::hours(1);
        let base64 = |bytes: &[u8]| {
            let mut out = KEYRING_BASE64_PREFIX.to_vec();
            out.extend(
                base64::engine::general_purpose::STANDARD
                    .encode(bytes)
                    .bytes(),
            );
            out.push(b'\n');
            out
        };
        let mut oversize = agy_doc(AGY_TOKEN, rfc3339(now + hour));
        oversize.resize(MAX_BYTES + 1, b' ');
        let cases: Vec<(&str, Vec<u8>, Result<bool, &str>)> = vec![
            (
                "plain JSON",
                agy_doc(AGY_TOKEN, rfc3339(now + hour)),
                Ok(false),
            ),
            (
                "go-keyring base64",
                base64(&agy_doc(AGY_TOKEN, rfc3339(now + hour))),
                Ok(false),
            ),
            (
                "Go zero time",
                agy_doc(AGY_TOKEN, json!("0001-01-01T00:00:00Z")),
                Ok(false),
            ),
            (
                "no expiry",
                serde_json::to_vec(&json!({"access_token": AGY_TOKEN})).unwrap(),
                Ok(false),
            ),
            ("expired", agy_doc(AGY_TOKEN, rfc3339(now - hour)), Ok(true)),
            (
                "inside the margin",
                agy_doc(AGY_TOKEN, rfc3339(now + chrono::Duration::seconds(30))),
                Ok(true),
            ),
            (
                "epoch milliseconds",
                agy_doc(AGY_TOKEN, json!((now - hour).timestamp_millis())),
                Ok(true),
            ),
            ("not JSON", b"not json".to_vec(), Err("invalid_response")),
            ("JSON array", b"[1,2]".to_vec(), Err("invalid_response")),
            (
                "bad base64",
                b"go-keyring-base64:@@@".to_vec(),
                Err("invalid_response"),
            ),
            (
                "base64 of text",
                base64(b"plain text"),
                Err("invalid_response"),
            ),
            (
                "no access token",
                serde_json::to_vec(&json!({"expiry": "2099-01-01T00:00:00Z"})).unwrap(),
                Err("auth_missing"),
            ),
            (
                "empty access token",
                agy_doc(" ", rfc3339(now + hour)),
                Err("auth_missing"),
            ),
            (
                "control character",
                agy_doc("tok\nen", rfc3339(now + hour)),
                Err("auth_missing"),
            ),
            ("oversize", oversize, Err("invalid_response")),
        ];
        for (name, bytes, expected) in cases {
            let parsed = parse_antigravity(&bytes, now);
            match expected {
                Ok(expired) => {
                    let credential = parsed.unwrap_or_else(|reason| panic!("{name}: {reason}"));
                    assert_eq!(credential.expired, expired, "{name}");
                    assert_eq!(&*credential.token, AGY_TOKEN.as_bytes(), "{name}");
                    // Only a fingerprint stands for the account.
                    assert_eq!(
                        credential.identity.account,
                        Some(fingerprint(AGY_TOKEN.as_bytes())),
                        "{name}"
                    );
                }
                Err(reason) => assert_eq!(parsed.err(), Some(reason), "{name}"),
            }
        }

        let wrapped_cases: Vec<(&str, Vec<u8>, Option<&str>, Result<bool, &str>)> = vec![
            (
                "wrapped plain JSON with email",
                wrapped_agy_doc(AGY_TOKEN, rfc3339(now + hour), Some("u@example.test")),
                Some("u@example.test"),
                Ok(false),
            ),
            (
                "wrapped go-keyring base64 without email",
                base64(&wrapped_agy_doc(AGY_TOKEN, rfc3339(now + hour), None)),
                None,
                Ok(false),
            ),
            (
                "wrapped expired",
                wrapped_agy_doc(AGY_TOKEN, rfc3339(now - hour), Some("u@example.test")),
                Some("u@example.test"),
                Ok(true),
            ),
            (
                "wrapped empty nested access token",
                wrapped_agy_doc(" ", rfc3339(now + hour), Some("u@example.test")),
                None,
                Err("auth_missing"),
            ),
            (
                "wrapped missing nested access token",
                serde_json::to_vec(&json!({"auth_method": "consumer", "token": {"expiry": "2099-01-01T00:00:00Z"}})).unwrap(),
                None,
                Err("auth_missing"),
            ),
        ];
        for (name, bytes, email, expected) in wrapped_cases {
            let parsed = parse_antigravity(&bytes, now);
            match expected {
                Ok(expired) => {
                    let credential = parsed.unwrap_or_else(|reason| panic!("{name}: {reason}"));
                    assert_eq!(credential.expired, expired, "{name}");
                    assert_eq!(&*credential.token, AGY_TOKEN.as_bytes(), "{name}");
                    match email {
                        Some(email) => {
                            assert_eq!(credential.identity.account, None, "{name}");
                            assert_eq!(
                                credential.identity.email,
                                Some(fingerprint(email.as_bytes())),
                                "{name}"
                            );
                        }
                        None => {
                            assert_eq!(credential.identity.email, None, "{name}");
                            assert_eq!(
                                credential.identity.account,
                                Some(fingerprint(AGY_TOKEN.as_bytes())),
                                "{name}"
                            );
                        }
                    }
                }
                Err(reason) => assert_eq!(parsed.err(), Some(reason), "{name}"),
            }
        }
    }

    #[test]
    fn quota_response_parses_to_windows_or_a_reason() {
        let cases: Vec<(&str, Value, Result<Vec<(&str, u16)>, &str>)> = vec![
            ("no buckets", json!({}), Err("invalid_response")),
            (
                "buckets not a list",
                json!({"buckets": {}}),
                Err("invalid_response"),
            ),
            ("empty", json!({"buckets": []}), Ok(vec![])),
            (
                "malformed buckets skipped",
                json!({"buckets": [
                    1, "x", {"modelId": "gemini-2.5-pro"},
                    {"modelId": "gemini-2.5-pro", "remainingFraction": 1.5},
                    {"modelId": "gemini-2.5-pro", "remainingFraction": -0.1},
                    {"modelId": " ", "remainingFraction": 0.5},
                    {"modelId": "gemini-2.5-flash", "remainingFraction": "0.5"},
                    {"modelId": "gemini-2.5-pro", "remainingFraction": 0.25, "resetTime": "not a time"}
                ]}),
                Ok(vec![("Pro", 750)]),
            ),
            (
                "antigravity buckets collapse claude variants and rank Pro, Flash, Claude",
                json!({"buckets": [
                    { "modelId": "claude-opus-5-5-high", "remainingFraction": 1.0, "resetTime": "2026-12-14T22:53:58Z" },
                    { "modelId": "claude-sonnet-5-5-medium", "remainingFraction": 0.85, "resetTime": "2026-12-14T22:53:58Z" },
                    { "modelId": "tab_flash_lite_preview", "remainingFraction": 1.0 },
                    { "modelId": "gemini-3-flash", "remainingFraction": 0.99, "resetTime": "2026-12-14T22:48:41Z" },
                    { "modelId": "gemini-2.5-pro", "remainingFraction": 0.60, "resetTime": "2026-12-14T22:40:00Z" }
                ]}),
                Ok(vec![("Pro", 400), ("Flash", 10), ("Claude", 150)]),
            ),
        ];
        for (name, value, expected) in cases {
            let parsed = parse_quota_response(&value).map(|windows| {
                windows
                    .into_iter()
                    .map(|window| (window.label.unwrap(), window.used_permille.unwrap()))
                    .collect::<Vec<_>>()
            });
            let expected = expected.map(|rows| {
                rows.into_iter()
                    .map(|(label, used)| (label.to_owned(), used))
                    .collect::<Vec<_>>()
            });
            assert_eq!(parsed, expected, "{name}");
        }
    }

    async fn quota_server() -> FakeServer {
        spawn_server(
            200,
            json!({}),
            200,
            json!({ "buckets": [{ "modelId": "gemini-3-pro", "remainingFraction": 0.6 }] }),
            None,
        )
        .await
    }

    /// Antigravity's item is read only on a pressed Refresh, and only when
    /// Gemini CLI has no sign-in; a silent read never reaches the Keychain.
    #[tokio::test]
    async fn antigravity_is_read_only_on_a_pressed_refresh_after_gemini_cli() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("antigravity-cli")).unwrap();
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());
        let item = || {
            Ok(Some(agy_doc(
                AGY_TOKEN,
                rfc3339(Utc::now() + chrono::Duration::hours(1)),
            )))
        };

        // Silent (Insights opening): no Keychain read, no HTTP, and a reason
        // that keeps any earlier reading rather than a sign-in failure.
        let server = quota_server().await;
        let keychain = FakeAntigravity::new(item(), item());
        let err = collect_via(
            &test_login(dir.path()),
            false,
            &lease,
            &target_with(server.base.clone(), Arc::clone(&keychain)),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "keychain_needs_permission");
        assert!(keychain.reads().is_empty());
        assert!(server.seen.lock().unwrap().is_empty());

        // Pressed Refresh: silent query first; its token reads the quota.
        let reading = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &target_with(server.base.clone(), Arc::clone(&keychain)),
        )
        .await
        .unwrap();
        assert_eq!(keychain.reads(), [false]);
        assert_eq!(reading.windows[0].label.as_deref(), Some("Pro"));
        assert_eq!(reading.native_revision, Some(metadata_revision(dir.path())));
        let seen = server.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|request| request.authorization.as_deref()
            == Some("Bearer fixture-antigravity-access-token-never-logged")));
        assert!(
            seen.iter()
                .all(|request| request.user_agent.as_deref() == Some(ANTIGRAVITY_USER_AGENT))
        );
        assert_eq!(seen[0].body["metadata"]["ideType"], "ANTIGRAVITY");

        // Only an interaction need earns the one prompting read; a Deny is final.
        for (with_ui, expected) in [
            (item(), None),
            (
                Err("keychain_needs_permission"),
                Some("keychain_needs_permission"),
            ),
        ] {
            let keychain = FakeAntigravity::new(Err(external::INTERACTION_REQUIRED), with_ui);
            let result = collect_via(
                &test_login(dir.path()),
                true,
                &lease,
                &target_with(server.base.clone(), Arc::clone(&keychain)),
            )
            .await;
            assert_eq!(result.err().map(|failure| failure.reason), expected);
            assert_eq!(keychain.reads(), [false, true]);
        }

        // No item: Gemini CLI's own reason stands.
        let keychain = FakeAntigravity::new(Ok(None), Err("unexpected"));
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &target_with(server.base.clone(), Arc::clone(&keychain)),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_missing");

        // Gemini CLI signed in: the Keychain is never read, and Antigravity's
        // User-Agent / ideType override is not sent.
        let future_ms = (Utc::now() + chrono::Duration::hours(1)).timestamp_millis();
        write_creds(dir.path(), future_ms, "sub-1", "u@example.test", TOKEN);
        let keychain = FakeAntigravity::new(item(), item());
        let before = server.seen.lock().unwrap().len();
        collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &target_with(server.base, Arc::clone(&keychain)),
        )
        .await
        .unwrap();
        assert!(keychain.reads().is_empty());
        let cli_seen = &server.seen.lock().unwrap()[before..];
        assert_eq!(cli_seen.len(), 2);
        assert_eq!(cli_seen[0].body["metadata"]["ideType"], "IDE_UNSPECIFIED");
        assert!(
            cli_seen
                .iter()
                .all(|request| request.user_agent.as_deref() != Some(ANTIGRAVITY_USER_AGENT))
        );
    }

    /// Antigravity is known only by `<root>/antigravity-cli` existing as a
    /// directory, the root being `$GEMINI_CLI_HOME` or `~/.gemini` (owner,
    /// 2026-12-07): nothing in it is read or listed. It detects Gemini on its
    /// own, and only with it does a silent read offer the Keychain line.
    #[tokio::test]
    async fn antigravity_presence_drives_detection_and_the_silent_reason() {
        enum Agy {
            Absent,
            Directory,
            File,
            IdeOnly,
        }
        let cases = [
            ("nothing", false, Agy::Absent, false, "auth_missing"),
            (
                "Antigravity only",
                false,
                Agy::Directory,
                true,
                "keychain_needs_permission",
            ),
            (
                "a file by that name",
                false,
                Agy::File,
                false,
                "auth_missing",
            ),
            (
                "Antigravity IDE only",
                false,
                Agy::IdeOnly,
                false,
                "auth_missing",
            ),
            (
                "Gemini CLI settings only",
                true,
                Agy::Absent,
                true,
                "auth_missing",
            ),
            (
                "settings and Antigravity",
                true,
                Agy::Directory,
                true,
                "keychain_needs_permission",
            ),
        ];
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());
        let server = quota_server().await;
        for (name, settings, agy, detected, silent) in cases {
            let dir = tempfile::tempdir().unwrap();
            if settings {
                std::fs::write(dir.path().join("settings.json"), b"{}").unwrap();
            }
            match agy {
                Agy::Absent => {}
                Agy::Directory => std::fs::create_dir(dir.path().join("antigravity-cli")).unwrap(),
                Agy::File => std::fs::write(dir.path().join("antigravity-cli"), b"").unwrap(),
                Agy::IdeOnly => std::fs::create_dir(dir.path().join("antigravity-ide")).unwrap(),
            }
            assert_eq!(is_detected(dir.path()), detected, "{name}");
            let keychain = FakeAntigravity::new(Err("unexpected"), Err("unexpected"));
            let err = collect_via(
                &test_login(dir.path()),
                false,
                &lease,
                &target_with(server.base.clone(), Arc::clone(&keychain)),
            )
            .await
            .unwrap_err();
            assert_eq!(err.reason, silent, "{name}");
            assert!(keychain.reads().is_empty(), "{name}");
        }
        assert!(server.seen.lock().unwrap().is_empty());
    }

    /// The token is never renewed: an expired one is reported before any
    /// request, and a refused one ends the read with no token request.
    #[tokio::test]
    async fn an_antigravity_token_is_never_renewed() {
        let dir = tempfile::tempdir().unwrap();
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        let lease = Arc::new(permits.acquire_owned().await.unwrap());

        let server = quota_server().await;
        let expired = agy_doc(
            AGY_TOKEN,
            rfc3339(Utc::now() - chrono::Duration::minutes(5)),
        );
        let keychain = FakeAntigravity::new(Ok(Some(expired)), Err("unexpected"));
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &target_with(server.base, Arc::clone(&keychain)),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_expired");
        assert_eq!(keychain.reads(), [false]);
        assert!(server.seen.lock().unwrap().is_empty());

        let refused = spawn_server(401, json!({}), 200, json!({ "buckets": [] }), None).await;
        let current = agy_doc(AGY_TOKEN, rfc3339(Utc::now() + chrono::Duration::hours(1)));
        let keychain = FakeAntigravity::new(Ok(Some(current)), Err("unexpected"));
        let err = collect_via(
            &test_login(dir.path()),
            true,
            &lease,
            &target_with(refused.base, Arc::clone(&keychain)),
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, "auth_expired");
        assert_eq!(keychain.reads(), [false]);
        let seen = refused.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].path, "/v1internal:loadCodeAssist");
    }
}
