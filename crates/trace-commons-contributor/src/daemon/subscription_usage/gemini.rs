//! Read-only Gemini CLI OAuth usage collector.
//!
//! Reads `$GEMINI_CLI_HOME/oauth_creds.json` (or `~/.gemini/oauth_creds.json`)
//! without modifying or renewing tokens, checks optional `settings.json` for
//! non-OAuth auth modes, and queries Google Cloud Code Assist's
//! `loadCodeAssist` + `retrieveUserQuota` endpoints using the bearer token.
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
use trace_commons_contributor_platform::external_claude_credentials::SecretBytes;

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

const LOAD_CODE_ASSIST_URL: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
const RETRIEVE_USER_QUOTA_URL: &str =
    "https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota";

/// Detection without reading credential contents: avoids false positives on
/// `~/.gemini/antigravity-ide` when Gemini CLI itself is not present.
pub(super) fn is_detected(root: &Path) -> bool {
    root.join("oauth_creds.json").is_file() || root.join("settings.json").is_file()
}

/// Credential-free invalidation revision using file metadata only.
pub(super) fn metadata_revision(root: &Path) -> String {
    format!(
        "{}|{}",
        file_revision(&root.join("oauth_creds.json")),
        file_revision(&root.join("settings.json"))
    )
}

pub(super) struct Target {
    client: reqwest::Client,
    /// Test-only endpoint base override; `None` in production.
    base: Option<reqwest::Url>,
}

impl Target {
    pub(super) fn production() -> Result<Self, &'static str> {
        Ok(Self {
            client: usage_client()?,
            base: None,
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
    } else {
        model_id.to_owned()
    }
}

fn group_rank(label: &str) -> (u8, &str) {
    match label {
        "Pro" => (0, label),
        "Flash" => (1, label),
        other => (2, other),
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
    lease: &Arc<OwnedSemaphorePermit>,
) -> Result<Reading, ProbeFailure> {
    let target = Target::production().map_err(|reason| failure(reason, None))?;
    collect_via(login, lease, &target).await
}

pub(super) async fn collect_via(
    login: &LoginSpec,
    lease: &Arc<OwnedSemaphorePermit>,
    target: &Target,
) -> Result<Reading, ProbeFailure> {
    let load_url = target
        .load_code_assist_url()
        .map_err(|reason| failure(reason, None))?;
    let quota_url = target
        .retrieve_user_quota_url()
        .map_err(|reason| failure(reason, None))?;
    let cred = load(&login.root, lease).await?;
    let identity = cred.identity.clone();
    let token = std::str::from_utf8(&cred.token)
        .map_err(|_| failure("auth_missing", Some(identity.clone())))?;

    let deadline = tokio::time::Instant::now() + HTTP_TIMEOUT;

    // Step A: loadCodeAssist (best effort on non-auth errors, matching CodexBar).
    let load_body = json!({
        "metadata": {
            "ideType": "IDE_UNSPECIFIED",
            "platform": "PLATFORM_UNSPECIFIED",
            "pluginType": "GEMINI"
        }
    });
    let load_resp = target
        .client
        .post(load_url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .json(&load_body)
        .timeout(HTTP_TIMEOUT)
        .send()
        .await;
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
    let quota_resp = target
        .client
        .post(quota_url)
        .bearer_auth(token)
        .header("Accept", "application/json")
        .json(&quota_body)
        .timeout(remaining_budget)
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

    // Post-read witness: ensure oauth_creds.json wasn't swapped or deleted mid-read.
    let witness_root = login.root.clone();
    let expected_id = cred.file_identity.clone();
    let revision = tokio::time::timeout(
        READ_TIMEOUT,
        native_read(Arc::clone(lease), move || {
            let current = read_credential(&witness_root, Utc::now())?;
            if current.file_identity != expected_id {
                return Err("auth_changed");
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
                    let path = uri.path().to_owned();
                    record.lock().unwrap().push(SeenRequest {
                        path: path.clone(),
                        authorization: auth,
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
        Target {
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            base: Some(base),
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
        let reading = collect_via(&test_login(dir.path()), &lease, &test_target(server.base))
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
        let reading = collect_via(&test_login(dir.path()), &lease, &test_target(server.base))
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
            let err = collect_via(&test_login(dir.path()), &lease, &test_target(server.base))
                .await
                .unwrap_err();
            assert_eq!(err.reason, expected);
        }

        let server = spawn_server(200, json!({}), 200, json!({ "unexpected": [] }), None).await;
        let err = collect_via(&test_login(dir.path()), &lease, &test_target(server.base))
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
        let err = collect_via(&test_login(dir.path()), &lease, &test_target(server.base))
            .await
            .unwrap_err();
        assert_eq!(err.reason, "auth_changed");
    }
}
