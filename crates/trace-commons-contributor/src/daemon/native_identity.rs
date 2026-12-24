//! The native account session: its status, sign-in and sign-out. Account
//! authority stays in the OS credential store; only the session's state
//! crosses IPC.
use anyhow::{Result, anyhow, bail};
use reqwest::Method;
use serde_json::{Value, json};
use trace_commons_operator_client::Client;

use super::commons_credentials::{self, Kind};
use super::ipc::{DaemonShared, ERR_UNAVAILABLE, Request, Response};
use crate::{account_auth, config::ConfigStore};

fn canonical_origin(input: &str) -> Result<String> {
    let url = reqwest::Url::parse(input).map_err(|_| anyhow!("account-origin-refused"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("account-origin-refused");
    }
    // Syntax normalization is independent of host policy.
    Ok(url.origin().ascii_serialization())
}

// The account API deployed for the native app is the channel's.
// An IPC URL or a retained credential cannot establish a new trust root.
const NATIVE_ACCOUNT_ORIGIN: &str = crate::channel::NATIVE_ACCOUNT_ORIGIN;

fn unconfigured_origin(origin: &str) -> Result<()> {
    if canonical_origin(origin)? != NATIVE_ACCOUNT_ORIGIN {
        bail!("account-origin-refused");
    }
    Ok(())
}

pub(super) fn resolve_origin(store: &ConfigStore, params: &Value) -> Result<String> {
    let configured = store.load_config()?.map(|c| c.ingest_url);
    let retained = commons_credentials::load(store, Kind::Account)?
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .and_then(|v| {
            v.get("ingest_origin")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
    let requested = params.get("ingest_url").and_then(Value::as_str);
    let pinned = configured.as_deref().or(retained.as_deref());
    let origin = canonical_origin(pinned.or(requested).unwrap_or(NATIVE_ACCOUNT_ORIGIN))?;
    if configured.is_none() {
        unconfigured_origin(&origin)?;
    }
    if let Some(requested) = requested {
        if canonical_origin(requested)? != origin {
            bail!("account-origin-refused");
        }
    }
    if let Some(retained) = retained {
        if canonical_origin(&retained)? != origin {
            bail!("account-origin-refused");
        }
    }
    Ok(origin)
}

pub(super) fn client(origin: &str, token: &str) -> Result<Client> {
    let allowed = super::account_onboarding::signup_allowlist(origin, &[])?;
    Client::builder(origin, "TRACE_COMMONS_CONTRIBUTOR_UNUSED_BEARER_ENV")
        .bearer_token(token)
        .max_response_bytes(256 * 1024)
        .host_allowlist(allowed)
        .build()
        .map_err(|_| anyhow!("account-origin-refused"))
}

/// Whether a usable account session is held. An expired session on a
/// NEAR AI-provisioned account is renewed first, so the app's signed-in
/// state follows a renewal ([`super::account_session_renewal`]). A usable
/// session is read only, never presented to the commons, so a poll rotates
/// nothing; an expired one renews once, and a refused renewal is not tried
/// again for the same record and login for its backoff.
///
/// Never waits long for a renewal: past `READ_WAIT` it answers
/// `renewal: "renewing"` and the renewal finishes on its own. A refused one
/// answers `renewal: "failed"` with its class (`renewal_failure`), and
/// `sign_in: "near_ai"` says Sign in again (`near_ai_account_sign_in`) is
/// this account's way back.
async fn status(shared: &DaemonShared) -> Value {
    use super::account_session_renewal as renewal;
    let sign_in = renewal::near_ai_enrolled(shared).then_some("near_ai");
    match renewal::account_session_for_read(shared).await {
        Ok((Some(loaded), _)) => json!({
            "state": "known",
            "signed_in": true,
            "expires_at": loaded.session.expires_at,
            "renewal": null,
            "renewal_failure": null,
            "sign_in": sign_in,
        }),
        Ok((None, renewing)) => {
            let failure = (!renewing).then(|| renewal::last_failure(shared)).flatten();
            let state = if renewing {
                Some("renewing")
            } else {
                failure.map(|_| "failed")
            };
            json!({
                "state": "known",
                "signed_in": false,
                "expires_at": null,
                "renewal": state,
                "renewal_failure": failure,
                "sign_in": sign_in,
            })
        }
        Err(_) => json!({
            "state": "unknown",
            "signed_in": null,
            "expires_at": null,
            "renewal": null,
            "renewal_failure": null,
            "sign_in": sign_in,
        }),
    }
}
async fn sign_out(shared: &DaemonShared) -> Result<Value> {
    // Clear first even when Keychain is unavailable.
    let expected = commons_credentials::snapshot(&shared.store, Kind::Account).ok();
    if let Err(error) = commons_credentials::clear(&shared.store, &[Kind::Account]) {
        // A malformed account record refuses the Commons clear; the NEAR AI
        // half is independent of it and still goes, so a sign-out never
        // leaves Private AI signed in behind a record it cannot read.
        let _ = super::nearai_credential::disconnect(shared).await;
        return Err(error);
    }
    let held_session = expected.as_ref().is_some_and(|s| s.held_record());
    let config = expected
        .as_ref()
        .and_then(|s| s.configuration().ok().flatten());
    let raw = expected.as_ref().and_then(|s| {
        commons_credentials::removed_payload(&shared.store, s)
            .ok()
            .flatten()
    });
    let _ = commons_credentials::cleanup(&shared.store);
    // The Commons session is revoked at the server and the NEAR AI half
    // cleared and revoked at NEAR AI, side by side: the two are independent,
    // and a slow NEAR AI must not hold up the account's own revoke. Private
    // AI does not outlive the account (owner decision 2026-11-02).
    let (server_revoked, near_ai) = tokio::join!(
        revoke_at_server(config.as_ref(), raw, held_session),
        super::nearai_credential::disconnect(shared)
    );
    // A NEAR AI half that could not be cleared is reported on its own: the
    // Commons sign-out above has happened and is not undone or hidden by it.
    let (near_ai_cleared, near_ai_revoked) = match near_ai {
        Ok(done) => (true, done.revoked),
        Err(_) => (false, None),
    };
    // `server_revoked`: whether the server accepted the account session's
    // revoke, `null` when there was no session to revoke. `near_ai_revoked`:
    // whether the NEAR AI key is gone at NEAR AI, `null` when none was
    // stored; `false` is when a shell says `credential_forget_not_revoked`.
    Ok(json!({
        "signed_out": true,
        "server_revoked": server_revoked,
        "near_ai_cleared": near_ai_cleared,
        "near_ai_revoked": near_ai_revoked,
    }))
}

/// `POST /v1/account/logout` with the session just cleared. `None` when there
/// was no session to revoke; `Some(false)` when there was one and the server
/// did not accept the revoke, it could not be sent to an origin this build
/// trusts, or the session's secret could not be read (`held_session` with no
/// `raw`: stored, cleared here, never revoked there).
async fn revoke_at_server(
    config: Option<&crate::config::ContributorConfig>,
    raw: Option<Vec<u8>>,
    held_session: bool,
) -> Option<bool> {
    let Some(raw) = raw else {
        return held_session.then_some(false);
    };
    let origin = config
        .map(|c| c.ingest_url.clone())
        .or_else(|| {
            serde_json::from_slice::<Value>(&raw).ok().and_then(|v| {
                v.get("ingest_origin")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
        })
        .and_then(|v| canonical_origin(&v).ok());
    // A stored session that does not parse was still a session, cleared
    // here and never revoked there: not "nothing to revoke".
    let Ok(session) = serde_json::from_slice::<account_auth::AccountSession>(&raw) else {
        return Some(false);
    };
    let Some(origin) = origin else {
        return Some(false);
    };
    let allowed = config
        .map(crate::config::config_allowlist)
        .map(Ok)
        .unwrap_or_else(|| {
            unconfigured_origin(&origin)?;
            super::account_onboarding::signup_allowlist(&origin, &[])
        });
    let Ok(allowed) = allowed else {
        return Some(false);
    };
    let Ok(client) = Client::builder(&origin, "TRACE_COMMONS_CONTRIBUTOR_UNUSED_BEARER_ENV")
        .bearer_token(session.access_token)
        .max_response_bytes(256 * 1024)
        .host_allowlist(allowed)
        .build()
    else {
        return Some(false);
    };
    Some(
        client
            .call_raw::<()>(Method::POST, "/v1/account/logout", &[], None)
            .await
            .is_ok(),
    )
}
/// The browser sign-in each configuration directory is waiting on, by
/// generation, with the sender that ends it.
type WaitingSignIns =
    std::collections::HashMap<std::path::PathBuf, (u64, tokio::sync::oneshot::Sender<()>)>;

fn waiting_sign_ins() -> &'static std::sync::Mutex<(u64, WaitingSignIns)> {
    static WAITING: std::sync::OnceLock<std::sync::Mutex<(u64, WaitingSignIns)>> =
        std::sync::OnceLock::new();
    WAITING.get_or_init(Default::default)
}

/// The service must also release its handover hold when the caller drops
/// the sign-in future before the browser answers.
#[derive(Debug, PartialEq, Eq)]
struct SignInWait<'a> {
    dir: &'a std::path::Path,
    generation: u64,
}

impl Drop for SignInWait<'_> {
    fn drop(&mut self) {
        sign_in_end(self.dir, self.generation);
    }
}

/// Register a browser sign-in for `dir`, ending the one already waiting
/// there. Sign in, close the tab, Sign in again: nothing tells the first
/// call the tab is gone, so it would hold its loopback listener and the
/// shell's "waiting" state for the whole `LOOPBACK_WAIT`. The newer request
/// is the person's, so the older one ends now (`account-sign-in-replaced`)
/// and releases its port. The receiver resolves when a later sign-in
/// replaces this one.
fn sign_in_begin(dir: &std::path::Path) -> (SignInWait<'_>, tokio::sync::oneshot::Receiver<()>) {
    let (send, receive) = tokio::sync::oneshot::channel();
    let mut waiting = waiting_sign_ins()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    waiting.0 = waiting.0.wrapping_add(1);
    let generation = waiting.0;
    if let Some((_, earlier)) = waiting.1.insert(dir.to_path_buf(), (generation, send)) {
        let _ = earlier.send(());
    }
    (SignInWait { dir, generation }, receive)
}

/// Whether a browser sign-in for `dir` is waiting.
pub(super) fn sign_in_waiting(dir: &std::path::Path) -> bool {
    waiting_sign_ins()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .1
        .contains_key(dir)
}

/// Forget `dir`'s waiting sign-in, if it is still `generation`'s.
fn sign_in_end(dir: &std::path::Path, generation: u64) {
    let mut waiting = waiting_sign_ins()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if waiting
        .1
        .get(dir)
        .is_some_and(|(current, _)| *current == generation)
    {
        waiting.1.remove(dir);
    }
}

/// A waiting sign-in for tests of what it holds back, and what ends it.
#[cfg(test)]
pub(super) fn wait_for_test(dir: &std::path::Path) -> impl FnOnce() + '_ {
    let (wait, _receive) = sign_in_begin(dir);
    move || drop(wait)
}

async fn handle_inner(shared: &DaemonShared, req: &Request) -> Result<Value> {
    match req.method.as_str() {
        "account_session_status" => Ok(status(shared).await),
        "account_sign_out" => sign_out(shared).await,
        "account_sign_in" => {
            let cfg = shared
                .store
                .load_config()?
                .ok_or_else(|| anyhow!("account-enrollment-required"))?;
            resolve_origin(&shared.store, &req.params)?;
            let (_wait, superseded) = sign_in_begin(shared.store.dir());
            let outcome = tokio::select! {
                result = account_auth::sign_in(&shared.store, &cfg, true, |_| {}) => Some(result),
                _ = superseded => None,
            };
            let result = outcome
                .ok_or_else(|| anyhow!("account-sign-in-replaced"))?
                .map_err(|_| anyhow!("account-sign-in-refused"))?;
            Ok(json!({"signed_in":true,"expires_at":result.expires_at}))
        }
        _ => bail!("account-unavailable"),
    }
}
pub(super) async fn handle(shared: &DaemonShared, req: &Request) -> Response {
    match handle_inner(shared, req).await {
        Ok(value) => Response::ok(req.id, value),
        Err(error) => Response::err(req.id, ERR_UNAVAILABLE, ipc_label(&error.to_string())),
    }
}

/// The label an identity call answers with: one of this module's own, or
/// `account-unavailable`. An error string from a transport or a remote body is
/// never forwarded.
fn ipc_label(error: &str) -> &'static str {
    match error {
        "account-origin-refused" => "account-origin-refused",
        "account-enrollment-required" => "account-enrollment-required",
        "account-sign-in-refused" => "account-sign-in-refused",
        "account-sign-in-replaced" => "account-sign-in-replaced",
        _ => "account-unavailable",
    }
}

#[cfg(test)]
#[path = "native_identity_tests.rs"]
mod tests;
