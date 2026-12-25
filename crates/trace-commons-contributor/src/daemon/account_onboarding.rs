//! Explicit wallet signup: daemon-owned device signing and PKCE, hosted wallet
//! handoff, and a state-bound loopback callback. No shell handles private keys.
//!
//! Bootstrap trust is TOFU: witness and issuer pins are obtained over allowlisted
//! HTTPS from the ingest origin chosen by the user. HTTPS authenticates that
//! origin; it does not independently endorse its advertised keys or measurements.
//! Later witness checks enforce the persisted pins. Operators must authenticate
//! the service origin out of band before directing contributors to it.

use super::ipc::{DaemonShared, ERR_BAD_PARAMS, ERR_UNAVAILABLE, Request, Response};
use crate::config::{
    CONTRIBUTOR_CONFIG_SCHEMA_VERSION, ConfigStore, ContributorConfig, WitnessSettings,
    allowlist_for,
};
use crate::identity::DeviceIdentity;
use anyhow::{Result, anyhow, bail};
use base64::Engine;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use trace_commons_operator_client::host_allowlist::HostAllowlist;

pub const LOOPBACK_PATH: &str = "/trace-commons/near-onboarding/callback";
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    account_id: String,
    ingest_url: String,
    #[serde(default)]
    issuer_url: String,
    #[serde(default)]
    audience: String,
}
#[derive(Deserialize)]
struct Capability {
    ready: bool,
    /// Whether this commons offers the NEAR AI **login** enrollment path.
    ///
    /// Additive and deliberately separate from `ready`, which is the wallet
    /// path's readiness and stays exactly as it was: redefining it would have
    /// silently changed behaviour for every existing wallet client with no
    /// test going red. `Capability` does not `deny_unknown_fields`, so a
    /// client older than this field ignores it rather than refusing the
    /// response, and `Option` is what lets a client newer than the *server*
    /// fall back — see [`Path::ready_for`].
    #[serde(default)]
    near_ai_login_ready: Option<bool>,
    witness: Option<serde_json::Value>,
    issuer_url: Option<String>,
    audience: Option<String>,
    /// The provider base URL clients fetch inference receipts from.
    ///
    /// Optional in both directions: a commons serving no attested inference
    /// publishes nothing here, and a commons older than this field is simply
    /// one that publishes nothing. `Capability` deliberately does not
    /// `deny_unknown_fields`, so the reverse -- this client against a newer
    /// commons -- was already safe.
    inference_receipt_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct Challenge {
    ceremony_id: String,
    message: String,
    nonce: String,
    recipient: String,
    expires_at: i64,
    device_signing_bytes: String,
    wallet_url: String,
    network: String,
}
#[derive(Deserialize)]
pub(super) struct WalletResult {
    state: String,
    pub(super) account_id: String,
    pub(super) wallet_public_key: String,
    pub(super) wallet_signature: String,
}
#[derive(Deserialize)]
struct Completed {
    access_token: String,
    token_type: String,
    expires_in_secs: i64,
    account_id: String,
    tenant_id: String,
    device_key_id: String,
    anchor_hash: String,
}
#[derive(Clone, Serialize)]
struct Status {
    attempt_id: String,
    status: &'static str,
}
struct Attempt {
    state: Status,
    abort: Option<tokio::task::AbortHandle>,
}
static ATTEMPTS: OnceLock<Mutex<HashMap<PathBuf, Attempt>>> = OnceLock::new();
// Embedded FFI creates a short-lived runtime per IPC call. Wallet work and its
// reactor must outlive that call, including while the app waits in the browser.
pub(super) fn signup_runtime() -> Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<Option<tokio::runtime::Runtime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("near-signup")
                .enable_all()
                .build()
                .ok()
        })
        .as_ref()
        .ok_or_else(|| anyhow!("near_signup_unavailable"))
}
fn attempts() -> &'static Mutex<HashMap<PathBuf, Attempt>> {
    ATTEMPTS.get_or_init(Default::default)
}
/// Whether a wallet sign-up for this directory is waiting on its browser.
pub(super) fn in_progress(dir: &std::path::Path) -> bool {
    attempts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(dir)
        .and_then(|attempt| attempt.abort.as_ref())
        .is_some_and(|task| !task.is_finished())
}
pub(super) fn random() -> Result<String> {
    let mut bytes = [0; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| anyhow!("near_signup_unavailable"))?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}
/// Why a signup step stopped, in the three classes a person acts on
/// differently. Every failure below is one of these, and the shells render
/// one sentence per class -- see [`crate::witness_copy::wallet_refusal_line`].
/// Collapsing them, as this surface used to, leaves a person told only that
/// signup is "unavailable" with nothing to check and nothing to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignupRefusal {
    /// The address was rejected here, before any request left the process:
    /// not https, carrying credentials or a query, unparseable, or not on a
    /// host list this installation was configured with.
    AddressRefused,
    /// The address was dialled and did not answer, or answered in a way this
    /// client could not read.
    Unreachable,
    /// The commons answered and does not offer wallet signup, or published
    /// trust material this client will not accept.
    Unsupported,
}

impl SignupRefusal {
    /// The stable wire value. Native shells map this to a sentence; they must
    /// never re-derive the class from anything else in the response.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::AddressRefused => "address_refused",
            Self::Unreachable => "unreachable",
            Self::Unsupported => "unsupported",
        }
    }
}

/// The hosts one signup step may reach, and who chose each of them.
///
/// This exists because the shipped applications set no
/// `TRACE_COMMONS_ALLOWED_HOSTS`, and [`client`] refuses when the allowlist
/// is not enforcing -- so signup was impossible from Finder, the Start Menu
/// or a flatpak, and the only documented remedy was an environment variable
/// no contributor can reasonably be asked to set.
///
/// The list is now:
///
/// * An operator's `TRACE_COMMONS_ALLOWED_HOSTS`, unchanged and in full,
///   whenever it is set. An operator who pins hosts keeps pinning them, and
///   an origin outside that list is still refused.
/// * Otherwise exactly the hosts named in `origin` and `published`: `origin`
///   is the commons address the person typed on the signup screen, and
///   `published` holds hosts that same origin returned over authenticated
///   HTTPS for this step (its issuer, its witness). Nothing else is
///   reachable, and no host enters the list that the person did not choose
///   or that their chosen origin did not name.
///
/// The derivation never degrades to permissive: an origin with no host is an
/// error, and [`HostAllowlist::from_hosts`] treats an empty set as
/// "nothing", not "everything".
/// The allowlist that admits a receipt endpoint this origin published.
///
/// The same derivation signup uses, exposed for the adoption that happens
/// after signup: an already-enrolled client asking its commons for an endpoint
/// must vet the answer on the same basis signup would have, rather than
/// against a list that is permissive on every machine where no operator set
/// one.
///
/// `configured` is the operator's own allowlist and still governs when it is
/// enforcing -- at signup that is the environment's, and after signup the
/// enrolled config's, which is the operator choice that outlived the ceremony.
///
/// # Errors
///
/// When the origin or the endpoint has no host to derive from.
pub(super) fn published_host_allowlist(
    configured: &HostAllowlist,
    origin: &str,
    endpoint: &str,
) -> Result<HostAllowlist> {
    derive_signup_allowlist(configured, origin, &[endpoint])
}

pub(super) fn signup_allowlist(origin: &str, published: &[&str]) -> Result<HostAllowlist> {
    derive_signup_allowlist(&allowlist_for(None), origin, published)
}

fn derive_signup_allowlist(
    configured: &HostAllowlist,
    origin: &str,
    published: &[&str],
) -> Result<HostAllowlist> {
    // The other channel's hosts are refused whatever the allowlist says, and
    // before any caller has fetched, posted or spent anything: every signup
    // and enrollment path derives its allowlist here first.
    for url in std::iter::once(origin).chain(published.iter().copied()) {
        crate::channel::refuse_other_channel_origin(url)
            .map_err(|_| anyhow!("near_signup_endpoint_refused"))?;
    }
    if configured.is_enforcing() {
        return Ok(configured.clone());
    }
    let mut hosts = Vec::with_capacity(1 + published.len());
    for url in std::iter::once(origin).chain(published.iter().copied()) {
        let parsed =
            reqwest::Url::parse(url).map_err(|_| anyhow!("near_signup_endpoint_refused"))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| anyhow!("near_signup_endpoint_refused"))?;
        hosts.push(host.to_string());
    }
    Ok(HostAllowlist::from_hosts(hosts))
}

/// The address checks [`client`] makes before it builds anything: an
/// enforcing allowlist that holds `url`, over HTTPS, with no credentials,
/// query or fragment.
pub(super) fn check_address(url: &str, allowed: &HostAllowlist) -> Result<()> {
    let parsed = reqwest::Url::parse(url)?;
    if !allowed.is_enforcing()
        || parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        bail!("near_signup_endpoint_refused");
    }
    allowed.check(&parsed)?;
    Ok(())
}

pub(super) fn client(
    url: &str,
    allowed: &HostAllowlist,
) -> Result<trace_commons_operator_client::Client> {
    check_address(url, allowed)?;
    trace_commons_operator_client::Client::builder(
        url,
        "TRACE_COMMONS_CONTRIBUTOR_UNUSED_BEARER_ENV",
    )
    .bearer_token("unauthenticated")
    .max_response_bytes(256 * 1024)
    .host_allowlist(allowed.clone())
    .build()
    .map_err(|_| anyhow!("near_signup_endpoint_refused"))
}

pub async fn handle_capabilities(_shared: &DaemonShared, req: &Request) -> Response {
    let Some(url) = req.params.get("ingest_url").and_then(|v| v.as_str()) else {
        return Response::err(req.id, ERR_BAD_PARAMS, "near_signup_invalid");
    };
    match validated_capability(url, Path::Wallet).await {
        Ok((issuer, audience, witness, _endpoint)) => Response::ok(
            req.id,
            serde_json::json!({"ready":true,"issuer_url":issuer,"audience":audience,"witness":witness,"funding_available":false}),
        ),
        // A refusal names its class. Without it every failure here -- an
        // address this daemon will not dial, a commons that did not answer,
        // and a commons that does not offer wallet signup -- reached the
        // person as one "unavailable" sentence they could not act on.
        Err(refusal) => Response::ok(
            req.id,
            serde_json::json!({"ready":false,"reason":refusal.wire(),"funding_available":false}),
        ),
    }
}

/// Which enrollment path is asking, and therefore which readiness flag in the
/// capabilities response answers it.
///
/// This type exists because of #839: readiness checks belonging to one
/// onboarding path were silently gating the other, in three separate places.
/// The rule it encodes is that a path's readiness is derived from what that
/// path's own route requires, never mirrored from a neighbour.
///
/// The two paths have genuinely different preconditions: the wallet ceremony
/// needs NEP-413 sign-in configuration and a public origin to redirect a
/// browser to, and the login ceremony needs neither because it has no browser
/// redirect at all. A commons can offer one and not the other, so one flag
/// cannot answer for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Path {
    Wallet,
    NearAiLogin,
}

impl Path {
    /// The path an already-enrolled config signs in by: the identity kind it
    /// records, or for a config written before that was recorded, its tenant
    /// namespace ([`ContributorConfig::signs_in_with`], F10 decision 4). A
    /// wallet-origin account that changed to a NEAR AI login keeps its
    /// `near-` tenant and signs in by the login path.
    ///
    /// A client asking its commons a readiness question after enrollment must
    /// ask it for the path it actually takes. Asking as the wallet on behalf of
    /// a login-enrolled contributor is the same class of mistake as gating the
    /// login ceremony on `ready`: a check belonging to the other mechanism.
    pub(super) fn for_config(cfg: &ContributorConfig) -> Self {
        if cfg.signs_in_with_near_ai() {
            Self::NearAiLogin
        } else {
            Self::Wallet
        }
    }

    /// Whether this commons offers this path.
    ///
    /// The login path prefers `near_ai_login_ready` and falls back to `ready`
    /// when it is absent, which is what makes the field additive in both
    /// directions: a commons older than the field, and one offering both
    /// paths, are both answered correctly by `ready`, while a login-only
    /// commons publishes `near_ai_login_ready: true` alongside `ready: false`.
    ///
    /// **An explicit `false` wins over the fallback, and that clause is not
    /// redundant.** `unwrap_or` is doing two different jobs here: absent means
    /// "this commons is older than the field, so ask the flag that existed",
    /// and `Some(false)` means "this commons has been asked and says no". A
    /// later reader may notice that a commons with `ready: true` is plainly
    /// running and simplify this to `capability.ready ||
    /// capability.near_ai_login_ready.unwrap_or(false)`. That would silently
    /// re-enable the login path on every commons that turned it off
    /// deliberately, and no test of the wallet path would notice. See #839.
    fn ready_for(self, capability: &Capability) -> bool {
        match self {
            Self::Wallet => capability.ready,
            Self::NearAiLogin => capability.near_ai_login_ready.unwrap_or(capability.ready),
        }
    }
}

/// Whether the commons says the sign-in paths a change of login needs are
/// ready (F10): the NEAR AI login path, and for a wallet-origin account the
/// wallet path too. The commons publishes the change routes whatever their
/// readiness, and refuses a start while either is not ready. Reads the
/// readiness flags only.
// A test build answers readiness itself (`account_login_change::paths_ready`).
#[cfg_attr(test, allow(dead_code))]
pub(super) async fn change_paths_ready(
    url: &str,
    wallet: bool,
) -> std::result::Result<bool, SignupRefusal> {
    let capability: Capability = origin_only_client(url)?
        .call_json(
            reqwest::Method::GET,
            "/v1/account/near/provision/capabilities",
            &[],
            None::<&serde_json::Value>,
        )
        .await
        .map_err(|_| SignupRefusal::Unreachable)?;
    Ok(change_ready_for(&capability, wallet))
}

/// [`change_paths_ready`]'s decision on a capability document.
fn change_ready_for(capability: &Capability, wallet: bool) -> bool {
    Path::NearAiLogin.ready_for(capability) && (!wallet || Path::Wallet.ready_for(capability))
}

pub(super) async fn validated_capability(
    url: &str,
    path: Path,
) -> std::result::Result<(String, String, WitnessSettings, Option<String>), SignupRefusal> {
    capability_from(&origin_only_client(url)?, url, path).await
}

/// The client every capability fetch dials: `url`'s own host and nothing else.
fn origin_only_client(
    url: &str,
) -> std::result::Result<trace_commons_operator_client::Client, SignupRefusal> {
    let origin_only = signup_allowlist(url, &[]).map_err(|_| SignupRefusal::AddressRefused)?;
    client(url, &origin_only).map_err(|_| SignupRefusal::AddressRefused)
}

/// [`validated_capability`] over a client the caller built: the request and
/// the validation, with no client construction of its own. `commons` must be
/// the origin-only client for `url`, as [`origin_only_client`] builds it.
async fn capability_from(
    commons: &trace_commons_operator_client::Client,
    url: &str,
    path: Path,
) -> std::result::Result<(String, String, WitnessSettings, Option<String>), SignupRefusal> {
    let capability: Capability = commons
        .call_json(
            reqwest::Method::GET,
            "/v1/account/near/provision/capabilities",
            &[],
            None::<&serde_json::Value>,
        )
        .await
        .map_err(|_| SignupRefusal::Unreachable)?;
    validate_capability(url, capability, path)
}

/// What the NEAR AI login enrollment needs from its commons: where upload
/// claims are minted, for which audience, the witness when the commons
/// publishes one, and the receipt service when it names one.
#[derive(Debug, PartialEq, Eq)]
pub struct LoginCapability {
    pub issuer_url: String,
    pub audience: String,
    /// Always present in a production build, which enrolls through the
    /// capabilities route that requires it. Absent in a `near-ai-staging`
    /// build, whose commons runs without a witness (staging spec S12).
    pub witness: Option<WitnessSettings>,
    pub receipt_endpoint: Option<String>,
}

/// The NEAR AI login path's capability, over the origin-only client for
/// `url`. Which route is asked is a property of the build, not a setting:
///
/// - a default (production) build asks `/v1/account/near/provision/capabilities`
///   exactly as before, and requires its witness;
/// - a `near-ai-staging` build asks [`NEAR_AI_CAPABILITIES_V2_PATH`], which
///   publishes no witness.
pub(super) async fn login_capability_from(
    commons: &trace_commons_operator_client::Client,
    url: &str,
) -> std::result::Result<LoginCapability, SignupRefusal> {
    #[cfg(not(feature = "near-ai-staging"))]
    {
        let (issuer_url, audience, witness, receipt_endpoint) =
            capability_from(commons, url, Path::NearAiLogin).await?;
        Ok(LoginCapability {
            issuer_url,
            audience,
            witness: Some(witness),
            receipt_endpoint,
        })
    }
    #[cfg(feature = "near-ai-staging")]
    {
        let document: serde_json::Value = commons
            .call_json(
                reqwest::Method::GET,
                NEAR_AI_CAPABILITIES_V2_PATH,
                &[],
                None::<&serde_json::Value>,
            )
            .await
            .map_err(|_| SignupRefusal::Unreachable)?;
        validate_near_ai_capability_v2(url, document)
    }
}

/// [`login_capability_from`], building the origin-only client itself.
pub(super) async fn validated_login_capability(
    url: &str,
) -> std::result::Result<LoginCapability, SignupRefusal> {
    login_capability_from(&origin_only_client(url)?, url).await
}

/// The v2 capabilities route (`capabilities_v2` in the ingest).
pub const NEAR_AI_CAPABILITIES_V2_PATH: &str = "/v1/account/near/provision/capabilities/v2";
/// The `contract_version` the v2 capabilities route answers with.
pub const NEAR_AI_CAPABILITIES_V2_CONTRACT: &str = "near-provision-capabilities-v2";
/// The v2 NEAR AI login provisioning start route.
pub const NEAR_AI_START_V2_PATH: &str = "/v1/account/near-ai/provision/start/v2";
/// The v2 NEAR AI login provisioning finish route.
pub const NEAR_AI_FINISH_V2_PATH: &str = "/v1/account/near-ai/provision/finish/v2";

/// The fields of the v2 capabilities document this client reads. Not
/// `deny_unknown_fields`: the document also carries wallet and
/// inference-connection fields this path does not use.
#[derive(Deserialize)]
struct CapabilityV2 {
    contract_version: String,
    near_ai_login_ready: bool,
    near_ai_start_path: String,
    near_ai_finish_path: String,
    issuer_url: Option<String>,
    audience: Option<String>,
    inference_receipt_endpoint: Option<String>,
}

/// Everything a v2 capabilities document has to satisfy for the NEAR AI
/// login path, with no I/O of its own.
///
/// # Why this is `pub` and compiled into every build
///
/// Only a `near-ai-staging` build enrolls through it. It is `pub` so the
/// ingest's own suite can hand it the document the real `capabilities_v2`
/// handler serves -- the seam at which the two halves can be shown to agree,
/// the same reason `nearai_onboarding::start_payload` is `pub`.
///
/// Fail-closed on every field: an explicit `near_ai_login_ready: true` (no
/// fallback to the wallet's `ready`), the contract version, the two ceremony
/// routes this client calls, and the issuer and audience under the same rules
/// the v1 document's are held to. There is no witness in this contract, and
/// none is read.
pub fn validate_near_ai_capability_v2(
    origin: &str,
    document: serde_json::Value,
) -> std::result::Result<LoginCapability, SignupRefusal> {
    let capability: CapabilityV2 =
        serde_json::from_value(document).map_err(|_| SignupRefusal::Unsupported)?;
    if capability.contract_version != NEAR_AI_CAPABILITIES_V2_CONTRACT
        || !capability.near_ai_login_ready
        || capability.near_ai_start_path != NEAR_AI_START_V2_PATH
        || capability.near_ai_finish_path != NEAR_AI_FINISH_V2_PATH
    {
        return Err(SignupRefusal::Unsupported);
    }
    let issuer = capability.issuer_url.ok_or(SignupRefusal::Unsupported)?;
    let audience = capability.audience.ok_or(SignupRefusal::Unsupported)?;
    if audience.trim().is_empty() || audience.len() > 256 {
        return Err(SignupRefusal::Unsupported);
    }
    let receipt =
        admit_published_hosts(origin, &issuer, None, capability.inference_receipt_endpoint)?;
    Ok(LoginCapability {
        issuer_url: issuer,
        audience,
        witness: None,
        receipt_endpoint: receipt,
    })
}

/// Everything the capabilities response has to satisfy, with no I/O of its
/// own, so the decision is testable without a live HTTPS commons.
fn validate_capability(
    origin: &str,
    capability: Capability,
    path: Path,
) -> std::result::Result<(String, String, WitnessSettings, Option<String>), SignupRefusal> {
    if !path.ready_for(&capability) {
        return Err(SignupRefusal::Unsupported);
    }
    let issuer = capability.issuer_url.ok_or(SignupRefusal::Unsupported)?;
    let audience = capability.audience.ok_or(SignupRefusal::Unsupported)?;
    if audience.trim().is_empty() || audience.len() > 256 {
        return Err(SignupRefusal::Unsupported);
    }
    let witness = published_witness(capability.witness.ok_or(SignupRefusal::Unsupported)?)
        .map_err(|_| SignupRefusal::Unsupported)?;
    let receipt = admit_published_hosts(
        origin,
        &issuer,
        Some(&witness),
        capability.inference_receipt_endpoint,
    )?;
    Ok((issuer, audience, witness, receipt))
}

/// The host checks both capability documents share: every host this origin
/// published (issuer, witness when there is one, receipt service) is admitted
/// on the list that origin derives, and an issuer or witness that list
/// refuses refuses the enrollment. Returns the receipt endpoint, or `None`
/// when it is absent or refused.
fn admit_published_hosts(
    origin: &str,
    issuer: &str,
    witness: Option<&WitnessSettings>,
    inference_receipt_endpoint: Option<String>,
) -> std::result::Result<Option<String>, SignupRefusal> {
    // The issuer, the witness and the receipt service are hosts this origin
    // named for itself. They enter the list because the person chose this
    // origin, and only for as long as this call: an operator's own allowlist,
    // when set, still governs and refuses any of them if it does not list
    // them.
    // Dropped before the derivation, not after: `signup_allowlist` parses
    // every host it is given, so a commons publishing a receipt endpoint that
    // is not even a URL would otherwise refuse the whole derivation and take
    // enrollment down with it. The endpoint is the optional one of the three.
    let receipt = inference_receipt_endpoint
        .filter(|endpoint| reqwest::Url::parse(endpoint).is_ok_and(|url| url.host_str().is_some()));
    let mut named = vec![issuer];
    if let Some(witness) = witness {
        named.push(witness.url.as_str());
    }
    if let Some(endpoint) = receipt.as_deref() {
        named.push(endpoint);
    }
    let published = signup_allowlist(origin, &named).map_err(|_| SignupRefusal::AddressRefused)?;
    client(issuer, &published).map_err(|_| SignupRefusal::AddressRefused)?;
    if let Some(witness) = witness {
        client(&witness.url, &published).map_err(|_| SignupRefusal::AddressRefused)?;
    }
    // Gated by the list its own source produced. A published endpoint is
    // admitted on the same basis the issuer and witness are -- this origin
    // named it -- and an operator's own allowlist, when set, is what
    // `signup_allowlist` returns instead and refuses it against. Dropped
    // rather than fatal: a commons naming a receipt service this client will
    // not call still enrolls the person, and they contribute unattested.
    Ok(receipt.filter(|endpoint| {
        crate::config::validate_inference_receipt_endpoint(endpoint, &published).is_ok()
    }))
}

/// Ask a commons what receipt endpoint it publishes, for a client that is
/// already enrolled.
///
/// Signup reads the same value out of the same document; this exists because
/// an account enrolled before the commons published one would otherwise never
/// get it, and hand-editing `contributor.json` is not a thing a person does.
///
/// The whole capability document is validated on the way through -- including
/// the endpoint against the allowlist this origin's own published hosts derive
/// -- so a commons that has since stopped being ready, or that names a receipt
/// service outside its published set, publishes nothing here either.
///
/// Never fatal to the caller: no endpoint simply means the refusal the caller
/// was already going to make.
pub(super) async fn published_receipt_endpoint(ingest_url: &str, path: Path) -> Option<String> {
    match path {
        Path::Wallet => validated_capability(ingest_url, path)
            .await
            .ok()
            .and_then(|(_, _, _, endpoint)| endpoint),
        // The route enrollment itself asked, so a staging client enrolled
        // through v2 asks v2 here too. A production build asks exactly what
        // it asked before.
        Path::NearAiLogin => validated_login_capability(ingest_url)
            .await
            .ok()
            .and_then(|capability| capability.receipt_endpoint),
    }
}

pub const CEREMONY_MISMATCH: &str = "near_signup_ceremony_mismatch";

#[derive(Debug, thiserror::Error)]
#[error("near_signup_ceremony_mismatch")]
struct CeremonyMismatch;

fn verify_device_preimage(encoded: &str, expected: &[u8]) -> Result<()> {
    let supplied = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| anyhow!("near_signup_invalid"))?;
    if supplied != expected {
        return Err(CeremonyMismatch.into());
    }
    Ok(())
}

fn start_error_label(error: &anyhow::Error) -> &'static str {
    if error.downcast_ref::<CeremonyMismatch>().is_some() {
        CEREMONY_MISMATCH
    } else {
        "near_signup_unavailable"
    }
}

pub async fn handle_start(shared: &DaemonShared, req: &Request) -> Response {
    let options: Options = match serde_json::from_value(req.params.clone()) {
        Ok(v) => v,
        Err(_) => return Response::err(req.id, ERR_BAD_PARAMS, "near_signup_invalid"),
    };
    match begin(&shared.store, options).await {
        Ok(value) => Response::ok(req.id, value),
        Err(error) => Response::err(req.id, ERR_UNAVAILABLE, start_error_label(&error)),
    }
}
pub fn handle_status(shared: &DaemonShared, req: &Request) -> Response {
    let map = attempts().lock().expect("signup state lock");
    match map.get(shared.store.dir()).filter(|a| {
        req.params.get("attempt_id").and_then(|v| v.as_str()) == Some(a.state.attempt_id.as_str())
    }) {
        Some(a) => Response::ok(req.id, serde_json::to_value(&a.state).unwrap_or_default()),
        None => Response::err(req.id, ERR_BAD_PARAMS, "near_signup_unknown"),
    }
}
pub fn handle_cancel(shared: &DaemonShared, req: &Request) -> Response {
    let mut map = attempts().lock().expect("signup state lock");
    let Some(a) = map.get_mut(shared.store.dir()).filter(|a| {
        req.params.get("attempt_id").and_then(|v| v.as_str()) == Some(a.state.attempt_id.as_str())
    }) else {
        return Response::err(req.id, ERR_BAD_PARAMS, "near_signup_unknown");
    };
    if matches!(a.state.status, "starting" | "waiting_for_wallet") {
        if super::commons_credentials::invalidate(&shared.store).is_err() {
            return Response::err(
                req.id,
                ERR_UNAVAILABLE,
                "commons_credential_storage_unavailable",
            );
        }
        a.state.status = "cancelled";
        if let Some(task) = &a.abort {
            task.abort();
        }
    }
    Response::ok(req.id, serde_json::to_value(&a.state).unwrap_or_default())
}

async fn begin(store: &ConfigStore, options: Options) -> Result<serde_json::Value> {
    if store.load_config()?.is_some() {
        bail!("near_signup_already_enrolled")
    }
    let ingest = client(
        &options.ingest_url,
        &signup_allowlist(&options.ingest_url, &[])?,
    )?;

    let id = random()?;
    let dir = store.dir().to_path_buf();
    {
        let mut map = attempts().lock().expect("signup state lock");
        if map
            .get(&dir)
            .is_some_and(|a| matches!(a.state.status, "starting" | "waiting_for_wallet"))
        {
            bail!("near_signup_busy")
        }
        if map.len() > 128 && !map.contains_key(&dir) {
            bail!("near_signup_busy")
        }
        map.insert(
            dir.clone(),
            Attempt {
                state: Status {
                    attempt_id: id.clone(),
                    status: "starting",
                },
                abort: None,
            },
        );
    }
    let result = prepare(store, options, ingest, &id).await;
    if result.is_err()
        && let Some(a) = attempts().lock().expect("signup state lock").get_mut(&dir)
        && a.state.attempt_id == id
        && a.state.status != "cancelled"
    {
        a.state.status = "failed";
    }
    result
}

async fn prepare(
    store: &ConfigStore,
    mut options: Options,
    ingest: trace_commons_operator_client::Client,
    id: &str,
) -> Result<serde_json::Value> {
    let credential_snapshot =
        super::commons_credentials::snapshot(store, super::commons_credentials::Kind::Account)?;
    let (issuer, audience, witness, published) =
        validated_capability(&options.ingest_url, Path::Wallet)
            .await
            .map_err(|refusal| anyhow!(refusal.wire()))?;
    // The environment stays ahead of the published value so an operator who
    // set it on this host keeps the last word; a contributor who set nothing
    // now gets the commons's answer instead of no answer at all. An invalid
    // operator value refuses here rather than falling through to the server.
    //
    // Each source is gated by its own list: an operator's value against the
    // operator's allowlist, and the published value against the one the
    // origin's published hosts derived, which `validated_capability` has
    // already applied.
    let receipt_endpoint = crate::config::receipt_endpoint_to_adopt(
        None,
        crate::config::inference_receipt_endpoint_from_env().as_deref(),
        &allowlist_for(None),
        published.as_deref(),
        &published
            .as_deref()
            .and_then(|endpoint| {
                published_host_allowlist(&allowlist_for(None), &options.ingest_url, endpoint).ok()
            })
            .unwrap_or_else(HostAllowlist::permissive),
    );
    if (!options.issuer_url.is_empty() && options.issuer_url != issuer)
        || (!options.audience.is_empty() && options.audience != audience)
    {
        bail!("near_signup_invalid");
    }
    options.issuer_url = issuer;
    options.audience = audience;
    let identity = DeviceIdentity::load_or_generate_async(store).await?;
    let verifier = random()?;
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    let signed:Challenge=ingest.call_json(reqwest::Method::POST,"/v1/account/near/provision/start",&[],Some(&serde_json::json!({"account_id":options.account_id,"device_public_key":identity.public_key_b64,"code_challenge":challenge,"code_challenge_method":"S256"}))).await.map_err(|_|anyhow!("near_signup_start_failed"))?;
    let device: [u8; 32] = base64::engine::general_purpose::STANDARD
        .decode(&identity.public_key_b64)?
        .try_into()
        .map_err(|_| anyhow!("near_signup_invalid"))?;
    let nonce: [u8; 32] = base64::engine::general_purpose::STANDARD
        .decode(&signed.nonce)?
        .try_into()
        .map_err(|_| anyhow!("near_signup_invalid"))?;
    let binding: [u8; 32] =
        Sha256::digest(format!("trace_commons.near_native_pkce.v1\n{challenge}")).into();
    let wallet = reqwest::Url::parse(&signed.wallet_url)?;
    let base = reqwest::Url::parse(&options.ingest_url)?;
    if wallet.origin() != base.origin()
        || wallet.path() != "/account/near/provision/wallet"
        || wallet.query().is_some()
        || wallet.fragment().is_some()
        || !matches!(signed.network.as_str(), "mainnet" | "testnet")
        || signed.expires_at <= Utc::now().timestamp()
        || signed.expires_at > Utc::now().timestamp() + 600
    {
        bail!("near_signup_invalid")
    }
    let expected = trace_commons_protocol::onboarding::near_provisioning_message(
        &signed.network,
        &options.account_id,
        &device,
        &binding,
        signed.expires_at,
    );
    if signed.message != expected {
        bail!("near_signup_invalid")
    }
    let bytes = trace_commons_protocol::onboarding::near_provisioning_device_bytes(
        &nonce,
        &expected,
        &signed.recipient,
        &binding,
        Some(&signed.wallet_url),
    );
    verify_device_preimage(&signed.device_signing_bytes, &bytes)?;
    let device_signature = identity.sign_b64(&bytes);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let callback = format!(
        "http://127.0.0.1:{}{LOOPBACK_PATH}",
        listener.local_addr()?.port()
    );
    let state = random()?;
    let fragment=base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&serde_json::json!({"account_id":options.account_id,"message":signed.message,"nonce":signed.nonce,"recipient":signed.recipient,"expires_at":signed.expires_at,"network":signed.network,"loopback":callback,"state":state}))?);
    let browser_url = format!("{}#{fragment}", signed.wallet_url);
    let dir = store.dir().to_path_buf();
    let attempt_id = id.to_string();
    let mut map = attempts().lock().expect("signup state lock");
    let entry = map
        .get_mut(&dir)
        .ok_or_else(|| anyhow!("near_signup_cancelled"))?;
    if entry.state.attempt_id != id || entry.state.status == "cancelled" {
        bail!("near_signup_cancelled")
    }
    entry.state.status = "waiting_for_wallet";
    let listener = listener.into_std()?;
    let task = signup_runtime()?.spawn(async move {
        let result = async {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            // Never reuse a connection pool attached to the caller's reactor.
            let ingest = client(
                &options.ingest_url,
                &signup_allowlist(&options.ingest_url, &[])?,
            )?;
            finish(
                listener,
                &state,
                &options,
                &identity,
                signed,
                &verifier,
                &device_signature,
                &ingest,
            )
            .await
        }
        .await;
        let publish_dir = dir.clone();
        let published = tokio::task::spawn_blocking(move || {
            result.and_then(|completed| {
                persist(
                    &publish_dir,
                    &options,
                    &identity,
                    completed,
                    Some(&credential_snapshot),
                    witness,
                    receipt_endpoint,
                )
            })
        })
        .await;
        let mut map = attempts().lock().expect("signup state lock");
        if let Some(entry) = map
            .get_mut(&dir)
            .filter(|a| a.state.attempt_id == attempt_id && a.state.status == "waiting_for_wallet")
        {
            entry.state.status = if matches!(published, Ok(Ok(()))) {
                "complete"
            } else {
                "failed"
            };
            entry.abort = None;
        }
    });
    entry.abort = Some(task.abort_handle());
    Ok(serde_json::json!({"attempt_id":id,"status":"waiting_for_wallet","browser_url":browser_url}))
}

#[allow(clippy::too_many_arguments)] // One private, purpose-bound ceremony, never shell-provided keys.
async fn finish(
    listener: tokio::net::TcpListener,
    state: &str,
    options: &Options,
    identity: &DeviceIdentity,
    signed: Challenge,
    verifier: &str,
    device_signature: &str,
    client: &trace_commons_operator_client::Client,
) -> Result<Completed> {
    let result = tokio::time::timeout(Duration::from_secs(300), receive_wallet(listener, state))
        .await
        .map_err(|_| anyhow!("near_signup_expired"))??;
    if result.account_id != options.account_id {
        bail!("near_signup_account_changed")
    }
    client.call_json(reqwest::Method::POST,"/v1/account/near/provision/finish",&[],Some(&serde_json::json!({"ceremony_id":signed.ceremony_id,"account_id":options.account_id,"device_public_key":identity.public_key_b64,"wallet_public_key":result.wallet_public_key,"wallet_signature":result.wallet_signature,"device_signature":device_signature,"code_verifier":verifier}))).await.map_err(|error| super::nearai_onboarding::finish_refusal(&error, "near_signup_verification_failed", "near_signup_unavailable"))
}

fn parse_callback(target: &str, state: &str) -> Result<WalletResult> {
    let url = reqwest::Url::parse(&format!("http://127.0.0.1{target}"))?;
    if url.path() != LOOPBACK_PATH || url.fragment().is_some() {
        bail!("near_signup_callback_invalid")
    }
    let values: Vec<_> = url.query_pairs().filter(|(k, _)| k == "result").collect();
    if values.len() != 1 || values[0].1.len() > 4096 {
        bail!("near_signup_callback_invalid")
    }
    let result: WalletResult = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(values[0].1.as_bytes())?,
    )?;
    if result.state != state
        || result.wallet_public_key.len() > 120
        || result.wallet_signature.len() > 128
    {
        bail!("near_signup_callback_invalid")
    }
    Ok(result)
}
/// The wallet page's signed callback on `listener`, for `state`. Shared with
/// the change of login's wallet proof (F10 W1), which signs on the same page.
pub(super) async fn receive_wallet(
    listener: tokio::net::TcpListener,
    state: &str,
) -> Result<WalletResult> {
    // Ignore unrelated local requests, but bound both each connection and total
    // waiting time so a process cannot monopolize the callback listener.
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut bytes = vec![0; 8192];
        let read_headers = async {
            let mut n = 0;
            while n < bytes.len() {
                let count = stream.read(&mut bytes[n..]).await?;
                if count == 0 {
                    bail!("near_signup_callback_invalid");
                }
                n += count;
                if bytes[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    return Ok(n);
                }
            }
            Err(anyhow!("near_signup_callback_invalid"))
        };
        let Ok(Ok(n)) = tokio::time::timeout(Duration::from_secs(2), read_headers).await else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes[..n]);
        let line = text.lines().next().unwrap_or("");
        let parts: Vec<_> = line.split_whitespace().collect();
        let result = if parts.len() == 3 && parts[0] == "GET" {
            parse_callback(parts[1], state)
        } else {
            Err(anyhow!("near_signup_callback_invalid"))
        };
        let body = if result.is_ok() {
            concat!(
                "The signed request was received. Return to ",
                crate::app_name!(),
                " while it verifies your account."
            )
        } else {
            "This callback was not accepted."
        };
        let code = if result.is_ok() {
            "200 OK"
        } else {
            "400 Bad Request"
        };
        let response = format!(
            "HTTP/1.1 {code}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            stream.write_all(response.as_bytes()),
        )
        .await;
        if let Ok(result) = result {
            return Ok(result);
        }
    }
}

/// Shape and pin checks on the witness an origin published. Deliberately does
/// NOT decide whether its host may be reached -- the caller owns that, because
/// only the caller knows which origin published it. See
/// [`validated_capability`].
fn published_witness(mut value: serde_json::Value) -> Result<WitnessSettings> {
    value
        .as_object_mut()
        .ok_or_else(|| anyhow!("near_signup_trust_invalid"))?
        .insert("admission_evidence".into(), serde_json::Value::Bool(true));
    let witness: WitnessSettings = serde_json::from_value(value)?;
    let url = reqwest::Url::parse(&witness.url)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("near_signup_trust_invalid")
    }
    let address = witness
        .signing_address
        .strip_prefix("0x")
        .ok_or_else(|| anyhow!("near_signup_trust_invalid"))?;
    if address.len() != 40
        || !address.bytes().all(|b| b.is_ascii_hexdigit())
        || !witness.trust()?.is_pinned()
    {
        bail!("near_signup_trust_invalid")
    }
    Ok(witness)
}

/// A config written by the real signup path, for tests in sibling modules
/// that must otherwise hand-build one.
///
/// `persist` is what produces it, so a test using this cannot pass by setting
/// a field signup never sets. That is exactly how the `allowed_hosts: None`
/// defect survived: every test that reached a host-allowlist gate constructed
/// its own config and set `allowed_hosts` itself, so the gate was never asked
/// the question a real enrollment asks it.
#[cfg(test)]
pub(super) fn signup_written_config(
    dir: &std::path::Path,
    receipt_endpoint: Option<String>,
) -> ContributorConfig {
    let store = ConfigStore::open(dir.to_path_buf()).expect("opening the fixture store");
    let identity = DeviceIdentity::load_or_generate(&store).expect("device identity");
    let options = Options {
        account_id: "alice.near".into(),
        ingest_url: "https://commons.example".into(),
        issuer_url: "https://issuer.example".into(),
        audience: "trace-commons-upload".into(),
    };
    let witness: WitnessSettings = serde_json::from_value(serde_json::json!({
        "url": "https://witness.example",
        "signing_address": format!("0x{}", "ab".repeat(20)),
        "expected_measurements": [format!("mrtd={}", "ab".repeat(48))],
        "admission_evidence": true,
    }))
    .expect("witness fixture");
    let completed = Completed {
        access_token: "tcn1_example".into(),
        token_type: "Bearer".into(),
        expires_in_secs: 3600,
        account_id: "alice.near".into(),
        tenant_id: format!("near-{}", "3c".repeat(32)),
        device_key_id: identity.device_key_id.clone(),
        anchor_hash: format!("sha256:{}", "ab".repeat(32)),
    };
    persist(
        dir,
        &options,
        &identity,
        completed,
        None,
        witness,
        receipt_endpoint,
    )
    .expect("signup persist");
    store
        .load_config()
        .expect("reading back the written config")
        .expect("signup must have written a config")
}

fn persist(
    dir: &std::path::Path,
    options: &Options,
    identity: &DeviceIdentity,
    result: Completed,
    expected: Option<&super::commons_credentials::Snapshot>,
    witness: WitnessSettings,
    receipt_endpoint: Option<String>,
) -> Result<()> {
    if result.token_type != "Bearer"
        || !result.access_token.starts_with("tcn1_")
        || result.expires_in_secs <= 0
        || result.expires_in_secs > 43200
        || result.device_key_id != identity.device_key_id
        || !result.anchor_hash.starts_with("sha256:")
        || result.anchor_hash.len() != 71
        || !result.anchor_hash[7..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || !crate::config::is_near_tenant_id(&result.tenant_id)
    {
        bail!("near_signup_result_invalid")
    }
    let store = ConfigStore::open(dir.to_path_buf())?;
    if store.load_config()?.is_some()
        || DeviceIdentity::load(&store)?.is_none_or(|k| k.device_key_id != identity.device_key_id)
    {
        bail!("near_signup_state_changed")
    }
    let config = ContributorConfig {
        schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.into(),
        issuer_url: options.issuer_url.clone(),
        ingest_url: options.ingest_url.clone(),
        audience: options.audience.clone(),
        tenant_id: result.tenant_id,
        instance_id: String::new(),
        user_subject: identity.device_key_id.clone(),
        device_key_id: identity.device_key_id.clone(),
        consent_scopes: Vec::new(),
        allowed_hosts: None,
        display_handle: None,
        public_bio: None,
        public_since: None,
        witness_origin: Some(crate::config::WitnessOriginRecord::for_witness(
            &witness,
            crate::config::WitnessOrigin::PublishedAtJoin,
        )),
        witness: Some(witness),
        inference_receipt_endpoint: receipt_endpoint,
        consent_scopes_chosen: Some(false),
        inference_receipt_check_attestation: true,
        // Joined with a NEAR wallet: signs in with it until a change of
        // login (F10) records otherwise.
        account_identity: Some(trace_commons_protocol::account_login_change::IdentityKind::Wallet),
    };
    let session = crate::account_auth::AccountSession {
        access_token: result.access_token,
        expires_at: Utc::now() + chrono::Duration::seconds(result.expires_in_secs),
        account_id: result.account_id,
    };
    let fresh;
    let expected = match expected {
        Some(expected) => expected,
        None => {
            fresh = super::commons_credentials::snapshot(
                &store,
                super::commons_credentials::Kind::Account,
            )?;
            &fresh
        }
    };
    super::commons_credentials::replace(
        &store,
        expected,
        &serde_json::to_vec(&session)?,
        Some(&config),
    )?;
    // A new account, joined without a NEAR AI login: no earlier account's
    // login may stand as this one's.
    super::nearai_credential::login_record::enrolled_with(&store, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ACCOUNT_SESSION_FILE;
    #[test]
    fn device_preimage_mismatch_survives_start_error_mapping_without_exposing_material() {
        let expected = b"synthetic expected preimage";
        let encoded = base64::engine::general_purpose::STANDARD.encode(expected);
        assert!(verify_device_preimage(&encoded, expected).is_ok());
        let error = verify_device_preimage(&encoded, b"different preimage").unwrap_err();
        assert_eq!(start_error_label(&error), CEREMONY_MISMATCH);
        assert_eq!(error.to_string(), CEREMONY_MISMATCH);
        assert_eq!(
            start_error_label(&verify_device_preimage("!", expected).unwrap_err()),
            "near_signup_unavailable"
        );
    }

    #[test]
    fn callback_requires_exact_path_state_and_single_result() {
        let state = "expected";
        let result = serde_json::json!({"state":state,"account_id":"alice.near","wallet_public_key":"ed25519:key","wallet_signature":"sig"});
        let value = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&result).unwrap());
        let target = format!("{LOOPBACK_PATH}?result={value}");
        assert!(parse_callback(&target, state).is_ok());
        assert!(parse_callback(&target, "wrong").is_err());
        assert!(parse_callback(&format!("/wrong?result={value}"), state).is_err());
        assert!(parse_callback(&format!("{target}&result={value}"), state).is_err());
    }
    #[test]
    fn refuses_untrusted_or_unpinned_witness_capabilities() {
        for witness in [
            serde_json::json!({"url":"http://localhost:1234","signing_address":format!("0x{}","ab".repeat(20)),"expected_measurements":[format!("mrtd={}","ab".repeat(48))]}),
            serde_json::json!({"url":"https://api.tracecommons.org","signing_address":format!("0x{}","ab".repeat(20)),"expected_measurements":[]}),
            serde_json::json!({"url":"https://api.tracecommons.org","signing_address":"broken","expected_measurements":["broken"]}),
            serde_json::json!({"url":"https://api.tracecommons.org?x=1","signing_address":format!("0x{}","ab".repeat(20)),"expected_measurements":[format!("mrtd={}","ab".repeat(48))]}),
        ] {
            assert!(published_witness(witness).is_err());
        }
    }

    /// A witness on a host the operator did not list stays refused. This case
    /// used to live in the loop above, where it passed for the wrong reason:
    /// `client` refused *every* host, because the allowlist was never
    /// enforcing. The refusal that remains is the real one -- an operator's
    /// `TRACE_COMMONS_ALLOWED_HOSTS` still governs what any published host
    /// may be.
    #[test]
    fn an_operator_allowlist_still_refuses_a_published_witness_host() {
        let operator = HostAllowlist::from_csv("commons.example");
        let allowed = derive_signup_allowlist(
            &operator,
            "https://commons.example",
            &["https://attacker.invalid"],
        )
        .unwrap();
        assert!(client("https://commons.example", &allowed).is_ok());
        assert!(client("https://attacker.invalid", &allowed).is_err());
    }

    #[test]
    fn with_no_operator_list_the_person_chosen_origin_is_the_list() {
        // The defect: with `TRACE_COMMONS_ALLOWED_HOSTS` unset the allowlist
        // was permissive, `client` refused on `!is_enforcing()`, and signup
        // was impossible in every shipped application.
        let unset = HostAllowlist::permissive();
        let allowed = derive_signup_allowlist(&unset, "https://commons.example/join", &[]).unwrap();
        assert!(allowed.is_enforcing());
        assert!(client("https://commons.example", &allowed).is_ok());
        // And it is a list, not a bypass: nothing the person did not choose
        // is reachable through it.
        assert!(client("https://evil.example", &allowed).is_err());
        assert!(client("https://sub.commons.example", &allowed).is_err());
    }

    #[test]
    fn a_published_host_is_reachable_only_once_the_origin_has_named_it() {
        let unset = HostAllowlist::permissive();
        let origin = "https://commons.example";
        let before = derive_signup_allowlist(&unset, origin, &[]).unwrap();
        assert!(client("https://issuer.example", &before).is_err());
        let after = derive_signup_allowlist(&unset, origin, &["https://issuer.example"]).unwrap();
        assert!(client("https://issuer.example", &after).is_ok());
        // Naming one host does not name its neighbours.
        assert!(client("https://witness.example", &after).is_err());
    }

    #[test]
    fn an_origin_without_a_host_is_an_error_and_never_a_permissive_list() {
        let unset = HostAllowlist::permissive();
        for origin in ["", "not a url", "file:///etc/passwd", "https://"] {
            assert!(
                derive_signup_allowlist(&unset, origin, &[]).is_err(),
                "{origin} must not yield a list"
            );
        }
    }

    #[test]
    fn a_shape_refusal_does_not_depend_on_the_allowlist_admitting_the_host() {
        // Every one of these names a host the derived list contains, so the
        // only thing that can refuse them is the shape check in `client`.
        let unset = HostAllowlist::permissive();
        for url in [
            "http://commons.example",
            "https://user@commons.example",
            "https://user:pw@commons.example",
            "https://commons.example/?token=abc",
            "https://commons.example/#frag",
        ] {
            let allowed = derive_signup_allowlist(&unset, url, &[]).unwrap();
            assert!(client(url, &allowed).is_err(), "{url} must be refused");
        }
    }

    fn capability(issuer: &str, witness_url: &str) -> Capability {
        capability_publishing(issuer, witness_url, None)
    }

    fn capability_publishing(issuer: &str, witness_url: &str, receipt: Option<&str>) -> Capability {
        Capability {
            near_ai_login_ready: None,
            ready: true,
            issuer_url: Some(issuer.into()),
            audience: Some("trace-commons-upload".into()),
            witness: Some(serde_json::json!({
                "url": witness_url,
                "signing_address": format!("0x{}", "ab".repeat(20)),
                "expected_measurements": [format!("mrtd={}", "ab".repeat(48))],
            })),
            inference_receipt_endpoint: receipt.map(str::to_string),
        }
    }

    /// A commons that publishes a receipt endpoint hands it back, on the same
    /// basis it hands back an issuer and a witness: this origin named it.
    /// The four commons shapes the additive field has to answer correctly,
    /// including the one that does not exist yet.
    #[test]
    fn each_path_reads_its_own_readiness_flag() {
        let shape = |ready: bool, login: Option<bool>| {
            let mut c = capability("https://issuer.example", "https://witness.example");
            c.ready = ready;
            c.near_ai_login_ready = login;
            c
        };
        let accepted = |c: Capability, path: Path| {
            validate_capability("https://commons.example", c, path).is_ok()
        };

        // Today: both paths on. `ready` answers for both, and the field is
        // absent because no server publishes it yet.
        assert!(accepted(shape(true, None), Path::Wallet));
        assert!(accepted(shape(true, None), Path::NearAiLogin));

        // The configuration #836 makes possible: login only. The wallet path
        // is refused and the login path is not, which is the whole point --
        // before the field existed this commons could not be expressed.
        assert!(!accepted(shape(false, Some(true)), Path::Wallet));
        assert!(accepted(shape(false, Some(true)), Path::NearAiLogin));

        // Wallet only, stated explicitly. An explicit `false` must win over
        // the fallback -- a commons saying the login path is off is not
        // overruled because the wallet path is on.
        assert!(accepted(shape(true, Some(false)), Path::Wallet));
        assert!(!accepted(shape(true, Some(false)), Path::NearAiLogin));

        // Neither offered.
        assert!(!accepted(shape(false, None), Path::Wallet));
        assert!(!accepted(shape(false, None), Path::NearAiLogin));
    }

    fn enrolled(tenant: &str, identity: Option<&str>) -> ContributorConfig {
        let mut value = serde_json::json!({
            "schema_version": "1", "issuer_url": "https://i", "ingest_url": "https://g",
            "audience": "a", "tenant_id": tenant, "instance_id": "", "user_subject": "s",
            "device_key_id": "d", "consent_scopes": []
        });
        if let Some(identity) = identity {
            value["account_identity"] = identity.into();
        }
        serde_json::from_value(value).expect("config")
    }

    /// An enrolled config asks its commons for the path it signs in by, not
    /// for the other one: the namespace when nothing is recorded.
    #[test]
    fn the_path_is_read_from_the_enrolled_tenant_namespace() {
        let wallet = format!("near-{}", "ab".repeat(32));
        let near_ai = format!("nearai-{}", "ab".repeat(32));
        assert_eq!(Path::for_config(&enrolled(&wallet, None)), Path::Wallet);
        assert_eq!(
            Path::for_config(&enrolled(&near_ai, None)),
            Path::NearAiLogin
        );
        // Anything that is not a well-formed account tenant is treated as the
        // wallet path, which is the pre-existing behaviour and the safe
        // default: it is the stricter readiness flag of the two -- whatever
        // a config records.
        assert_eq!(
            Path::for_config(&enrolled("tenant-whatever", Some("near_ai_login"))),
            Path::Wallet
        );
    }

    /// F10: a change needs the NEAR AI login path ready, and for a
    /// wallet-origin account the wallet path too.
    #[test]
    fn a_change_needs_its_sign_in_paths_ready() {
        let doc = |ready: bool, login: Option<bool>| -> Capability {
            serde_json::from_value(serde_json::json!({
                "ready": ready, "near_ai_login_ready": login, "witness": null,
                "issuer_url": null, "audience": null, "inference_receipt_endpoint": null,
            }))
            .unwrap()
        };
        assert!(change_ready_for(&doc(false, Some(true)), false));
        assert!(!change_ready_for(&doc(false, Some(true)), true));
        assert!(change_ready_for(&doc(true, Some(true)), true));
        assert!(!change_ready_for(&doc(true, Some(false)), false));
        assert!(change_ready_for(&doc(true, None), false));
    }

    /// F10 decision 4: a wallet-origin account that changed to a NEAR AI
    /// login keeps its `near-` tenant and signs in by the login path. The
    /// recorded kind decides, not the namespace.
    #[test]
    fn a_near_tenant_that_records_a_near_ai_login_takes_the_login_path() {
        let wallet = format!("near-{}", "ab".repeat(32));
        assert_eq!(
            Path::for_config(&enrolled(&wallet, Some("near_ai_login"))),
            Path::NearAiLogin
        );
        assert_eq!(
            Path::for_config(&enrolled(&wallet, Some("wallet"))),
            Path::Wallet
        );
    }

    #[test]
    fn a_published_receipt_endpoint_comes_back_from_the_capability() {
        let (_, _, _, receipt) = validate_capability(
            "https://commons.example",
            capability_publishing(
                "https://issuer.example",
                "https://witness.example",
                Some(crate::channel::NEAR_AI_INFERENCE_BASE),
            ),
            Path::Wallet,
        )
        .expect("a ready commons");
        assert_eq!(
            receipt.as_deref(),
            Some(crate::channel::NEAR_AI_INFERENCE_BASE)
        );
    }

    /// A commons that publishes none is not a commons that fails. The person
    /// still enrolls; they contribute unattested, which is what they did
    /// before any of this existed.
    #[test]
    fn a_commons_publishing_no_receipt_endpoint_still_enrolls_the_person() {
        let (_, _, _, receipt) = validate_capability(
            "https://commons.example",
            capability("https://issuer.example", "https://witness.example"),
            Path::Wallet,
        )
        .expect("a ready commons");
        assert!(receipt.is_none());
    }

    /// The endpoint is an address this daemon has to dial, so it faces the
    /// address rules the issuer and witness face. A capabilities response is
    /// not a licence to name anything.
    ///
    /// Dropped rather than fatal: enrollment survives, attestation does not.
    /// A commons naming a receipt service this client will not call should not
    /// cost the person their account.
    #[test]
    fn a_published_receipt_endpoint_that_is_not_a_dialable_address_is_dropped() {
        for endpoint in [
            "http://receipts.example/v1",
            "https://user:secret@receipts.example/v1",
            "https://receipts.example/v1?token=secret",
            "https://receipts.example/v1#fragment",
            "not a URL",
            "",
        ] {
            let (_, _, _, receipt) = validate_capability(
                "https://commons.example",
                capability_publishing(
                    "https://issuer.example",
                    "https://witness.example",
                    Some(endpoint),
                ),
                Path::Wallet,
            )
            .expect("enrollment survives a receipt endpoint this client will not call");
            assert!(receipt.is_none(), "{endpoint} was published");
        }
    }

    /// A real commons publishes its issuer and its witness on hosts that are
    /// not the ingest host. If those do not enter the list this step enforces,
    /// signup is refused against every such deployment -- which is the same
    /// failure this change exists to remove, moved one step later.
    #[test]
    fn a_commons_may_publish_its_issuer_and_witness_on_other_hosts() {
        let (issuer, audience, witness, _) = validate_capability(
            "https://commons.example",
            capability("https://issuer.example", "https://witness.example"),
            Path::Wallet,
        )
        .expect("hosts the chosen origin published must be reachable");
        assert_eq!(issuer, "https://issuer.example");
        assert_eq!(audience, "trace-commons-upload");
        assert_eq!(witness.url, "https://witness.example");
    }

    /// And the list is still a list. A published host that fails the address
    /// rules is refused as an address, not admitted because the origin named
    /// it.
    #[test]
    fn a_published_host_still_has_to_be_an_address_this_daemon_will_dial() {
        for issuer in [
            "http://issuer.example",
            "https://user@issuer.example",
            "https://issuer.example/?token=abc",
            "https://",
        ] {
            assert_eq!(
                validate_capability(
                    "https://commons.example",
                    capability(issuer, "https://witness.example"),
                    Path::Wallet,
                ),
                Err(SignupRefusal::AddressRefused),
                "{issuer}"
            );
        }
        // A witness address that breaks the same rules is caught earlier, by
        // the trust checks, and is reported as trust material this client will
        // not accept rather than as an address.
        for witness_url in ["http://witness.example", "https://witness.example?x=1"] {
            assert_eq!(
                validate_capability(
                    "https://commons.example",
                    capability("https://issuer.example", witness_url),
                    Path::Wallet,
                ),
                Err(SignupRefusal::Unsupported),
                "{witness_url}"
            );
        }
    }

    #[test]
    fn a_commons_that_is_not_offering_signup_is_unsupported_rather_than_refused() {
        let mut not_ready = capability("https://issuer.example", "https://witness.example");
        not_ready.ready = false;
        assert_eq!(
            validate_capability("https://commons.example", not_ready, Path::Wallet),
            Err(SignupRefusal::Unsupported)
        );
        let mut no_audience = capability("https://issuer.example", "https://witness.example");
        no_audience.audience = Some("   ".into());
        assert_eq!(
            validate_capability("https://commons.example", no_audience, Path::Wallet),
            Err(SignupRefusal::Unsupported)
        );
        let mut no_witness = capability("https://issuer.example", "https://witness.example");
        no_witness.witness = None;
        assert_eq!(
            validate_capability("https://commons.example", no_witness, Path::Wallet),
            Err(SignupRefusal::Unsupported)
        );
    }

    /// `client` refuses a permissive list outright rather than trusting
    /// `HostAllowlist::check`, which is a no-op on one. Every caller here
    /// passes an enforcing list, so this guard is what keeps a future one
    /// from quietly reaching anything at all.
    #[test]
    fn a_permissive_list_is_refused_rather_than_checked() {
        let permissive = HostAllowlist::permissive();
        assert!(
            permissive
                .check(&reqwest::Url::parse("https://evil.example").unwrap())
                .is_ok()
        );
        assert!(client("https://evil.example", &permissive).is_err());
        assert!(client("https://commons.example", &permissive).is_err());
    }

    #[test]
    fn the_three_refusal_classes_have_three_distinct_wire_values_and_sentences() {
        use crate::witness_copy::wallet_refusal_line;
        let classes = [
            SignupRefusal::AddressRefused,
            SignupRefusal::Unreachable,
            SignupRefusal::Unsupported,
        ];
        let wires: std::collections::BTreeSet<_> = classes.iter().map(|c| c.wire()).collect();
        assert_eq!(wires.len(), classes.len(), "the classes must not collide");
        let lines: std::collections::BTreeSet<_> = classes
            .iter()
            .map(|c| wallet_refusal_line(Some(c.wire())))
            .collect();
        assert_eq!(
            lines.len(),
            classes.len(),
            "each class must read differently to a person"
        );
        // A class this build does not know about must not be described.
        assert_eq!(
            wallet_refusal_line(Some("a_class_from_2027")),
            wallet_refusal_line(None)
        );
    }

    /// The receipt endpoint is read off the capability document under the name
    /// the server publishes it as, and a commons that omits it publishes none
    /// rather than failing to parse.
    ///
    /// The second case is also the compatibility check that matters in the
    /// other direction: the extra keys it carries are ones `Capability` does
    /// not name, and they are tolerated because the struct deliberately does
    /// not `deny_unknown_fields`.
    #[test]
    fn a_capability_document_carries_the_published_receipt_endpoint() {
        let published: Capability = serde_json::from_value(serde_json::json!({
            "ready": true,
            "witness": null,
            "issuer_url": "https://issuer.example",
            "audience": "upload",
            "inference_receipt_endpoint": "https://cloud-api.near.ai/v1"
        }))
        .expect("a capability document");
        assert_eq!(
            published.inference_receipt_endpoint.as_deref(),
            Some("https://cloud-api.near.ai/v1")
        );

        let silent: Capability = serde_json::from_value(serde_json::json!({
            "ready": true,
            "witness": null,
            "issuer_url": "https://issuer.example",
            "audience": "upload",
            "network": "mainnet",
            "funding_available": false
        }))
        .expect("a commons that publishes no receipt endpoint still parses");
        assert!(silent.inference_receipt_endpoint.is_none());
    }
    #[tokio::test]
    async fn callback_accepts_fragmented_http_headers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { receive_wallet(listener, "state").await });
        let result = serde_json::json!({"state":"state","account_id":"alice.near","wallet_public_key":"key","wallet_signature":"sig"});
        let value = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&result).unwrap());
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(b"GET /trace-commons/near-onboarding/")
            .await
            .unwrap();
        tokio::task::yield_now().await;
        stream
            .write_all(
                format!("callback?result={value} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(task.await.unwrap().unwrap().account_id, "alice.near");
    }
    #[test]
    fn persists_no_capture_consent_and_never_replaces_enrollment() {
        for receipt_endpoint in [None, Some("https://receipts.example/v1".to_string())] {
            let dir = tempfile::tempdir().unwrap();
            let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
            let identity = DeviceIdentity::load_or_generate(&store).unwrap();
            let options = Options {
                account_id: "alice.near".into(),
                ingest_url: "https://commons.example".into(),
                issuer_url: "https://issuer.example".into(),
                audience: "traces".into(),
            };
            let witness: WitnessSettings = serde_json::from_value(serde_json::json!({"url":"https://witness.example","signing_address":format!("0x{}","ab".repeat(20)),"expected_measurements":[format!("mrtd={}","ab".repeat(48))],"admission_evidence":true})).unwrap();
            let completed = || Completed {
                access_token: "tcn1_example".into(),
                token_type: "Bearer".into(),
                expires_in_secs: 3600,
                account_id: "example-account".into(),
                // Deliberately unrelated to anchor_hash below. The server's
                // tenant id is now drawn at random, so a fixture where the two
                // agreed would keep passing under the retired
                // `tenant_id == "near-" || anchor_hash[7..]` binding and prove
                // nothing about the check that replaced it.
                tenant_id: format!("near-{}", "3c".repeat(32)),
                device_key_id: identity.device_key_id.clone(),
                anchor_hash: format!("sha256:{}", "ab".repeat(32)),
            };
            // A directory at the session destination makes atomic session install
            // fail after config staging. Enrollment must remain absent and retryable.
            std::fs::create_dir(dir.path().join(ACCOUNT_SESSION_FILE)).unwrap();
            assert!(
                persist(
                    dir.path(),
                    &options,
                    &identity,
                    completed(),
                    None,
                    witness.clone(),
                    None
                )
                .is_err()
            );
            assert!(store.load_config().unwrap().is_none());
            assert!(!dir.path().join("near-signup-failed-session.json").exists());
            std::fs::remove_dir(dir.path().join(ACCOUNT_SESSION_FILE)).unwrap();
            persist(
                dir.path(),
                &options,
                &identity,
                completed(),
                None,
                witness.clone(),
                receipt_endpoint.clone(),
            )
            .unwrap();
            let before = std::fs::read(dir.path().join("contributor.json")).unwrap();
            let config = store.load_config().unwrap().unwrap();
            assert!(config.consent_scopes.is_empty());
            assert!(config.inference_receipt_check_attestation);
            assert!(config.witness.as_ref().unwrap().admission_evidence);
            assert_eq!(config.witness, Some(witness.clone()));
            // K11: the join says where the witness came from.
            assert_eq!(
                config.witness_origin_view(),
                Some(crate::config::WitnessOriginView::Recorded(
                    crate::config::WitnessOrigin::PublishedAtJoin
                ))
            );
            assert_eq!(
                config.inference_receipt_endpoint.as_deref(),
                receipt_endpoint.as_deref()
            );
            assert!(
                persist(
                    dir.path(),
                    &options,
                    &identity,
                    completed(),
                    None,
                    witness,
                    None
                )
                .is_err()
            );
            assert_eq!(
                std::fs::read(dir.path().join("contributor.json")).unwrap(),
                before
            );
        }
    }
    #[test]
    fn wallet_tenant_ids_are_accepted_on_shape_and_not_on_a_derivation() {
        assert!(crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "3c".repeat(32)
        )));
        assert!(crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "ab".repeat(32)
        )));
        // Upper-case hex, the wrong length, and the wrong namespace are all
        // rejected; the server emits lower-case hex in the `near-` namespace.
        assert!(!crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "AB".repeat(32)
        )));
        assert!(!crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "ab".repeat(31)
        )));
        assert!(!crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "ab".repeat(33)
        )));
        assert!(!crate::config::is_near_tenant_id(&format!(
            "tenant-{}",
            "ab".repeat(32)
        )));
        assert!(!crate::config::is_near_tenant_id("near-"));
        assert!(!crate::config::is_near_tenant_id(&format!(
            "near-{}",
            "gz".repeat(32)
        )));
    }

    #[test]
    fn callback_survives_originating_ipc_runtime_drop() {
        use std::io::Write;
        let origin = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (address, result) = origin.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let listener = listener.into_std().unwrap();
            let (send, result) = std::sync::mpsc::channel();
            signup_runtime().unwrap().spawn(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let _ = send.send(
                    receive_wallet(listener, "state")
                        .await
                        .map(|v| v.account_id),
                );
            });
            (address, result)
        });
        drop(origin);
        let value = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(&serde_json::json!({"state":"state","account_id":"alice.near","wallet_public_key":"key","wallet_signature":"sig"})).unwrap());
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream
            .write_all(
                format!("GET {LOOPBACK_PATH}?result={value} HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .as_bytes(),
            )
            .unwrap();
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
            "alice.near"
        );
    }
}

/// The v2 capabilities document as the NEAR AI login path reads it. Compiled
/// into both builds, like the validator: only a staging build enrolls
/// through it, and a production build must refuse the same documents for the
/// same reasons should it ever be pointed at one.
#[cfg(test)]
mod capability_v2_tests {
    use super::*;
    use serde_json::{Value, json};

    const ORIGIN: &str = "https://commons.example";

    fn document() -> Value {
        json!({
            "contract_version": "near-provision-capabilities-v2",
            "ready": false,
            "near_ai_login_ready": true,
            "network": null,
            "wallet_start_path": "/v1/account/near/provision/start/v2",
            "wallet_finish_path": "/v1/account/near/provision/finish/v2",
            "near_ai_start_path": "/v1/account/near-ai/provision/start/v2",
            "near_ai_finish_path": "/v1/account/near-ai/provision/finish/v2",
            "inference_connection_selection_required": true,
            "offers_available": false,
            "funding_available": false,
            "issuer_url": "https://issuer.example",
            "audience": "upload",
            "inference_receipt_endpoint": "https://receipts.example/v1",
        })
    }

    #[test]
    fn a_ready_document_yields_the_issuer_and_no_witness() {
        assert_eq!(
            validate_near_ai_capability_v2(ORIGIN, document()),
            Ok(LoginCapability {
                issuer_url: "https://issuer.example".into(),
                audience: "upload".into(),
                witness: None,
                receipt_endpoint: Some("https://receipts.example/v1".into()),
            })
        );
        // The receipt endpoint is optional, as on the v1 document.
        let mut without = document();
        without
            .as_object_mut()
            .unwrap()
            .remove("inference_receipt_endpoint");
        assert_eq!(
            validate_near_ai_capability_v2(ORIGIN, without)
                .unwrap()
                .receipt_endpoint,
            None
        );
    }

    /// Each field that makes the document usable is required, and a commons
    /// that has not said the login path is open has not opened it: there is no
    /// fallback to the wallet's `ready` on this contract.
    #[test]
    fn every_required_field_refuses_on_its_own() {
        let cases: Vec<(&str, Box<dyn Fn(&mut serde_json::Map<String, Value>)>)> = vec![
            (
                "contract version",
                Box::new(|d| {
                    d.insert(
                        "contract_version".into(),
                        json!("near-provision-capabilities-v3"),
                    );
                }),
            ),
            (
                "login closed",
                Box::new(|d| {
                    d.insert("near_ai_login_ready".into(), json!(false));
                }),
            ),
            (
                "login readiness absent, wallet ready",
                Box::new(|d| {
                    d.remove("near_ai_login_ready");
                    d.insert("ready".into(), json!(true));
                }),
            ),
            (
                "the old start route",
                Box::new(|d| {
                    d.insert(
                        "near_ai_start_path".into(),
                        json!("/v1/account/near-ai/provision/start"),
                    );
                }),
            ),
            (
                "the old finish route",
                Box::new(|d| {
                    d.insert(
                        "near_ai_finish_path".into(),
                        json!("/v1/account/near-ai/provision/finish"),
                    );
                }),
            ),
            (
                "no issuer",
                Box::new(|d| {
                    d.remove("issuer_url");
                }),
            ),
            (
                "no audience",
                Box::new(|d| {
                    d.remove("audience");
                }),
            ),
            (
                "blank audience",
                Box::new(|d| {
                    d.insert("audience".into(), json!("  "));
                }),
            ),
            (
                "overlong audience",
                Box::new(|d| {
                    d.insert("audience".into(), json!("a".repeat(257)));
                }),
            ),
        ];
        for (name, mutate) in cases {
            let mut document = document();
            mutate(document.as_object_mut().unwrap());
            assert_eq!(
                validate_near_ai_capability_v2(ORIGIN, document),
                Err(SignupRefusal::Unsupported),
                "{name}"
            );
        }
        assert_eq!(
            validate_near_ai_capability_v2(ORIGIN, json!("not an object")),
            Err(SignupRefusal::Unsupported)
        );
    }

    /// The issuer is dialled under the same rules as the v1 document's: https
    /// only, and on the list the origin derives.
    #[test]
    fn an_issuer_this_client_will_not_dial_refuses_the_address() {
        for issuer in [
            "http://issuer.example",
            "https://user@issuer.example",
            "https://issuer.example/?q=1",
        ] {
            let mut document = document();
            document["issuer_url"] = json!(issuer);
            assert_eq!(
                validate_near_ai_capability_v2(ORIGIN, document),
                Err(SignupRefusal::AddressRefused),
                "{issuer}"
            );
        }
    }

    /// A receipt endpoint that is not a dialable address is dropped rather
    /// than fatal, exactly as on the v1 document.
    #[test]
    fn an_undialable_receipt_endpoint_is_dropped() {
        let mut document = document();
        document["inference_receipt_endpoint"] = json!("not a url");
        assert_eq!(
            validate_near_ai_capability_v2(ORIGIN, document)
                .unwrap()
                .receipt_endpoint,
            None
        );
    }
}
