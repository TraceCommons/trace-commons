//! CLI command implementations: login, whoami, logout, mint-grant.
//!
//! These are thin orchestration layers over `config`, `identity`, and
//! `issuer_client`. They never print raw `user_subject` (only its hash) and
//! never echo issuer response bodies on error.

use std::io::IsTerminal;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::Utc;
use trace_commons_operator_client::format::print_table;
use trace_commons_protocol::onboarding::user_subject_hash;

use trace_commons_protocol::onboarding::{
    TRACE_ONBOARD_REQUEST_SCHEMA_VERSION, TraceOnboardClientInfo, TraceOnboardRequest,
};

use crate::config::{
    CONTRIBUTOR_CONFIG_SCHEMA_VERSION, ConfigStore, ContributorConfig, allowlist_for,
};
use crate::consent::{
    ConsentAnswers, prompt_consent_answers, scopes_from_answers, validate_scopes,
};
use crate::identity::{
    DeviceIdentity, EnrollmentGrant, build_enroll_request, mint_grant, pem_to_pkcs8_der,
};
use crate::issuer_client::IssuerClient;
use crate::picker;
use crate::source::{SessionRef, SessionTranscript, TraceSource, all_sources, cli_source_roots};
use crate::submit::{self, SubmitOptions, SubmitOutcome};
use trace_commons_protocol::trace_contribution::ConsentScope;

const UNENROLLED_PREVIEW_NOTICE: &str = "unenrolled preview: deterministic-only redaction; identity \
    fields are placeholders, external privacy filters are ignored to keep pre-enrollment data \
    offline, and nothing was submitted";

// These explicit placeholders exist only so an unenrolled preview can build
// the same local envelope shape without claiming a real contributor identity.
const PREVIEW_ISSUER_URL: &str = "https://unenrolled-preview.invalid";
const PREVIEW_INGEST_URL: &str = "https://unenrolled-preview.invalid";
const PREVIEW_AUDIENCE: &str = "unenrolled-preview-placeholder";
// Canonical tenant ids are `tenant-` plus a SHA-256 hex digest. Keeping the
// placeholder at that exact serialized width makes the envelope size boundary
// independent of whether enrollment has happened.
const PREVIEW_TENANT_ID: &str =
    "tenant-0000000000000000000000000000000000000000000000000000000000000000";
const PREVIEW_INSTANCE_ID: &str = "unenrolled-preview-placeholder";
const PREVIEW_USER_SUBJECT: &str = "unenrolled-preview-placeholder";
const PREVIEW_DEVICE_KEY_ID: &str = "unenrolled-preview-placeholder";

pub(crate) fn unenrolled_preview_config() -> ContributorConfig {
    ContributorConfig {
        schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
        issuer_url: PREVIEW_ISSUER_URL.to_string(),
        ingest_url: PREVIEW_INGEST_URL.to_string(),
        audience: PREVIEW_AUDIENCE.to_string(),
        tenant_id: PREVIEW_TENANT_ID.to_string(),
        instance_id: PREVIEW_INSTANCE_ID.to_string(),
        user_subject: PREVIEW_USER_SUBJECT.to_string(),
        device_key_id: PREVIEW_DEVICE_KEY_ID.to_string(),
        consent_scopes: vec!["debugging_evaluation".to_string()],
        allowed_hosts: None,
        display_handle: None,
        public_bio: None,
        public_since: None,
        // The unenrolled preview has no claim and therefore cannot be
        // witnessed -- see `witness_claim_unavailable`. `None` rather than
        // reading the environment, so an operator who exported the witness
        // variables does not get a preview that refuses for a reason they
        // did not ask for.
        witness: None,
        // And nothing to attest: the preview never reaches a witness, so a
        // receipt fetch would disclose an exchange to the provider for a
        // submission that is not going to happen.
        inference_receipt_endpoint: None,
        consent_scopes_chosen: Some(false),
        witness_origin: None,
        account_identity: None,
        inference_receipt_check_attestation: false,
    }
}

/// Signals that a command's JSON result has already been rendered to
/// stdout. The binary uses this to return a failing exit status without
/// appending a second JSON document.
///
/// `--json` exists for callers driving this CLI programmatically, and a
/// strict `json.load(stdout)` fails on trailing data, so a failing command
/// that has already printed its own document must not let the binary print
/// `trace_commons.cli_error.v1` after it. This message is never shown: the
/// binary recognizes the type before it formats anything.
#[derive(Debug, thiserror::Error)]
#[error("the run failed; its JSON document on stdout carries the error")]
pub struct RenderedJsonFailure;

/// The result of a non-interactive enrollment attempt.
///
/// The grant path can be run with no grant in hand yet, in which case it
/// only records this device's identity so an instance operator can vouch
/// for it; every other path produces a saved, usable config.
pub(crate) enum EnrollOutcome {
    Enrolled(Box<ContributorConfig>),
    AwaitingGrant { device_key_id: String },
}

/// Enroll this device with an instance-signed grant or an invite link, with
/// no interaction: `consent_scopes` must already be resolved, since nothing
/// here can prompt a terminal.
///
/// This is the single enrollment implementation shared by the interactive
/// `login` command and the daemon's `enroll` IPC method, so a socket caller
/// (a native application) and a terminal caller enroll identically rather
/// than through two hand-maintained copies of the same network calls.
///
/// When `allowed_hosts` is provided it takes precedence over the
/// `TRACE_COMMONS_ALLOWED_HOSTS` env fallback and is persisted into the
/// saved config so every later command enforces it.
pub(crate) async fn enroll_core(
    store: &ConfigStore,
    grant_b64: Option<&str>,
    invite: Option<&str>,
    allowed_hosts: Option<&str>,
    consent_scopes: Vec<String>,
    // Whether the person chose `consent_scopes` (the CLI's own consent
    // question, answered) rather than having them saved for them. Recorded
    // as `consent_scopes_chosen`; see `ContributorConfig`.
    consent_chosen: bool,
) -> Result<EnrollOutcome> {
    if grant_b64.is_some() && invite.is_some() {
        anyhow::bail!("--grant and --invite are alternative enrollment paths; pass only one");
    }

    let device = DeviceIdentity::load_or_generate_async(store)
        .await
        .context("loading device identity")?;

    if let Some(invite) = invite {
        let cfg = enroll_with_invite_core(
            store,
            invite,
            allowed_hosts,
            &device,
            consent_scopes,
            consent_chosen,
        )
        .await?;
        return Ok(EnrollOutcome::Enrolled(Box::new(cfg)));
    }

    let Some(grant_b64) = grant_b64 else {
        return Ok(EnrollOutcome::AwaitingGrant {
            device_key_id: device.device_key_id,
        });
    };

    // Refuse to overwrite an existing enrollment, exactly like the invite
    // path. `enroll` is now socket-reachable on a continuously-uploading
    // daemon, so without this check a single call could repoint a running
    // daemon's issuer/ingest/tenant out from under it. There is no
    // legitimate re-enrollment flow that needs this to silently overwrite;
    // `logout` first if re-enrolling is actually intended.
    if store
        .load_config()
        .context("loading contributor config")?
        .is_some()
    {
        anyhow::bail!(ALREADY_ENROLLED);
    }

    let grant = EnrollmentGrant::decode(grant_b64).context("decoding enrollment grant")?;
    let req = build_enroll_request(&grant, &device).context("building enroll request")?;

    // Pre-enrollment there is no saved config yet; the flag takes
    // precedence, else fall back to the env var.
    let allowlist = allowlist_for(allowed_hosts);
    let client = IssuerClient::new(allowlist).context("building issuer client")?;
    let response = client.enroll(&grant.issuer_url, &req).await?;

    let env_witness = crate::config::witness_settings_from_env();
    let cfg = ContributorConfig {
        schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
        issuer_url: grant.issuer_url.clone(),
        ingest_url: response.ingest_url,
        audience: response.audience,
        tenant_id: response.tenant_id,
        instance_id: grant.attestation.instance_id.clone(),
        user_subject: grant.attestation.user_subject.clone(),
        device_key_id: response.device_key_id,
        consent_scopes,
        allowed_hosts: allowed_hosts.map(str::to_string),
        display_handle: None,
        public_bio: None,
        public_since: None,
        // Enrollment never turns the witness on. It is opt-in, from config or
        // the environment, and a server-supplied enablement is exactly the
        // "no server-pushed enablement" rule this field exists under.
        witness: env_witness.clone(),
        // Same rule, same reason: the receipt endpoint is opt-in from the
        // environment or the config file, and never something enrollment
        // hands a contributor.
        inference_receipt_endpoint: crate::config::inference_receipt_endpoint_from_env(),
        consent_scopes_chosen: Some(consent_chosen),
        witness_origin: crate::config::environment_witness_origin(env_witness.as_ref()),
        account_identity: None,
        inference_receipt_check_attestation:
            crate::config::inference_receipt_check_attestation_from_env(),
    };
    store
        .save_config(&cfg)
        .context("saving contributor config")?;
    Ok(EnrollOutcome::Enrolled(Box::new(cfg)))
}

/// The refusal every enrollment route gives a device that already has a
/// config. Nothing is overwritten; `logout` first to re-enroll.
pub(crate) const ALREADY_ENROLLED: &str = concat!(
    crate::this_computer!(),
    " is already enrolled; run `logout` first if you intend to re-enroll"
);

/// Which enrollment route a `login` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoginRoute {
    /// `--grant`: an instance-signed enrollment grant.
    Grant,
    /// An invite link, from `--invite` or `TRACE_COMMONS_INVITE`.
    Invite(String),
    /// Neither: the NEAR AI browser sign-in, then enrollment.
    NearAi,
}

/// Pick the route: a grant wins, then an invite (the flag before the
/// environment), and with neither, the NEAR AI sign-in. The invite is
/// sourced through [`auto_enroll_invite`], as `submit` sources it.
pub(crate) fn login_route(
    grant_b64: Option<&str>,
    invite: Option<&str>,
    env_invite: Option<&str>,
) -> LoginRoute {
    if grant_b64.is_some() {
        return LoginRoute::Grant;
    }
    match auto_enroll_invite(invite, env_invite, false) {
        Some(invite) => LoginRoute::Invite(invite),
        None => LoginRoute::NearAi,
    }
}

/// Refuse `login --json` when it would take the NEAR AI route: a `--json`
/// caller parses stdout and has nobody at a browser, which is why
/// `submit --json` never starts a sign-in either.
pub(crate) fn refuse_json_sign_in(
    json: bool,
    grant_b64: Option<&str>,
    invite: Option<&str>,
    env_invite: Option<&str>,
) -> Result<()> {
    if json && login_route(grant_b64, invite, env_invite) == LoginRoute::NearAi {
        anyhow::bail!(crate::near_ai_login::JSON_REFUSED);
    }
    Ok(())
}

/// Print this device's key id, for an instance operator to mint a grant
/// against (`login --key-id`). Enrolls nothing.
pub fn key_id(store: &ConfigStore) -> Result<()> {
    print_key_id(store, &mut std::io::stdout())
}

pub(crate) fn print_key_id(store: &ConfigStore, out: &mut impl std::io::Write) -> Result<()> {
    let device = DeviceIdentity::load_or_generate(store).context("loading device identity")?;
    writeln!(out, "device_key_id: {}", device.device_key_id)?;
    writeln!(
        out,
        "give this to your instance to mint an enrollment grant, then re-run \
         `login --grant <grant>` -- or, if you were handed an invite link, run \
         `login --invite <url>`"
    )?;
    Ok(())
}

/// Enroll this device: with an instance-signed grant, with an invite link
/// (`--invite` or `TRACE_COMMONS_INVITE`), or -- with neither -- through
/// the NEAR AI browser sign-in.
///
/// `scopes` (a CSV of wire-name consent scopes) is validated before any
/// network call. When absent, an interactive terminal prompts for consent
/// choices; a non-interactive session, or one passing `default_consent`,
/// falls back to the `debugging_evaluation` floor only. The same answers
/// are recorded on every route.
pub async fn login(
    store: &ConfigStore,
    grant_b64: Option<&str>,
    invite: Option<&str>,
    allowed_hosts: Option<&str>,
    scopes: Option<&str>,
    default_consent: bool,
    no_browser: bool,
) -> Result<()> {
    let env_invite = std::env::var("TRACE_COMMONS_INVITE").ok();
    login_with(
        store,
        grant_b64,
        invite,
        env_invite.as_deref(),
        allowed_hosts,
        scopes,
        default_consent,
        &mut |store, consent| crate::near_ai_login::run(store, consent, no_browser),
    )
    .await
}

/// [`login`] with the environment's invite and the NEAR AI sign-in passed
/// in, so the routing is testable without a browser.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn login_with(
    store: &ConfigStore,
    grant_b64: Option<&str>,
    invite: Option<&str>,
    env_invite: Option<&str>,
    allowed_hosts: Option<&str>,
    scopes: Option<&str>,
    default_consent: bool,
    near_ai: &mut dyn FnMut(&ConfigStore, &crate::near_ai_login::Consent) -> Result<()>,
) -> Result<()> {
    let invite = match login_route(grant_b64, invite, env_invite) {
        LoginRoute::NearAi => {
            // The daemon derives the sign-in's host list from
            // TRACE_COMMONS_ALLOWED_HOSTS; a flag it cannot see would be
            // silently ignored.
            if allowed_hosts.is_some() {
                anyhow::bail!(crate::near_ai_login::ALLOWED_HOSTS_REFUSED);
            }
            // Before the consent questions and before the browser: an
            // enrolled device has nothing to sign in for.
            if store
                .load_config()
                .context("loading contributor config")?
                .is_some()
            {
                anyhow::bail!(ALREADY_ENROLLED);
            }
            let (scopes, chosen) = resolve_consent_scopes(scopes, default_consent)?;
            return near_ai(store, &crate::near_ai_login::Consent { scopes, chosen });
        }
        LoginRoute::Invite(invite) => Some(invite),
        LoginRoute::Grant => invite.map(str::to_string),
    };
    let (consent_scopes, consent_chosen) = resolve_consent_scopes(scopes, default_consent)?;
    let used_invite = invite.is_some();
    match enroll_core(
        store,
        grant_b64,
        invite.as_deref(),
        allowed_hosts,
        consent_scopes,
        consent_chosen,
    )
    .await?
    {
        // Not reached from `login`, which routes a bare call to NEAR AI;
        // kept for completeness of the shared enrollment outcome.
        EnrollOutcome::AwaitingGrant { .. } => print_key_id(store, &mut std::io::stdout())?,
        EnrollOutcome::Enrolled(cfg) if used_invite => {
            println!("enrolled: tenant_id={}", cfg.tenant_id);
            println!("this invite use is now spent");
            println!(
                "run `trace-commons-contributor whoami` to confirm, then \
                 `trace-commons-contributor submit --dry-run` before contributing anything"
            );
        }
        EnrollOutcome::Enrolled(cfg) => {
            println!("enrolled: tenant_id={}", cfg.tenant_id);
            println!(
                "Traces you submit carry the {} consent scope(s); secrets are removed locally \
                 (including tool payloads), and the server re-applies the same deterministic \
                 redaction on receipt. The optional NEAR AI PII pass (--pii-filter near-ai) covers \
                 message text only.",
                cfg.consent_scopes.join(", ")
            );
        }
    }
    Ok(())
}

/// Where this login's consent answers come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConsentSource<'a> {
    /// An explicit `--scopes` CSV, still to be validated.
    Explicit(&'a str),
    /// The default answer (no) to every optional scope.
    DefaultAnswers,
    /// The interactive consent menu.
    Prompt,
}

impl ConsentSource<'_> {
    /// Whether the scopes this source yields are the person's choice: an
    /// explicit `--scopes`, or answers to the menu. Default answers are taken
    /// for them, so they are not, and the enrollment records no choice
    /// (`ContributorConfig::consent_scopes_chosen`).
    fn is_a_choice(&self) -> bool {
        matches!(self, ConsentSource::Explicit(_) | ConsentSource::Prompt)
    }
}

/// Decide where consent answers come from, given the flags and whether
/// stdin is a terminal. Split out from [`resolve_consent_scopes`] so the
/// precedence is testable without a real terminal.
///
/// `--scopes` wins over everything; `--default` then suppresses the prompt
/// even on a terminal, which is the case TTY detection alone cannot cover:
/// an agent driving this CLI through a pty looks interactive.
fn consent_source(
    scopes: Option<&str>,
    default_consent: bool,
    is_terminal: bool,
) -> ConsentSource<'_> {
    match (scopes, default_consent, is_terminal) {
        (Some(csv), _, _) => ConsentSource::Explicit(csv),
        (None, true, _) => ConsentSource::DefaultAnswers,
        (None, false, true) => ConsentSource::Prompt,
        (None, false, false) => ConsentSource::DefaultAnswers,
    }
}

/// Resolve the consent scopes to request for this login: an explicit
/// `--scopes` CSV wins (validated immediately, before any network call);
/// `--default` takes the default (no) answer for every optional scope; a
/// TTY prompts interactively; a non-interactive session with neither flag
/// falls back to the `debugging_evaluation` floor only.
///
/// The default answers are deliberately the most restrictive ones: nothing
/// beyond the always-on floor is granted unless someone said so.
///
/// Also answers whether the scopes are the person's choice
/// ([`ConsentSource::is_a_choice`]).
pub(crate) fn resolve_consent_scopes(
    scopes: Option<&str>,
    default_consent: bool,
) -> Result<(Vec<String>, bool)> {
    use std::io::IsTerminal;
    let source = consent_source(scopes, default_consent, std::io::stdin().is_terminal());
    let resolved = match source {
        ConsentSource::Explicit(csv) => {
            let names: Vec<String> = csv.split(',').map(|s| s.trim().to_string()).collect();
            validate_scopes(&names).context("invalid --scopes value")?
        }
        ConsentSource::DefaultAnswers => scopes_from_answers(ConsentAnswers::default()),
        ConsentSource::Prompt => {
            let mut stdin = std::io::stdin().lock();
            let mut stdout = std::io::stdout();
            let answers = prompt_consent_answers(&mut stdin, &mut stdout)
                .context("reading interactive consent answers")?;
            scopes_from_answers(answers)
        }
    };
    Ok((resolved, source.is_a_choice()))
}

/// Print local identity: never the raw `user_subject`, only its hash.
pub fn whoami(store: &ConfigStore, json: bool) -> Result<()> {
    let cfg = store
        .load_config()
        .context("loading contributor config")?
        .context("not logged in; run `login` first")?;
    let device = DeviceIdentity::load_or_generate(store).context("loading device identity")?;

    if json {
        // The raw user_subject is never emitted, in either mode: it is
        // contributor identity, and this output is exactly what an
        // automating caller will log.
        let out = serde_json::json!({
            "schema_version": "trace_commons.whoami.v1",
            "instance_id": cfg.instance_id,
            "tenant_id": cfg.tenant_id,
            "device_key_id": device.device_key_id,
            "user_subject_hash": user_subject_hash(&cfg.user_subject),
            "config_dir": store.dir().display().to_string(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }

    println!("instance_id: {}", cfg.instance_id);
    println!("tenant_id: {}", cfg.tenant_id);
    println!("device_key_id: {}", device.device_key_id);
    println!(
        "user_subject_hash: {}",
        user_subject_hash(&cfg.user_subject)
    );
    println!("config_dir: {}", store.dir().display());
    Ok(())
}

/// Sign in to the contributor's ACCOUNT, as distinct from enrolling this
/// device (`login`).
///
/// The device key can upload; it deliberately cannot withdraw traces or read
/// account history, because a stolen device key must not be worth the ability
/// to delete someone's contribution record. So withdrawal needs the account,
/// and the account is proven the only way it can be: the human completes the
/// ordinary browser login flow, and the browser hands this machine a
/// short-lived token on a loopback redirect.
///
/// The printed URL is the headless path. It carries a single-use code, so it
/// is treated as a secret: it is printed for the person at the keyboard and
/// never logged.
pub async fn account_login(store: &ConfigStore, no_browser: bool, json: bool) -> Result<()> {
    let cfg = store
        .load_config()?
        .context("not enrolled: run `login` first")?;
    let outcome = crate::account_auth::sign_in(store, &cfg, !no_browser, |url| {
        if json {
            // Machine-readable callers still need the URL: in --json mode the
            // whole point is that a wrapper drives the browser itself.
            println!(
                "{}",
                serde_json::json!({
                    "schema_version": "trace_commons.account_login_url.v1",
                    "url": url,
                })
            );
        } else {
            println!("Open this in your browser to finish signing in:\n\n  {url}\n");
            println!("Waiting for the browser...");
        }
    })
    .await?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": "trace_commons.account_login.v1",
                "account_id": outcome.account_id,
                "expires_at": outcome.expires_at,
            }))?
        );
    } else {
        println!("signed in; session expires {}", outcome.expires_at);
    }
    Ok(())
}

/// Report whether a live account session is stored, and when it expires,
/// WITHOUT printing it; then, when enrolled, fetch contribution readiness.
///
/// The local half never depends on the network. If the fetch fails -- ingest
/// unreachable, a refusal, the session changing mid-call -- the report keeps
/// `signed_in` and `expires_at`, sets `contribution_status` to null, and names
/// the failure in `contribution_status_error` by label only.
pub(crate) async fn account_status_value(store: &ConfigStore) -> Result<serde_json::Value> {
    let loaded =
        crate::daemon::run_blocking(|| crate::account_auth::try_load_session_with_snapshot(store))?;
    let Some(loaded) = loaded else {
        return Ok(
            serde_json::json!({"schema_version":"trace_commons.account_status.v1", "signed_in":false, "expires_at":null, "contribution_status":null, "contribution_status_error":null}),
        );
    };
    let (status, error) = match store.load_config()? {
        Some(cfg) => match contribution_status_for(store, &cfg, &loaded.snapshot).await {
            Ok(status) => (Some(status), None),
            Err(error) => (None, Some(contribution_status_error_label(&error))),
        },
        None => (None, None),
    };
    Ok(
        serde_json::json!({"schema_version":"trace_commons.account_status.v1", "signed_in":true, "expires_at":loaded.session.expires_at, "contribution_status":status, "contribution_status_error":error}),
    )
}

async fn contribution_status_for(
    store: &ConfigStore,
    cfg: &crate::config::ContributorConfig,
    snapshot: &crate::daemon::commons_credentials::Snapshot,
) -> Result<crate::account_contribution::ContributionStatus> {
    let scope = crate::daemon::commons_credentials::scope_for_snapshot(snapshot)?;
    let operation = crate::account_contribution::Operation::open(store, cfg).await?;
    if operation.scope != scope {
        anyhow::bail!("account-session-changed");
    }
    operation.status().await
}

/// A fixed label, never the error's own text: that can carry a URL or a
/// transport message.
fn contribution_status_error_label(error: &anyhow::Error) -> &'static str {
    match error.to_string().as_str() {
        "account-session-changed" => "account-session-changed",
        "account-sign-in-required" => "account-sign-in-required",
        "account-contribution-refused" => "account-contribution-refused",
        _ => "account-contribution-unavailable",
    }
}
pub async fn account_status(store: &ConfigStore, json: bool) -> Result<()> {
    let value = account_status_value(store).await?;
    print_account_status(value, json)
}
fn print_account_status(value: serde_json::Value, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else if let Ok(status) = serde_json::from_value::<
        crate::account_contribution::ContributionStatus,
    >(value["contribution_status"].clone())
    {
        println!("{}", status.line());
    } else if value["signed_in"] == true {
        println!("signed in; session expires {}", value["expires_at"]);
    } else {
        println!("not signed in; run `account login`");
    }
    Ok(())
}

/// Revoke the account session server-side and forget it locally. Leaves the
/// device enrollment alone -- that is what `logout` is for.
///
/// The NEAR AI sign-in goes too, and its key is revoked at NEAR AI, best
/// effort (owner decision 2026-11-02: Private AI does not outlive the
/// account). When a daemon holds this state directory the daemon signs out,
/// so its in-memory copy and running proxy let go of the key with the file;
/// clearing the file under it would leave the daemon using a key it no
/// longer has on disk.
pub async fn account_logout(store: &ConfigStore) -> Result<()> {
    let cfg = store
        .load_config()?
        .context("not enrolled: run `login` first")?;
    let owned = store.clone();
    let answered = tokio::task::spawn_blocking(move || {
        crate::daemon::client::try_call(&owned, "account_sign_out", &serde_json::json!({}))
    })
    .await
    .context("reaching the daemon")??;
    let api = crate::daemon::nearai_credential::disconnect::api(store);
    let outcome = match answered {
        Some(response) => match daemon_sign_out_outcome(response) {
            DaemonSignOut::Answered(outcome) => outcome,
            // A developer dry-run daemon refuses `account_sign_out` (it
            // reaches ingest and NEAR AI, which a dry run never does) and still
            // holds the state directory, with the NEAR AI key in memory.
            // Clearing the files under it is what this command avoids, so it
            // stops here and says how to go on.
            DaemonSignOut::DryRun => AccountLogoutOutcome {
                near_ai_revoked: None,
                result: Err(anyhow::anyhow!(
                    "the running daemon is a developer dry run, which does not sign out: \
                     stop it and run `account logout` again"
                )),
            },
        },
        None => account_logout_local(store, &cfg, api.as_ref()).await,
    };
    if outcome.near_ai_revoked == Some(false) {
        println!(
            "{}",
            crate::private_inference_copy::CREDENTIAL_FORGET_NOT_REVOKED
        );
    }
    outcome.result?;
    println!("signed out of your account");
    Ok(())
}

/// What `account logout` did: whether the NEAR AI key was revoked (`None`
/// when none was stored), and the error to fail with, if any. The two are
/// apart so a failed revoke is said even when the command fails for another
/// reason.
#[derive(Debug)]
pub(crate) struct AccountLogoutOutcome {
    pub near_ai_revoked: Option<bool>,
    pub result: Result<()>,
}

pub(crate) enum DaemonSignOut {
    Answered(AccountLogoutOutcome),
    DryRun,
}

/// Read a daemon's `account_sign_out` answer the way `account logout`
/// reports it. It fails, as the local path does, when the server did not
/// accept the account session's revoke or the NEAR AI sign-in could not be
/// cleared. An answer with no `near_ai_revoked` is from a daemon that
/// predates clearing the NEAR AI sign-in on sign-out, so that sign-in is
/// still there: said, never read as cleared.
pub(crate) fn daemon_sign_out_outcome(response: Response) -> DaemonSignOut {
    let fail = |message: String| AccountLogoutOutcome {
        near_ai_revoked: None,
        result: Err(anyhow::anyhow!(message)),
    };
    if let Some(error) = response.error {
        if error.message == crate::daemon::ipc::ERR_DEV_DRY_RUN {
            return DaemonSignOut::DryRun;
        }
        return DaemonSignOut::Answered(fail(error.message));
    }
    let result = response.result.unwrap_or_default();
    let Some(revoked) = result.get("near_ai_revoked") else {
        return DaemonSignOut::Answered(fail(
            "signed out of the account, but the running daemon is too old to \
             clear the NEAR AI sign-in: restart it and run `account logout` again"
                .to_string(),
        ));
    };
    let near_ai_revoked = revoked.as_bool();
    let result = if result.get("near_ai_cleared") == Some(&serde_json::Value::Bool(false)) {
        Err(anyhow::anyhow!(
            "signed out of the account, but the NEAR AI sign-in could not be \
             cleared: run `account logout` again"
        ))
    } else if result.get("server_revoked") == Some(&serde_json::Value::Bool(false)) {
        Err(anyhow::anyhow!("revoking the account session"))
    } else {
        Ok(())
    };
    DaemonSignOut::Answered(AccountLogoutOutcome {
        near_ai_revoked,
        result,
    })
}

/// `account logout` with no daemon running: the account session is revoked
/// at the server while the NEAR AI half is cleared through its cleanup
/// journal and revoked with the session just cleared. The NEAR AI half goes
/// even when the account sign-out could not reach the server.
pub(crate) async fn account_logout_local(
    store: &ConfigStore,
    cfg: &crate::config::ContributorConfig,
    near_ai: Option<&crate::daemon::nearai_credential::api::CloudApi>,
) -> AccountLogoutOutcome {
    let owned = store.clone();
    let near_ai_half = async {
        let cleared = tokio::task::spawn_blocking(move || {
            crate::daemon::nearai_credential::disconnect::clear_store(&owned)
        })
        .await
        .context("reaching the credential store")??;
        let revoked = match cleared.revocation {
            Some(revocation) => revocation.run(near_ai).await,
            None => None,
        };
        Ok::<_, anyhow::Error>((revoked, cleared.cleaned))
    };
    let (signed_out, near_ai_half) =
        tokio::join!(crate::account_auth::sign_out(store, cfg), near_ai_half);
    match near_ai_half {
        Ok((near_ai_revoked, cleaned)) => AccountLogoutOutcome {
            near_ai_revoked,
            result: signed_out.and(cleaned),
        },
        Err(error) => AccountLogoutOutcome {
            near_ai_revoked: None,
            result: signed_out.and(Err(error)),
        },
    }
}

/// What `logout` is about to delete, for the confirmation. Counts only:
/// nothing here names a path, a submission or a key.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LogoutInventory {
    pub pending: Option<usize>,
    pub approved_not_uploaded: Option<usize>,
    pub approved_envelopes: Option<usize>,
    pub receipts: usize,
    pub history_rows: usize,
    pub device_key: bool,
    pub account_session: bool,
}

/// Count what the wipe will remove. A file that cannot be read counts as
/// empty: this is a summary for a prompt, and refusing to log out because
/// a receipts file is corrupt would be the wrong failure.
pub(crate) fn logout_inventory(store: &ConfigStore) -> LogoutInventory {
    // Unlike normal recovery loading, a deletion summary must not silently
    // skip corrupt rows and call the remaining count complete.
    let queue = store
        .read_daemon_file(crate::config::DAEMON_QUEUE_FILE)
        .ok()
        .and_then(|body| {
            let Some(body) = body else {
                return Some(Vec::new());
            };
            let text = std::str::from_utf8(&body).ok()?;
            text.lines()
                .filter(|line| !line.trim().is_empty())
                .map(serde_json::from_str::<crate::daemon::queue::QueueEntry>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .ok()
        });
    let approved_envelopes = std::fs::read_dir(store.dir()).ok().and_then(|entries| {
        let entries = entries.collect::<std::io::Result<Vec<_>>>().ok()?;
        Some(
            entries
                .iter()
                .filter(|entry| {
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    name.starts_with(crate::config::DAEMON_APPROVED_ENVELOPE_PREFIX)
                        || name.starts_with(&format!(
                            ".{}",
                            crate::config::DAEMON_APPROVED_ENVELOPE_PREFIX
                        ))
                })
                .count(),
        )
    });
    LogoutInventory {
        pending: queue.as_ref().map(|q| {
            q.iter()
                .filter(|e| e.state == crate::daemon::queue::QueueState::Pending)
                .count()
        }),
        approved_not_uploaded: queue.as_ref().map(|q| {
            q.iter()
                .filter(|e| {
                    matches!(
                        e.state,
                        crate::daemon::queue::QueueState::Approved
                            | crate::daemon::queue::QueueState::Uploading
                    )
                })
                .count()
        }),
        approved_envelopes,
        receipts: store.load_receipts().map(|r| r.len()).unwrap_or(0),
        history_rows: crate::daemon::history::HistoryCache::load(store)
            .map(|h| h.len())
            .unwrap_or(0),
        device_key: store.device_key_path().exists(),
        account_session: store
            .daemon_path(crate::config::ACCOUNT_SESSION_FILE)
            .exists(),
    }
}

/// The summary a contributor confirms before `logout` wipes anything.
pub(crate) fn logout_summary_lines(inv: &LogoutInventory) -> Vec<String> {
    let device_key = if inv.device_key {
        concat!(
            "deleted; ",
            crate::this_computer!(),
            "'s enrollment cannot be recovered afterwards"
        )
    } else {
        "none stored"
    };
    let account = if inv.account_session {
        "the signed-in account session is deleted too"
    } else {
        "no account session is stored"
    };
    let count = |value: Option<usize>| {
        value
            .map(|n| n.to_string())
            .unwrap_or_else(|| "unknown (unreadable state)".to_string())
    };
    vec![
        concat!(concat!("about to log out and delete ", crate::this_computer!(), "'s local "), crate::app_name!(), " state:").to_string(),
        format!(
            concat!("  receipts   : {} receipt(s), the local record of what ", crate::this_computer!(), " submitted"),
            inv.receipts
        ),
        format!(
            "  history    : {} history row(s), plus the local audit log",
            inv.history_rows
        ),
        format!("  pending    : {} queued session(s) discarded", count(inv.pending)),
        format!("  approved   : {} approved but not confirmed uploaded session(s) discarded", count(inv.approved_not_uploaded)),
        format!("  envelopes  : {} stored approved envelope file(s), including temporary files, deleted", count(inv.approved_envelopes)),
        "  settings   : watched folders, project choices and auto-upload opt-ins deleted".to_string(),
        "queued sessions can be rediscovered only if their source session files still exist; approval must be given again.".to_string(),
        "counts are a snapshot; any additional local queue state present when logout stops the daemon is also discarded.".to_string(),
        format!("  device key : {device_key}"),
        format!("  account    : {account}"),
        "submitted traces stay on the server. `daemon withdraw` is what removes them, \
         and it needs the account session logout deletes: withdraw first if you mean to."
            .to_string(),
    ]
}

/// Delete all local contributor state (config, device key, receipts,
/// history, audit log). Requires a terminal confirmation or explicit `yes`.
///
/// The NEAR AI sign-in goes too, and its inference key is revoked at NEAR AI,
/// best effort (owner decision 2026-11-02: Private AI does not outlive the
/// account). See `daemon::nearai_credential::disconnect`.
pub async fn logout(store: &ConfigStore, yes: bool) -> Result<()> {
    if !yes && !std::io::stdin().is_terminal() {
        anyhow::bail!("logout requires confirmation; use --yes in non-interactive mode");
    }
    let api = crate::daemon::nearai_credential::disconnect::api(store);
    logout_with(
        store,
        yes,
        &mut std::io::stdin(),
        &mut std::io::stdout(),
        api.as_ref(),
    )
    .await
}

/// `logout` over explicit streams and an explicit NEAR AI client, so the
/// confirmation and the revoke are testable.
pub(crate) async fn logout_with(
    store: &ConfigStore,
    yes: bool,
    reader: &mut impl std::io::Read,
    writer: &mut impl std::io::Write,
    near_ai: Option<&crate::daemon::nearai_credential::api::CloudApi>,
) -> Result<()> {
    if !yes {
        for line in logout_summary_lines(&logout_inventory(store)) {
            writeln!(writer, "{line}").context("writing logout summary")?;
        }
        if !read_yes_no("log out and delete this? [y/N] ", reader, writer)? {
            writeln!(writer, "logout cancelled; nothing removed")
                .context("writing logout outcome")?;
            anyhow::bail!("logout cancelled; nothing removed");
        }
    }
    // Stop a running daemon first. It holds a minted claim that stays valid
    // for minutes, so wiping the state out from under it would leave it
    // uploading against an enrollment the contributor has just revoked, into
    // a receipts file that no longer exists.
    match stop_running_daemon(store) {
        Ok(DaemonStopOutcome::NotRunning) => {}
        Ok(DaemonStopOutcome::Stopped) => println!("stopped the background daemon"),
        Ok(DaemonStopOutcome::AcknowledgedButStillHoldingTheLock) => {
            // Not a failure, and not worth an alarming warning. An
            // FFI-hosted daemon releases `daemon.lock` only in
            // `tc_handle_free` / `tc_daemon_stop`, never on the socket's
            // `"shutdown"` -- so the supervise loop really has stopped, the
            // lock is simply still held by the hosting application. Logout
            // against an embedded daemon therefore *always* waited out the
            // full deadline and then printed a warning about a stop that
            // had in fact happened.
            println!(
                "the background daemon stopped its upload loop; the application \
                 hosting it still holds the state directory and will release it \
                 when it exits."
            );
        }
        Err(_e) => {
            // Never block a logout on this: the wipe below removes the device
            // key, and the daemon refuses to upload without one. A fixed
            // label, not the error text, which can carry a state-directory
            // path.
            tracing::warn!("could not signal the daemon");
            // Say what is actually true: the credentials are gone either way,
            // and the daemon refuses to upload without them.
            println!(
                "warning: the background daemon did not confirm it stopped. Local \
                 credentials have been removed regardless, so it cannot upload \
                 anything; it will exit on its next pass."
            );
        }
    }
    // The NEAR AI half first, through its cleanup journal, so the keychain
    // bundle is never orphaned by the wipe below. Then the revoke, with the
    // session just cleared; it never stops the logout.
    // Blocking (an OS read and deletes), so on a blocking worker.
    let owned = store.clone();
    let cleared = tokio::task::spawn_blocking(move || {
        crate::daemon::nearai_credential::disconnect::clear_store(&owned)
    })
    .await
    .context("reaching the credential store")??;
    if let Some(revocation) = cleared.revocation {
        if revocation.run(near_ai).await == Some(false) {
            writeln!(
                writer,
                "{}",
                crate::private_inference_copy::CREDENTIAL_FORGET_NOT_REVOKED
            )
            .context("writing logout outcome")?;
        }
    }
    cleared.cleaned?;
    store.wipe().context("wiping contributor state")?;
    let _ = store.remove_daemon_file(crate::config::DAEMON_SOCK_FILE);
    let _ = store.remove_daemon_file(crate::config::DAEMON_LOCK_FILE);
    writeln!(writer, "logged out; local state removed").context("writing logout outcome")?;
    Ok(())
}

/// What actually happened when logout asked a running daemon to stop.
///
/// The distinction that matters is the last variant. A daemon embedded in a
/// native application via the C ABI releases `daemon.lock` only in
/// `tc_handle_free` / `tc_daemon_stop` -- never in response to the socket's
/// `"shutdown"`, which stops the supervise loop and nothing else. Treating
/// a still-held lock as "did not confirm it stopped" made logout against an
/// FFI-hosted daemon wait out the full deadline every single time and then
/// print an alarming warning about a stop that had in fact happened.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DaemonStopOutcome {
    /// No socket, or a stale one from a crashed daemon.
    NotRunning,
    /// It acknowledged and released its lock: fully gone.
    Stopped,
    /// It acknowledged the stop -- so its upload loop has stopped -- but
    /// the lock is still held, which is what an embedded daemon looks like.
    AcknowledgedButStillHoldingTheLock,
}

/// Ask a running daemon to stop, and wait briefly for it to let go of its
/// lock. Reports which of the three things above happened.
fn stop_running_daemon(store: &ConfigStore) -> Result<DaemonStopOutcome> {
    use std::io::{BufRead, BufReader, Write};

    // Both transports are reached the same way the one-shot client reaches
    // them, so this cannot drift from `daemon::client` when one of them
    // changes.
    let mut stream = match crate::daemon::client::connect_for_shutdown(store) {
        Some(s) => s,
        // Nothing listening, or a stale endpoint from a crashed daemon.
        None => return Ok(DaemonStopOutcome::NotRunning),
    };
    stream
        .write_all(b"{\"id\":0,\"method\":\"shutdown\"}\n")
        .context("sending shutdown")?;
    stream.flush().ok();
    let mut reply = String::new();
    BufReader::new(&stream).read_line(&mut reply).ok();
    let acknowledged = serde_json::from_str::<crate::daemon::ipc::Response>(reply.trim())
        .map(|r| r.error.is_none())
        .unwrap_or(false);

    // Wait for the lock to be released, which is the daemon actually gone
    // rather than merely acknowledging.
    let lock_path = store.daemon_path(crate::config::DAEMON_LOCK_FILE);
    // Generous, because a standalone daemon finishes the pass it is in
    // before it stops, and a large session store makes that pass take a few
    // seconds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while std::time::Instant::now() < deadline {
        if !lock_path.exists() {
            return Ok(DaemonStopOutcome::Stopped);
        }
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&lock_path) {
            if f.try_lock().is_ok() {
                // Probing takes the lock. Release it rather than closing over
                // it: `flock` belongs to the open file description, and a
                // child forked from another thread between `fork` and `exec`
                // carries a copy of this descriptor, so a close alone can
                // leave the lock held against the next daemon start.
                let _ = f.unlock();
                return Ok(DaemonStopOutcome::Stopped);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if acknowledged {
        return Ok(DaemonStopOutcome::AcknowledgedButStillHoldingTheLock);
    }
    anyhow::bail!("daemon did not exit within 15s")
}

/// Operator/dogfood tool: mint an enrollment grant with an instance private
/// key and print it (base64) to stdout.
// Arity is fixed by the plan's interface contract for this function.
#[allow(clippy::too_many_arguments)]
pub fn mint_grant_cmd(
    store: &ConfigStore,
    instance_key_pem_path: &Path,
    instance_id: &str,
    user_subject: &str,
    audience: &str,
    issuer_url: &str,
    device_key_id: Option<&str>,
    ttl_seconds: i64,
) -> Result<()> {
    let pem = std::fs::read_to_string(instance_key_pem_path)
        .with_context(|| format!("reading {}", instance_key_pem_path.display()))?;
    let der = pem_to_pkcs8_der(&pem).context("parsing instance key PEM")?;

    let device_key_id = match device_key_id {
        Some(id) => id.to_string(),
        None => {
            DeviceIdentity::load_or_generate(store)
                .context("loading device identity")?
                .device_key_id
        }
    };

    let grant = mint_grant(
        &der,
        issuer_url,
        instance_id,
        user_subject,
        audience,
        &device_key_id,
        ttl_seconds,
        chrono::Utc::now(),
    )
    .context("minting enrollment grant")?;

    println!("{}", grant.encode());
    Ok(())
}

/// Pure predicate for the `--project` filter. Prefers the session's true
/// decoded working directory (`cwd`) for a hyphen-safe, component-wise
/// path-prefix match; falls back to the legacy basename-or-path heuristic
/// only when the true cwd is unavailable.
fn cwd_matches_project(
    cwd: Option<&str>,
    legacy_project: Option<&str>,
    path: &Path,
    project: &Path,
) -> bool {
    if let Some(cwd) = cwd {
        return Path::new(cwd).starts_with(project);
    }
    let basename = project
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    legacy_project == Some(basename) || path.starts_with(project)
}

/// True when a ref's `--project` eligibility cannot be decided from the
/// cheap `SessionRef` alone: no cwd, and no legacy basename either. This is
/// a property of the ref, not of which source produced it -- an adapter
/// whose true working directory lives inside the session content itself,
/// rather than being cheaply knowable at discovery, always looks like
/// this, but the check itself must stay keyed on the missing fields
/// rather than the source name so it cannot silently drift out of sync
/// with a new adapter that has the same limitation.
fn project_filter_undecided(r: &SessionRef) -> bool {
    r.cwd.is_none() && r.project.is_none()
}

/// Resolve every ref `discover_filtered` could not decide against
/// `project` (see `project_filter_undecided`) by loading it and checking
/// the loaded transcript's real `cwd`. A ref already decided (it has a cwd
/// or a legacy project basename) is passed through unchanged; a ref this
/// function cannot even load is dropped rather than guessed into the
/// result.
fn resolve_undecided_project_refs(
    refs: Vec<SessionRef>,
    project: &Path,
    trajectory: Option<&Path>,
) -> Vec<SessionRef> {
    refs.into_iter()
        .filter(|r| {
            if !project_filter_undecided(r) {
                return true;
            }
            let Some(source) = source_for(r.source, trajectory) else {
                return false;
            };
            let Ok(transcript) = source.load(r) else {
                return false;
            };
            // Canonicalize the same way the cheap pass above does, so a
            // symlinked path compares equal on both sides here too.
            let cwd = transcript.cwd.as_deref().map(|c| {
                std::fs::canonicalize(c)
                    .map(|abs| abs.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| c.to_string())
            });
            cwd_matches_project(
                cwd.as_deref(),
                transcript.project.as_deref(),
                &r.path,
                project,
            )
        })
        .collect()
}

/// Runs `discover` on each source `source_filter` admits. A source named by
/// `source_filter` that fails is an error, since the caller asked for it.
/// Without a filter, a failing source is returned in the second list and
/// skipped, as the daemon's watcher does: one unreadable store (an OpenCode
/// database that is busy or of an unknown version) must not stop `submit`
/// for every other source.
fn discover_across_sources(
    sources: impl IntoIterator<Item = Box<dyn TraceSource>>,
    source_filter: Option<&str>,
) -> Result<(Vec<SessionRef>, Vec<(&'static str, anyhow::Error)>)> {
    let mut refs = Vec::new();
    let mut skipped = Vec::new();
    for source in sources {
        if source_filter.is_some_and(|sf| source.name() != sf) {
            continue;
        }
        match source.discover() {
            Ok(found) => refs.extend(found),
            Err(err) if source_filter.is_some() => {
                return Err(err.context("discovering local sessions"));
            }
            Err(err) => skipped.push((source.name(), err)),
        }
    }
    Ok((refs, skipped))
}

/// Discover every locally discoverable session across all sources, applying
/// optional `source`/`project`/`since` filters. `project` matches the
/// session's true decoded working directory when available; otherwise falls
/// back to the legacy heuristic (basename match or path prefix). A ref with
/// neither is carried through undecided rather than excluded -- see
/// `project_filter_undecided` -- so a caller applying `project` must follow
/// up with `resolve_undecided_project_refs` before treating the result as
/// final. `since` filters against `started_at` (falls back to excluding
/// sessions with no timestamp when set).
fn discover_filtered(
    source_filter: Option<&str>,
    project_filter: Option<&Path>,
    since: Option<chrono::Duration>,
    trajectory: Option<&Path>,
) -> Result<Vec<SessionRef>> {
    // An explicitly-supplied path that does not exist is user error, not an
    // empty result. Silent-empty makes a typo indistinguishable from "this
    // file had no sessions". Follows the --project precedent below.
    if let Some(p) = trajectory {
        if !p.exists() {
            anyhow::bail!("--trajectory path {} does not exist", p.display());
        }
    }

    // Resolve `--project` against the real filesystem before matching. A
    // participant standing in their hackathon project types `--project .`
    // (or a relative path, or one crossing a symlink); an unresolved value
    // never prefix-matches an absolute session `cwd`, so the batch would
    // come back empty and look like "this project has no traces".
    let resolved_project = match project_filter {
        None => None,
        Some(p) => Some(std::fs::canonicalize(p).with_context(|| {
            format!("resolving --project path {} (does it exist?)", p.display())
        })?),
    };
    let project_filter = resolved_project.as_deref();

    let (mut refs, skipped) =
        discover_across_sources(all_sources(&cli_source_roots(trajectory)), source_filter)?;
    for (name, err) in &skipped {
        eprintln!("Skipped {name} sessions: {err:#}");
    }

    let now = Utc::now();
    refs.retain(|r| {
        let project_ok = match project_filter {
            None => true,
            // A ref with neither a cwd nor a legacy project basename cannot
            // be decided here at all -- resolving it against `r.path` would
            // wrongly exclude a session from an adapter whose real cwd
            // lives inside its conversation content and is never on the
            // cheap `SessionRef`. Carry it through undecided; the caller
            // resolves it against the loaded transcript via
            // `resolve_undecided_project_refs` before it reaches upload.
            Some(_) if project_filter_undecided(r) => true,
            Some(p) => {
                // Canonicalize the session cwd too when it still exists, so a
                // symlinked path (e.g. macOS /tmp -> /private/tmp) compares
                // equal on both sides. A cwd that no longer exists falls back
                // to the raw string.
                let cwd = r.cwd.as_deref().map(|c| {
                    std::fs::canonicalize(c)
                        .map(|abs| abs.to_string_lossy().into_owned())
                        .unwrap_or_else(|_| c.to_string())
                });
                cwd_matches_project(cwd.as_deref(), r.project.as_deref(), &r.path, p)
            }
        };
        let since_ok = match since {
            None => true,
            Some(d) => r.started_at.map(|t| now - t <= d).unwrap_or(false),
        };
        project_ok && since_ok
    });
    Ok(refs)
}

/// Build a fresh `TraceSource` instance for the adapter named `name` (used
/// to pair a previously discovered `SessionRef` with a loadable source).
fn source_for(name: &str, trajectory: Option<&Path>) -> Option<Box<dyn TraceSource>> {
    all_sources(&cli_source_roots(trajectory))
        .into_iter()
        .find(|s| s.name() == name)
}

/// Human-readable "Nh"/"Nd" age, or "-" when the session has no timestamp.
fn format_age(started_at: Option<chrono::DateTime<Utc>>) -> String {
    match started_at {
        None => "-".to_string(),
        Some(t) => {
            let age = Utc::now() - t;
            if age.num_hours() < 48 {
                format!("{}h", age.num_hours().max(0))
            } else {
                format!("{}d", age.num_days())
            }
        }
    }
}

/// Human-readable byte size (bytes/KB/MB).
fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    if bytes >= MB {
        format!("{:.1}MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1}KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes}B")
    }
}

fn session_row(idx: usize, r: &SessionRef) -> Vec<String> {
    vec![
        (idx + 1).to_string(),
        r.displayed_source().to_string(),
        r.project.clone().unwrap_or_else(|| "-".to_string()),
        format_age(r.started_at),
        format_size(r.size_bytes),
    ]
}

/// SUBMITTED marker for the interactive submit picker: `Some(true)` when a
/// receipt with an already-submitted status matches this session's hash,
/// `Some(false)` when not, `None` when the transcript failed to load (the
/// session stays selectable; `submit_sessions` will classify it).
///
/// A receipt's status is read through
/// [`crate::daemon::history::receipt_status`], so a `processing` receipt
/// whose submission the server has since read back as `rejected` is not
/// marked -- the same rule the submit short-circuit applies.
fn submitted_marker(
    source: &dyn TraceSource,
    r: &SessionRef,
    receipts: &[crate::config::Receipt],
    verdicts: &std::collections::BTreeMap<uuid::Uuid, String>,
) -> Option<bool> {
    let transcript = source.load(r).ok()?;
    Some(receipts.iter().any(|rec| {
        rec.session_hash == transcript.session_hash
            && crate::submit::is_already_submitted(crate::daemon::history::receipt_status(
                rec, verdicts,
            ))
    }))
}

/// Row for the submit picker table: the `list` columns plus a SUBMITTED
/// cell ("yes" / "-" / "?" when the transcript could not be loaded).
fn submit_picker_row(idx: usize, r: &SessionRef, submitted: Option<bool>) -> Vec<String> {
    let mut row = session_row(idx, r);
    row.push(
        match submitted {
            Some(true) => "yes",
            Some(false) => "-",
            None => "?",
        }
        .to_string(),
    );
    row
}

/// List every discoverable local session in a numbered table. Never prints
/// full paths -- only the source name, project basename, age, and size.
pub fn list(trajectory: Option<&Path>, json: bool) -> Result<()> {
    let sessions = discover_filtered(None, None, None, trajectory)?;
    if json {
        // Never the full path: it is a local filesystem path and this output
        // is machine-consumed. Source, project basename, and size are what a
        // caller needs to choose a session.
        let items: Vec<serde_json::Value> = sessions
            .iter()
            .map(|r| {
                // `source` stays the adapter, because a consumer uses it to
                // ask for the same session again (`--source`). The origin is
                // ADDED beside it rather than replacing it, so this stays
                // the field it has always been.
                serde_json::json!({
                    "source": r.source,
                    "declared_source": r.declared_source,
                    "project": r.project,
                    "started_at": r.started_at,
                    "size_bytes": r.size_bytes,
                })
            })
            .collect();
        let out = serde_json::json!({
            "schema_version": "trace_commons.session_list.v1",
            "sessions": items,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    if sessions.is_empty() {
        println!("no sessions found");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = sessions
        .iter()
        .enumerate()
        .map(|(i, r)| session_row(i, r))
        .collect();
    print_table(
        &mut std::io::stdout(),
        &["#", "SOURCE", "PROJECT", "AGE", "SIZE"],
        &rows,
    )
    .context("printing session table")?;
    Ok(())
}

/// The three inputs that decide how much of the machine a `submit` run
/// covers. Grouped so the decision is one testable function rather than a
/// condition spread through `submit`.
pub(crate) struct SubmitScopeInputs<'a> {
    pub all: bool,
    pub project: Option<&'a Path>,
    pub json: bool,
}

/// Resolve the effective `--project` filter for a run. `None` means "no
/// filter": everything this machine can discover.
///
/// Slice C's whole mechanism lives here. `cwd_matches_project` has always
/// matched a path *subtree*, so scoping a run to where the contributor is
/// standing needs nothing more than handing that filter the working
/// directory instead of `None`.
///
/// `--json` is frozen: a collector driving this CLI programmatically must
/// not have its result set silently narrowed, nor acquire a refusal, in a
/// point release. It keeps the historical unscoped default.
///
/// The refusal is the one case a subtree does not bound. From `$HOME`, an
/// ancestor of it, or a filesystem root the subtree is every session ever
/// recorded -- so the run stops and names `--all`, rather than offering a
/// whole contribution history behind one keystroke.
pub(crate) fn resolve_submit_scope(
    inputs: &SubmitScopeInputs<'_>,
    cwd: &Path,
    home: Option<&Path>,
) -> Result<Option<std::path::PathBuf>> {
    if inputs.all {
        return Ok(None);
    }
    if let Some(p) = inputs.project {
        return Ok(Some(p.to_path_buf()));
    }
    if inputs.json {
        return Ok(None);
    }
    let at_root = cwd.parent().is_none();
    // `home.starts_with(cwd)` covers both "this is $HOME" and "this is above
    // $HOME"; either way the subtree contains every session store.
    let above_home = home.map(|h| h.starts_with(cwd)).unwrap_or(false);
    if at_root || above_home {
        anyhow::bail!(
            "refusing to submit from a directory that contains every session on this \
             machine: run `submit` from a project directory, pass `--project <path>`, \
             or pass `--all` if you really mean everything, everywhere"
        );
    }
    Ok(Some(cwd.to_path_buf()))
}

/// The invite an auto-enroll may use, from `--invite` or
/// `TRACE_COMMONS_INVITE`. `None` under `--json`: that surface is frozen and
/// must never acquire an enrollment side effect.
pub(crate) fn auto_enroll_invite(
    flag: Option<&str>,
    env: Option<&str>,
    json: bool,
) -> Option<String> {
    if json {
        return None;
    }
    flag.or(env)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Enroll an unenrolled machine before a `submit` that means to upload.
///
/// An invite (`--invite` or `TRACE_COMMONS_INVITE`) enrolls through the
/// invite route. Without one, a person at a terminal signs in with NEAR AI
/// (`near_ai`); anyone else -- no terminal, or `--json`, whose surface never
/// acquires a sign-in -- is refused with the hint naming both routes.
pub(crate) async fn enroll_before_submit(
    store: &ConfigStore,
    sel: &SubmitSelection<'_>,
    env_invite: Option<&str>,
    interactive: bool,
    near_ai: &mut dyn FnMut(&ConfigStore) -> Result<()>,
) -> Result<()> {
    if let Some(invite) = auto_enroll_invite(sel.invite, env_invite, sel.json) {
        // Consent is asked in full here, exactly as `login` asks it.
        // Pre-seeding scopes from an invite would be a dark pattern.
        return login(store, None, Some(&invite), None, None, false, false)
            .await
            .context("enrolling with the supplied invite");
    }
    if sel.json || !interactive {
        anyhow::bail!(crate::near_ai_login::UNENROLLED_HINT);
    }
    near_ai(store)
}

/// How a `submit` run decides which of the discovered sessions to send.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SubmitSelectionMode {
    /// Everything discovered, no prompt.
    All,
    /// The y/N batch summary.
    Summary,
    /// The numbered per-session picker.
    Picker,
}

/// Pick the selection mode. `--json` never reaches the summary: that surface
/// is frozen on the picker branch it has always taken, so a collector driving
/// this CLI programmatically sees no new prompt in a point release.
///
/// `--all` widens the scope to every session on the machine; it does not
/// answer the y/N summary, which is what `--yes` is for. It used to be
/// treated as `--yes`, so the widest batch was the one that uploaded
/// without a look. The one exception is `--json --all`, which never read
/// stdin and whose caller has nobody to answer a picker: it stays on the
/// no-prompt branch it has always taken.
pub(crate) fn submit_selection_mode(
    all: bool,
    yes: bool,
    pick: bool,
    json: bool,
) -> SubmitSelectionMode {
    if yes || (all && json) {
        SubmitSelectionMode::All
    } else if json || pick {
        SubmitSelectionMode::Picker
    } else {
        SubmitSelectionMode::Summary
    }
}

/// The summary a contributor confirms before anything uploads: how many
/// sessions, which projects, over what dates, and under which consent
/// scopes. It replaces the index picker for the common case -- at a deadline
/// the question is "is this the right batch", not "which of these 40 rows".
pub(crate) fn submit_summary_lines(
    refs: &[SessionRef],
    scope: Option<&Path>,
    consent_scopes: &[String],
) -> Vec<String> {
    let mut projects: Vec<&str> = refs
        .iter()
        .map(|r| r.project.as_deref().unwrap_or("-"))
        .collect();
    projects.sort_unstable();
    projects.dedup();

    let mut stamps: Vec<chrono::DateTime<Utc>> = refs.iter().filter_map(|r| r.started_at).collect();
    stamps.sort_unstable();
    let dates = match (stamps.first(), stamps.last()) {
        (Some(a), Some(b)) if a == b => a.format("%Y-%m-%d").to_string(),
        (Some(a), Some(b)) => format!("{} to {}", a.format("%Y-%m-%d"), b.format("%Y-%m-%d")),
        _ => "-".to_string(),
    };

    let scope_cell = match scope {
        Some(p) => p.display().to_string(),
        None => "everywhere (--all)".to_string(),
    };
    let consent_cell = if consent_scopes.is_empty() {
        "-".to_string()
    } else {
        consent_scopes.join(", ")
    };

    vec![
        format!("about to submit {} session(s)", refs.len()),
        format!("  scope    : {scope_cell}"),
        format!("  projects : {}", projects.join(", ")),
        format!("  dates    : {dates}"),
        format!("  consent  : {consent_cell}"),
    ]
}

/// Read one y/N answer. Anything that is not an explicit yes -- including an
/// empty line and a closed stdin -- is a no. The default answer to "upload
/// these" must never be "yes".
pub(crate) fn read_confirmation(
    reader: &mut impl std::io::Read,
    writer: &mut impl std::io::Write,
) -> Result<bool> {
    read_yes_no("submit these? [y/N] ", reader, writer)
}

/// One y/N question with the same rule as `read_confirmation`: only an
/// explicit yes is a yes, and a closed stdin is a no.
pub(crate) fn read_yes_no(
    prompt: &str,
    reader: &mut impl std::io::Read,
    writer: &mut impl std::io::Write,
) -> Result<bool> {
    write!(writer, "{prompt}").context("writing confirmation prompt")?;
    writer.flush().context("flushing confirmation prompt")?;
    let mut line = String::new();
    std::io::BufRead::read_line(&mut std::io::BufReader::new(reader), &mut line)
        .context("reading confirmation from stdin")?;
    let answer = line.trim().to_ascii_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// Options controlling which local sessions `submit` considers and whether
/// it prompts interactively before uploading.
pub struct SubmitSelection<'a> {
    pub all: bool,
    pub since: Option<&'a str>,
    pub project: Option<&'a Path>,
    pub source: Option<&'a str>,
    pub yes: bool,
    /// Show the per-session index picker instead of the y/N summary. The
    /// summary answers "is this the right batch"; this answers "which of
    /// these", which is still worth having when the batch is not.
    pub pick: bool,
    pub dry_run: bool,
    pub manifest: Option<&'a Path>,
    /// Where to write the signed score attestation for this run's
    /// submissions. Absent leaves the standalone `attest` command as the only
    /// way to get one.
    pub attest_out: Option<&'a Path>,
    /// Collector endpoint to POST the attestation to, so the contributor never
    /// carries the file themselves. Host must be on the allowlist.
    pub attest_post: Option<&'a str>,
    /// Path to a trajectory-v1 file or a directory of them. Trajectory
    /// sessions are only discoverable when this is set.
    pub trajectory: Option<&'a Path>,
    /// Emit machine-readable JSON instead of human lines, for callers
    /// driving this CLI programmatically.
    pub json: bool,
    /// Drop model reasoning from this run. Reasoning is included by default.
    pub no_reasoning: bool,
    /// Re-submit corrected envelopes for locally-known quarantined sessions
    /// under the same submission_id (server supersedes; see #214).
    pub remediate_quarantined: bool,
    /// How the contributor says these sessions went: `worked` or `failed`.
    /// Absent leaves `task_success` `Unknown`, as every envelope this client
    /// has ever sent carried.
    pub verdict: Option<&'a str>,
    /// Invite link to enroll with when this machine has no config yet.
    /// `TRACE_COMMONS_INVITE` is the equivalent, and is what the one-time
    /// script uses so the invite never appears in argv.
    pub invite: Option<&'a str>,
}

/// Drop reasoning events before envelope construction. Reasoning is captured
/// by default; this is the per-run opt-out behind `--no-reasoning`.
pub(crate) fn strip_reasoning(t: &mut SessionTranscript) {
    t.events
        .retain(|e| e.kind != crate::source::SessionEventKind::Reasoning);
}

/// Discover, filter, (optionally) interactively pick, redact, and submit
/// local sessions. Prints exactly one outcome line per session; returns an
/// error (nonzero exit) if a real submission is refused or any run fails.
/// How long `--attest-out` waits for the traces it just sent to be scored.
///
/// Deliberately short. The scoring driver runs a small batch on a fixed tick
/// and may be disabled entirely, so a long wait buys nothing on a queue that
/// is not moving, and a contributor at a deadline needs the artifact more than
/// they need it complete. The document is written either way and says how much
/// of it is still pending.
const ATTEST_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// How often to re-ask while waiting. One request per tick of the driver's
/// default interval is enough; asking faster only adds load to the endpoint
/// that is already the bottleneck.
const ATTEST_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_secs(15);

pub async fn submit(store: &ConfigStore, sel: &SubmitSelection<'_>) -> Result<()> {
    // A dry run mints envelope ids locally but delivers nothing, so its ids
    // do not exist server-side. Writing them would hand an external collector
    // ids that can never be scored. Refuse up front, before any work.
    if sel.manifest.is_some() && sel.dry_run {
        anyhow::bail!(
            "--manifest cannot be combined with --dry-run: a dry run uploads nothing, \
             so its envelope ids would never exist server-side"
        );
    }
    // Same reasoning: a scoped attestation names submission ids, and a dry
    // run's ids exist only in this process. The server would return a signed
    // document listing every one of them as `unknown`, which is a worse thing
    // to hand a collector than nothing at all.
    if sel.attest_out.is_some() && sel.dry_run {
        anyhow::bail!(
            "--attest-out cannot be combined with --dry-run: a dry run uploads nothing, \
             so the server could attest to none of its submission ids"
        );
    }
    if sel.attest_post.is_some() && sel.dry_run {
        anyhow::bail!(
            "--attest-post cannot be combined with --dry-run: a dry run uploads nothing, \
             so there would be no attestation to deliver"
        );
    }
    // Validate the destination before discovering or uploading anything. A
    // contributor who mistyped the collector, or named a host they never
    // allowlisted, should find out before their traces are on the server and
    // not after.
    let attest_post_target = match sel.attest_post {
        Some(raw) => {
            let saved = store.load_config().ok().flatten();
            let allowlist = crate::config::allowlist_for(
                saved.as_ref().and_then(|c| c.allowed_hosts.as_deref()),
            );
            Some(submit::validate_attest_post_target(raw, &allowlist)?)
        }
        None => None,
    };
    // Refuse an unbounded run before anything else: enrolling, discovering,
    // or loading transcripts for a run that is about to be refused is work
    // done on the way to an error.
    let cwd = std::env::current_dir().context("resolving the current working directory")?;
    let scope = resolve_submit_scope(
        &SubmitScopeInputs {
            all: sel.all,
            project: sel.project,
            json: sel.json,
        },
        &cwd,
        dirs::home_dir().as_deref(),
    )?;

    let mut saved_cfg = store.load_config().context("loading contributor config")?;
    // Enroll first only when there is nothing to lose by it: no config yet
    // and a run that means to upload. A dry run changes nothing server-side
    // by definition, so it must not spend an invite use or start a sign-in;
    // it keeps the unenrolled-preview path below.
    if saved_cfg.is_none() && !sel.dry_run {
        let env_invite = std::env::var("TRACE_COMMONS_INVITE").ok();
        let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
        enroll_before_submit(
            store,
            sel,
            env_invite.as_deref(),
            interactive,
            &mut |store| {
                // Consent is asked in full here, exactly as `login` asks it.
                let (scopes, chosen) = resolve_consent_scopes(None, false)?;
                crate::near_ai_login::run(
                    store,
                    &crate::near_ai_login::Consent { scopes, chosen },
                    false,
                )
            },
        )
        .await?;
        saved_cfg = store.load_config().context("loading contributor config")?;
    }
    let (cfg, unenrolled_preview) = match saved_cfg {
        Some(cfg) => (cfg, false),
        None if sel.dry_run => (unenrolled_preview_config(), true),
        None => anyhow::bail!(crate::near_ai_login::UNENROLLED_HINT),
    };

    // The retired client-side NEAR AI second scan: an old `pii_filter` in
    // the config, its credential in the daemon settings, or the environment
    // switch is ignored and logged once. Uploads are scrubbed locally only.
    crate::retired_second_scan::log_if_configured(store);
    let mut notices = Vec::new();
    if unenrolled_preview {
        notices.push(UNENROLLED_PREVIEW_NOTICE);
    }
    if !sel.json {
        for notice in &notices {
            println!("{notice}");
        }
    }

    let since = sel.since.map(picker::parse_since).transpose()?;
    let mut refs = discover_filtered(sel.source, scope.as_deref(), since, sel.trajectory)?;
    // `discover_filtered` carries through any ref it could not decide
    // against `scope` from the cheap `SessionRef` alone (see
    // `project_filter_undecided`); resolve those now, before anything is
    // shown or selected, against each one's loaded transcript.
    if let Some(p) = scope.as_deref() {
        refs = resolve_undecided_project_refs(refs, p, sel.trajectory);
    }
    refs.sort_by_key(|r| std::cmp::Reverse(r.started_at));

    if refs.is_empty() {
        println!("no sessions found");
        // Say what was searched. Under subtree scoping the commonest cause of
        // an empty run is standing one directory away from the project, and
        // "no sessions found" alone reads as "this tool cannot see anything".
        if let Some(p) = scope.as_deref() {
            println!(
                "  searched {} and everything under it; use `--project <path>` or `--all`",
                p.display()
            );
        }
        return Ok(());
    }

    let mode = submit_selection_mode(sel.all, sel.yes, sel.pick, sel.json);
    let indices: Vec<usize> = if mode == SubmitSelectionMode::All {
        (0..refs.len()).collect()
    } else if mode == SubmitSelectionMode::Summary {
        if !std::io::stdin().is_terminal() {
            anyhow::bail!("submit requires confirmation; use --yes in non-interactive mode");
        }
        for line in submit_summary_lines(&refs, scope.as_deref(), &cfg.consent_scopes) {
            println!("{line}");
        }
        let confirmed = read_confirmation(&mut std::io::stdin(), &mut std::io::stdout())?;
        println!();
        if !confirmed {
            anyhow::bail!("submission cancelled; nothing submitted");
        }
        (0..refs.len()).collect()
    } else {
        let receipts = store.load_receipts().context("loading receipts")?;
        // A cache that cannot be read leaves every receipt's own status in
        // force, which is what the picker showed before the cache was read.
        let verdicts = crate::daemon::history::reported_verdicts(
            &crate::daemon::history::HistoryCache::load(store).unwrap_or_default(),
        );
        let rows: Vec<Vec<String>> = refs
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let marker = source_for(r.source, sel.trajectory)
                    .and_then(|src| submitted_marker(src.as_ref(), r, &receipts, &verdicts));
                submit_picker_row(i, r, marker)
            })
            .collect();
        print_table(
            &mut std::io::stdout(),
            &["#", "SOURCE", "PROJECT", "AGE", "SIZE", "SUBMITTED"],
            &rows,
        )
        .context("printing session table")?;
        println!("Select sessions to submit (e.g. 3, 1,3-5, or 'all'):");
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .context("reading selection from stdin")?;
        picker::parse_selection(&line, refs.len())?
    };

    let pairs: Vec<(Box<dyn TraceSource>, SessionRef)> = indices
        .into_iter()
        .map(|i| {
            let r = refs[i].clone();
            let src = source_for(r.source, sel.trajectory)
                .with_context(|| format!("no adapter registered for source '{}'", r.source))?;
            Ok((src, r))
        })
        .collect::<Result<_>>()?;

    // Refuse an unrecognised verdict rather than silently submitting the
    // whole run as `Unknown`: a contributor who typed it meant to say
    // something, and a typo must not quietly discard the answer.
    let verdict =
        match sel.verdict {
            None => None,
            Some(name) => Some(crate::envelope::ContributorVerdict::parse(name).ok_or_else(
                || anyhow::anyhow!("unknown --outcome '{name}': use worked, partly or failed"),
            )?),
        };
    let opts = SubmitOptions {
        dry_run: sel.dry_run,
        no_reasoning: sel.no_reasoning,
        machine_readable: sel.json,
        unenrolled_preview,
        remediate_quarantined: sel.remediate_quarantined,
        verdict,
    };
    // One stderr line per session, so a batch that waits on the network is
    // seen to move rather than sitting silent until the end. Labels only,
    // and never in `--json` mode, whose stdout a caller parses.
    let quiet = sel.json;
    let outcomes =
        submit::submit_sessions_with_progress(store, &cfg, pairs, &opts, |done, total, outcome| {
            // One session too: a lone witnessed session can wait minutes,
            // so each says it has started before it waits.
            if !quiet {
                match outcome {
                    None => eprintln!("{done} of {total}..."),
                    Some(outcome) => eprintln!(
                        "{done} of {total}: {}",
                        submit::outcome_progress_label(outcome)
                    ),
                }
            }
        })
        .await?;

    if let Some(path) = sel.manifest {
        let entries = submit::build_manifest(&outcomes);
        let json = serde_json::to_string_pretty(&entries).context("serializing manifest")?;
        std::fs::write(path, json)
            .with_context(|| format!("writing manifest to {}", path.display()))?;
        println!("wrote {} envelope id(s) to manifest", entries.len());
    }

    // The attestation covers what this run actually delivered, so it is built
    // from the outcomes rather than from the sessions we set out to send:
    // anything refused, quarantined or skipped is not something the server can
    // attest to.
    let scoped_attestation = match sel.attest_out {
        Some(path) if !unenrolled_preview => {
            let ids = submit::submitted_ids(&outcomes);
            submit::emit_scoped_attestation(
                store,
                &cfg,
                &ids,
                path,
                ATTEST_WAIT_TIMEOUT,
                ATTEST_POLL_INTERVAL,
            )
            .await
        }
        _ => None,
    };

    let mut attestation_delivered = None;
    if let (Some(target), Some(attested)) = (&attest_post_target, &scoped_attestation) {
        attestation_delivered =
            Some(submit::post_attestation(target, attested, cfg.allowed_hosts.as_deref()).await);
    }

    if sel.json {
        let mut document = submit::outcomes_to_json(&outcomes, unenrolled_preview, &notices);
        if let Some(delivered) = attestation_delivered {
            if let Some(map) = document.as_object_mut() {
                map.insert(
                    "attestation_delivered".to_string(),
                    serde_json::json!(delivered),
                );
            }
        }
        if let Some(attested) = &scoped_attestation {
            submit::attach_attestation_to_json(&mut document, attested);
        }
        println!("{}", serde_json::to_string_pretty(&document)?);
        if submit::outcomes_have_failure(&outcomes, sel.dry_run) {
            return Err(RenderedJsonFailure.into());
        }
        return Ok(());
    }

    if let Some(attested) = &scoped_attestation {
        println!("{}", attested.progress_line());
    }
    match attestation_delivered {
        Some(true) => println!("attestation delivered to the collector"),
        Some(false) => {
            println!("attestation NOT delivered; your traces are submitted regardless.");
            println!("get it with: trace-commons-contributor attest --out attestation.jws");
        }
        None => {}
    }

    let preview_prefix = if unenrolled_preview {
        "unenrolled-preview "
    } else {
        ""
    };
    for outcome in &outcomes {
        match outcome {
            SubmitOutcome::Submitted {
                submission_id,
                status,
            } => {
                if unenrolled_preview {
                    println!("{preview_prefix}previewed {submission_id} {status}");
                } else {
                    println!("submitted {submission_id} {status}");
                }
                // "quarantined" reads as rejection to a first-time
                // contributor. It is not: the trace was delivered and is
                // held pending operator privacy review. Say so at the moment
                // they see the word, not only if they later run `status`.
                if status == "quarantined" {
                    println!(
                        "  held for privacy review, not rejected; credit is 0.00 until it \
                         completes. Run `status` for the server's explanation."
                    );
                }
            }
            SubmitOutcome::AlreadySubmitted {
                submission_id,
                prior_status,
            } => {
                // Name the status it already has. "already-submitted" alone
                // reads as a failure when it usually means the trace was
                // accepted on an earlier run.
                println!("{preview_prefix}already-submitted {submission_id} ({prior_status})");
            }
            SubmitOutcome::SkippedParseFailure { reason_label } => {
                println!("{preview_prefix}skipped ({reason_label})");
            }
            SubmitOutcome::Refused {
                reason_label,
                session_ref,
                size_bytes,
                limit_bytes,
                ..
            } => {
                if let (Some(size), Some(limit)) = (size_bytes, limit_bytes) {
                    println!(
                        "{preview_prefix}refused ({reason_label}) session={session_ref} \
                         size={size} limit={limit}"
                    );
                } else {
                    println!("{preview_prefix}refused ({reason_label}) session={session_ref}");
                }
            }
            SubmitOutcome::Failed { reason_label }
                if reason_label == submit::REASON_RATE_LIMITED =>
            {
                // Not a verdict on the session, and nothing was recorded for
                // it, so running `submit` again sends it.
                println!("{preview_prefix}{}", submit::RATE_LIMITED_CLI_LINE);
            }
            SubmitOutcome::Failed { reason_label } => {
                println!("{preview_prefix}failed ({reason_label})");
            }
            // Only the daemon asks for a hold; listed so a CLI run that ever
            // got one says so rather than failing to compile it away.
            SubmitOutcome::HeldForReview { reason_label, .. }
            | SubmitOutcome::HeldForSecondLook { reason_label, .. } => {
                println!("{preview_prefix}held ({reason_label})");
            }
        }
    }

    if submit::outcomes_have_failure(&outcomes, sel.dry_run) {
        anyhow::bail!("one or more sessions were refused or failed to submit");
    }
    Ok(())
}

/// Render a comma-joined list of wire-name consent scopes for the status
/// table; an empty slice renders as `"-"`.
pub(crate) fn scopes_cell(scopes: &[ConsentScope]) -> String {
    if scopes.is_empty() {
        return "-".to_string();
    }
    scopes
        .iter()
        .map(|scope| {
            serde_json::to_value(scope)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Print server-side status for every locally recorded submission receipt.
pub async fn profile(
    store: &ConfigStore,
    handle: Option<&str>,
    bio: Option<&str>,
    no_bio: bool,
    withdraw: bool,
    json: bool,
) -> Result<()> {
    let mut cfg = store
        .load_config()
        .context("loading contributor config")?
        .context("not logged in; run `login` first")?;

    // Deliberately no local public_attribution check. `cfg.consent_scopes`
    // records what was selected for submissions, while these calls mint an
    // empty-scope claim that the issuer resolves to the caller's full grant
    // ceiling - so the local set can be narrower than what the credential
    // actually carries, and checking it here would refuse contributors the
    // server would have allowed. The server is the authority; the context
    // below carries the remedy if it refuses.

    if withdraw {
        submit::clear_profile(store, &cfg).await?;
        // Same local cache the daemon's `clear_public_profile` drops, through
        // the same helper. A CLI withdrawal that left the cache in place
        // would keep the daemon polling the roster for a row that is gone.
        let cache_written = submit::clear_cached_public_profile(store, &mut cfg);
        if json {
            println!(
                "{}",
                serde_json::json!({"withdrawn": true, "handle_persisted": cache_written})
            );
        } else {
            println!("public attribution withdrawn; the row goes at the next snapshot");
            if !cache_written {
                println!(concat!(
                    "note: withdrawn on the server, but ",
                    crate::this_computer!(),
                    "'s local copy could not \
                     be updated"
                ));
            }
        }
        return Ok(());
    }

    let Some(handle) = handle else {
        anyhow::bail!("nothing to do: pass --handle <name> or --withdraw");
    };
    // The server upserts with `bio = excluded.bio`, so this call replaces the
    // whole profile - there is no "leave the bio alone". Requiring the choice
    // is the difference between clearing a published bio because you were
    // asked, and clearing it because you renamed your handle.
    if bio.is_none() && !no_bio {
        anyhow::bail!(
            "setting a handle replaces your whole public profile: pass --bio <text> \
             to publish one, or --no-bio to publish none"
        );
    }

    let profile = submit::set_profile(store, &cfg, handle, bio)
        .await
        .context(
            "setting your public handle (this needs the public_attribution scope; if the \
             server refuses, re-run `login` with --scopes debugging_evaluation,public_attribution)",
        )?;
    // Cache what the server reported, through the same helper the daemon's
    // `set_public_profile` uses. This is not cosmetic bookkeeping: there is
    // no read-back endpoint, so without this write nothing on the machine
    // knows a handle was claimed. `daemon::refresh_community` polls the
    // roster only when the config names a handle, so a contributor who
    // claimed one through the CLI -- the flow that ships today -- would never
    // see their community standing appear.
    let cache_written = submit::cache_public_profile(store, &mut cfg, &profile);
    if json {
        println!(
            "{}",
            serde_json::json!({
                "display_handle": profile.display_handle,
                "bio": profile.bio,
                "public_since": profile.public_since,
                "handle_persisted": cache_written,
            })
        );
    } else {
        println!("public handle: {}", profile.display_handle);
        println!("public since: {}", profile.public_since);
        println!("your handle appears once an accepted submission lands in the window");
        if !cache_written {
            // Published either way; only the local read-back is missing.
            println!(concat!(
                "note: published, but ",
                crate::this_computer!(),
                " could not record it, so the desktop app \
                 will not show your community standing until you run this again"
            ));
        }
    }
    Ok(())
}

/// The FINAL cell of the status and history tables: the final figure, with
/// the server's reason label beside a figure decided without an award, and
/// `-` while the trace is still pending.
fn final_credit_cell(final_points: Option<f32>, reason: Option<&str>) -> String {
    match (final_points, reason) {
        (Some(points), Some(reason)) => format!("{points:.2} ({reason})"),
        (Some(points), None) => format!("{points:.2}"),
        (None, _) => "-".to_string(),
    }
}

pub async fn status(store: &ConfigStore) -> Result<()> {
    let cfg = store
        .load_config()
        .context("loading contributor config")?
        .context("not logged in; run `login` first")?;

    let updates = submit::status(store, &cfg).await?;
    if updates.is_empty() {
        println!("no submissions found");
        return Ok(());
    }

    let rows: Vec<Vec<String>> = updates
        .iter()
        .map(|u| {
            vec![
                u.submission_id.to_string(),
                u.status.clone(),
                scopes_cell(&u.consent_scopes),
                format!("{:.2}", u.credit_points_pending),
                final_credit_cell(u.credit_points_final, u.credit_outcome_reason.as_deref()),
            ]
        })
        .collect();
    print_table(
        &mut std::io::stdout(),
        &["SUBMISSION", "STATUS", "SCOPES", "PENDING", "FINAL"],
        &rows,
    )
    .context("printing status table")?;

    // The server already explains a non-accepted status, and the table drops
    // it. Quarantine in particular means "held for operator privacy review",
    // not "rejected" -- a contributor who only sees the word reads it as
    // failure and has nothing to act on.
    let explained: Vec<&trace_commons_protocol::trace_contribution::TraceSubmissionStatusUpdate> =
        updates
            .iter()
            .filter(|u| !u.explanation.is_empty() || !u.delayed_credit_explanations.is_empty())
            .collect();
    if !explained.is_empty() {
        println!();
        for u in explained {
            println!("{} ({}):", u.submission_id, u.status);
            for line in u
                .explanation
                .iter()
                .chain(u.delayed_credit_explanations.iter())
            {
                println!("  {line}");
            }
        }
    }

    // #444: coverage. The server scores a bounded number of sections of a long
    // trace, so a gate result on a capped trace speaks for the part that was
    // read, not the whole. Say so, or a contributor reads it as a verdict on
    // their work.
    //
    // Best-effort by construction: this is one extra read of an endpoint the
    // CLI already calls, and a caveat is worth less than the table above. Any
    // failure -- offline, an older server, an attestation shape this build
    // does not know -- leaves `status` exactly as it was.
    if let Ok(attestation) = submit::fetch_score_attestation(store, &cfg).await {
        if let Some(lines) = partial_coverage_lines(&attestation) {
            if !lines.is_empty() {
                println!();
                println!("coverage:");
                for (submission_id, sentence) in lines {
                    println!("  {submission_id}: {sentence}");
                }
            }
        }
    }

    Ok(())
}

/// Why an import staged nothing. Three distinguishable causes, and the
/// whole reason the summary carries counts at all: `imported: 0` alone is
/// the same output in all three.
///
/// Order matters. `skipped_no_content` is checked FIRST because a non-zero
/// value means conversations DID match this project -- saying "nothing here
/// matched" over the top of that is false, and it is exactly the case a
/// contributor most needs told apart from a mis-scoped run.
///
/// The fourth cause -- the IDE is not running -- never reaches here: it
/// comes back from `discover` as `ERR_NOT_RUNNING` and this function is
/// never called.
fn zero_import_explanation(
    skipped_other_projects: usize,
    skipped_no_content: usize,
) -> &'static str {
    if skipped_no_content > 0 {
        "every conversation that matched had no transcript to import; nothing was staged"
    } else if skipped_other_projects > 0 {
        "nothing here matched; run from the project you worked in, or pass --all"
    } else {
        "the running Antigravity instance exposed no conversations"
    }
}

/// The `--json` output for one import run: the single document that reaches
/// stdout, and the status the command returns alongside it.
///
/// Both halves of a partial import travel in that one document -- the
/// counts of what was staged, and the error that stopped the run -- because
/// a programmatic caller parses stdout with a strict reader and a second
/// document is trailing data to it. The non-zero exit is carried by
/// [`RenderedJsonFailure`], which the binary turns into a failing status
/// without printing anything more.
fn antigravity_import_json(
    outcome: crate::antigravity::import::ImportOutcome,
) -> (serde_json::Value, Result<()>) {
    let summary = &outcome.summary;
    let mut document = serde_json::json!({
        "schema_version": "trace_commons.antigravity_import.v1",
        "imported": summary.imported,
        "skipped_other_projects": summary.skipped_other_projects,
        "skipped_no_content": summary.skipped_no_content,
        "staged_dir": summary.staged_dir.display().to_string(),
    });
    let status = match outcome.error {
        Some(err) => {
            document["error"] = serde_json::json!(format!("{err:#}"));
            Err(RenderedJsonFailure.into())
        }
        None => Ok(()),
    };
    (document, status)
}

/// Import Antigravity IDE conversations into the trajectory staging folder.
///
/// The counts are the point of the output. `imported: 0` on its own reads
/// as "you have no conversations"; alongside a non-zero skip count it reads
/// as "you are standing in the wrong directory", which is a thing the
/// contributor can act on. Both lines are therefore always printed, even
/// when they are zero.
///
/// Nothing here can name the discovered endpoint: every failure below
/// arrives as one of the module's fixed labels, and the port and CSRF token
/// never leave `antigravity::endpoint`.
pub async fn import_antigravity(
    store: &ConfigStore,
    project: Option<&Path>,
    all: bool,
    json: bool,
) -> Result<()> {
    let project = match project {
        Some(p) => Some(
            p.to_str()
                .context("--project must be valid UTF-8")?
                .to_string(),
        ),
        None => None,
    };
    let outcome = match crate::antigravity::import::import_antigravity(
        store,
        project.as_deref(),
        all,
    )
    .await
    {
        Ok(outcome) => outcome,
        // A discovery failure is the one a first attempt is most likely
        // to produce, and it arrived as a bare label. Human runs get the
        // sentence; `--json` keeps the label, because a caller parses
        // `error` and matches on it.
        Err(error) => {
            if json {
                return Err(error);
            }
            return Err(
                match crate::antigravity::import::discovery_guidance(&error) {
                    Some(guidance) => anyhow::anyhow!(guidance),
                    None => error,
                },
            );
        }
    };

    if json {
        let (document, status) = antigravity_import_json(outcome);
        println!("{}", serde_json::to_string_pretty(&document)?);
        return status;
    }
    let summary = &outcome.summary;

    println!("imported {} conversation(s)", summary.imported);
    println!(
        "skipped {} belonging to another project",
        summary.skipped_other_projects
    );
    if summary.skipped_no_content > 0 {
        println!(
            "skipped {} with no transcript to import",
            summary.skipped_no_content
        );
    }
    if summary.imported > 0 {
        println!("staged in {}", summary.staged_dir.display());
        println!("run `trace-commons-contributor submit` to redact and upload them");
    } else if outcome.error.is_none() {
        // Only when the run actually finished: none of the three
        // explanations is true of a run that stopped early, and telling a
        // contributor whose IDE quit that "the instance exposed no
        // conversations" would send them looking in the wrong place.
        println!(
            "{}",
            zero_import_explanation(summary.skipped_other_projects, summary.skipped_no_content)
        );
    }
    // The counts are printed first and the run still exits non-zero: what
    // reached the staging directory is live either way, because the
    // trajectory source discovers it without `--trajectory`.
    match outcome.error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A decided trace with no award shows 0 and why; a pending one shows
    /// no figure.
    #[test]
    fn the_final_cell_names_a_no_credit_reason() {
        assert_eq!(
            final_credit_cell(Some(0.0), Some("duplicate")),
            "0.00 (duplicate)"
        );
        assert_eq!(final_credit_cell(Some(5.0), None), "5.00");
        assert_eq!(final_credit_cell(None, None), "-");
    }

    /// The three zero-import causes must each get their own sentence, and
    /// in particular a run whose matches were all empty must NOT be told
    /// the instance exposed no conversations -- it exposed some, they were
    /// this project's, and they were empty.
    #[test]
    fn each_zero_import_cause_gets_its_own_sentence() {
        let nothing_exists = zero_import_explanation(0, 0);
        let wrong_project = zero_import_explanation(3, 0);
        let matched_but_empty = zero_import_explanation(0, 3);

        assert_ne!(nothing_exists, wrong_project);
        assert_ne!(nothing_exists, matched_but_empty);
        assert_ne!(wrong_project, matched_but_empty);
        assert_eq!(
            matched_but_empty,
            zero_import_explanation(3, 3),
            "matches that were empty outrank the skip count: something did match"
        );
        assert!(!matched_but_empty.contains("no conversations"));
    }

    /// `--json` is for callers driving this CLI programmatically, and a
    /// strict reader fails on trailing data. A partial import must
    /// therefore print exactly ONE document, carrying both the counts of
    /// what was staged and the error that stopped the run -- and the error
    /// it returns must be the one the binary recognizes as
    /// already-rendered, or a second `trace_commons.cli_error.v1` document
    /// follows it onto stdout.
    #[test]
    fn a_partial_import_prints_one_json_document_with_both_halves() {
        use crate::antigravity::import::{ImportOutcome, ImportSummary};

        let outcome = ImportOutcome {
            summary: ImportSummary {
                imported: 2,
                skipped_other_projects: 1,
                skipped_no_content: 0,
                staged_dir: std::path::PathBuf::from("/tmp/staging"),
            },
            error: Some(anyhow::anyhow!("antigravity-api-failed")),
        };
        let (document, status) = antigravity_import_json(outcome);
        let printed = serde_json::to_string_pretty(&document).unwrap();

        // Exactly one document, the way a strict caller reads stdout.
        let documents: Vec<serde_json::Value> = serde_json::Deserializer::from_str(&printed)
            .into_iter::<serde_json::Value>()
            .collect::<std::result::Result<_, _>>()
            .expect("stdout must parse");
        assert_eq!(documents.len(), 1, "one document, no trailing data");

        let only = &documents[0];
        assert_eq!(
            only["schema_version"],
            "trace_commons.antigravity_import.v1"
        );
        assert_eq!(only["imported"], 2, "what was staged is still reported");
        assert_eq!(only["skipped_other_projects"], 1);
        assert_eq!(only["staged_dir"], "/tmp/staging");
        assert_eq!(only["error"], "antigravity-api-failed");

        // Non-zero exit, and of the shape that suppresses the binary's own
        // error document -- the two properties together are the fix.
        let err = status.expect_err("a partial import still fails");
        assert!(
            err.downcast_ref::<RenderedJsonFailure>().is_some(),
            "the binary must recognize this as already rendered"
        );
    }

    /// A run that finished carries no `error` key at all, so a caller can
    /// test for its presence rather than parse a message.
    #[test]
    fn a_complete_import_prints_one_document_and_no_error_key() {
        use crate::antigravity::import::{ImportOutcome, ImportSummary};

        let outcome = ImportOutcome {
            summary: ImportSummary {
                imported: 1,
                skipped_other_projects: 0,
                skipped_no_content: 0,
                staged_dir: std::path::PathBuf::from("/tmp/staging"),
            },
            error: None,
        };
        let (document, status) = antigravity_import_json(outcome);
        assert!(document.get("error").is_none());
        assert!(status.is_ok());
    }

    #[test]
    fn scopes_cell_renders_wire_names() {
        use trace_commons_protocol::trace_contribution::ConsentScope;
        assert_eq!(scopes_cell(&[]), "-");
        assert_eq!(
            scopes_cell(&[
                ConsentScope::DebuggingEvaluation,
                ConsentScope::ModelTraining
            ]),
            "debugging_evaluation,model_training"
        );
    }

    #[test]
    fn submit_picker_marks_already_submitted_fixture_session() {
        let root =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/claude-code");
        let src = crate::source::claude_code::ClaudeCodeSource::new(root);
        let r = src.discover().unwrap().remove(0);
        let transcript = src.load(&r).unwrap();

        let no_verdicts = std::collections::BTreeMap::new();

        // No receipts: not submitted, cell renders "-".
        assert_eq!(submitted_marker(&src, &r, &[], &no_verdicts), Some(false));
        let row = submit_picker_row(0, &r, Some(false));
        assert_eq!(row.last().unwrap(), "-");

        // Matching receipt with an already-submitted status: "yes".
        let receipt = crate::config::Receipt {
            submission_id: uuid::Uuid::new_v4(),
            session_hash: transcript.session_hash.clone(),
            source: r.source.to_string(),
            submitted_at: chrono::Utc::now(),
            status: "accepted".into(),
            approved_unattended: None,
            approved_verdict: None,
            uploaded_bytes: None,
        };
        assert_eq!(
            submitted_marker(&src, &r, std::slice::from_ref(&receipt), &no_verdicts),
            Some(true)
        );
        let row = submit_picker_row(0, &r, Some(true));
        assert_eq!(row.last().unwrap(), "yes");

        // The versioned pipeline's receipt status: uploaded, no verdict
        // reported yet.
        let mut processing = receipt.clone();
        processing.status = "processing".into();
        assert_eq!(
            submitted_marker(&src, &r, std::slice::from_ref(&processing), &no_verdicts),
            Some(true)
        );

        // poldsam's review of #1169: Admission can reject a trace inside
        // the request that returned `processing`. A refreshed read-back of
        // `rejected` wins over that receipt, so the session is selectable
        // again; `quarantined` still marks it.
        let read_back = |status: &str| {
            std::collections::BTreeMap::from([(processing.submission_id, status.to_string())])
        };
        assert_eq!(
            submitted_marker(
                &src,
                &r,
                std::slice::from_ref(&processing),
                &read_back("rejected")
            ),
            Some(false)
        );
        assert_eq!(
            submitted_marker(
                &src,
                &r,
                std::slice::from_ref(&processing),
                &read_back("quarantined")
            ),
            Some(true)
        );

        // Receipt with a non-terminal status does not mark the session.
        let mut rejected = receipt;
        rejected.status = "rejected".into();
        assert_eq!(
            submitted_marker(&src, &r, &[rejected], &no_verdicts),
            Some(false)
        );

        // Load failure renders "?" and stays selectable.
        let row = submit_picker_row(0, &r, None);
        assert_eq!(row.last().unwrap(), "?");
    }

    #[test]
    fn scopes_flag_error_is_flag_scoped_not_stored_config() {
        let err = resolve_consent_scopes(Some("bogus"), false).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("--scopes"), "{msg}");
        assert!(
            msg.contains("bogus") && msg.contains("model_training"),
            "{msg}"
        );
        assert!(!msg.contains("stored config"), "{msg}");
    }

    #[test]
    fn default_flag_skips_the_prompt_even_on_a_terminal() {
        // The whole point of `--default`: an agent driving the CLI through a
        // pty still has a terminal on stdin, so TTY detection alone cannot
        // save it from the interactive consent menu.
        assert_eq!(
            consent_source(None, true, true),
            ConsentSource::DefaultAnswers
        );
        assert_eq!(
            consent_source(None, true, false),
            ConsentSource::DefaultAnswers
        );
        // Without the flag, a terminal still prompts.
        assert_eq!(consent_source(None, false, true), ConsentSource::Prompt);
        assert_eq!(
            consent_source(None, false, false),
            ConsentSource::DefaultAnswers
        );
        // An explicit --scopes wins over both.
        assert_eq!(
            consent_source(Some("model_training"), true, true),
            ConsentSource::Explicit("model_training")
        );
    }

    /// Only an answer the person gave is a choice: an explicit `--scopes`,
    /// or the interactive menu. Default answers are taken for them.
    #[test]
    fn only_an_answered_consent_question_is_a_choice() {
        assert!(ConsentSource::Explicit("debugging_evaluation").is_a_choice());
        assert!(ConsentSource::Prompt.is_a_choice());
        assert!(!ConsentSource::DefaultAnswers.is_a_choice());
        assert!(!resolve_consent_scopes(None, true).unwrap().1);
        assert!(
            resolve_consent_scopes(Some("debugging_evaluation"), false)
                .unwrap()
                .1
        );
    }

    #[test]
    fn default_consent_grants_only_the_floor_scope() {
        assert_eq!(
            resolve_consent_scopes(None, true).unwrap().0,
            vec!["debugging_evaluation".to_string()]
        );
    }

    #[test]
    fn non_tty_default_falls_back_to_debugging_evaluation_only() {
        // `cargo test` runs with stdin that is not a terminal, so this
        // exercises the non-interactive silent-default branch rather than
        // the interactive prompt path.
        let (scopes, _) = resolve_consent_scopes(None, false).unwrap();
        assert_eq!(scopes, vec!["debugging_evaluation".to_string()]);
    }

    #[tokio::test]
    async fn login_rejects_issuer_host_off_allowlist_and_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let device = DeviceIdentity::load_or_generate(&store).unwrap();
        let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .unwrap();
        // Grant issuer host is 127.0.0.1; the allowlist only permits
        // api.example, so login must fail before any request is sent.
        let grant = mint_grant(
            doc.as_ref(),
            "http://127.0.0.1:9",
            "instance-1",
            "alice",
            "aud",
            &device.device_key_id,
            300,
            chrono::Utc::now(),
        )
        .unwrap();
        let err = login(
            &store,
            Some(&grant.encode()),
            None,
            Some("api.example"),
            None,
            false,
            false,
        )
        .await
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("not on the allowed-hosts list"), "{msg}");
        // No config was persisted.
        assert!(store.load_config().unwrap().is_none());
    }

    #[tokio::test]
    async fn a_grant_enrollment_refuses_to_overwrite_an_existing_one() {
        // `enroll` is socket-reachable on a continuously-uploading daemon
        // now; without this check, one call could repoint a running
        // daemon's issuer/ingest/tenant out from under it. The grant path
        // used to overwrite silently while the invite path already refused
        // -- this closes that gap.
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let device = DeviceIdentity::load_or_generate(&store).unwrap();
        let existing = ContributorConfig {
            inference_receipt_endpoint: None,
            consent_scopes_chosen: Some(true),
            witness_origin: None,
            account_identity: None,
            inference_receipt_check_attestation: false,
            schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
            issuer_url: "https://issuer.original.invalid".to_string(),
            ingest_url: "https://ingest.original.invalid".to_string(),
            audience: "aud".to_string(),
            tenant_id: "tenant-original".to_string(),
            instance_id: "instance-original".to_string(),
            user_subject: "alice".to_string(),
            device_key_id: device.device_key_id.clone(),
            consent_scopes: vec!["debugging_evaluation".to_string()],
            allowed_hosts: None,
            display_handle: None,
            public_bio: None,
            public_since: None,
            witness: None,
        };
        store.save_config(&existing).unwrap();

        let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .unwrap();
        let grant = mint_grant(
            doc.as_ref(),
            "https://issuer.attacker.invalid",
            "instance-attacker",
            "alice",
            "aud",
            &device.device_key_id,
            300,
            chrono::Utc::now(),
        )
        .unwrap();
        let err = login(
            &store,
            Some(&grant.encode()),
            None,
            None,
            None,
            false,
            false,
        )
        .await
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("already enrolled"), "{msg}");
        // The original config must survive untouched: no repointing to a
        // different issuer/ingest/tenant.
        let cfg = store.load_config().unwrap().unwrap();
        assert_eq!(cfg.issuer_url, "https://issuer.original.invalid");
        assert_eq!(cfg.tenant_id, "tenant-original");
    }

    /// A local issuer that hands back a fixed claim, and a local ingest that
    /// answers the profile PUT/DELETE. Neither validates anything: these
    /// tests are about what the command does with the answer, not about the
    /// protocol, which `submit`'s own tests pin.
    async fn spawn_stub(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    fn stub_issuer() -> axum::Router {
        axum::Router::new().route(
            "/v1/trace-upload-claim",
            axum::routing::post(|| async {
                axum::Json(serde_json::json!({
                    "access_token": "stub-claim-jwt",
                    "token_type": "Bearer",
                    "expires_at": chrono::Utc::now() + chrono::Duration::seconds(300),
                    "expires_in": 300,
                    "consent_scopes": ["debugging_evaluation"],
                    "allowed_uses": ["debugging"],
                }))
            }),
        )
    }

    fn stub_profile_ingest() -> axum::Router {
        axum::Router::new().route(
            "/v1/community/profile",
            axum::routing::put(|| async {
                axum::Json(serde_json::json!({
                    "display_handle": "quiet-otter",
                    "handle_normalized": "quiet-otter",
                    "bio": "Ships billing systems by day.",
                    "public_since": "2026-07-09T10:30:00Z",
                    "last_updated_at": "2026-07-09T10:30:00Z",
                    "update_count": 0,
                }))
            })
            .delete(|| async { axum::http::StatusCode::NO_CONTENT }),
        )
    }

    #[tokio::test]
    async fn the_cli_profile_command_records_the_handle_it_claimed() {
        // The CLI is the flow that ships today, and there is no
        // `GET /v1/community/profile`. A `profile --handle` that publishes
        // without writing the local cache leaves the contributor on the
        // roster with nothing on the machine that knows it: the daemon's
        // `get_public_profile` answers `on_roster: false`, and
        // `refresh_community` takes its no-handle branch and never polls, so
        // the History screen's community section never appears for them.
        let issuer = spawn_stub(stub_issuer()).await;
        let ingest = spawn_stub(stub_profile_ingest()).await;
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let device = DeviceIdentity::load_or_generate(&store).unwrap();
        let mut cfg = enrolled_with_a_claimed_handle(&device.device_key_id);
        cfg.issuer_url = issuer;
        cfg.ingest_url = ingest;
        cfg.allowed_hosts = Some("127.0.0.1".to_string());
        cfg.display_handle = None;
        cfg.public_bio = None;
        cfg.public_since = None;
        store.save_config(&cfg).unwrap();

        profile(
            &store,
            Some("quiet-otter"),
            Some("Ships billing systems by day."),
            false,
            false,
            true,
        )
        .await
        .unwrap();

        let saved = store.load_config().unwrap().unwrap();
        assert_eq!(saved.display_handle.as_deref(), Some("quiet-otter"));
        assert_eq!(
            saved.public_bio.as_deref(),
            Some("Ships billing systems by day.")
        );
        assert!(saved.public_since.is_some());

        // ...and a withdrawal takes all three back off again, so the daemon
        // stops polling the roster for a row that no longer exists.
        profile(&store, None, None, false, true, true)
            .await
            .unwrap();
        let saved = store.load_config().unwrap().unwrap();
        assert!(saved.display_handle.is_none());
        assert!(saved.public_bio.is_none());
        assert!(saved.public_since.is_none());
    }

    /// A config with a public handle already claimed on this machine.
    fn enrolled_with_a_claimed_handle(device_key_id: &str) -> ContributorConfig {
        ContributorConfig {
            inference_receipt_endpoint: None,
            consent_scopes_chosen: Some(true),
            witness_origin: None,
            account_identity: None,
            inference_receipt_check_attestation: false,
            schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
            issuer_url: "https://issuer.original.invalid".to_string(),
            ingest_url: "https://ingest.original.invalid".to_string(),
            audience: "aud".to_string(),
            tenant_id: "tenant-original".to_string(),
            instance_id: "instance-original".to_string(),
            user_subject: "alice".to_string(),
            device_key_id: device_key_id.to_string(),
            consent_scopes: vec!["debugging_evaluation".to_string()],
            allowed_hosts: None,
            display_handle: Some("quiet-otter".to_string()),
            public_bio: Some("Ships billing systems by day.".to_string()),
            public_since: Some(chrono::Utc::now()),
            witness: None,
        }
    }

    #[tokio::test]
    async fn re_enrolling_cannot_destroy_a_claimed_public_handle() {
        // Both enrollment constructors write `display_handle: None`, which
        // would be a real loss if either could run over an existing config:
        // the server row would survive with no way to read it back, so the
        // handle would exist publicly and be invisible locally forever.
        //
        // It is safe because neither path can run over an existing config --
        // both refuse before any config write, and before the network call
        // that would produce a response to write. So the `None` is the value
        // for a device with no prior enrollment, which by construction has no
        // prior handle. `logout` (`ConfigStore::wipe`) removes the config
        // file outright and is the one operation that is *meant* to take the
        // handle with it.
        //
        // That makes this a test about the refusals holding, since the day
        // one of them stops refusing is the day the `None` becomes data loss.
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let device = DeviceIdentity::load_or_generate(&store).unwrap();
        store
            .save_config(&enrolled_with_a_claimed_handle(&device.device_key_id))
            .unwrap();

        let doc = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new())
            .unwrap();
        let grant = mint_grant(
            doc.as_ref(),
            "https://issuer.other.invalid",
            "instance-other",
            "alice",
            "aud",
            &device.device_key_id,
            300,
            chrono::Utc::now(),
        )
        .unwrap();
        let err = login(
            &store,
            Some(&grant.encode()),
            None,
            None,
            None,
            false,
            false,
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("already enrolled"));

        // The invite path refuses before the redemption call, so an
        // unreachable issuer host in the invite is never contacted.
        let err = enroll_with_invite_core(
            &store,
            "https://issuer.other.invalid/onboard#VQWWPGYSG8Y4LTP6",
            None,
            &device,
            vec!["debugging_evaluation".to_string()],
            false,
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("already enrolled"));

        let cfg = store.load_config().unwrap().unwrap();
        assert_eq!(cfg.display_handle.as_deref(), Some("quiet-otter"));
        assert_eq!(
            cfg.public_bio.as_deref(),
            Some("Ships billing systems by day.")
        );
        assert!(cfg.public_since.is_some());
    }

    #[test]
    fn strip_reasoning_removes_only_reasoning_events() {
        use crate::source::{SessionEvent, SessionEventKind};
        let mk = |kind: SessionEventKind| SessionEvent {
            served_by: None,
            kind,
            timestamp: None,
            content: Some("x".to_string()),
            structured: serde_json::Value::Null,
            tool_name: None,
            token_counts: None,
            tool_call_id: None,
            success: None,
        };
        let mut t = crate::source::SessionTranscript {
            source_session: None,
            source: std::borrow::Cow::Borrowed("claude-code"),
            agent_version: None,
            model: None,
            project: None,
            cwd: None,
            started_at: None,
            session_hash: "sha256:aa".to_string(),
            conversation_id: None,
            events: vec![
                mk(SessionEventKind::User),
                mk(SessionEventKind::Reasoning),
                mk(SessionEventKind::Assistant),
            ],
            subagent_count: 0,
            subagents_dropped: 0,
            routing: Vec::new(),
            attested_call: None,
            attested_refusal: None,
        };
        super::strip_reasoning(&mut t);
        let kinds: Vec<_> = t.events.iter().map(|e| e.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![SessionEventKind::User, SessionEventKind::Assistant]
        );
    }
}

#[cfg(test)]
mod login_route_tests {
    use super::*;
    use crate::near_ai_login::{ALLOWED_HOSTS_REFUSED, Consent, UNENROLLED_HINT};

    fn store() -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        (dir, store)
    }

    /// A bare invite code, which the invite route refuses before any network
    /// call -- so reaching that refusal proves the invite route was taken.
    const BARE_CODE: &str = "VQWWPGYSG8Y4LTP6";

    fn never(_: &ConfigStore, _: &Consent) -> Result<()> {
        panic!("the NEAR AI sign-in must not start")
    }

    fn never_submit(_: &ConfigStore) -> Result<()> {
        panic!("the NEAR AI sign-in must not start")
    }

    #[test]
    fn the_route_is_grant_then_invite_then_near_ai() {
        assert_eq!(login_route(None, None, None), LoginRoute::NearAi);
        assert_eq!(login_route(None, None, Some("  ")), LoginRoute::NearAi);
        assert_eq!(login_route(Some("g"), None, None), LoginRoute::Grant);
        assert_eq!(login_route(Some("g"), None, Some("env")), LoginRoute::Grant);
        assert_eq!(
            login_route(None, Some("flag"), Some("env")),
            LoginRoute::Invite("flag".into())
        );
        assert_eq!(
            login_route(None, None, Some("env")),
            LoginRoute::Invite("env".into())
        );
    }

    /// A `--json` caller parses stdout and has nobody at a browser, so it
    /// never starts the NEAR AI sign-in, as `submit --json` never does.
    /// A grant or an invite still enrolls.
    #[test]
    fn json_login_refuses_only_the_near_ai_route() {
        let error = refuse_json_sign_in(true, None, None, None).unwrap_err();
        assert_eq!(error.to_string(), crate::near_ai_login::JSON_REFUSED);
        assert!(refuse_json_sign_in(true, Some("g"), None, None).is_ok());
        assert!(refuse_json_sign_in(true, None, Some("flag"), None).is_ok());
        assert!(refuse_json_sign_in(true, None, None, Some("env")).is_ok());
        assert!(refuse_json_sign_in(false, None, None, None).is_ok());
    }

    #[tokio::test]
    async fn bare_login_takes_the_near_ai_route_with_the_consent_answers() {
        let (_d, store) = store();
        let mut seen = Vec::new();
        login_with(
            &store,
            None,
            None,
            None,
            None,
            None,
            true,
            &mut |_, consent| {
                seen.push(consent.clone());
                Ok(())
            },
        )
        .await
        .unwrap();
        login_with(
            &store,
            None,
            None,
            None,
            None,
            Some("debugging_evaluation,model_training"),
            false,
            &mut |_, consent| {
                seen.push(consent.clone());
                Ok(())
            },
        )
        .await
        .unwrap();
        assert_eq!(
            seen,
            [
                Consent {
                    scopes: vec!["debugging_evaluation".into()],
                    chosen: false,
                },
                Consent {
                    scopes: vec!["debugging_evaluation".into(), "model_training".into()],
                    chosen: true,
                },
            ]
        );
    }

    /// An invite, from the flag or from `TRACE_COMMONS_INVITE`, enrolls
    /// through the invite route and never starts the NEAR AI sign-in.
    #[tokio::test]
    async fn an_invite_takes_the_invite_route_and_never_the_near_ai_one() {
        let (_d, store) = store();
        for (flag, env) in [(Some(BARE_CODE), None), (None, Some(BARE_CODE))] {
            let err = login_with(&store, None, flag, env, None, None, true, &mut never)
                .await
                .unwrap_err();
            assert!(
                format!("{err:#}").contains("full invite URL"),
                "{flag:?} {env:?}: {err:#}"
            );
        }
    }

    /// A real `/v1/onboard` responder on an ephemeral `127.0.0.1` port.
    async fn spawn_onboard_mock() -> String {
        use axum::{Json, Router, routing::post};
        let router = Router::new().route(
            "/v1/onboard",
            post(|| async move {
                Json(serde_json::json!({
                    "schema_version": "trace_commons.onboard_response.v1",
                    "tenant_id": "tenant-mock",
                    "ingest_url": "https://ingest.invalid",
                    "issuer_url": "https://issuer.invalid",
                    "audience": "trace-commons-upload",
                    "device_key_id": "sha256:mockdevice",
                }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    /// The invite route still enrolls, from the flag or the environment,
    /// with the same consent recording as before, and the NEAR AI sign-in
    /// is never started.
    #[tokio::test]
    async fn an_invite_still_enrolls_through_the_invite_route() {
        let base = spawn_onboard_mock().await;
        let invite = format!("{base}/onboard#SOME-CODE");
        for (flag, env) in [(Some(invite.as_str()), None), (None, Some(invite.as_str()))] {
            let (_d, store) = store();
            login_with(&store, None, flag, env, None, None, true, &mut never)
                .await
                .unwrap();
            let cfg = store.load_config().unwrap().expect("enrolled");
            assert_eq!(cfg.tenant_id, "tenant-mock", "{flag:?} {env:?}");
            assert_eq!(cfg.consent_scopes, vec!["debugging_evaluation"]);
            assert_eq!(cfg.consent_scopes_chosen, Some(false));
        }
    }

    #[tokio::test]
    async fn an_enrolled_device_says_so_and_does_not_sign_in() {
        let (_d, store) = store();
        let device = DeviceIdentity::load_or_generate(&store).unwrap();
        store
            .save_config(&ContributorConfig {
                schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.into(),
                issuer_url: "https://issuer.example".into(),
                ingest_url: "https://ingest.example".into(),
                audience: "aud".into(),
                tenant_id: "tenant-a".into(),
                instance_id: "instance-a".into(),
                user_subject: "alice".into(),
                device_key_id: device.device_key_id,
                consent_scopes: vec!["debugging_evaluation".into()],
                allowed_hosts: None,
                display_handle: None,
                public_bio: None,
                public_since: None,
                witness: None,
                inference_receipt_endpoint: None,
                consent_scopes_chosen: Some(false),
                witness_origin: None,
                account_identity: None,
                inference_receipt_check_attestation: false,
            })
            .unwrap();
        let err = login_with(&store, None, None, None, None, None, true, &mut never)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), ALREADY_ENROLLED);
    }

    #[tokio::test]
    async fn allowed_hosts_is_refused_on_the_near_ai_route() {
        let (_d, store) = store();
        let err = login_with(
            &store,
            None,
            None,
            None,
            Some("issuer.example"),
            None,
            true,
            &mut never,
        )
        .await
        .unwrap_err();
        assert_eq!(err.to_string(), ALLOWED_HOSTS_REFUSED);
    }

    #[test]
    fn key_id_prints_this_devices_key_id() {
        let (_d, store) = store();
        let mut out = Vec::new();
        print_key_id(&store, &mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        let device = DeviceIdentity::load(&store).unwrap().unwrap();
        assert!(
            out.starts_with(&format!("device_key_id: {}\n", device.device_key_id)),
            "{out}"
        );
        assert!(store.load_config().unwrap().is_none(), "nothing enrolled");
    }

    fn selection(json: bool) -> SubmitSelection<'static> {
        SubmitSelection {
            all: false,
            since: None,
            project: None,
            source: None,
            yes: false,
            pick: false,
            dry_run: false,
            manifest: None,
            attest_out: None,
            attest_post: None,
            trajectory: None,
            json,
            no_reasoning: false,
            remediate_quarantined: false,
            verdict: None,
            invite: None,
        }
    }

    /// Unenrolled with nobody at a terminal (or under `--json`, which never
    /// acquires a sign-in): refused with the one-line hint naming both routes.
    #[tokio::test]
    async fn unenrolled_submit_without_a_terminal_refuses_with_the_hint() {
        let (_d, store) = store();
        for (json, interactive) in [(false, false), (true, false), (true, true)] {
            let err = enroll_before_submit(
                &store,
                &selection(json),
                None,
                interactive,
                &mut never_submit,
            )
            .await
            .unwrap_err();
            assert_eq!(err.to_string(), UNENROLLED_HINT, "{json} {interactive}");
            assert!(UNENROLLED_HINT.contains("trace-commons-contributor login"));
            assert!(UNENROLLED_HINT.contains("--invite"));
        }
    }

    #[tokio::test]
    async fn unenrolled_submit_at_a_terminal_signs_in() {
        let (_d, store) = store();
        let mut called = 0;
        enroll_before_submit(&store, &selection(false), None, true, &mut |_| {
            called += 1;
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(called, 1);
    }

    #[tokio::test]
    async fn unenrolled_submit_with_an_invite_takes_the_invite_route() {
        let (_d, store) = store();
        let err = enroll_before_submit(
            &store,
            &selection(false),
            Some(BARE_CODE),
            true,
            &mut never_submit,
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("full invite URL"), "{err:#}");
    }
}

#[cfg(test)]
mod project_filter_tests {
    use super::{
        cwd_matches_project, discover_across_sources, project_filter_undecided,
        resolve_undecided_project_refs, session_row, submit_picker_row,
    };
    use crate::source::{SessionRef, TraceSource};
    use anyhow::Result;
    use std::path::{Path, PathBuf};

    #[tokio::test]
    async fn manifest_with_dry_run_is_refused_before_any_upload() {
        // A dry run mints envelope ids locally but delivers nothing, so a
        // manifest written from its outcomes would hand devfolio ids the
        // server has never seen. The combination must be refused up front.
        let dir = tempfile::tempdir().unwrap();
        let store = crate::config::ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let manifest = dir.path().join("ids.json");
        let sel = super::SubmitSelection {
            all: true,
            since: None,
            project: None,
            source: None,
            yes: true,
            pick: false,
            dry_run: true,
            manifest: Some(&manifest),
            attest_out: None,
            attest_post: None,
            trajectory: None,
            json: false,
            no_reasoning: false,
            remediate_quarantined: false,
            verdict: None,
            invite: None,
        };

        let error = super::submit(&store, &sel).await.expect_err("refused");
        assert!(
            error.to_string().contains("--dry-run"),
            "unexpected error: {error}"
        );
        // Refused BEFORE the not-logged-in check, i.e. before any work.
        assert!(!manifest.exists(), "no manifest is written on refusal");
    }

    #[tokio::test]
    async fn attest_out_with_dry_run_is_refused_before_any_upload() {
        // Same reasoning as the manifest guard, and the same failure if it is
        // missing. A scoped attestation asks the server to attest to specific
        // submission ids; a dry run's ids were minted locally and delivered
        // nowhere, so the server owns none of them and would answer with every
        // one of them listed as `unknown`. Handing a collector a signed
        // document that disclaims the entire submission is worse than handing
        // them nothing.
        let dir = tempfile::tempdir().unwrap();
        let store = crate::config::ConfigStore::open(dir.path().to_path_buf()).unwrap();
        let attestation = dir.path().join("attestation.jws");
        let sel = super::SubmitSelection {
            all: true,
            since: None,
            project: None,
            source: None,
            yes: true,
            pick: false,
            dry_run: true,
            manifest: None,
            attest_out: Some(&attestation),
            attest_post: None,
            trajectory: None,
            json: false,
            no_reasoning: false,
            remediate_quarantined: false,
            verdict: None,
            invite: None,
        };

        let error = super::submit(&store, &sel).await.expect_err("refused");
        assert!(
            error.to_string().contains("--dry-run"),
            "unexpected error: {error}"
        );
        assert!(
            !attestation.exists(),
            "no attestation is written on refusal"
        );
    }

    #[test]
    fn project_filter_resolves_relative_and_dot_paths() {
        // The primary devfolio path: a participant stands in their project
        // and types `--project .`. An unresolved "." never prefix-matches an
        // absolute session cwd, so the filter must canonicalize first.
        let dir = tempfile::tempdir().unwrap();
        let project = std::fs::canonicalize(dir.path()).unwrap();
        let resolved = std::fs::canonicalize(Path::new(".")).unwrap();
        assert!(resolved.is_absolute(), "canonicalize yields absolute paths");
        assert!(cwd_matches_project(
            Some(project.join("sub").to_str().unwrap()),
            None,
            Path::new("/x.jsonl"),
            &project,
        ));
    }

    #[test]
    fn true_cwd_prefix_matches_including_hyphenated_name() {
        // Project literally named "my-hack" — the legacy basename would decode
        // to "hack" and miss it; the true cwd matches exactly.
        let cwd = Some("/Users/dev/code/my-hack");
        assert!(cwd_matches_project(
            cwd,
            Some("hack"),
            Path::new("/Users/dev/.claude/projects/-Users-dev-code-my-hack/s.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
    }

    /// A source whose `discover` either lists one ref or fails.
    struct StubSource {
        name: &'static str,
        fails: bool,
    }

    impl TraceSource for StubSource {
        fn name(&self) -> &'static str {
            self.name
        }
        fn discover(&self) -> Result<Vec<SessionRef>> {
            if self.fails {
                anyhow::bail!("{} store unreadable", self.name);
            }
            Ok(vec![undecided_ref(PathBuf::from(self.name))])
        }
        fn load(&self, _r: &SessionRef) -> Result<crate::source::SessionTranscript> {
            unreachable!("discovery only")
        }
    }

    fn stub_sources() -> Vec<Box<dyn TraceSource>> {
        vec![
            Box::new(StubSource {
                name: "opencode",
                fails: true,
            }),
            Box::new(StubSource {
                name: "claude_code",
                fails: false,
            }),
        ]
    }

    /// One unreadable store (a busy or newer OpenCode database) must not
    /// stop `submit` for every other source: it is skipped and named.
    #[test]
    fn a_failing_source_is_skipped_when_none_was_named() {
        let (refs, skipped) = discover_across_sources(stub_sources(), None).unwrap();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].path, PathBuf::from("claude_code"));
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].0, "opencode");
    }

    /// `--source opencode` asked for that store, so its failure is the
    /// command's failure, not an empty result.
    #[test]
    fn a_failing_source_named_by_the_filter_is_an_error() {
        let err = discover_across_sources(stub_sources(), Some("opencode")).unwrap_err();
        assert!(
            format!("{err:#}").contains("opencode store unreadable"),
            "{err:#}"
        );
        let (refs, skipped) = discover_across_sources(stub_sources(), Some("claude_code")).unwrap();
        assert_eq!(refs.len(), 1);
        assert!(skipped.is_empty());
    }

    /// A ref that can never be decided against `--project` from the cheap
    /// `SessionRef` alone -- both `cwd` and `project` unset -- must survive
    /// `discover_filtered`'s retain pass rather than being resolved against
    /// `r.path`.
    fn undecided_ref(path: std::path::PathBuf) -> SessionRef {
        SessionRef {
            source: "test-source",
            declared_source: None,
            path,
            project: None,
            cwd: None,
            started_at: None,
            size_bytes: 0,
            group_modified_at: None,
            group_member_count: 0,
        }
    }

    /// `list` and the picker name what a trace came FROM, not how it is
    /// stored.
    ///
    /// An imported Antigravity conversation is staged as a trajectory file
    /// and read by the `trajectory` adapter, so both tables called it
    /// `trajectory`. That is a word for the storage format and not the one
    /// the contributor typed to collect it -- someone who ran
    /// `import-antigravity` and then `list` saw no row that said so.
    ///
    /// The adapter name stays on `source`, because that is what pairs a ref
    /// back to something that can load it. Only the display changes.
    #[test]
    fn a_row_names_the_declared_source_when_discovery_knows_it() {
        let imported = SessionRef {
            source: crate::source::SOURCE_TRAJECTORY,
            declared_source: Some("antigravity".to_string()),
            ..undecided_ref("/staged/conversation.json".into())
        };
        assert_eq!(
            session_row(0, &imported)[1],
            "antigravity",
            "an imported conversation must not be listed under the adapter that stores it"
        );
        // The picker is the same row plus its marker, so it follows.
        assert_eq!(
            submit_picker_row(0, &imported, Some(false))[1],
            "antigravity"
        );

        // A named `--trajectory` path is offered without a discovery-time
        // parse, so nothing is known to declare: fall back to the adapter
        // rather than printing an empty column or guessing.
        let named = SessionRef {
            source: crate::source::SOURCE_TRAJECTORY,
            declared_source: None,
            ..undecided_ref("/named/file.json".into())
        };
        assert_eq!(session_row(0, &named)[1], "trajectory");
    }

    #[test]
    fn a_ref_with_no_cwd_survives_the_cheap_project_filter_undecided() {
        assert!(project_filter_undecided(&undecided_ref(
            "/whatever/uuid.db".into()
        )));
        assert!(!project_filter_undecided(&SessionRef {
            project: Some("trace-commons-server".to_string()),
            ..undecided_ref("/whatever/uuid.db".into())
        }));
    }

    /// A Trajectory ref: `session_ref_for` in `source/trajectory.rs` always
    /// leaves `cwd`/`project` unset at discovery (determining the real cwd
    /// requires a full parse), so every trajectory ref is exactly the
    /// undecided shape `resolve_undecided_project_refs` exists to resolve.
    fn undecided_trajectory_ref(path: std::path::PathBuf) -> SessionRef {
        SessionRef {
            source: crate::source::SOURCE_TRAJECTORY,
            ..undecided_ref(path)
        }
    }

    fn write_trajectory_with_cwd(dir: &std::path::Path, cwd: &str) -> std::path::PathBuf {
        let p = dir.join("a.json");
        std::fs::write(
            &p,
            format!(
                r#"[{{"role":"meta","source":"pi","cwd":"{cwd}"}},
                    {{"role":"user","content":"hi","timestamp":"2026-07-10T12:00:00Z"}}]"#
            ),
        )
        .unwrap();
        p
    }

    #[test]
    fn resolve_undecided_project_refs_keeps_a_real_cwd_match() {
        let dir = tempfile::tempdir().unwrap();
        let p =
            write_trajectory_with_cwd(dir.path(), "/Users/anonymized/code/trace-commons-server");
        let r = undecided_trajectory_ref(p.clone());
        let kept = resolve_undecided_project_refs(
            vec![r],
            Path::new("/Users/anonymized/code/trace-commons-server"),
            Some(&p),
        );
        assert_eq!(
            kept.len(),
            1,
            "the loaded transcript's real cwd sits under the requested project"
        );
    }

    #[test]
    fn resolve_undecided_project_refs_drops_a_real_cwd_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let p =
            write_trajectory_with_cwd(dir.path(), "/Users/anonymized/code/trace-commons-server");
        let r = undecided_trajectory_ref(p.clone());
        let kept = resolve_undecided_project_refs(
            vec![r],
            Path::new("/Users/anonymized/code/some-other-project"),
            Some(&p),
        );
        assert!(
            kept.is_empty(),
            "the loaded transcript's real cwd does not sit under the requested \
             project, so it must not reach upload"
        );
    }

    #[test]
    fn discover_filtered_includes_trajectory_only_when_a_path_is_given() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.json");
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(
            br#"[{"role":"meta","source":"pi"},
                 {"role":"user","content":"hi","timestamp":"2026-07-10T12:00:00Z"}]"#,
        )
        .unwrap();

        let without = super::discover_filtered(Some("trajectory"), None, None, None).unwrap();
        assert!(
            without.is_empty(),
            "trajectory files must never appear without an explicit path"
        );

        let with = super::discover_filtered(Some("trajectory"), None, None, Some(&p)).unwrap();
        assert_eq!(with.len(), 1);
        assert_eq!(with[0].source, crate::source::SOURCE_TRAJECTORY);
    }

    #[test]
    fn nonexistent_trajectory_path_is_an_error() {
        let err =
            super::discover_filtered(None, None, None, Some(Path::new("/nonexistent/x.json")))
                .unwrap_err()
                .to_string();
        assert!(err.contains("does not exist"), "got: {err}");
    }

    #[test]
    fn true_cwd_excludes_sibling_and_prefix_collision() {
        // Sibling dir and a "my-hack-2" name must NOT match "my-hack".
        assert!(!cwd_matches_project(
            Some("/Users/dev/code/other"),
            None,
            Path::new("/x.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
        assert!(!cwd_matches_project(
            Some("/Users/dev/code/my-hack-2"),
            None,
            Path::new("/x.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
    }

    #[test]
    fn falls_back_to_basename_or_path_prefix_when_cwd_unknown() {
        // No true cwd available -> legacy heuristic: basename match ...
        assert!(cwd_matches_project(
            None,
            Some("my-hack"),
            Path::new("/somewhere/s.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
        // ... or session-file path prefix.
        assert!(cwd_matches_project(
            None,
            None,
            Path::new("/Users/dev/code/my-hack/s.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
        // Neither matches -> false.
        assert!(!cwd_matches_project(
            None,
            Some("other"),
            Path::new("/elsewhere/s.jsonl"),
            Path::new("/Users/dev/code/my-hack"),
        ));
    }
}

/// Redeem an invite link: register this device with the issuer and write
/// `contributor.json` from the response.
///
/// This exists so an agent does not have to hand-roll `POST /v1/onboard`,
/// base64 a raw Ed25519 public key, and then know that the response has to be
/// persisted. Every one of those was a step contributors got wrong by reading
/// the source instead of a document.
async fn enroll_with_invite_core(
    store: &ConfigStore,
    invite: &str,
    allowed_hosts: Option<&str>,
    device: &DeviceIdentity,
    consent_scopes: Vec<String>,
    consent_chosen: bool,
) -> Result<ContributorConfig> {
    let parsed = parse_invite(invite)?;

    // Redeeming spends one use of the invite whether or not the config write
    // later succeeds, so refuse before the network call rather than burning
    // the invite on a device that is already enrolled.
    if store
        .load_config()
        .context("loading contributor config")?
        .is_some()
    {
        anyhow::bail!(concat!(
            crate::this_computer!(),
            " is already enrolled; redeeming an invite would spend one of its uses              for nothing. Run `logout` first if you intend to re-enroll."
        ));
    }

    let req = TraceOnboardRequest {
        schema_version: TRACE_ONBOARD_REQUEST_SCHEMA_VERSION.to_string(),
        invite_code: parsed.code.clone(),
        device_public_key: device.public_key_b64.clone(),
        client_info: TraceOnboardClientInfo {
            agent: "trace-commons-contributor".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        },
    };

    let client =
        IssuerClient::new(allowlist_for(allowed_hosts)).context("building issuer client")?;
    let response = client.onboard(&parsed.issuer_url, &req).await?;

    let env_witness = crate::config::witness_settings_from_env();
    let cfg = ContributorConfig {
        schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
        issuer_url: parsed.issuer_url.clone(),
        ingest_url: response.ingest_url,
        audience: response.audience,
        tenant_id: response.tenant_id,
        // An invite enrolls a device directly, with no instance vouching for
        // it, so there is no instance identity to record.
        instance_id: String::new(),
        user_subject: response
            .contributor_label
            .clone()
            .unwrap_or_else(|| device.device_key_id.clone()),
        device_key_id: response.device_key_id,
        consent_scopes,
        allowed_hosts: allowed_hosts.map(str::to_string),
        display_handle: None,
        public_bio: None,
        public_since: None,
        // Enrollment never turns the witness on. It is opt-in, from config or
        // the environment, and a server-supplied enablement is exactly the
        // "no server-pushed enablement" rule this field exists under.
        witness: env_witness.clone(),
        // Same rule, same reason: the receipt endpoint is opt-in from the
        // environment or the config file, and never something enrollment
        // hands a contributor.
        inference_receipt_endpoint: crate::config::inference_receipt_endpoint_from_env(),
        consent_scopes_chosen: Some(consent_chosen),
        witness_origin: crate::config::environment_witness_origin(env_witness.as_ref()),
        account_identity: None,
        inference_receipt_check_attestation:
            crate::config::inference_receipt_check_attestation_from_env(),
    };
    store
        .save_config(&cfg)
        .context("saving contributor config")?;
    // A new account, joined without a NEAR AI login: no earlier account's
    // login may stand as this one's.
    crate::daemon::nearai_credential::login_record::enrolled_with(store, None);
    // The invite's subject hash -- never the code -- so a later move to a
    // NEAR AI account can name the invite without asking anyone for it.
    // Best effort: the migration asks the issuer when it is missing.
    crate::daemon::legacy_migration::remember_invite_subject(store, &parsed.code);
    Ok(cfg)
}

/// Fetch a server-signed attestation of this contributor's own scores and
/// write it out.
///
/// This is what a contributor hands to a collector instead of a list of
/// submission ids. An id list is forgeable by anyone who learns the ids --
/// they have been published in plain text before now -- whereas forging an
/// attestation requires the server's signing key.
/// Coverage caveats to print under the `status` table, as
/// `(submission_id, sentence)` pairs, for submissions only partly scored.
///
/// #444: the gate can only afford to score a bounded number of sections of a
/// long trace. Measured on the pilot, a capped decision reads about a third
/// of its trace, and one carried 2,362 sections against a cap of 16. A
/// contributor seeing a bare gate result has no way to know their work was
/// not read in full, which reads as a verdict on the work rather than on our
/// budget.
///
/// The attestation already carries this per submission, but `attest` prints
/// the raw signed JWT -- a thing to hand a collector, not to read.
///
/// **Display only.** The signature is deliberately NOT verified here: this is
/// a contributor reading their own scores back from their own server over an
/// already-authenticated call. Verification is the collector's job and that
/// path is untouched. Nothing here is a trust boundary, which is why a
/// malformed attestation returns `None` rather than erroring -- showing the
/// submission table matters more than showing a caveat.
fn partial_coverage_lines(attestation: &str) -> Option<Vec<(String, String)>> {
    use base64::Engine as _;

    let payload = attestation.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let submissions = claims.get("submissions")?.as_array()?;

    let mut lines = Vec::new();
    for entry in submissions {
        let Some(coverage) = entry.get("coverage") else {
            continue;
        };
        let Some(scored) = coverage.get("chunks_scored").and_then(|v| v.as_u64()) else {
            continue;
        };
        let sentence = match coverage.get("coverage_state").and_then(|v| v.as_str()) {
            // A fully scored trace needs no caveat.
            Some("complete") | None => continue,
            Some("partial") => match coverage.get("chunks_total").and_then(|v| v.as_u64()) {
                Some(total) => format!(
                    "scored {scored} of {total} sections; the rest was not read, so any gate result covers only the part that was scored"
                ),
                // State says partial but no denominator survived: report what
                // is known rather than inventing one.
                None => format!(
                    "scored {scored} sections; the rest was not read, so any gate result covers only the part that was scored"
                ),
            },
            Some(_) => format!(
                "scored {scored} sections; the rest was not read, and how many there were was not recorded for this submission"
            ),
        };
        let id = entry
            .get("submission_id")
            .and_then(|v| v.as_str())
            .unwrap_or("(unknown submission)")
            .to_string();
        lines.push((id, sentence));
    }
    Some(lines)
}

pub async fn attest(store: &ConfigStore, out: Option<&Path>, json: bool) -> Result<()> {
    let cfg = store
        .load_config()
        .context("loading contributor config")?
        .context("not logged in; run `login` first")?;

    let attestation = submit::fetch_score_attestation(store, &cfg).await?;

    if let Some(path) = out {
        std::fs::write(path, &attestation)
            .with_context(|| format!("writing attestation to {}", path.display()))?;
    }

    if json {
        let value = serde_json::json!({
            "schema_version": "trace_commons.attest_result.v1",
            "attestation": attestation,
            "written_to": out.map(|p| p.display().to_string()),
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else if let Some(path) = out {
        println!("wrote score attestation to {}", path.display());
        println!("hand this to your collector; they verify it against the server keyset");
    } else {
        println!("{attestation}");
    }
    Ok(())
}

/// An invite as handed to a contributor: the issuer origin plus the code.
#[derive(Debug, PartialEq)]
pub(crate) struct ParsedInvite {
    pub issuer_url: String,
    pub code: String,
}

/// Parse an invite link into its issuer origin and code.
///
/// Contributors are handed a URL like
/// `https://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6`. The code is the
/// fragment; a `?code=` query parameter is also accepted because some clients
/// strip fragments. A bare code is rejected: without an origin there is
/// nothing to POST to, and guessing a default issuer would silently send an
/// invite to the wrong host.
pub(crate) fn parse_invite(raw: &str) -> Result<ParsedInvite> {
    let raw = raw.trim();
    let url = reqwest::Url::parse(raw)
        .map_err(|_| anyhow::anyhow!("--invite must be the full invite URL, not a bare code"))?;
    if !matches!(url.scheme(), "https" | "http") {
        anyhow::bail!("--invite must be an http(s) URL");
    }
    // The other channel's issuer: refused here, before anything redeems the
    // code, shows its host or asks the issuer about it.
    crate::channel::refuse_other_channel_origin(url.as_str())?;
    let code = url
        .fragment()
        .map(str::to_string)
        .filter(|f| !f.is_empty())
        .or_else(|| {
            url.query_pairs()
                .find(|(k, _)| k == "code")
                .map(|(_, v)| v.into_owned())
        })
        .filter(|c| !c.trim().is_empty())
        .ok_or_else(|| {
            anyhow::anyhow!("invite URL carries no code (expected #CODE or ?code=CODE)")
        })?;
    let mut origin = url.clone();
    origin.set_fragment(None);
    origin.set_query(None);
    origin.set_path("");
    Ok(ParsedInvite {
        issuer_url: origin.as_str().trim_end_matches('/').to_string(),
        code: code.trim().to_string(),
    })
}

/// The instance an invite names, for a shell that has to show a contributor
/// whose commons they are about to join before they commit to joining it
/// (shared design spec, "### 2. Connect": *resolve and show the instance
/// before committing*).
///
/// Returns the host only, and deliberately nothing else. The obvious API
/// here would expose [`ParsedInvite`], but that carries `code` -- the
/// credential -- and handing it to four shells is four chances to put it in
/// a label, a log line, or a window title. A shell cannot leak what it was
/// never given, so this returns the one field it has a reason to draw.
///
/// `None` for anything `parse_invite` refuses, which is what the caller
/// wants: the shared spec gives the whole invite path a single failure
/// sentence, so the distinction between "not a URL" and "no code in it" is
/// one the interface must not draw anyway.
pub fn invite_issuer_host(raw: &str) -> Option<String> {
    let (_, url) = acceptable_invite(raw)?;
    url.host_str().map(str::to_string)
}

/// `raw` parsed as an invite the daemon's `invite_lookup` would ask its
/// issuer about, with the issuer URL; `None` for anything it refuses. One
/// check for both, so a shell never shows a host for an invite the lookup
/// then refuses: https, or http to a literal loopback address only; no
/// userinfo; a code of at most 256 characters with no control character.
/// A port is accepted.
pub(crate) fn acceptable_invite(raw: &str) -> Option<(ParsedInvite, reqwest::Url)> {
    let parsed = parse_invite(raw).ok()?;
    let url = reqwest::Url::parse(&parsed.issuer_url).ok()?;
    let literal_loopback = match url.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        _ => false,
    };
    let acceptable = (url.scheme() == "https" || (url.scheme() == "http" && literal_loopback))
        && url.username().is_empty()
        && url.password().is_none()
        && parsed.code.len() <= 256
        && !parsed.code.chars().any(char::is_control);
    acceptable.then_some((parsed, url))
}

/// The invite inside a `tracecommons://enroll?invite=…` deep link, or
/// `None` for anything else — including every other argument a shell is
/// launched with, since registering a scheme handler means this question
/// gets asked about all of them.
///
/// An issuer link cannot open a desktop app, so an invite mail carries the
/// app's own scheme with the real invite folded into the `invite`
/// parameter. Scheme and host are compared case-insensitively, matching
/// `DeepLink.inviteURL` on macOS: a handler registration elsewhere in the
/// system need not preserve the case anyone typed.
///
/// This lives here rather than in a shell so that every Rust shell agrees
/// on what a deep link is, and so none of them vendors its own URL parser
/// to find out.
pub fn invite_from_deep_link(arg: &str) -> Option<String> {
    let url = reqwest::Url::parse(arg).ok()?;
    if !url
        .scheme()
        .eq_ignore_ascii_case(crate::channel::URL_SCHEME)
    {
        return None;
    }
    if !url.host_str()?.eq_ignore_ascii_case("enroll") {
        return None;
    }
    url.query_pairs()
        .find(|(k, _)| k == "invite")
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod invite_tests {
    use super::{invite_from_deep_link, invite_issuer_host, parse_invite};

    /// `rest` under this build's URL scheme (`tracecommons`, or
    /// `tracecommons-staging` in a staging build), in `case`.
    fn link(scheme_case: fn(&str) -> String, rest: &str) -> String {
        format!("{}://{rest}", scheme_case(crate::channel::URL_SCHEME))
    }

    #[test]
    fn deep_link_yields_the_invite() {
        let got = invite_from_deep_link(&link(
            str::to_owned,
            "enroll?invite=https%3A%2F%2Fissuer.example%2Fonboard%23CODE",
        ));
        assert_eq!(got.as_deref(), Some("https://issuer.example/onboard#CODE"));
    }

    #[test]
    fn deep_link_scheme_and_host_are_case_insensitive() {
        let got = invite_from_deep_link(&link(
            str::to_uppercase,
            "ENROLL?invite=https%3A%2F%2Fi.example%2Fo%23C",
        ));
        assert_eq!(got.as_deref(), Some("https://i.example/o#C"));
    }

    /// The exact argv a real Windows shell delivered when a
    /// `tracecommons://` link was opened: it normalised the URL and added a
    /// slash after the host, which nothing in our code wrote. Parsing via
    /// `Url` survives that; splitting on `"://enroll?"` would not have.
    ///
    /// Kept here as well as in the Windows tests because both shells parse
    /// links produced by the same invite mail, and a desktop portal is as
    /// free to normalise as the Windows shell was.
    #[test]
    fn the_form_a_shell_actually_delivers() {
        let got = invite_from_deep_link(&link(
            str::to_owned,
            "enroll/?invite=https%3A%2F%2Fissuer.example.ai%2Fonboard%23VQWWPGYSG8Y4LTP6",
        ));
        assert_eq!(
            got.as_deref(),
            Some("https://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6")
        );
    }

    #[test]
    fn other_arguments_are_not_invites() {
        // Registering a scheme handler means this is asked about every
        // argument the shell is ever launched with, including its own.
        assert_eq!(invite_from_deep_link("https://example.com/"), None);
        assert_eq!(
            invite_from_deep_link(&link(str::to_owned, "open?x=1")),
            None
        );
        assert_eq!(invite_from_deep_link("--state-dir"), None);
        assert_eq!(
            invite_from_deep_link(&link(str::to_owned, "enroll?invite=")),
            None
        );
    }

    #[test]
    fn issuer_host_is_shown_without_the_code() {
        let host = invite_issuer_host("https://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6")
            .expect("a well-formed invite resolves to its host");
        assert_eq!(host, "issuer.example.ai");
        // The point of the narrow return type: the credential is not in it.
        assert!(!host.contains("VQWWPGYSG8Y4LTP6"));
    }

    #[test]
    fn issuer_host_refuses_what_parse_invite_refuses() {
        // A bare code, and a URL carrying no code at all. Both are `None`,
        // because the interface shows one sentence for every failure here.
        assert_eq!(invite_issuer_host("VQWWPGYSG8Y4LTP6"), None);
        assert_eq!(
            invite_issuer_host("https://issuer.example.ai/onboard"),
            None
        );
    }

    /// Kristi b#16: the host a shell shows is only ever one the daemon's
    /// `invite_lookup` would go on to ask. http (but to a literal loopback
    /// address), userinfo, and a code too long or holding a control
    /// character are refused here as they are there; a port is accepted by
    /// both.
    #[test]
    fn issuer_host_refuses_what_invite_lookup_refuses() {
        for bad in [
            "http://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6",
            "https://someone@issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6",
            "https://someone:secret@issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6",
        ] {
            assert_eq!(invite_issuer_host(bad), None, "{bad}");
            assert!(super::acceptable_invite(bad).is_none(), "{bad}");
        }
        let long = format!("https://issuer.example.ai/onboard#{}", "A".repeat(257));
        assert_eq!(invite_issuer_host(&long), None);
        assert_eq!(
            invite_issuer_host("https://issuer.example.ai:8443/onboard#VQWWPGYSG8Y4LTP6")
                .as_deref(),
            Some("issuer.example.ai")
        );
        assert_eq!(
            invite_issuer_host("http://127.0.0.1:8080/onboard#VQWWPGYSG8Y4LTP6").as_deref(),
            Some("127.0.0.1")
        );
    }

    #[test]
    fn parses_fragment_form() {
        let p = parse_invite("https://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6").unwrap();
        assert_eq!(p.issuer_url, "https://issuer.example.ai");
        assert_eq!(p.code, "VQWWPGYSG8Y4LTP6");
    }

    #[test]
    fn parses_query_form_when_fragment_was_stripped() {
        let p = parse_invite("https://issuer.example.ai/onboard?code=ABC123XYZ").unwrap();
        assert_eq!(p.issuer_url, "https://issuer.example.ai");
        assert_eq!(p.code, "ABC123XYZ");
    }

    #[test]
    fn rejects_a_bare_code() {
        // Guessing a default issuer would send someone's invite to the wrong
        // host, and the code is single-use.
        let err = parse_invite("VQWWPGYSG8Y4LTP6").unwrap_err().to_string();
        assert!(err.contains("full invite URL"), "got: {err}");
    }

    #[test]
    fn rejects_a_url_with_no_code() {
        let err = parse_invite("https://issuer.example.ai/onboard")
            .unwrap_err()
            .to_string();
        assert!(err.contains("no code"), "got: {err}");
    }

    #[test]
    fn rejects_a_non_http_scheme() {
        assert!(parse_invite("file:///etc/passwd#CODE").is_err());
    }

    /// An invite to the other channel's issuer is refused when it is parsed,
    /// which is before `enroll_with_invite_core` redeems it and before a
    /// shell shows its host or the daemon's `invite_lookup` asks about it: a
    /// production build never sends a code or a device key to the staging
    /// issuer, nor the reverse.
    #[test]
    fn an_invite_to_the_other_channel_is_refused_before_any_request() {
        #[cfg(not(feature = "near-ai-staging"))]
        let other = format!("issuer.{}", ["staging", "tracecommons", "ai"].join("."));
        #[cfg(feature = "near-ai-staging")]
        let other = "issuer.tracecommons.ai".to_string();
        let invite = format!("https://{other}/onboard#VQWWPGYSG8Y4LTP6");
        let error = parse_invite(&invite).unwrap_err();
        assert_eq!(error.to_string(), "service-origin-other-channel");
        assert!(super::acceptable_invite(&invite).is_none());
        assert_eq!(invite_issuer_host(&invite), None);
        // Positive control: the same invite on another host parses.
        parse_invite("https://issuer.example.ai/onboard#VQWWPGYSG8Y4LTP6").unwrap();
    }
}

// ---------------------------------------------------------------------------
// Background daemon control
//
// These drive the same request handlers the IPC socket exposes. When a daemon
// is running they are sent to *it*, over that socket; only when nothing is
// running do they fall back to reading and writing the state files in-process.
// Both paths reach `ipc::handle_request_async`, so a CLI caller and a native
// application get identical answers to the same request.
//
// Every method here is reachable over the socket too. There is no
// terminal-only carve-out: arming a project for automatic upload and
// approving the whole queue at once are both available to a socket caller,
// and both append a local audit entry instead (see `daemon::audit` and the
// `ipc` module doc's "Authorization" section for why the old gate did not
// survive scrutiny). `daemon audit` is how a contributor reads that log.
// ---------------------------------------------------------------------------

use crate::daemon::ipc::{DaemonShared, ERR_UNAVAILABLE, Response, handle_local};
use crate::daemon::policy::ProjectMode;
use crate::daemon::withdraw::ERR_ACCOUNT_SESSION_REQUIRED;

/// Load daemon state for a one-shot command against a *stopped* daemon.
///
/// Only ever reached through `daemon_call`'s no-daemon-running fallback.
/// Writing the state files is the right thing to do there -- it primes the
/// next daemon start -- and is exactly the wrong thing to do while one is
/// running, which is what `daemon_call` is for. See `daemon::client`.
fn daemon_shared(store: &ConfigStore) -> Result<DaemonShared> {
    DaemonShared::load(ConfigStore::open(store.dir().to_path_buf())?)
        .context("loading daemon state")
}

/// Answer one daemon request: from the running daemon over its socket when
/// there is one, otherwise from the on-disk state directly.
///
/// The socket is not an optimization here, it is the only correct path when
/// a daemon is running: the running daemon holds the authoritative queue,
/// policy, pause flag and health in memory, re-reads none of them, and
/// overwrites the files from its own copy on its next pass. See
/// `daemon::client`'s module doc for the full list of what silently did not
/// work before this.
pub(crate) fn daemon_call(
    store: &ConfigStore,
    method: &str,
    params: serde_json::Value,
) -> Result<Response> {
    daemon_call_probed(store, method, params).map(|(resp, _)| resp)
}

/// Which of `daemon_call`'s two paths answered.
///
/// The two answers look the same on the wire and used to be rendered the
/// same, which is how `daemon status` came to print `health: ok` beside
/// `logged in: no` on a machine that had never started a daemon: the
/// fallback loads a fresh `HealthState::default()` and nothing said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DaemonLiveness {
    /// A running daemon answered over its socket.
    Running,
    /// No daemon answered; the answer came from saved state. Connection
    /// errors can also take this path, so this does not prove absence.
    NotRunning,
}

/// `daemon_call`, also saying which path answered. The commands whose
/// meaning changes with that -- `status`, `pause`, `resume` -- use this
/// one; everything else keeps `daemon_call`.
fn daemon_call_probed(
    store: &ConfigStore,
    method: &str,
    params: serde_json::Value,
) -> Result<(Response, DaemonLiveness)> {
    match crate::daemon::client::try_call(store, method, &params)? {
        Some(resp) => Ok((resp, DaemonLiveness::Running)),
        None => {
            let shared = daemon_shared(store)?;
            Ok((
                handle_local(&shared, method, params),
                DaemonLiveness::NotRunning,
            ))
        }
    }
}

/// The first line of a human `daemon status`.
pub(crate) fn daemon_liveness_line(liveness: DaemonLiveness) -> &'static str {
    match liveness {
        DaemonLiveness::Running => "daemon:      running",
        DaemonLiveness::NotRunning => "daemon:      not reachable (showing saved local state)",
    }
}

/// Add the CLI-only `daemon_running` annotation. Offline health is unknown
/// and is replaced with null rather than presenting a fabricated healthy state.
/// An error response has no result to annotate and passes through.
pub(crate) fn annotate_daemon_running(mut resp: Response, liveness: DaemonLiveness) -> Response {
    if let Some(serde_json::Value::Object(map)) = resp.result.as_mut() {
        if liveness == DaemonLiveness::NotRunning && map.contains_key("health") {
            map.insert("health".to_string(), serde_json::Value::Null);
        }
        map.insert(
            "daemon_running".to_string(),
            serde_json::Value::Bool(liveness == DaemonLiveness::Running),
        );
    }
    resp
}

/// What `daemon pause` / `daemon resume` print. Against a stopped daemon
/// the flag was written to the state files, which is real but takes effect
/// only at the next start, and "paused" alone read as if something running
/// had just stopped.
pub(crate) fn daemon_pause_line(paused: bool, liveness: DaemonLiveness) -> String {
    match (paused, liveness) {
        (true, DaemonLiveness::Running) => "paused".to_string(),
        (false, DaemonLiveness::Running) => "running".to_string(),
        (true, DaemonLiveness::NotRunning) => {
            "paused (daemon not reachable; recorded in local state)".to_string()
        }
        (false, DaemonLiveness::NotRunning) => {
            "not paused (daemon not reachable; recorded in local state)".to_string()
        }
    }
}

/// Render an IPC response for a human or for a script.
fn render(resp: Response, json: bool, table: impl FnOnce(&serde_json::Value)) -> Result<()> {
    if let Some(err) = resp.error {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema_version": "trace_commons.cli_error.v1",
                    "error": err.code,
                    "detail": err.message,
                }))?
            );
        }
        anyhow::bail!("{}: {}", err.code, err.message);
    }
    let result = resp.result.unwrap_or(serde_json::Value::Null);
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        table(&result);
    }
    Ok(())
}

/// Show what the daemon is doing and whether anything is wrong.
///
/// Goes through `daemon_call`, so the health line reports the *running*
/// daemon's real health. It used to be answered from a fresh
/// `DaemonShared::load`, whose `HealthState` is always
/// `HealthState::default()` -- `HealthState` is in-memory only and is never
/// persisted -- so this command printed `health: ok` unconditionally, even
/// while the daemon was refusing every upload.
pub fn daemon_status(store: &ConfigStore, json: bool) -> Result<()> {
    let (resp, liveness) = daemon_call_probed(store, "status", serde_json::json!({}))?;
    let resp = annotate_daemon_running(resp, liveness);
    render(resp, json, |v| {
        let health = &v["health"];
        println!("{}", daemon_liveness_line(liveness));
        println!(
            "logged in:   {}",
            if v["logged_in"] == true { "yes" } else { "no" }
        );
        println!(
            "paused:      {}",
            if v["paused"] == true { "yes" } else { "no" }
        );
        println!("pending:     {}", v["queue_depth"]);
        if liveness == DaemonLiveness::NotRunning {
            println!("health:      unknown (daemon not reachable)");
            return;
        }
        match health["last_error_label"].as_str() {
            Some(label) => println!(
                "health:      {label} (since {})",
                health["since"].as_str().unwrap_or("unknown")
            ),
            None => println!("health:      ok"),
        }
    })
}

pub fn daemon_pending(store: &ConfigStore, json: bool) -> Result<()> {
    let (resp, liveness) = daemon_call_probed(store, "list_pending", serde_json::json!({}))?;
    let resp = annotate_daemon_running(resp, liveness);
    render(resp, json, |v| {
        let empty = Vec::new();
        let entries = v["pending"].as_array().unwrap_or(&empty);
        if entries.is_empty() {
            println!("nothing waiting");
            return;
        }
        let rows: Vec<Vec<String>> = entries
            .iter()
            .map(|e| {
                vec![
                    e["entry_id"].as_str().unwrap_or("-").to_string(),
                    e["project_label"].as_str().unwrap_or("-").to_string(),
                    e["source"].as_str().unwrap_or("-").to_string(),
                    format!("{}", e["size_bytes"].as_u64().unwrap_or(0)),
                    e["discovered_at"].as_str().unwrap_or("-").to_string(),
                ]
            })
            .collect();
        let _ = print_table(
            &mut std::io::stdout(),
            &["ENTRY", "PROJECT", "SOURCE", "BYTES", "READY SINCE"],
            &rows,
        );
    })
}

pub fn daemon_preview(store: &ConfigStore, entry_id: &str, json: bool) -> Result<()> {
    let resp = daemon_call(
        store,
        "preview",
        serde_json::json!({ "entry_id": entry_id }),
    )?;
    render(resp, json, |v| {
        println!(
            "project: {}",
            v["entry"]["project_label"].as_str().unwrap_or("-")
        );
        println!("source:  {}", v["entry"]["source"].as_str().unwrap_or("-"));
        println!("bytes:   {}", v["would_send_bytes"]);
        println!(
            "hash:    {}",
            v["entry"]["session_hash"].as_str().unwrap_or("-")
        );
    })
}

/// Refuse an ambiguous or empty approve selector; `Some(message)` is the
/// error to surface, `None` means exactly one selector was given.
///
/// The daemon's `approve` accepts all three of `entry_id`, `all: true`, and
/// `project_id` at once and resolves the ambiguity with a documented
/// precedence (`all` > `project_id` > `entry_id`, see
/// `docs/contributor-daemon-ipc-v1_1.md`'s approve row). That precedence
/// exists for protocol robustness, not as something a human should have to
/// know to use this CLI safely -- so the CLI refuses here rather than
/// silently picking a winner and approving something other than what was
/// asked for.
fn approve_selector_error(
    entry_id: Option<&str>,
    all: bool,
    project: Option<&str>,
) -> Option<String> {
    let selected = [entry_id.is_some(), all, project.is_some()]
        .iter()
        .filter(|b| **b)
        .count();
    if selected == 1 {
        None
    } else {
        Some("give exactly one of: an entry id, --all, or --project <id>".to_string())
    }
}

/// Manual arg-slice parser used only to unit-test the approve selector rule
/// against CLI-shaped input without depending on the `clap::Parser` type
/// defined in the `trace-commons-contributor` binary (which this lib crate
/// does not, and should not, depend on). Recognizes `--all` and `--project
/// <id>`; anything else is treated as the positional entry id.
///
/// The parsed selectors are handed to [`daemon_approve`] itself, not to
/// [`approve_selector_error`] directly: what has to hold is that the command
/// an operator actually runs refuses to act, and a test that only exercises
/// the predicate would still pass if `daemon_approve` stopped consulting it.
/// An ambiguous selector bails before any socket is touched, so the store
/// here is never connected to anything.
#[cfg(test)]
fn approve_args_error(args: &[&str]) -> String {
    let mut entry_id = None;
    let mut all = false;
    let mut project = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "--all" => all = true,
            "--project" => {
                i += 1;
                project = args.get(i).copied();
            }
            other => entry_id = Some(other),
        }
        i += 1;
    }
    let (_dir, store) = crate::config::tests_support::temp_store();
    match daemon_approve(&store, entry_id, all, project, false) {
        Ok(()) => String::new(),
        Err(e) => e.to_string(),
    }
}

pub fn daemon_approve(
    store: &ConfigStore,
    entry_id: Option<&str>,
    all: bool,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    if let Some(err) = approve_selector_error(entry_id, all, project) {
        anyhow::bail!(err);
    }
    let params = if all {
        serde_json::json!({ "all": true })
    } else if let Some(project) = project {
        serde_json::json!({ "project_id": project })
    } else {
        serde_json::json!({ "entry_id": entry_id })
    };
    let resp = daemon_call(store, "approve", params)?;
    render(resp, json, |v| {
        println!("approved {}", v["approved"]);
        let flagged = v["flagged"].as_u64().unwrap_or(0);
        if flagged > 0 {
            println!("flagged {flagged}");
        }
        if let Some(redactions) = v["redactions"].as_object() {
            let total: u64 = redactions.values().filter_map(|c| c.as_u64()).sum();
            if total > 0 {
                println!("redactions {total}");
            }
        }
        let empty = Vec::new();
        let skipped = v["skipped"].as_array().unwrap_or(&empty);
        if !skipped.is_empty() {
            println!("skipped {}:", skipped.len());
            for s in skipped {
                println!(
                    "  {} ({})",
                    s["entry_id"].as_str().unwrap_or("-"),
                    s["reason_label"].as_str().unwrap_or("-"),
                );
            }
        }
    })
}

pub fn daemon_dismiss(store: &ConfigStore, entry_id: &str, json: bool) -> Result<()> {
    let resp = daemon_call(
        store,
        "dismiss",
        serde_json::json!({ "entry_id": entry_id }),
    )?;
    render(resp, json, |_| println!("dismissed"))
}

/// Withdraw one submitted trace, or every quarantined one at once.
///
/// `--all-quarantined` rather than a generic `--all-status <status>`:
/// "take back everything held for privacy review" is the realistic bulk
/// case this feature exists to answer (see
/// `docs/superpowers/specs/2026-08-08-trace-withdrawal-design.md`), and the
/// daemon's `withdraw_bulk` IPC method accepts other statuses if a future
/// caller needs them.
///
/// Withdrawal is authenticated by an account session, not this device's key.
/// When there is no live session the daemon answers
/// `account-session-required`, and that is turned into a specific "run
/// `account login`" instruction here rather than falling through to
/// `render`'s generic `code: message` bail, so a contributor is not left
/// staring at a bare error code with no idea what to do about it.
pub fn daemon_withdraw(
    store: &ConfigStore,
    submission_id: Option<&str>,
    all_quarantined: bool,
    json: bool,
) -> Result<()> {
    if !all_quarantined && submission_id.is_none() {
        anyhow::bail!("give a submission id, or --all-quarantined");
    }
    let (method, params) = if all_quarantined {
        (
            "withdraw_bulk",
            serde_json::json!({ "status": "quarantined" }),
        )
    } else {
        (
            "withdraw",
            serde_json::json!({ "submission_id": submission_id }),
        )
    };
    let resp = daemon_call(store, method, params)?;
    if let Some(err) = &resp.error {
        if err.code == ERR_UNAVAILABLE && err.message == ERR_ACCOUNT_SESSION_REQUIRED {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "schema_version": "trace_commons.cli_error.v1",
                        "error": err.code,
                        "detail": err.message,
                    }))?
                );
            }
            anyhow::bail!(
                "withdrawal needs your account, not just this device's key. Run \
                 `trace-commons-contributor account login` and try again."
            );
        }
    }
    render(resp, json, |v| {
        if all_quarantined {
            println!(
                "withdrawn {} quarantined trace(s); {} failed",
                v["withdrawn"], v["failed"]
            );
        } else {
            println!(
                "withdrawn: {}",
                v["distribution_reach"].as_str().unwrap_or("-")
            );
        }
    })
}

/// Read the local audit log: when autonomy was armed, when the queue was
/// bulk-approved, when consent scopes changed, when the NEAR AI notice was
/// acknowledged.
///
/// This log is the stated replacement for a removed terminal-only
/// restriction (see `daemon::audit`), and until this command existed it was
/// reachable only over IPC -- and no native application ships in this
/// branch. A replacement nobody can read is not a replacement.
pub fn daemon_audit(store: &ConfigStore, limit: usize, json: bool) -> Result<()> {
    let resp = daemon_call(store, "list_audit", serde_json::json!({ "limit": limit }))?;
    render(resp, json, |v| {
        let empty = Vec::new();
        let entries = v["entries"].as_array().unwrap_or(&empty);
        if entries.is_empty() {
            println!("nothing audited yet");
            return;
        }
        let rows: Vec<Vec<String>> = entries
            .iter()
            .map(|e| {
                vec![
                    e["at"].as_str().unwrap_or("-").to_string(),
                    e["action"].as_str().unwrap_or("-").to_string(),
                    e["project_label"].as_str().unwrap_or("-").to_string(),
                    e["detail"].as_str().unwrap_or("-").to_string(),
                ]
            })
            .collect();
        let _ = print_table(
            &mut std::io::stdout(),
            &["WHEN", "ACTION", "PROJECT", "DETAIL"],
            &rows,
        );
    })
}

pub fn daemon_pause(store: &ConfigStore, pause: bool, json: bool) -> Result<()> {
    let (resp, liveness) = daemon_call_probed(
        store,
        if pause { "pause" } else { "resume" },
        serde_json::json!({}),
    )?;
    let resp = annotate_daemon_running(resp, liveness);
    render(resp, json, |v| {
        println!("{}", daemon_pause_line(v["paused"] == true, liveness));
    })
}

pub fn daemon_projects(store: &ConfigStore, json: bool) -> Result<()> {
    let (resp, liveness) = daemon_call_probed(store, "list_projects", serde_json::json!({}))?;
    let resp = annotate_daemon_running(resp, liveness);
    render(resp, json, |v| {
        let empty = Vec::new();
        let projects = v["projects"].as_array().unwrap_or(&empty);
        if projects.is_empty() {
            println!("no projects known yet; everything defaults to notify-only");
            return;
        }
        // `list_projects` reports discovered-but-unruled projects too, so
        // the mode column alone would not say whether a `notify_only` row
        // is a decision the contributor made or just the default in force.
        // The third column says which.
        let rows: Vec<Vec<String>> = projects
            .iter()
            .map(|p| {
                vec![
                    p["project_label"].as_str().unwrap_or("-").to_string(),
                    p["mode"].as_str().unwrap_or("-").to_string(),
                    if p["configured"].as_bool().unwrap_or(true) {
                        "configured".to_string()
                    } else {
                        "discovered".to_string()
                    },
                ]
            })
            .collect();
        let _ = print_table(
            &mut std::io::stdout(),
            &["PROJECT", "MODE", "SOURCE"],
            &rows,
        );
    })
}

/// Parse the CLI's short mode words into policy modes.
pub(crate) fn parse_project_mode(s: &str) -> Result<ProjectMode> {
    match s {
        "auto" | "auto_upload" => Ok(ProjectMode::AutoUpload),
        "notify" | "notify_only" => Ok(ProjectMode::NotifyOnly),
        "ignore" => Ok(ProjectMode::Ignore),
        other => anyhow::bail!("unknown mode {other}: expected auto, notify, or ignore"),
    }
}

/// Resolve a `daemon project` path argument into a policy key.
///
/// The watcher keys policy off the session's *recorded* working directory,
/// which is always absolute and fully resolved. A relative path, a trailing
/// slash, a `.`, or a path crossing a symlink produces a key that matches
/// no session at all -- and the command still printed success. The
/// dangerous direction is `--mode ignore` silently not applying, so the
/// path is resolved against the real filesystem here, exactly as
/// `discover_filtered` already does for `submit --project`.
///
/// The locked unknown-cwd bucket is a sentinel, not a path, and is passed
/// through untouched so `policy::set_mode` can refuse to arm it by name.
fn resolve_project_key(path: &Path) -> Result<String> {
    let raw = path.to_string_lossy().to_string();
    if raw == crate::daemon::policy::UNKNOWN_PROJECT_KEY {
        return Ok(raw);
    }
    let resolved = std::fs::canonicalize(path)
        .with_context(|| format!("resolving project path {} (does it exist?)", path.display()))?;
    Ok(resolved.to_string_lossy().to_string())
}

/// The `include_backlog` parameter `daemon project` sends for its flags.
///
/// Neither flag sends none, so the daemon's default applies: a project that
/// moves into Automatic includes the sessions already waiting in it (owner
/// decision, 2026-10-19), and one already Automatic keeps whatever hold it
/// has. `--from-now` sends `false`, arming for new sessions only (K5).
/// `--include-backlog` sends `true`; it is kept for scripts written when the
/// default was from now. Both at once is a contradiction, and either one
/// means nothing outside `--mode auto`.
fn project_backlog_param(
    mode: ProjectMode,
    include_backlog: bool,
    from_now: bool,
) -> Result<Option<bool>> {
    if include_backlog && from_now {
        anyhow::bail!("--from-now and --include-backlog cannot be used together");
    }
    if mode != ProjectMode::AutoUpload {
        if include_backlog {
            anyhow::bail!("--include-backlog applies only to --mode auto");
        }
        if from_now {
            anyhow::bail!("--from-now applies only to --mode auto");
        }
        return Ok(None);
    }
    Ok(match (include_backlog, from_now) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    })
}

pub fn daemon_set_project(
    store: &ConfigStore,
    path: &Path,
    mode: &str,
    include_backlog: bool,
    from_now: bool,
    json: bool,
) -> Result<()> {
    let mode = parse_project_mode(mode)?;
    let backlog_param = project_backlog_param(mode, include_backlog, from_now)?;
    let key = resolve_project_key(path)?;
    // No `label` is sent. The daemon derives it from the key -- it ignores
    // any label a client supplies, because a caller-chosen string reaching
    // `list_projects` and `daemon-audit.jsonl` was an injection path into
    // both. This is the same bare basename the daemon will store;
    // disambiguation happens at render time (here, and in `daemon projects`
    // / the queue) against the current known-key set, so a stored label
    // never goes stale when a colliding project shows up later.
    // The daemon stores the key normalized (#992): case-folded on macOS and
    // Windows and walked up to the repository root. The label it derives is
    // that root's, in the case on disk, so derive it the same way here.
    let label = crate::daemon::policy::project_label_for(
        &crate::daemon::policy::display_path_for_key(&key).unwrap_or_else(|| key.clone()),
    );
    let resp = daemon_call(
        store,
        "set_project_mode",
        // Only when a flag asks: with none, the daemon's default decides
        // (see `project_backlog_param`).
        match backlog_param {
            Some(b) => {
                serde_json::json!({ "project_key": key, "mode": mode, "include_backlog": b })
            }
            None => serde_json::json!({ "project_key": key, "mode": mode }),
        },
    )?;
    // Ask the same daemon that just applied the edit what it now knows, so
    // the label shown is disambiguated against the authoritative known-key
    // set rather than against a private copy loaded from disk.
    let known_labels = daemon_call(store, "list_projects", serde_json::json!({}))
        .ok()
        .and_then(|r| r.result)
        .map(|v| {
            v["projects"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p["project_label"].as_str().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let display_label = known_labels
        .iter()
        .find(|l| l.as_str() == label || l.starts_with(&format!("{label} (")))
        .cloned()
        .unwrap_or_else(|| label.clone());

    // A key that matches nothing the daemon has ever seen is very likely a
    // typo, and a typo'd `--mode ignore` reads as "this project is now
    // silenced" while silencing nothing at all. Say so rather than printing
    // an unqualified success.
    let matches_nothing = daemon_call(store, "list_pending", serde_json::json!({}))
        .ok()
        .and_then(|r| r.result)
        .map(|v| {
            v["pending"]
                .as_array()
                .map(|a| {
                    !a.iter()
                        .any(|e| e["project_label"].as_str() == Some(display_label.as_str()))
                })
                .unwrap_or(true)
        })
        .unwrap_or(true);

    render(resp, json, |result| {
        println!(
            "{display_label}: {}",
            serde_json::to_string(&mode).unwrap_or_default()
        );
        // What the daemon actually did, from its reply: a project already
        // armed from now keeps its hold when re-set without a flag.
        if mode == ProjectMode::AutoUpload {
            if result["from_now"].as_bool() == Some(true) {
                println!(
                    "note: new sessions from this project are sent automatically; \
                     sessions already on disk wait for you (`daemon pending`). Pass \
                     --include-backlog to send them too."
                );
            } else {
                println!(
                    "note: sessions already waiting are sent too. Pass --from-now to \
                     send only new ones."
                );
            }
        }
        if matches_nothing {
            println!(
                "note: no session the daemon currently knows about comes from this \
                 project. If you meant an already-queued project, check `daemon \
                 pending` -- the mode applies to the session's recorded working \
                 directory, not to the directory you happen to be standing in."
            );
        }
    })
}

pub async fn daemon_history(
    store: &ConfigStore,
    limit: usize,
    refresh: bool,
    json: bool,
) -> Result<()> {
    if refresh {
        // Refreshing needs the network and an enrollment, so it happens here
        // rather than inside the request handler.
        refresh_history_cache(store).await?;
    }
    let resp = daemon_call(store, "list_history", serde_json::json!({ "limit": limit }))?;
    if json {
        // Emit history and rollup together so a caller gets one document.
        let rollup = daemon_call(store, "history_rollup", serde_json::json!({}))?;
        let out = serde_json::json!({
            "history": resp.result.unwrap_or(serde_json::Value::Null)["history"],
            "rollup": rollup.result.unwrap_or(serde_json::Value::Null),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    render(resp, false, |v| {
        let empty = Vec::new();
        let records = v["history"].as_array().unwrap_or(&empty);
        if records.is_empty() {
            println!("no contributions yet");
            return;
        }
        let rows: Vec<Vec<String>> = records
            .iter()
            .map(|r| {
                vec![
                    r["submitted_at"].as_str().unwrap_or("-").to_string(),
                    r["project_label"].as_str().unwrap_or("-").to_string(),
                    r["status"].as_str().unwrap_or("-").to_string(),
                    format!("{:.2}", r["credit_points_pending"].as_f64().unwrap_or(0.0)),
                    final_credit_cell(
                        r["credit_points_final"].as_f64().map(|f| f as f32),
                        r["credit_outcome_reason"].as_str(),
                    ),
                ]
            })
            .collect();
        let _ = print_table(
            &mut std::io::stdout(),
            &["WHEN", "PROJECT", "STATUS", "PENDING", "FINAL"],
            &rows,
        );
    })?;

    let rollup = daemon_call(store, "history_rollup", serde_json::json!({}))?;
    if let Some(v) = rollup.result {
        println!();
        println!(
            "this week: {} | this month: {} | all time: {}",
            v["week"]["accepted"].as_u64().unwrap_or(0)
                + v["week"]["submitted"].as_u64().unwrap_or(0)
                + v["week"]["quarantined"].as_u64().unwrap_or(0),
            v["month"]["accepted"].as_u64().unwrap_or(0)
                + v["month"]["submitted"].as_u64().unwrap_or(0)
                + v["month"]["quarantined"].as_u64().unwrap_or(0),
            v["all_time"]["accepted"].as_u64().unwrap_or(0)
                + v["all_time"]["submitted"].as_u64().unwrap_or(0)
                + v["all_time"]["quarantined"].as_u64().unwrap_or(0),
        );
        println!(
            "credit: {:.2} pending, {:.2} final",
            v["credit_pending"].as_f64().unwrap_or(0.0),
            v["credit_final"].as_f64().unwrap_or(0.0),
        );
        let quarantined = v["quarantined"].as_u64().unwrap_or(0);
        if quarantined > 0 {
            // Quarantine is "held for operator privacy review", not rejected.
            println!(
                "{quarantined} held for privacy review (not rejected; an operator \
                 has to look at these)"
            );
        }
        if let Some(t) = v["last_refreshed_at"].as_str() {
            println!("last refreshed {t}");
        } else {
            println!("never refreshed from the server; run with --refresh");
        }
    }
    Ok(())
}

/// Poll the server for submission status and rewrite the history cache.
async fn refresh_history_cache(store: &ConfigStore) -> Result<()> {
    let cfg = store
        .load_config()
        .context("loading contributor config")?
        .context("not logged in; run `login` first")?;
    let updates = submit::status(store, &cfg).await?;
    let receipts = store.load_receipts().context("loading receipts")?;
    let labels = {
        let queue = crate::daemon::queue::Queue::load(store)?;
        let mut m = std::collections::BTreeMap::new();
        for e in queue.all() {
            if let Some(id) = e.submission_id {
                // The opaque id beside the label: the key itself is a path
                // and never reaches a history record.
                m.insert(
                    id,
                    (
                        crate::daemon::policy::project_id_for(&e.project_key),
                        e.project_label.clone(),
                    ),
                );
            }
        }
        m
    };
    // Keep local withdrawals across the rebuild; see `history::join`.
    let previous = crate::daemon::history::HistoryCache::load(store).unwrap_or_default();
    let records = crate::daemon::history::join(&receipts, &updates, &labels, &previous, Utc::now());
    crate::daemon::history::HistoryCache::save(store, &records)
}

pub fn daemon_settings(store: &ConfigStore, set: &[String], json: bool) -> Result<()> {
    if set.is_empty() {
        let resp = daemon_call(store, "get_settings", serde_json::json!({}))?;
        return render(resp, json, |v| {
            println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
        });
    }
    let mut params = serde_json::Map::new();
    for pair in set {
        let (k, v) = pair
            .split_once('=')
            .with_context(|| format!("expected KEY=VALUE, got {pair}"))?;
        params.insert(k.to_string(), settings_set_value(k, v));
    }
    let resp = daemon_call(store, "set_settings", serde_json::Value::Object(params))?;
    render(resp, json, |v| {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    })
}

/// The JSON `daemon settings --set KEY=VALUE` sends for `value`: a
/// boolean, a number, or a string. An empty `claude_root` or `codex_root`
/// sends `null`, which clears the folder (`set_settings`); stored as an
/// empty string it would name no folder at all.
fn settings_set_value(key: &str, value: &str) -> serde_json::Value {
    if value.is_empty() && matches!(key, "claude_root" | "codex_root") {
        serde_json::Value::Null
    } else if let Ok(b) = value.parse::<bool>() {
        serde_json::Value::Bool(b)
    } else if let Ok(n) = value.parse::<u64>() {
        serde_json::Value::from(n)
    } else {
        serde_json::Value::String(value.to_string())
    }
}

pub fn daemon_install(store: &ConfigStore) -> Result<()> {
    crate::daemon::install::install(store)
}

pub fn daemon_uninstall() -> Result<()> {
    crate::daemon::install::uninstall()
}

/// The one human-readable line for each update outcome. A function rather
/// than inline `println!`s so it is testable without capturing stdout.
pub(crate) fn update_outcome_line(outcome: &crate::update::run::UpdateOutcome) -> String {
    use crate::update::run::UpdateOutcome;
    match outcome {
        UpdateOutcome::DeferredToWinget => format!(
            "winget installed this copy, so winget updates it:\n  {}",
            crate::update::source::WINGET_UPGRADE_COMMAND
        ),
        // Nothing was installed here either, but unlike winget we have no
        // idea how this copy got here (Homebrew, a distro package, a
        // read-only Nix path, `install.sh --dir`), so there is no single
        // command to point at.
        UpdateOutcome::DeferredUnrecognized => "this copy was not installed by \
            trace-commons-contributor's own updater, so it will not replace it; \
            update it the same way you installed it"
            .to_string(),
        UpdateOutcome::UpToDate { version } => format!("already up to date ({version})"),
        UpdateOutcome::NoArtifactForPlatform => {
            "no update is published for this platform yet".to_string()
        }
        UpdateOutcome::Staged { version } => format!(
            "{version} verified and staged; it is applied at the daemon's next start, \
             or now with `trace-commons-contributor update`"
        ),
        UpdateOutcome::Applied { version } => format!("installed {version}"),
        UpdateOutcome::QuiesceTimedOutStaged { version } => format!(
            "{version} verified and staged, but an upload is still in flight; \
             nothing was replaced. Try again shortly."
        ),
    }
}

/// The machine-readable name for each outcome, for `--json` callers.
fn update_outcome_kind(outcome: &crate::update::run::UpdateOutcome) -> &'static str {
    use crate::update::run::UpdateOutcome;
    match outcome {
        UpdateOutcome::DeferredToWinget => "deferred_to_winget",
        UpdateOutcome::DeferredUnrecognized => "deferred_unrecognized",
        UpdateOutcome::UpToDate { .. } => "up_to_date",
        UpdateOutcome::NoArtifactForPlatform => "no_artifact_for_platform",
        UpdateOutcome::Staged { .. } => "staged",
        UpdateOutcome::Applied { .. } => "applied",
        UpdateOutcome::QuiesceTimedOutStaged { .. } => "quiesce_timed_out_staged",
    }
}

/// Check for, verify, and install an update.
///
/// Verification is not optional and there is no flag that skips it: this tool
/// reads coding transcripts, so an updater that can be talked into installing
/// something unverified is worse than no updater.
///
/// Every outcome here -- including "nothing to do" ones like `UpToDate`,
/// `NoArtifactForPlatform`, and the two deferred variants -- is `Ok(())`, so
/// the process exits 0. Only an `UpdateError` (a verification, fetch, or
/// swap failure) is `Err`, which exits non-zero. That is the intended
/// distinction: declining to update because there is nothing to do is not a
/// failure, but failing to verify or apply one is.
pub async fn update(store: &ConfigStore, stage_only: bool, json: bool) -> Result<()> {
    use crate::update::run::{UpdateMode, check_and_install};

    let mode = if stage_only {
        UpdateMode::Stage
    } else {
        UpdateMode::Apply
    };
    let outcome = check_and_install(store, mode)
        .await
        // The error labels are fixed and carry no path, URL, or signature.
        .map_err(|e| anyhow::anyhow!("update refused: {e}"))?;

    if json {
        let version = match &outcome {
            crate::update::run::UpdateOutcome::UpToDate { version }
            | crate::update::run::UpdateOutcome::Staged { version }
            | crate::update::run::UpdateOutcome::Applied { version }
            | crate::update::run::UpdateOutcome::QuiesceTimedOutStaged { version } => {
                Some(version.clone())
            }
            crate::update::run::UpdateOutcome::DeferredToWinget
            | crate::update::run::UpdateOutcome::DeferredUnrecognized
            | crate::update::run::UpdateOutcome::NoArtifactForPlatform => None,
        };
        let out = serde_json::json!({
            "schema_version": "trace_commons.cli_update.v1",
            "outcome": update_outcome_kind(&outcome),
            "version": version,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        println!("{}", update_outcome_line(&outcome));
    }
    Ok(())
}

#[cfg(test)]
mod daemon_command_tests {
    use super::*;

    /// `--set claude_root=` clears the folder: it sends `null`, which
    /// `set_settings` takes as a clear, rather than an empty path. Any
    /// other value is sent as before (#2171 review 2, finding 4).
    #[test]
    fn an_empty_root_is_sent_as_a_clear() {
        use serde_json::json;
        assert_eq!(settings_set_value("claude_root", ""), json!(null));
        assert_eq!(settings_set_value("codex_root", ""), json!(null));
        assert_eq!(
            settings_set_value("claude_root", "/home/u/.claude"),
            json!("/home/u/.claude")
        );
        assert_eq!(settings_set_value("claude_root", "null"), json!("null"));
        assert_eq!(settings_set_value("managed_terminal", ""), json!(""));
        assert_eq!(settings_set_value("scrub_check", "true"), json!(true));
        assert_eq!(settings_set_value("quiescence_secs", "30"), json!(30));
    }

    #[test]
    fn project_mode_words_parse_to_policy_modes() {
        assert_eq!(parse_project_mode("auto").unwrap(), ProjectMode::AutoUpload);
        assert_eq!(
            parse_project_mode("auto_upload").unwrap(),
            ProjectMode::AutoUpload
        );
        assert_eq!(
            parse_project_mode("notify").unwrap(),
            ProjectMode::NotifyOnly
        );
        assert_eq!(parse_project_mode("ignore").unwrap(), ProjectMode::Ignore);
    }

    /// `daemon project --mode auto` sends no `include_backlog`, so the daemon
    /// default applies: a folder moving into Automatic includes its backlog.
    /// `--from-now` sends `false`, `--include-backlog` sends `true`, both
    /// together are refused, and either is refused outside `--mode auto`.
    #[test]
    fn the_backlog_flags_map_to_the_include_backlog_param() {
        let auto = ProjectMode::AutoUpload;
        assert_eq!(project_backlog_param(auto, false, false).unwrap(), None);
        assert_eq!(
            project_backlog_param(auto, false, true).unwrap(),
            Some(false)
        );
        assert_eq!(
            project_backlog_param(auto, true, false).unwrap(),
            Some(true)
        );
        let both = project_backlog_param(auto, true, true).unwrap_err();
        assert!(both.to_string().contains("--from-now"), "{both}");
        assert!(both.to_string().contains("--include-backlog"), "{both}");
        for mode in [ProjectMode::NotifyOnly, ProjectMode::Ignore] {
            assert_eq!(project_backlog_param(mode, false, false).unwrap(), None);
            let e = project_backlog_param(mode, false, true).unwrap_err();
            assert!(e.to_string().contains("--from-now"), "{e}");
            let e = project_backlog_param(mode, true, false).unwrap_err();
            assert!(e.to_string().contains("--include-backlog"), "{e}");
        }
    }

    #[test]
    fn an_unknown_mode_word_is_rejected_with_the_valid_ones_named() {
        let err = parse_project_mode("yolo").unwrap_err();
        assert!(err.to_string().contains("auto"), "{err}");
        assert!(err.to_string().contains("notify"), "{err}");
        assert!(err.to_string().contains("ignore"), "{err}");
    }

    #[test]
    fn arming_the_unknown_bucket_is_refused_from_the_cli_too() {
        // The terminal carve-out grants autonomy over real projects, not over
        // sessions whose project could not be identified.
        let (_d, store) = crate::config::tests_support::temp_store();
        let err = daemon_set_project(
            &store,
            std::path::Path::new(crate::daemon::policy::UNKNOWN_PROJECT_KEY),
            "auto",
            false,
            false,
            false,
        )
        .unwrap_err();
        assert!(err.to_string().contains("unknown-project"), "{err}");
    }

    #[test]
    fn approving_with_neither_an_id_nor_all_is_an_error() {
        let (_d, store) = crate::config::tests_support::temp_store();
        let err = daemon_approve(&store, None, false, None, false).unwrap_err();
        assert!(err.to_string().contains("--all"), "{err}");
    }

    #[test]
    fn approve_accepts_a_project_or_an_id_or_all_but_not_two_at_once() {
        let err = approve_args_error(&["--all", "--project", "proj_abc"]);
        assert!(
            err.contains("one of"),
            "ambiguous selection must be refused, got: {err}"
        );
    }

    #[test]
    fn setting_a_project_to_auto_from_the_cli_is_persisted() {
        let (_d, store) = crate::config::tests_support::temp_store();
        // Arming records the terms in force, so it needs a config, and
        // scopes the contributor chose.
        let mut cfg = unenrolled_preview_config();
        cfg.consent_scopes_chosen = Some(true);
        store.save_config(&cfg).unwrap();
        let project = tempfile::tempdir().unwrap();
        daemon_set_project(&store, project.path(), "auto", false, false, false).unwrap();
        // The key a session in that directory resolves to (#992).
        let key = crate::daemon::policy::project_key_for(Some(
            &std::fs::canonicalize(project.path())
                .unwrap()
                .to_string_lossy(),
        ));
        let policy = crate::daemon::policy::ProjectPolicy::load(&store).unwrap();
        assert_eq!(policy.resolve(&key), ProjectMode::AutoUpload);
    }

    #[test]
    fn a_project_path_is_canonicalized_before_it_becomes_a_policy_key() {
        // The watcher keys off the session's recorded cwd, which is always
        // absolute and resolved. A trailing slash, a `.`, or a symlinked
        // path produced a key matching no session at all -- and `--mode
        // ignore` still printed success while silencing nothing.
        let project = tempfile::tempdir().unwrap();
        let canonical = std::fs::canonicalize(project.path()).unwrap();

        let with_trailing_slash =
            std::path::PathBuf::from(format!("{}/", project.path().display()));
        assert_eq!(
            resolve_project_key(&with_trailing_slash).unwrap(),
            canonical.to_string_lossy()
        );

        let with_dot = project.path().join(".");
        assert_eq!(
            resolve_project_key(&with_dot).unwrap(),
            canonical.to_string_lossy()
        );
    }

    #[test]
    fn a_project_path_that_does_not_exist_is_an_error_rather_than_a_silent_no_op() {
        let missing = std::path::Path::new("/nonexistent-trace-commons-project-xyz");
        let err = resolve_project_key(missing).unwrap_err();
        assert!(err.to_string().contains("does it exist?"), "{err}");
    }

    #[test]
    fn logout_reports_no_daemon_when_none_is_running() {
        let (_d, store) = crate::config::tests_support::temp_store();
        assert_eq!(
            stop_running_daemon(&store).unwrap(),
            DaemonStopOutcome::NotRunning
        );
    }

    #[test]
    fn the_unknown_bucket_sentinel_is_not_treated_as_a_filesystem_path() {
        assert_eq!(
            resolve_project_key(std::path::Path::new(
                crate::daemon::policy::UNKNOWN_PROJECT_KEY
            ))
            .unwrap(),
            crate::daemon::policy::UNKNOWN_PROJECT_KEY
        );
    }

    #[test]
    fn a_winget_install_is_told_the_winget_command_and_nothing_else() {
        use crate::update::run::UpdateOutcome;
        let text = crate::commands::update_outcome_line(&UpdateOutcome::DeferredToWinget);
        assert!(
            text.contains("winget upgrade TraceCommons.Contributor"),
            "{text}"
        );
        // Never suggest a manual replacement to somebody whose package
        // manager owns the file: doing it would leave winget offering a
        // phantom upgrade forever.
        assert!(!text.contains("install.ps1"), "{text}");
    }

    #[test]
    fn an_unrecognized_install_is_not_told_to_run_winget() {
        use crate::update::run::UpdateOutcome;
        let text = crate::commands::update_outcome_line(&UpdateOutcome::DeferredUnrecognized);
        // Telling a Homebrew (or distro package, or Nix, or install.ps1
        // --dir) install to run `winget upgrade` would be actively wrong.
        assert!(!text.contains("winget"), "{text}");
        assert!(!text.to_lowercase().contains("install.ps1"), "{text}");
    }

    #[test]
    fn an_up_to_date_install_says_so_without_a_version_bump_claim() {
        use crate::update::run::UpdateOutcome;
        let text = crate::commands::update_outcome_line(&UpdateOutcome::UpToDate {
            version: "0.1.0".to_string(),
        });
        assert!(text.contains("0.1.0"), "{text}");
        assert!(!text.contains("installed"), "{text}");
    }

    #[test]
    fn a_quiesce_timeout_is_reported_as_staged_not_as_installed() {
        use crate::update::run::UpdateOutcome;
        let text = crate::commands::update_outcome_line(&UpdateOutcome::QuiesceTimedOutStaged {
            version: "0.2.0".to_string(),
        });
        assert!(text.contains("staged"), "{text}");
        assert!(!text.contains("installed"), "{text}");
    }

    #[test]
    fn an_applied_update_names_the_version_installed() {
        use crate::update::run::UpdateOutcome;
        let text = crate::commands::update_outcome_line(&UpdateOutcome::Applied {
            version: "0.2.0".to_string(),
        });
        assert!(text.contains("installed"), "{text}");
        assert!(text.contains("0.2.0"), "{text}");
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    /// #444: the score attestation already carries how much of each trace was
    /// actually scored, but `attest` prints the raw signed JWT -- a thing to
    /// hand a collector, not to read. `status` is what a contributor looks at,
    /// and it says nothing about coverage.
    ///
    /// The decode here is DISPLAY ONLY and deliberately does not verify the
    /// signature: this is the contributor reading their own scores back. The
    /// signature is what a collector checks, and that path is unchanged.
    #[test]
    fn coverage_is_read_from_the_attestation_for_display() {
        // payload segment only; header and signature are not inspected.
        let payload = serde_json::json!({
            "submissions": [
                {"submission_id": "11111111-1111-1111-1111-111111111111",
                 "coverage": {"coverage_state": "partial",
                              "chunks_scored": 16, "chunks_total": 2362}},
                {"submission_id": "22222222-2222-2222-2222-222222222222",
                 "coverage": {"coverage_state": "complete",
                              "chunks_scored": 4, "chunks_total": 4}},
                {"submission_id": "33333333-3333-3333-3333-333333333333",
                 "coverage": {"coverage_state": "partial_unknown_total",
                              "chunks_scored": 16}}
            ]
        });
        let jwt = fake_compact_jws(&payload);

        let lines = partial_coverage_lines(&jwt).expect("payload decodes");

        // Only the two partial ones are reported. A complete trace needs no
        // caveat, and one on every row would train people to skip the line.
        assert_eq!(lines.len(), 2, "got {lines:?}");

        let partial = &lines[0];
        assert!(partial.0.starts_with("11111111"));
        assert!(
            partial.1.contains("16") && partial.1.contains("2362"),
            "both numbers must be shown: {}",
            partial.1
        );

        let unknown = &lines[1];
        assert!(unknown.0.starts_with("33333333"));
        assert!(
            unknown.1.contains("16") && !unknown.1.contains("2362"),
            "an unknown total must not be fabricated: {}",
            unknown.1
        );
    }

    /// A malformed or unexpected attestation must not break `status`. Showing
    /// the submission table matters more than showing a coverage caveat.
    #[test]
    fn a_undecodable_attestation_yields_no_lines_rather_than_an_error() {
        assert!(partial_coverage_lines("not-a-jwt").is_none());
        assert!(partial_coverage_lines("").is_none());
        assert!(partial_coverage_lines("a.!!!notbase64!!!.c").is_none());
    }

    fn fake_compact_jws(payload: &serde_json::Value) -> String {
        use base64::Engine as _;
        let body = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(payload).expect("payload serializes"));
        format!("ignored-header.{body}.ignored-signature")
    }
}

#[cfg(test)]
mod submit_scope_tests {
    use super::*;

    // ---- Slice C: one-step submit, scoped by where you are ----------------

    fn a_ref(cwd: &str, project: &str, at: &str) -> SessionRef {
        SessionRef {
            source: crate::source::SOURCE_CLAUDE_CODE,
            declared_source: None,
            path: Path::new("/store/s.jsonl").to_path_buf(),
            project: Some(project.to_string()),
            cwd: Some(cwd.to_string()),
            started_at: Some(at.parse::<chrono::DateTime<Utc>>().unwrap()),
            size_bytes: 1024,
            group_modified_at: None,
            group_member_count: 1,
        }
    }

    #[test]
    fn bare_submit_defaults_the_project_filter_to_the_working_directory() {
        let cwd = Path::new("/Users/dev/code/myproj");
        let scope = resolve_submit_scope(
            &SubmitScopeInputs {
                all: false,
                project: None,
                json: false,
            },
            cwd,
            Some(Path::new("/Users/dev")),
        )
        .unwrap();
        assert_eq!(scope.as_deref(), Some(cwd));
    }

    #[test]
    fn an_explicit_project_wins_and_all_ignores_the_working_directory() {
        let cwd = Path::new("/Users/dev/code/myproj");
        let home = Some(Path::new("/Users/dev"));
        let explicit = Path::new("/Users/dev/code/other");
        assert_eq!(
            resolve_submit_scope(
                &SubmitScopeInputs {
                    all: false,
                    project: Some(explicit),
                    json: false,
                },
                cwd,
                home,
            )
            .unwrap()
            .as_deref(),
            Some(explicit)
        );
        assert_eq!(
            resolve_submit_scope(
                &SubmitScopeInputs {
                    all: true,
                    project: None,
                    json: false,
                },
                cwd,
                home,
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn bare_submit_refuses_at_home_and_names_all() {
        let home = Path::new("/Users/dev");
        let err = resolve_submit_scope(
            &SubmitScopeInputs {
                all: false,
                project: None,
                json: false,
            },
            home,
            Some(home),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--all"), "got: {err}");
    }

    #[test]
    fn bare_submit_refuses_at_a_filesystem_root() {
        let root = Path::new("/");
        let err = resolve_submit_scope(
            &SubmitScopeInputs {
                all: false,
                project: None,
                json: false,
            },
            root,
            Some(Path::new("/Users/dev")),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--all"), "got: {err}");
    }

    #[test]
    fn an_ancestor_of_home_is_refused_too() {
        // `/Users` is an ancestor of every session store under `/Users/dev`,
        // so it is the same unbounded sweep `$HOME` is.
        let err = resolve_submit_scope(
            &SubmitScopeInputs {
                all: false,
                project: None,
                json: false,
            },
            Path::new("/Users"),
            Some(Path::new("/Users/dev")),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--all"), "got: {err}");
    }

    #[test]
    fn json_submit_keeps_the_unscoped_default_and_never_refuses() {
        // Frozen: a collector driving --json must see today's behaviour.
        let home = Path::new("/Users/dev");
        for cwd in [Path::new("/Users/dev/code/myproj"), home, Path::new("/")] {
            assert_eq!(
                resolve_submit_scope(
                    &SubmitScopeInputs {
                        all: false,
                        project: None,
                        json: true,
                    },
                    cwd,
                    Some(home),
                )
                .unwrap(),
                None,
                "cwd {}",
                cwd.display()
            );
        }
    }

    #[test]
    fn a_subtree_scope_matches_children_and_not_siblings() {
        // The mechanism Slice C rests on: the scope is handed to the same
        // `--project` predicate, which has always matched a subtree.
        let scope = Path::new("/Users/dev/code/myproj");
        assert!(cwd_matches_project(
            Some("/Users/dev/code/myproj/crates/x"),
            None,
            Path::new("/store/s.jsonl"),
            scope,
        ));
        assert!(!cwd_matches_project(
            Some("/Users/dev/code/other"),
            None,
            Path::new("/store/s.jsonl"),
            scope,
        ));
    }

    #[test]
    fn the_summary_reports_count_projects_dates_and_granted_scopes() {
        let refs = vec![
            a_ref("/Users/dev/code/myproj", "myproj", "2026-08-20T10:00:00Z"),
            a_ref(
                "/Users/dev/code/myproj/api",
                "myproj",
                "2026-08-27T10:00:00Z",
            ),
        ];
        let text = submit_summary_lines(
            &refs,
            Some(Path::new("/Users/dev/code/myproj")),
            &["debugging_evaluation".to_string()],
        )
        .join("\n");
        assert!(text.contains('2'), "count missing: {text}");
        assert!(text.contains("myproj"), "projects missing: {text}");
        assert!(text.contains("2026-08-20"), "range start missing: {text}");
        assert!(text.contains("2026-08-27"), "range end missing: {text}");
        assert!(
            text.contains("debugging_evaluation"),
            "consent missing: {text}"
        );
    }

    #[test]
    fn the_summary_names_all_when_the_run_is_unscoped() {
        let refs = vec![a_ref(
            "/Users/dev/code/myproj",
            "myproj",
            "2026-08-20T10:00:00Z",
        )];
        let text = submit_summary_lines(&refs, None, &[]).join("\n");
        assert!(text.contains("everywhere"), "got: {text}");
    }

    #[test]
    fn the_confirm_defaults_to_no() {
        for answer in ["\n", "\n", "n\n", "no\n", "maybe\n", ""] {
            let mut out = Vec::new();
            assert!(
                !read_confirmation(&mut answer.as_bytes(), &mut out).unwrap(),
                "answer {answer:?} must not confirm"
            );
        }
    }

    #[test]
    fn the_confirm_accepts_y_and_yes() {
        for answer in ["y\n", "Y\n", "yes\n", "YES\n"] {
            let mut out = Vec::new();
            assert!(
                read_confirmation(&mut answer.as_bytes(), &mut out).unwrap(),
                "answer {answer:?} must confirm"
            );
        }
    }

    #[test]
    fn the_invite_comes_from_the_flag_or_the_environment_but_never_from_json() {
        assert_eq!(
            auto_enroll_invite(Some("https://issuer.example/onboard#A"), Some("ENV"), false),
            Some("https://issuer.example/onboard#A".to_string())
        );
        assert_eq!(
            auto_enroll_invite(None, Some("ENV"), false),
            Some("ENV".to_string())
        );
        assert_eq!(auto_enroll_invite(None, Some(""), false), None);
        assert_eq!(auto_enroll_invite(None, None, false), None);
        // --json is frozen: no auto-enroll path at all.
        assert_eq!(
            auto_enroll_invite(Some("https://issuer.example/onboard#A"), Some("ENV"), true),
            None
        );
    }

    #[test]
    fn json_submit_never_reaches_the_new_summary_prompt() {
        // Frozen: every invocation in docs/collector-integration.md.
        assert_eq!(
            submit_selection_mode(false, false, false, true),
            SubmitSelectionMode::Picker
        );
        assert_eq!(
            submit_selection_mode(false, true, false, true),
            SubmitSelectionMode::All
        );
        // Frozen too: `--json --all` never read stdin, and a programmatic
        // caller has nobody to answer a picker. Under `--json` alone, `--all`
        // keeps implying `--yes`.
        assert_eq!(
            submit_selection_mode(true, false, false, true),
            SubmitSelectionMode::All
        );
    }

    #[test]
    fn the_summary_is_the_default_and_only_yes_and_pick_bypass_it() {
        assert_eq!(
            submit_selection_mode(false, false, false, false),
            SubmitSelectionMode::Summary
        );
        assert_eq!(
            submit_selection_mode(false, true, false, false),
            SubmitSelectionMode::All
        );
        assert_eq!(
            submit_selection_mode(false, false, true, false),
            SubmitSelectionMode::Picker
        );
    }

    #[test]
    fn all_widens_the_scope_and_still_asks() {
        // `--all` says "every session on this machine", which is the batch
        // that most needs a look before it uploads. It used to be treated as
        // `--yes` and skipped the y/N summary.
        assert_eq!(
            submit_selection_mode(true, false, false, false),
            SubmitSelectionMode::Summary
        );
        assert_eq!(
            submit_selection_mode(true, true, false, false),
            SubmitSelectionMode::All
        );
        assert_eq!(
            submit_selection_mode(true, false, true, false),
            SubmitSelectionMode::Picker
        );
    }
}

#[cfg(test)]
mod logout_tests {
    use super::*;
    use crate::config::tests_support::temp_store;

    // `logout` wiped receipts, history, the audit log and the device key
    // with no confirmation. It now lists what goes and asks, unless --yes.

    fn a_populated_store() -> (tempfile::TempDir, ConfigStore) {
        let (dir, store) = temp_store();
        store.save_device_key(b"not-a-real-key").unwrap();
        for _ in 0..3 {
            store
                .append_receipt(&crate::config::Receipt {
                    submission_id: uuid::Uuid::new_v4(),
                    session_hash: "abc".to_string(),
                    source: "claude-code".to_string(),
                    submitted_at: Utc::now(),
                    status: "accepted".to_string(),
                    approved_unattended: None,
                    approved_verdict: None,
                    uploaded_bytes: None,
                })
                .unwrap();
        }
        let row = serde_json::json!({
            "submission_id": uuid::Uuid::new_v4(),
            "submitted_at": Utc::now(),
            "project_label": "p",
            "source": "claude-code",
            "session_hash": "abc",
            "status": "accepted",
            "consent_scopes": [],
            "credit_points_pending": 0.0,
            "credit_points_final": null,
            "explanations": [],
            "last_refreshed_at": null,
        });
        let body = format!("{row}\n{row}\n");
        store
            .write_daemon_file(crate::config::DAEMON_HISTORY_FILE, body.as_bytes())
            .unwrap();
        (dir, store)
    }

    #[test]
    fn the_inventory_counts_what_will_go() {
        let (_d, store) = a_populated_store();
        assert_eq!(
            logout_inventory(&store),
            LogoutInventory {
                pending: Some(0),
                approved_not_uploaded: Some(0),
                approved_envelopes: Some(0),
                receipts: 3,
                history_rows: 2,
                device_key: true,
                account_session: false,
            }
        );
        let (_d, empty) = temp_store();
        assert_eq!(
            logout_inventory(&empty),
            LogoutInventory {
                pending: Some(0),
                approved_not_uploaded: Some(0),
                approved_envelopes: Some(0),
                receipts: 0,
                history_rows: 0,
                device_key: false,
                account_session: false,
            }
        );
    }

    #[test]
    fn inventory_counts_pending_and_approved_work_before_deletion() {
        let (_d, store) = temp_store();
        let mut rows = Vec::new();
        for state in ["pending", "approved", "uploading", "uploaded", "expired"] {
            let row = serde_json::json!({
                "entry_id": uuid::Uuid::new_v4(), "session_hash": "sha256:test",
                "source": "trajectory", "project_key": "private-project",
                "project_label": "private-label", "path": "private-source",
                "size_bytes": 1, "discovered_at": "2026-09-05T00:00:00Z",
                "state": state, "attempts": 0
            });
            let _: crate::daemon::queue::QueueEntry = serde_json::from_value(row.clone()).unwrap();
            rows.push(row.to_string());
        }
        store
            .write_daemon_file(crate::config::DAEMON_QUEUE_FILE, rows.join("\n").as_bytes())
            .unwrap();
        let inv = logout_inventory(&store);
        assert_eq!(inv.pending, Some(1));
        assert_eq!(inv.approved_not_uploaded, Some(2));
        let summary = logout_summary_lines(&inv).join("\n");
        assert!(!summary.contains("private-"));
    }

    #[test]
    fn unreadable_queue_is_unknown_and_orphaned_envelopes_are_counted() {
        let (_d, store) = temp_store();
        store
            .write_daemon_file(crate::config::DAEMON_QUEUE_FILE, b"broken\n")
            .unwrap();
        store
            .write_daemon_file("daemon-approved-envelope-orphan.json", b"{}")
            .unwrap();
        let inv = logout_inventory(&store);
        assert_eq!(inv.pending, None);
        assert_eq!(inv.approved_not_uploaded, None);
        assert_eq!(inv.approved_envelopes, Some(1));
        assert!(
            logout_summary_lines(&inv)
                .join("\n")
                .contains("unknown (unreadable state)")
        );
    }

    #[test]
    fn the_summary_names_the_counts_the_key_and_what_stays() {
        let text = logout_summary_lines(&LogoutInventory {
            pending: Some(4),
            approved_not_uploaded: Some(2),
            approved_envelopes: Some(3),
            receipts: 3,
            history_rows: 2,
            device_key: true,
            account_session: true,
        })
        .join("\n");
        assert!(text.contains("4 queued session"));
        assert!(text.contains("2 approved but not confirmed uploaded"));
        assert!(text.contains("3 stored approved envelope"));
        assert!(text.contains("auto-upload opt-ins"));
        assert!(text.contains("source session files still exist"));
        assert!(text.contains("3 receipt"), "got: {text}");
        assert!(text.contains("2 history"), "got: {text}");
        assert!(text.contains("device key"), "got: {text}");
        assert!(text.contains("audit"), "got: {text}");
        assert!(text.contains("stay on the server"), "got: {text}");
        assert!(text.contains("daemon withdraw"), "got: {text}");
        assert!(text.contains("account session"), "got: {text}");
    }

    #[tokio::test]
    async fn a_closed_stdin_or_no_leaves_everything_in_place() {
        for answer in ["", "\n", "n\n", "no\n"] {
            let (_d, store) = a_populated_store();
            let mut out = Vec::new();
            assert!(
                logout_with(&store, false, &mut answer.as_bytes(), &mut out, None)
                    .await
                    .is_err()
            );
            let text = String::from_utf8(out).unwrap();
            assert!(text.contains("[y/N]"), "answer {answer:?}: {text}");
            assert!(
                text.contains("nothing removed"),
                "answer {answer:?}: {text}"
            );
            assert!(store.device_key_path().exists(), "answer {answer:?}");
            assert_eq!(store.load_receipts().unwrap().len(), 3);
        }
    }

    #[tokio::test]
    async fn yes_on_stdin_wipes() {
        let (_d, store) = a_populated_store();
        let mut out = Vec::new();
        logout_with(&store, false, &mut "y\n".as_bytes(), &mut out, None)
            .await
            .unwrap();
        assert!(!store.device_key_path().exists());
        assert_eq!(store.load_receipts().unwrap().len(), 0);
        assert!(String::from_utf8(out).unwrap().contains("logged out"));
    }

    #[tokio::test]
    async fn the_yes_flag_skips_the_prompt() {
        let (_d, store) = a_populated_store();
        let mut out = Vec::new();
        // A closed stdin, so any attempt to prompt would read as "no".
        logout_with(&store, true, &mut "".as_bytes(), &mut out, None)
            .await
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains("[y/N]"), "got: {text}");
        assert!(!store.device_key_path().exists());
        assert_eq!(store.load_receipts().unwrap().len(), 0);
    }
}

#[cfg(test)]
mod daemon_liveness_tests {
    use super::*;

    // `daemon status` used to answer identically whether it had asked a
    // running daemon or loaded the state files itself, and printed
    // `health: ok` beside `logged in: no` on a machine with no daemon at
    // all. The first line now says which it was.

    #[test]
    fn the_status_first_line_says_whether_a_daemon_answered() {
        assert_eq!(
            daemon_liveness_line(DaemonLiveness::Running),
            "daemon:      running"
        );
        assert_eq!(
            daemon_liveness_line(DaemonLiveness::NotRunning),
            "daemon:      not reachable (showing saved local state)"
        );
    }

    #[test]
    fn json_status_gains_daemon_running_without_touching_existing_fields() {
        let resp = Response::ok(1, serde_json::json!({"logged_in": false, "paused": true}));
        let v = annotate_daemon_running(resp, DaemonLiveness::NotRunning)
            .result
            .unwrap();
        assert_eq!(v["daemon_running"], false);
        assert_eq!(v["logged_in"], false);
        assert_eq!(v["paused"], true);
        assert_eq!(v.as_object().unwrap().len(), 3);

        let resp = Response::ok(1, serde_json::json!({}));
        let v = annotate_daemon_running(resp, DaemonLiveness::Running)
            .result
            .unwrap();
        assert_eq!(v["daemon_running"], true);
    }

    #[test]
    fn offline_health_is_unknown_but_live_health_is_preserved() {
        let health = serde_json::json!({"last_error_label": null});
        for liveness in [DaemonLiveness::Running, DaemonLiveness::NotRunning] {
            let response = Response::ok(1, serde_json::json!({"health": health}));
            let value = annotate_daemon_running(response, liveness).result.unwrap();
            assert_eq!(
                value["health"],
                if liveness == DaemonLiveness::Running {
                    health.clone()
                } else {
                    serde_json::Value::Null
                }
            );
        }
    }

    #[test]
    fn an_error_response_is_left_alone() {
        let resp = Response::err(1, "nope", "no");
        let out = annotate_daemon_running(resp, DaemonLiveness::Running);
        assert!(out.result.is_none());
        assert_eq!(out.error.unwrap().code, "nope");
    }

    #[test]
    fn pause_and_resume_say_when_they_only_primed_the_next_start() {
        assert_eq!(daemon_pause_line(true, DaemonLiveness::Running), "paused");
        assert_eq!(daemon_pause_line(false, DaemonLiveness::Running), "running");
        assert_eq!(
            daemon_pause_line(true, DaemonLiveness::NotRunning),
            "paused (daemon not reachable; recorded in local state)"
        );
        assert_eq!(
            daemon_pause_line(false, DaemonLiveness::NotRunning),
            "not paused (daemon not reachable; recorded in local state)"
        );
    }
}

/// Explicit local lifecycle operations, separate from server withdrawal.
pub fn daemon_token_storage(
    store: &ConfigStore,
    cleanup: bool,
    discard: bool,
    confirmed: bool,
    json: bool,
) -> Result<()> {
    anyhow::ensure!(!discard || confirmed, "discard requires --confirm");
    let method = if discard {
        "discard_token_reviews"
    } else if cleanup {
        "remove_token_local_copies"
    } else {
        "token_storage_status"
    };
    let response = daemon_call(store, method, serde_json::json!({"confirmed":confirmed}))?;
    render(response, json, |value| {
        if let Some(line) = value.get("state_line").and_then(serde_json::Value::as_str) {
            println!("{line}");
        }
        if let Some(line) = value.get("scope_note").and_then(serde_json::Value::as_str) {
            println!("{line}");
        }
    })
}

pub async fn account_redeem(
    store: &ConfigStore,
    code: &str,
    key: uuid::Uuid,
    json: bool,
) -> Result<()> {
    let cfg = store
        .load_config()?
        .context("account-enrollment-required")?;
    let operation = crate::account_contribution::Operation::open(store, &cfg).await?;
    let status = operation.redeem_and_status(code, key).await?;
    print_account_status(
        serde_json::json!({"schema_version":"trace_commons.account_status.v1", "signed_in":true, "expires_at":operation.expires_at, "contribution_status":status}),
        json,
    )
}

// ---------------------------------------------------------------------------
// `unenroll` and `consent scopes`
// ---------------------------------------------------------------------------

/// One daemon request, as `daemon_call` answers it. A parameter so the two
/// commands below can be tested against a recording daemon.
pub(crate) type DaemonCaller<'a> = &'a mut dyn FnMut(&str, serde_json::Value) -> Result<Response>;

/// Remove this Mac's enrollment through the daemon (`unenroll`). Asks first
/// unless `yes`; a non-interactive session must pass `--yes`.
pub fn unenroll(store: &ConfigStore, yes: bool, json: bool) -> Result<()> {
    if !yes && !std::io::stdin().is_terminal() {
        anyhow::bail!("unenroll requires confirmation; use --yes in non-interactive mode");
    }
    unenroll_with(
        yes,
        json,
        &mut std::io::stdin(),
        &mut std::io::stdout(),
        &mut |method, params| daemon_call(store, method, params),
    )
}

/// What `unenroll` is about to do, for the confirmation. The core has no
/// words for this, so these follow `logout`'s summary.
pub(crate) fn unenroll_summary_lines() -> [&'static str; 3] {
    [
        concat!(
            "about to unenroll ",
            crate::this_computer!(),
            ": its contributor config, device key and account session are deleted here."
        ),
        "nothing is sent to the server: the account stays, and submitted traces stay where they are.",
        "approved sessions not yet sent go back to waiting; history, receipts, settings and folder rules stay.",
    ]
}

/// `unenroll` over explicit streams and an explicit daemon, so the
/// confirmation and the call are testable.
pub(crate) fn unenroll_with(
    yes: bool,
    json: bool,
    reader: &mut impl std::io::Read,
    writer: &mut impl std::io::Write,
    call: DaemonCaller<'_>,
) -> Result<()> {
    if !yes {
        for line in unenroll_summary_lines() {
            writeln!(writer, "{line}").context("writing unenroll summary")?;
        }
        if !read_yes_no(
            concat!("unenroll ", crate::this_computer!(), "? [y/N] "),
            reader,
            writer,
        )? {
            writeln!(writer, "unenroll cancelled; nothing removed")
                .context("writing unenroll outcome")?;
            anyhow::bail!("unenroll cancelled; nothing removed");
        }
    }
    let resp = call("unenroll", serde_json::json!({}))?;
    render_into(resp, json, writer, |v, w| {
        if v["removed"] == true {
            writeln!(
                w,
                concat!(
                    "unenrolled; ",
                    crate::this_computer!(),
                    " is no longer enrolled"
                )
            )?;
            let returned = v["approvals_returned"].as_u64().unwrap_or(0);
            if returned > 0 {
                writeln!(w, "{returned} approved session(s) went back to waiting")?;
            }
        } else {
            writeln!(w, "not enrolled; nothing to remove")?;
        }
        Ok(())
    })
}

/// `render`, onto `writer`.
fn render_into<W: std::io::Write>(
    resp: Response,
    json: bool,
    writer: &mut W,
    table: impl FnOnce(&serde_json::Value, &mut W) -> std::io::Result<()>,
) -> Result<()> {
    if let Some(err) = resp.error {
        if json {
            writeln!(
                writer,
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "schema_version": "trace_commons.cli_error.v1",
                    "error": err.code,
                    "detail": err.message,
                }))?
            )?;
        }
        anyhow::bail!("{}: {}", err.code, err.message);
    }
    let result = resp.result.unwrap_or(serde_json::Value::Null);
    if json {
        writeln!(writer, "{}", serde_json::to_string_pretty(&result)?)?;
    } else {
        table(&result, writer)?;
    }
    Ok(())
}

/// Choose the consent scopes (`set_consent_scopes`), from `--scopes` or the
/// core's consent menu. Recorded as the person's choice, which lifts the
/// consent hold a `login --default` or headless enrollment leaves.
pub fn consent_scopes(store: &ConfigStore, scopes: Option<&str>, json: bool) -> Result<()> {
    let interactive = std::io::stdin().is_terminal();
    consent_scopes_with(
        scopes,
        interactive,
        json,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout(),
        &mut |method, params| daemon_call(store, method, params),
    )
}

/// `consent scopes` over explicit streams and an explicit daemon.
///
/// The request always names the floor scope, even when nothing else was
/// ticked: `set_consent_scopes` records a choice only for a non-empty list,
/// and answering no to every optional use is a choice.
pub(crate) fn consent_scopes_with(
    scopes: Option<&str>,
    interactive: bool,
    json: bool,
    reader: &mut impl std::io::BufRead,
    writer: &mut impl std::io::Write,
    call: DaemonCaller<'_>,
) -> Result<()> {
    let options = crate::daemon::enroll::consent_options();
    let chosen = match scopes {
        Some(csv) => {
            let names: Vec<String> = csv.split(',').map(|s| s.trim().to_string()).collect();
            validate_scopes(&names).context("invalid --scopes value")?
        }
        None if interactive => prompt_consent_scopes(&options, reader, writer)?,
        // Nobody to ask, and choosing for the person is what the consent
        // hold exists to prevent.
        None => anyhow::bail!("consent scopes needs --scopes when not run in a terminal"),
    };
    let resp = call(
        "set_consent_scopes",
        serde_json::json!({ "scopes": chosen }),
    )?;
    render_into(resp, json, writer, |v, w| {
        writeln!(
            w,
            "{}:",
            crate::first_run_copy::first_run_copy().uses.eyebrow
        )?;
        let saved = v["consent_scopes"].as_array().cloned().unwrap_or_default();
        for scope in options["scopes"].as_array().into_iter().flatten() {
            if saved.contains(&scope["name"]) {
                writeln!(w, "  {}", scope["title"].as_str().unwrap_or_default())?;
            }
        }
        Ok(())
    })
}

/// The consent menu in the core's words (`consent_options`): each scope's
/// title, tag and description, and one y/N per optional scope. The floor
/// scope is shown and not asked. Only an explicit yes is a yes.
fn prompt_consent_scopes(
    options: &serde_json::Value,
    reader: &mut impl std::io::BufRead,
    writer: &mut impl std::io::Write,
) -> Result<Vec<String>> {
    writeln!(
        writer,
        "{}",
        crate::first_run_copy::first_run_copy().uses.eyebrow
    )?;
    let mut names = Vec::new();
    for scope in options["scopes"].as_array().into_iter().flatten() {
        let title = scope["title"].as_str().unwrap_or_default();
        let tag = scope["tag"].as_str().unwrap_or_default();
        let description = scope["description"].as_str().unwrap_or_default();
        writeln!(writer, "  {title}  [{tag}]")?;
        writeln!(writer, "      {description}")?;
        if scope["always_on"] == true {
            continue;
        }
        write!(writer, "  [y/N] ")?;
        writer.flush()?;
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let answer = line.trim();
        if answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes") {
            if let Some(name) = scope["name"].as_str() {
                names.push(name.to_string());
            }
        }
    }
    // Adds the floor scope and orders the list as the protocol does.
    validate_scopes(&names)
}

#[cfg(test)]
mod enrollment_command_tests {
    use super::*;
    use crate::daemon::ipc::ERR_BUSY;

    /// A daemon that records every call and answers each with `answer`.
    fn recorder<'a>(
        calls: &'a mut Vec<(String, serde_json::Value)>,
        answer: impl Fn(&str, &serde_json::Value) -> Response + 'a,
    ) -> impl FnMut(&str, serde_json::Value) -> Result<Response> + 'a {
        move |method, params| {
            let response = answer(method, &params);
            calls.push((method.to_string(), params));
            Ok(response)
        }
    }

    fn ok(v: serde_json::Value) -> Response {
        Response::ok(1, v)
    }

    #[test]
    fn unenroll_with_yes_calls_the_daemon_without_asking() {
        let mut calls = Vec::new();
        let mut out = Vec::new();
        unenroll_with(
            true,
            false,
            &mut std::io::empty(),
            &mut out,
            &mut recorder(&mut calls, |_, _| {
                ok(serde_json::json!({"unenrolled": true, "removed": true, "approvals_returned": 0}))
            }),
        )
        .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "unenroll");
        let printed = String::from_utf8(out).unwrap();
        assert!(!printed.contains("[y/N]"), "{printed}");
    }

    #[test]
    fn unenroll_asks_and_a_yes_calls_the_daemon() {
        let mut calls = Vec::new();
        let mut out = Vec::new();
        unenroll_with(
            false,
            false,
            &mut std::io::Cursor::new(b"y\n".to_vec()),
            &mut out,
            &mut recorder(&mut calls, |_, _| {
                ok(serde_json::json!({"unenrolled": true, "removed": true, "approvals_returned": 2}))
            }),
        )
        .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "unenroll");
        let printed = String::from_utf8(out).unwrap();
        assert!(printed.contains("[y/N]"), "{printed}");
    }

    #[test]
    fn unenroll_declined_or_closed_stdin_calls_nothing() {
        for input in [&b"n\n"[..], &b""[..]] {
            let mut calls = Vec::new();
            let r = unenroll_with(
                false,
                false,
                &mut std::io::Cursor::new(input.to_vec()),
                &mut Vec::new(),
                &mut recorder(&mut calls, |_, _| ok(serde_json::json!({}))),
            );
            assert!(r.is_err());
            assert!(calls.is_empty(), "a no is a no: {input:?}");
        }
    }

    #[test]
    fn unenroll_reports_a_refusal_as_an_error() {
        let mut calls = Vec::new();
        let r = unenroll_with(
            true,
            false,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut recorder(&mut calls, |_, _| {
                Response::err(1, ERR_BUSY, crate::daemon::unenroll::ERR_UPLOAD_IN_FLIGHT)
            }),
        );
        assert!(
            r.unwrap_err()
                .to_string()
                .contains(crate::daemon::unenroll::ERR_UPLOAD_IN_FLIGHT)
        );
    }

    #[test]
    fn explicit_scopes_are_sent_with_the_floor_scope() {
        let mut calls = Vec::new();
        consent_scopes_with(
            Some("model_training"),
            false,
            false,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut recorder(&mut calls, |_, p| {
                ok(serde_json::json!({"consent_scopes": p["scopes"].clone()}))
            }),
        )
        .unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "set_consent_scopes");
        assert_eq!(
            calls[0].1["scopes"],
            serde_json::json!(["debugging_evaluation", "model_training"])
        );
    }

    #[test]
    fn an_unknown_scope_is_refused_before_the_daemon_is_asked() {
        let mut calls = Vec::new();
        let r = consent_scopes_with(
            Some("training"),
            false,
            false,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut recorder(&mut calls, |_, _| ok(serde_json::json!({}))),
        );
        assert!(r.is_err());
        assert!(calls.is_empty());
    }

    /// Answering no to everything is still a choice: the floor scope is
    /// named in the request, so the daemon records it as one.
    #[test]
    fn the_menu_shows_the_cores_words_and_a_floor_only_answer_names_the_floor() {
        let mut calls = Vec::new();
        let mut out = Vec::new();
        consent_scopes_with(
            None,
            true,
            false,
            &mut std::io::Cursor::new(b"n\nn\nn\nn\n".to_vec()),
            &mut out,
            &mut recorder(&mut calls, |_, p| {
                ok(serde_json::json!({"consent_scopes": p["scopes"].clone()}))
            }),
        )
        .unwrap();
        assert_eq!(
            calls[0].1["scopes"],
            serde_json::json!(["debugging_evaluation"])
        );
        let printed = String::from_utf8(out).unwrap();
        assert!(printed.contains(crate::first_run_copy::first_run_copy().uses.eyebrow));
        for scope in crate::daemon::enroll::consent_options()["scopes"]
            .as_array()
            .unwrap()
        {
            assert!(
                printed.contains(scope["title"].as_str().unwrap()),
                "{printed}"
            );
            assert!(printed.contains(scope["description"].as_str().unwrap()));
            assert!(printed.contains(scope["tag"].as_str().unwrap()));
            // The wire name is never shown.
            assert!(!printed.contains(scope["name"].as_str().unwrap()));
        }
    }

    #[test]
    fn the_menu_sends_what_was_ticked() {
        let mut calls = Vec::new();
        consent_scopes_with(
            None,
            true,
            false,
            // benchmark, ranking, training, attribution
            &mut std::io::Cursor::new(b"y\nn\nyes\nn\n".to_vec()),
            &mut Vec::new(),
            &mut recorder(&mut calls, |_, p| {
                ok(serde_json::json!({"consent_scopes": p["scopes"].clone()}))
            }),
        )
        .unwrap();
        assert_eq!(
            calls[0].1["scopes"],
            serde_json::json!(["debugging_evaluation", "benchmark_only", "model_training"])
        );
    }

    #[test]
    fn without_a_terminal_scopes_must_be_named() {
        let mut calls = Vec::new();
        let r = consent_scopes_with(
            None,
            false,
            false,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut recorder(&mut calls, |_, _| ok(serde_json::json!({}))),
        );
        assert!(r.is_err());
        assert!(calls.is_empty(), "no choice is made for the person");
    }

    /// End to end against a stopped daemon's state: an enrollment that
    /// holds on unchosen scopes is released by `consent scopes`.
    #[test]
    fn consent_scopes_lifts_the_consent_hold() {
        let (_dir, store) = crate::config::tests_support::temp_store();
        let mut cfg = unenrolled_preview_config();
        cfg.consent_scopes_chosen = Some(false);
        store.save_config(&cfg).unwrap();
        assert!(crate::config::consent_hold(store.load_config().unwrap().as_ref()).is_some());

        consent_scopes_with(
            None,
            true,
            false,
            &mut std::io::Cursor::new(b"\n\n\n\n".to_vec()),
            &mut Vec::new(),
            &mut |method, params| {
                let shared = daemon_shared(&store)?;
                Ok(handle_local(&shared, method, params))
            },
        )
        .unwrap();
        let after = store.load_config().unwrap().unwrap();
        assert_eq!(after.consent_scopes_chosen, Some(true));
        assert_eq!(crate::config::consent_hold(Some(&after)), None);
    }

    /// End to end: `unenroll --yes` against a stopped daemon's state.
    #[test]
    fn unenroll_against_saved_state_reads_not_logged_in_after() {
        let (_dir, store) = crate::config::tests_support::temp_store();
        crate::identity::DeviceIdentity::load_or_generate(&store).unwrap();
        store.save_config(&unenrolled_preview_config()).unwrap();
        assert!(crate::daemon::uploader::enrollment_is_live(&store));

        unenroll_with(
            true,
            false,
            &mut std::io::empty(),
            &mut Vec::new(),
            &mut |method, params| {
                let shared = daemon_shared(&store)?;
                Ok(handle_local(&shared, method, params))
            },
        )
        .unwrap();
        assert!(!crate::daemon::uploader::enrollment_is_live(&store));
        assert!(store.load_config().unwrap().is_none());
    }
}
