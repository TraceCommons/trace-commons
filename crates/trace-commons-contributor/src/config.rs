//! Local contributor state: config file, device keystore path, receipts log.
//!
//! All files live under a single per-user directory (`ConfigStore::dir`).
//! Writes are atomic (temp file + rename) and permission-restricted on unix
//! (dir 0700, files 0600). Receipts are hash-only: never paths or content.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use trace_commons_attestation::measurements::{ExpectedMeasurements, ExpectedMeasurementsError};
use trace_commons_operator_client::host_allowlist::HostAllowlist;
use uuid::Uuid;

use crate::witness::WitnessTrust;

pub const CONTRIBUTOR_CONFIG_SCHEMA_VERSION: &str = "trace_commons.contributor_config.v1";

pub(crate) const CONFIG_FILE: &str = "contributor.json";
const DEVICE_KEY_FILE: &str = "device.pk8";
const RECEIPTS_FILE: &str = "receipts.jsonl";
/// The marker the retired NEAR AI first-use notice left once it had been
/// shown. Nothing creates or reads it any more; `wipe()` still sweeps one an
/// older build left, so logout leaves nothing behind.
const NEAR_AI_NOTICE_MARKER_FILE: &str = "near-ai-notice-shown";

/// Background-daemon state files. All live in the same 0700 directory as the
/// device key and are removed by `wipe()`, so a logout cannot leave one
/// contributor's auto-upload opt-ins in place for whoever enrolls next.
/// Revocable Claude Desktop routing metadata; never contains inference keys.
pub const DAEMON_CLAUDE_DESKTOP_CONNECTION_FILE: &str = "claude-desktop-connection.json";
pub const DAEMON_SETTINGS_FILE: &str = "daemon-settings.json";
/// Explicit CLI setup completion for one enrollment in this state directory.
pub const DAEMON_SETUP_COMPLETION_FILE: &str = "daemon-setup-completion.json";
pub const DAEMON_STATE_FILE: &str = "daemon-state.json";
pub const DAEMON_PROJECTS_FILE: &str = "daemon-projects.json";
pub const DAEMON_QUEUE_FILE: &str = "daemon-queue.jsonl";
pub const DAEMON_HISTORY_FILE: &str = "daemon-history.jsonl";
/// Local, label-only record of consequential autonomy changes (arming
/// auto-upload, bulk-approving). This is user-facing visibility, not a
/// security control -- see `daemon::audit`.
pub const DAEMON_AUDIT_FILE: &str = "daemon-audit.jsonl";
/// The settlement estimate's feature cache (`daemon::settlement_scan`):
/// per-trace `lef1` counts keyed by a hash of the source and path, so an
/// unchanged trace is never read twice. Holds no path and no content.
/// Deleted when the estimate switch is turned off; swept by `wipe()`.
pub const DAEMON_SETTLEMENT_FEATURES_FILE: &str = "daemon-settlement-features.json";
/// Local SQLite database for Gateway Chat threads, messages, attachments, and
/// attestation receipts (`0600`, WAL mode). Swept by `wipe()`, deliberately
/// excluded from [`ENROLLMENT_FILES`] so `unenroll` preserves local chats.
pub const DAEMON_CHAT_DB_FILE: &str = "chat.sqlite";
/// State directory (`0700`) for Gateway Chat's dedicated embedded IronWire
/// instance and its content-free ledger. Swept by `wipe()`, deliberately
/// excluded from [`ENROLLMENT_FILES`].
pub const DAEMON_CHAT_ROUTE_DIR: &str = "chat-route";
/// Optional local chat attachment staging directory (`0700`). Swept by
/// `wipe()`, deliberately excluded from [`ENROLLMENT_FILES`].
pub const DAEMON_CHAT_ATTACHMENTS_DIR: &str = "chat-attachments";
/// The account session token from the loopback browser sign-in
/// (`crate::account_auth`). A SECRET, written at 0600 inside the 0700 state
/// directory exactly like the device key, and swept by `wipe()` -- a logout
/// that left an account token behind would hand the next person to enroll on
/// this machine the ability to read and withdraw the previous contributor's
/// traces.
pub const ACCOUNT_SESSION_FILE: &str = "account-session.json";
/// This device's inference-connection state (`daemon::inference_connection`):
/// a selection awaiting explicit installation here, and what the last
/// installation wrote into the config. Belongs to this enrollment, so it is
/// swept by `wipe()` with the config it describes.
pub const DAEMON_INFERENCE_CONNECTION_FILE: &str = "daemon-inference-connection.json";
/// The payout links confirmed from this device (`daemon::payout_link`): per
/// rail, the idempotency key and NEAR AI org id the link was made with, so
/// the recipient ref the commons reports can be recomputed here. Never an
/// org name. Belongs to this enrollment; swept by `wipe()`.
pub const DAEMON_PAYOUT_LINK_FILE: &str = "daemon-payout-link.json";
/// The display name of the NEAR AI org a payout link from this device names
/// (`daemon::payout_link`): org id to the name last read from NEAR AI, for
/// the linked or pending org only, never the rest of the listing, so status
/// can show it after a restart. Cleared with the NEAR AI session on forget;
/// belongs to this enrollment and swept by `wipe()`.
pub const DAEMON_PAYOUT_ORG_NAMES_FILE: &str = "daemon-payout-org-names.json";
/// The reference to the second device key a legacy invite migration stages
/// for the NEAR AI identity it is moving to (`daemon::legacy_migration`).
/// Swept by `wipe()`: a logout mid-migration ends the migration.
pub const STAGED_DEVICE_KEY_FILE: &str = "device.staged.pk8";
/// The in-progress record of a legacy invite identity switch: what to put
/// back if it does not finish. Holds credential references and the old
/// config, never a secret. Swept by `wipe()`.
pub const IDENTITY_SWITCH_JOURNAL_FILE: &str = "identity-switch.json";
/// The countersigned legacy invite link record and the migration notice
/// (`daemon::legacy_migration`). Belongs to this enrollment; swept by
/// `wipe()`.
pub const LEGACY_INVITE_LINK_FILE: &str = "legacy-invite-link.json";
/// The subject hash of the invite this device was enrolled with, saved at
/// invite enrollment so a later move to a NEAR AI account can name it
/// without asking the issuer or the contributor. A hash, never the code.
/// Swept by `wipe()`.
pub const INVITE_SUBJECT_FILE: &str = "invite-subject.json";
/// A legacy invite move the server refused for good (a pooled tenant), so
/// the daemon stops offering it (`daemon::legacy_migration`). Hashes only;
/// belongs to this enrollment and swept by `wipe()`.
pub const LEGACY_INVITE_REFUSAL_FILE: &str = "legacy-invite-refusal.json";
/// A list of sign-in credentials an older daemon kept; nothing reads it any
/// more. Named only so it can be deleted: at daemon startup
/// ([`ConfigStore::remove_retired_files`]) and by `wipe()`. The file name is
/// what that daemon wrote, so it cannot change.
const RETIRED_REMEMBERED_CREDENTIALS_FILE: &str = "remembered-passkeys.json";
/// Name prefix of the per-entry redacted envelope files
/// (`daemon::approved_envelope`). One file per previewed-and-approved queue
/// entry, so they cannot be listed by name; `wipe()` sweeps them by prefix.
pub const DAEMON_APPROVED_ENVELOPE_PREFIX: &str = "daemon-approved-envelope-";

/// The marker a device that joined its account by one-time code keeps
/// (`daemon::device_codes`): such a device renews its session with its device
/// key. It belongs to that enrollment, so it goes with it. Its body is not
/// read.
pub const JOINED_BY_CODE_FILE: &str = "joined-by-device-code";

/// Written when the commons refused this device's key as revoked by its
/// account (`daemon::account_session_renewal::key_revoked`), naming that
/// key by digest. Stops further renewals of a key that can never sign in
/// again. It goes with the enrollment, so unenrolling and enrolling again (a
/// new key) starts clean; sign-out keeps the key, and so keeps the marker.
pub const DEVICE_KEY_REVOKED_FILE: &str = "device-key-revoked";

/// Which NEAR AI login this device's account was last accepted with, and
/// which one the stored session came from
/// (`daemon::nearai_credential::login_record`). Tags only. Not one of the
/// [`ENROLLMENT_FILES`]: each half is cleared with what it describes, through
/// `login_record` under its own lock. Unenrolling clears the account's half,
/// and its NEAR AI clear (#1843) clears the session's half with the session;
/// logging out removes the file.
pub const DAEMON_NEAR_AI_LOGIN_FILE: &str = "near-ai-login.json";

/// The plain files that belong to one enrollment, apart from the credential
/// references `commons_credentials` owns (device key, account session,
/// staged device key). `unenroll` removes exactly these, with the stored
/// approved envelopes; `wipe()` removes them with everything else.
///
/// Not here, deliberately: receipts, history and the audit log (the local
/// record of what this device did, and the audit log records the unenroll
/// itself), settings, folder rules and the queue (the person's choices about
/// this Mac, not about an account), and the NEAR AI notice marker.
pub(crate) const ENROLLMENT_FILES: [&str; 12] = [
    CONFIG_FILE,
    crate::daemon::first_trace::FILE,
    DAEMON_SETUP_COMPLETION_FILE,
    DAEMON_INFERENCE_CONNECTION_FILE,
    DAEMON_PAYOUT_LINK_FILE,
    DAEMON_PAYOUT_ORG_NAMES_FILE,
    IDENTITY_SWITCH_JOURNAL_FILE,
    LEGACY_INVITE_LINK_FILE,
    INVITE_SUBJECT_FILE,
    LEGACY_INVITE_REFUSAL_FILE,
    JOINED_BY_CODE_FILE,
    DEVICE_KEY_REVOKED_FILE,
];
/// Runtime files, not persistent state: removed on shutdown, not by `wipe()`.
pub const DAEMON_SOCK_FILE: &str = "daemon.sock";
pub const DAEMON_LOCK_FILE: &str = "daemon.lock";

/// Per-user contributor CLI configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContributorConfig {
    pub schema_version: String,
    pub issuer_url: String,
    pub ingest_url: String,
    pub audience: String,
    pub tenant_id: String,
    pub instance_id: String,
    pub user_subject: String,
    pub device_key_id: String,
    pub consent_scopes: Vec<String>,
    // `pii_filter` is retired with the client-side NEAR AI second scan. An
    // older file that still has the key parses (no `deny_unknown_fields`),
    // the value is ignored, and the next save drops it. See
    // `crate::retired_second_scan`.
    pub allowed_hosts: Option<String>,
    /// The public handle this device last claimed on the community roster,
    /// with the bio and roster date the server reported alongside it.
    ///
    /// This is a local cache of server-owned state, not the authority: the
    /// server derives the principal from the authenticated request, and
    /// there is no `GET /v1/community/profile` for a contributor to read
    /// their own row back. Without the cache a shell could not render the
    /// profile panel it just wrote, so the three fields are written on a
    /// successful `set_profile` and cleared on a successful `clear_profile`.
    ///
    /// Not a secret -- the whole point of a roster handle is that it is
    /// public -- but identity, so it lives with the enrollment it belongs to
    /// and is swept by `wipe()` on logout rather than left for whoever
    /// enrolls on this machine next.
    ///
    /// `#[serde(default)]` on all three is belt-and-braces, and the reason is
    /// worth stating so nobody "fixes" the two `Option` fields above to match.
    /// serde already treats a missing `Option` field as `None` without the
    /// attribute -- verified, not assumed -- so `allowed_hosts` is
    /// correct as it stands and a `contributor.json`
    /// written before any of these fields existed loads either way. The
    /// attribute is kept here because it states the intent at the field, and
    /// because the guarantee it makes explicit is the one that matters: this
    /// struct is read from a file the previous release wrote.
    ///
    /// It would NOT be optional on a non-`Option` field. `daemon-queue.jsonl`
    /// is the cautionary case -- unversioned, parsed line by line, and lines
    /// that fail are dropped with a warning rather than surfaced, so a
    /// non-defaulted addition there would silently empty a contributor's
    /// pending queue.
    #[serde(default)]
    pub display_handle: Option<String>,
    #[serde(default)]
    pub public_bio: Option<String>,
    #[serde(default)]
    pub public_since: Option<DateTime<Utc>>,
    /// The redaction witness, when one is configured.
    ///
    /// **Absent means the witness path does not execute at all** -- not "runs
    /// and falls back". `redact_to_envelope` runs locally, byte for byte, as
    /// it does today. There is no discovery, no server-pushed enablement, and
    /// no default that could move under a contributor.
    ///
    /// `#[serde(default)]` is required here rather than decorative: this
    /// struct is read from a file the previous release wrote, and that file
    /// has no `witness` key.
    #[serde(default)]
    pub witness: Option<WitnessSettings>,
    /// Base URL of the inference provider's receipt endpoint, e.g.
    /// `https://qwen3-6-27b.completions.near.ai/v1`.
    ///
    /// Absent -- the default, and every deployment today -- means no receipt
    /// is ever fetched and every submission is honestly unattested. It is a
    /// separate switch from the witness and from the body store, because
    /// fetching a receipt tells the provider that this exchange is being
    /// contributed (see `crate::routing::receipt`), and that is a disclosure
    /// a contributor opts into rather than inherits.
    ///
    /// A base URL rather than something derived from a routing row: the proxy
    /// records no upstream URL, so a derived base would be invented.
    ///
    /// `#[serde(default)]` is required rather than decorative: this struct is
    /// read from files written by releases that had no such key.
    #[serde(default)]
    pub inference_receipt_endpoint: Option<String>,
    /// Also fetch a nonced attestation report and refuse a receipt whose
    /// signer is not the gateway key bound in it. Off by default: it costs a
    /// second network call per submission, and it reads the report's
    /// self-description without verifying the quote -- so what it adds is
    /// consistency with NEAR AI's claim, not proof of it. Named so an
    /// operator turning it on reads that limit first.
    ///
    /// A receipt that fails this check is omitted, and the submission
    /// proceeds unattested with a fixed-label debug line; it is not refused.
    /// The witness's own `required` mode is where a refusal belongs.
    #[serde(default)]
    pub inference_receipt_check_attestation: bool,
    /// The contributor chose `consent_scopes` themselves, through
    /// `set_consent_scopes`, rather than holding what enrollment saved.
    ///
    /// R7 of the connect-and-forget design: the Flow 1 grant is refused
    /// without it (`grant_automatic`, `automatic-grant-scopes-not-chosen`).
    /// A scope list alone cannot say this, because `validate_scopes` always
    /// adds the floor scope and an invite enrollment saves it with nobody
    /// having picked it. Every enrollment path writes `false`; only
    /// `set_consent_scopes` writes `true`, and a new enrollment starts over.
    ///
    /// Three states, because the key's absence carries meaning:
    ///
    /// - `Some(true)`: chosen. Sends, and may carry the Flow 1 grant.
    /// - `Some(false)`: an enrollment whose scopes nobody chose. Nothing is
    ///   sent under it (`consent_hold`, `consent-scopes-not-chosen`) and the
    ///   grant is refused.
    /// - `None`: the config predates this record. No released client ever
    ///   wrote it, so every such config belongs to a contributor who joined
    ///   before it existed; they keep sending as they always have. The grant
    ///   still asks for an explicit choice (R7).
    ///
    /// Absent stays absent across a save (`skip_serializing_if`), so a legacy
    /// config rewritten for another reason is not turned into an unchosen
    /// enrollment. Every enrollment writes `Some(..)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent_scopes_chosen: Option<bool>,
    /// How [`Self::witness`] got here, for the disclosure screens (K11).
    ///
    /// Written only beside the witness it describes, by
    /// [`Self::set_witness`] or a constructor that knows the answer, and it
    /// names that witness by digest: a witness changed later by a path that
    /// records nothing reads as [`WitnessOriginView::NotRecorded`] rather
    /// than inheriting a stale answer. Absent on every config written before
    /// it existed, which reads the same way. Never an input to anything a
    /// session's bytes or a grant depends on (`NON_ENVELOPE_CONFIG_FIELDS`).
    ///
    /// Skipped when absent, so a config with no witness serializes exactly
    /// as it did before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub witness_origin: Option<WitnessOriginRecord>,
    /// What this account signs in with: a NEAR wallet or a NEAR AI login
    /// (F10 decision 4). Read through [`Self::signs_in_with`], never alone.
    ///
    /// The tenant namespace used to decide this, and it stops being able to
    /// when a wallet-origin account (`near-` tenant) changes to a NEAR AI
    /// login and keeps its tenant. Written from the commons' answer at
    /// enrollment and at a change. Absent on every config written before it
    /// existed, which then falls back to the namespace -- right for every
    /// account that has not changed. Not an input to an envelope
    /// (`NON_ENVELOPE_CONFIG_FIELDS`), and skipped when absent so an older
    /// config serializes as it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_identity: Option<trace_commons_protocol::account_login_change::IdentityKind>,
}

/// How a witness came to be configured on this device.
///
/// The spec's point 2 under "The disclosure": a NEAR AI or wallet join writes
/// the witness the commons publishes, without asking, and that is a different
/// fact from a witness the contributor chose by connecting inference or typed
/// into Settings. A screen can say which only if the write says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WitnessOrigin {
    /// Published by the commons and saved at a NEAR AI or wallet join.
    PublishedAtJoin,
    /// Installed by the contributor from a connected inference selection
    /// (`inference_connection_install`).
    ConnectedInference,
    /// Entered in an app's Settings on this device.
    Settings,
    /// Read from `TRACE_COMMONS_WITNESS_*` environment variables when this
    /// device enrolled.
    Environment,
}

/// The stored record: an origin, and the digest of the witness it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WitnessOriginRecord {
    pub origin: WitnessOrigin,
    /// [`WitnessSettings::identity_sha256`] of the witness when the origin
    /// was recorded. A digest, so the record repeats no URL or address.
    pub witness_sha256: String,
}

impl WitnessOriginRecord {
    /// The record for `witness`, arriving by `origin`.
    #[must_use]
    pub fn for_witness(witness: &WitnessSettings, origin: WitnessOrigin) -> Self {
        Self {
            origin,
            witness_sha256: witness.identity_sha256(),
        }
    }
}

/// What a screen may say about where the configured witness came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WitnessOriginView {
    /// The record matches the witness configured now.
    Recorded(WitnessOrigin),
    /// No record, or a record written for a different witness. Never
    /// resolved to a guess.
    NotRecorded,
}

impl WitnessOriginView {
    /// The wire label: the origin's own name, or `not_recorded`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Recorded(WitnessOrigin::PublishedAtJoin) => "published_at_join",
            Self::Recorded(WitnessOrigin::ConnectedInference) => "connected_inference",
            Self::Recorded(WitnessOrigin::Settings) => "settings",
            Self::Recorded(WitnessOrigin::Environment) => "environment",
            Self::NotRecorded => "not_recorded",
        }
    }

    /// The view a wire label names, or `None` for one this build does not
    /// know. `None` rather than `NotRecorded`: an unknown label is a newer
    /// daemon's answer, not this one's.
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "published_at_join" => Self::Recorded(WitnessOrigin::PublishedAtJoin),
            "connected_inference" => Self::Recorded(WitnessOrigin::ConnectedInference),
            "settings" => Self::Recorded(WitnessOrigin::Settings),
            "environment" => Self::Recorded(WitnessOrigin::Environment),
            "not_recorded" => Self::NotRecorded,
            _ => return None,
        })
    }
}

impl Serialize for WitnessOriginView {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.label())
    }
}

impl<'de> Deserialize<'de> for WitnessOriginView {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let label = String::deserialize(deserializer)?;
        Self::from_label(&label).ok_or_else(|| serde::de::Error::custom("unknown witness origin"))
    }
}

/// The origin record for a witness an enrollment read from the environment
/// ([`witness_settings_from_env`]), or `None` when it read none.
#[must_use]
pub fn environment_witness_origin(
    witness: Option<&WitnessSettings>,
) -> Option<WitnessOriginRecord> {
    witness.map(|w| WitnessOriginRecord::for_witness(w, WitnessOrigin::Environment))
}

/// Why nothing may be sent under an enrollment: its consent scopes were saved
/// by enrollment and never chosen (`ContributorConfig::consent_scopes_chosen`
/// is `Some(false)`). A fixed label, and the one every send path refuses or
/// holds with: `approve`, `include_past_sessions`, arming a folder, an
/// `auto_upload` contribution override, the watcher's unattended approvals,
/// and the uploader.
pub const CONSENT_SCOPES_NOT_CHOSEN: &str = "consent-scopes-not-chosen";

/// Whether sending under `cfg` is held because its consent scopes were never
/// chosen, as the fixed label to refuse or hold with. `None` with no
/// enrollment (nothing can be sent under one, and that is answered
/// elsewhere), with a choice recorded, and for a config that predates the
/// record (see `consent_scopes_chosen`).
pub fn consent_hold(cfg: Option<&ContributorConfig>) -> Option<&'static str> {
    match cfg {
        Some(cfg) if cfg.consent_scopes_chosen == Some(false) => Some(CONSENT_SCOPES_NOT_CHOSEN),
        _ => None,
    }
}

impl ContributorConfig {
    /// What this account signs in with (F10 decision 4): the recorded kind
    /// when the tenant is in one of the two account namespaces, otherwise
    /// what the namespace says. `None` outside both namespaces (an invite or
    /// pooled tenant), whatever is recorded: the namespace still decides
    /// what a tenant id may be, only not how it signs in.
    #[must_use]
    pub fn signs_in_with(
        &self,
    ) -> Option<trace_commons_protocol::account_login_change::IdentityKind> {
        use trace_commons_protocol::account_login_change::IdentityKind;
        let near_ai = crate::daemon::nearai_onboarding::is_near_ai_tenant_id(&self.tenant_id);
        let wallet = is_near_tenant_id(&self.tenant_id);
        if !near_ai && !wallet {
            return None;
        }
        Some(self.account_identity.unwrap_or(if near_ai {
            IdentityKind::NearAiLogin
        } else {
            IdentityKind::Wallet
        }))
    }

    /// Whether this account signs in, and renews, with a NEAR AI login
    /// ([`Self::signs_in_with`]).
    #[must_use]
    pub fn signs_in_with_near_ai(&self) -> bool {
        self.signs_in_with()
            == Some(trace_commons_protocol::account_login_change::IdentityKind::NearAiLogin)
    }

    /// Record the kind once on a config written before the field existed,
    /// from the namespace. `true` when it changed the config (the caller
    /// saves it). A recorded kind is never overwritten here.
    pub fn record_identity_from_namespace(&mut self) -> bool {
        if self.account_identity.is_some() {
            return false;
        }
        match self.signs_in_with() {
            Some(kind) => {
                self.account_identity = Some(kind);
                true
            }
            None => false,
        }
    }

    /// Configure `witness`, recording how it arrived.
    pub fn set_witness(&mut self, witness: WitnessSettings, origin: WitnessOrigin) {
        self.witness_origin = Some(WitnessOriginRecord::for_witness(&witness, origin));
        self.witness = Some(witness);
    }

    /// Remove the witness and its origin record.
    pub fn clear_witness(&mut self) {
        self.witness = None;
        self.witness_origin = None;
    }

    /// Where the configured witness came from, or `None` when there is no
    /// witness to ask about.
    #[must_use]
    pub fn witness_origin_view(&self) -> Option<WitnessOriginView> {
        let witness = self.witness.as_ref()?;
        Some(match &self.witness_origin {
            Some(record) if record.witness_sha256 == witness.identity_sha256() => {
                WitnessOriginView::Recorded(record.origin)
            }
            _ => WitnessOriginView::NotRecorded,
        })
    }
}

/// Where the redaction witness is, and what this client will accept from it.
///
/// A configured witness with no pinned measurement **refuses submissions**. It
/// does not fall back to local redaction: the contributor's bytes would stay
/// home, but the envelope would carry a self-reported risk while the
/// contributor believed it carried a certificate, and the operator would see
/// an uncertified submission from someone enrolled as certified.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WitnessSettings {
    /// Enable account-bound admission for final calls carrying its request marker.
    /// Existing unbound history still uses signed ordinary review and the server's
    /// bounded window. Legacy invited devices stay false.
    #[serde(default)]
    pub admission_evidence: bool,
    /// Base URL of the witness, e.g. `https://witness.example`.
    pub url: String,
    /// The address whose signature this client accepts on a certificate, and
    /// which the quote's report data must name.
    pub signing_address: String,
    /// Every admitted measurement set, each a comma-separated `key=value`
    /// list in `ExpectedMeasurements`' own spelling.
    ///
    /// A **list**, because dstack derives the signing key from a stable app
    /// id: an image upgrade moves the measurement and leaves the address, so
    /// a pin holding one value would break every client on every upgrade. The
    /// new measurement is added here before the fleet rolls.
    ///
    /// Empty means nothing is pinned, which is a refusal and never a pass.
    #[serde(default)]
    pub expected_measurements: Vec<String>,
}

impl WitnessSettings {
    /// A digest of which witness this is: its URL, signing address and pins,
    /// and not `admission_evidence`, which is a mode of the same witness.
    #[must_use]
    pub fn identity_sha256(&self) -> String {
        use sha2::{Digest, Sha256};
        let canonical =
            serde_json::json!([self.url, self.signing_address, self.expected_measurements,]);
        let digest = Sha256::digest(canonical.to_string().as_bytes());
        format!("sha256:{}", hex::encode(digest))
    }

    /// Parse the pinned measurement sets into a [`WitnessTrust`].
    ///
    /// A malformed entry is an error rather than a skipped line: a silently
    /// dropped pin would leave a contributor believing they had pinned
    /// something when nothing was checked.
    pub fn trust(&self) -> Result<WitnessTrust, ExpectedMeasurementsError> {
        let mut measurements = Vec::new();
        for entry in &self.expected_measurements {
            if let Some(parsed) = ExpectedMeasurements::from_env_value(Some(entry))? {
                measurements.push(parsed);
            }
        }
        Ok(WitnessTrust {
            signing_address: self.signing_address.clone(),
            measurements,
            accepted: Vec::new(),
        })
    }

    /// Validate a witness entered through Settings and build the
    /// `WitnessSettings` to save, or refuse with the same fixed label every
    /// shell renders.
    ///
    /// This used to be two independent implementations -- Tauri's
    /// `configure_witness_in` and the C ABI's `tc_witness_configure` -- each
    /// checking the URL's shape, the signing address, and the pin list, and
    /// each constructing the same struct by hand. A third shell would have
    /// been a third copy. One function now does the checking and the
    /// construction, so both callers can be a thin pass of their own inputs.
    ///
    /// `admission_evidence` is carried from the witness already configured
    /// (if any), never from this input: it is a record of account-bound
    /// admission being enabled elsewhere, not something a URL/address/pin
    /// form sets.
    ///
    /// Order, and why: the URL and signing address are checked before the
    /// pins because a malformed URL or address is the cheaper, more common
    /// typo, and a shell showing one error at a time should show the first
    /// field a contributor is likely to have gotten wrong. The pin list is
    /// checked last because `trust()` -- parsing every entry, then requiring
    /// at least one to have survived -- is the most expensive step.
    ///
    /// Returns `Err` on:
    /// - [`ERR_WITNESS_URL_INVALID`]: `url` has no `https://`/`http://`
    ///   scheme, or no host, or the host contains whitespace. Deliberately
    ///   shallow -- a scheme and a host -- because the real check is the
    ///   contributor's host allowlist, applied at submission time, and a
    ///   second, weaker URL parser here would just be a second opinion.
    /// - [`ERR_WITNESS_SIGNING_ADDRESS_INVALID`]: `signing_address` is empty
    ///   after trimming.
    /// - [`ERR_WITNESS_PIN_REQUIRED`]: `measurements` is empty after trimming
    ///   and dropping blank entries. This call will not write an unpinned
    ///   witness; see [`WitnessTrust::is_pinned`].
    /// - [`ERR_WITNESS_PIN_MALFORMED`]: at least one entry survived trimming,
    ///   but none of them parses into a measurement set this build can read.
    pub fn configure(
        admission_evidence: bool,
        url: &str,
        signing_address: &str,
        measurements: impl IntoIterator<Item = String>,
    ) -> Result<Self, &'static str> {
        let url = url.trim();
        if !witness_url_usable(url) {
            return Err(ERR_WITNESS_URL_INVALID);
        }
        let signing_address = signing_address.trim();
        if signing_address.is_empty() {
            return Err(ERR_WITNESS_SIGNING_ADDRESS_INVALID);
        }
        let expected_measurements: Vec<String> = measurements
            .into_iter()
            .map(|entry| entry.trim().to_owned())
            .filter(|entry| !entry.is_empty())
            .collect();
        if expected_measurements.is_empty() {
            return Err(ERR_WITNESS_PIN_REQUIRED);
        }
        let settings = Self {
            admission_evidence,
            url: url.to_owned(),
            signing_address: signing_address.to_owned(),
            expected_measurements,
        };
        // Parsed before it is ever saved: a pin this build cannot read would
        // otherwise be written and only discovered later, as a client
        // silently refusing every submission.
        match settings.trust() {
            Ok(trust) if trust.is_pinned() => Ok(settings),
            _ => Err(ERR_WITNESS_PIN_MALFORMED),
        }
    }
}

/// Whether a string is shaped like a witness base URL.
///
/// Deliberately shallow: a scheme and a host. The real check is the
/// contributor's host allowlist, applied at submission time before any
/// request is made, and duplicating a URL parser here would create a second,
/// weaker opinion about what is reachable.
fn witness_url_usable(url: &str) -> bool {
    let url = url.trim();
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.chars().any(char::is_whitespace)
}

/// [`WitnessSettings::configure`]'s refusal: the URL has no recognized
/// scheme, no host, or a host containing whitespace.
pub const ERR_WITNESS_URL_INVALID: &str = "witness-url-invalid";
/// [`WitnessSettings::configure`]'s refusal: the signing address is empty
/// after trimming.
pub const ERR_WITNESS_SIGNING_ADDRESS_INVALID: &str = "witness-signing-address-invalid";
/// [`WitnessSettings::configure`]'s refusal: no measurement entry survived
/// trimming and dropping blanks. This call will not write an unpinned
/// witness.
pub const ERR_WITNESS_PIN_REQUIRED: &str = "witness-pin-required";
/// [`WitnessSettings::configure`]'s refusal: at least one entry survived
/// trimming, but none of them parses as a measurement set.
pub const ERR_WITNESS_PIN_MALFORMED: &str = "witness-pin-malformed";

/// `TRACE_COMMONS_WITNESS_URL`.
pub const TRACE_COMMONS_WITNESS_URL: &str = "TRACE_COMMONS_WITNESS_URL";
/// `TRACE_COMMONS_WITNESS_SIGNING_ADDRESS`.
pub const TRACE_COMMONS_WITNESS_SIGNING_ADDRESS: &str = "TRACE_COMMONS_WITNESS_SIGNING_ADDRESS";
/// `TRACE_COMMONS_WITNESS_EXPECTED_MEASUREMENTS`. Sets are separated by `;`,
/// keys within a set by `,` -- because `ExpectedMeasurements` already uses the
/// comma.
pub const TRACE_COMMONS_WITNESS_EXPECTED_MEASUREMENTS: &str =
    "TRACE_COMMONS_WITNESS_EXPECTED_MEASUREMENTS";

/// Read witness settings from the environment, for a client that has not
/// written them into its config file.
///
/// All three must be present together. A URL with no address or no
/// measurements is a **refusal to configure**, not a partially configured
/// witness: the failure mode of the latter is a client that believes it is
/// pinned and is not.
pub fn witness_settings_from_env() -> Option<WitnessSettings> {
    let url = std::env::var(TRACE_COMMONS_WITNESS_URL).ok()?;
    let signing_address = std::env::var(TRACE_COMMONS_WITNESS_SIGNING_ADDRESS).ok()?;
    let expected = std::env::var(TRACE_COMMONS_WITNESS_EXPECTED_MEASUREMENTS).ok()?;
    Some(WitnessSettings {
        admission_evidence: false,
        url,
        signing_address,
        expected_measurements: expected
            .split(';')
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

/// `TRACE_COMMONS_INFERENCE_RECEIPT_ENDPOINT`.
pub const TRACE_COMMONS_INFERENCE_RECEIPT_ENDPOINT: &str =
    "TRACE_COMMONS_INFERENCE_RECEIPT_ENDPOINT";

/// Read the receipt endpoint from the environment.
///
/// Absent, or set to nothing but whitespace, is "no endpoint" -- not an
/// endpoint that fails later. An empty string reaching `receipt_url` would be
/// refused there too, but as a malformed URL rather than as the "not
/// configured" it actually is.
pub fn inference_receipt_endpoint_from_env() -> Option<String> {
    std::env::var(TRACE_COMMONS_INFERENCE_RECEIPT_ENDPOINT)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// The receipt endpoint this config should start using, or `None` to leave it
/// alone.
///
/// A contributor has no basis to type this URL. It names the provider that
/// served their inference and answers `/signature/{chat_id}` for it, which is
/// an operator's fact about a deployment rather than a preference of theirs --
/// so it arrives the way the witness settings already arrive, published by the
/// commons and adopted here.
///
/// The order is deliberate:
///
/// - **A saved endpoint wins over everything.** Adoption fills a hole; it
///   never overwrites an answer somebody already gave.
/// - **The environment outranks the published value.** An operator who set the
///   variable on this host is making a decision about this machine, and a
///   server must not be able to take it back.
///
/// An invalid environment value yields `None` rather than falling through to
/// the published one: a typo in an operator's own variable must not quietly
/// hand the choice back to the server.
///
/// # Each source is gated by its own list
///
/// The two allowlists are separate parameters because **the source of a value
/// decides what may vet it**, and collapsing them is how a check becomes
/// decorative.
///
/// `operator_allowlist` is the environment allowlist. It is the right gate for
/// `from_env` and only for it: that value came from an operator, so checking
/// it at the operator's trust level is checking it against its own author.
///
/// `published_allowlist` gates `published`, and must be a list derived from
/// the origin the person chose -- the same basis on which that origin's issuer
/// and witness are admitted. Passing the environment allowlist here would be a
/// hole rather than a shortcut: it is permissive whenever nobody set
/// `TRACE_COMMONS_ALLOWED_HOSTS`, which is every shipped app, and a permissive
/// list would admit whatever host a capabilities response named.
///
/// Neither branch degrades to permissive. `validate_inference_receipt_endpoint`
/// refuses a non-enforcing list outright, so an unvetted value is dropped and
/// the caller refuses, rather than being adopted unchecked.
pub(crate) fn receipt_endpoint_to_adopt(
    configured: Option<&str>,
    from_env: Option<&str>,
    operator_allowlist: &HostAllowlist,
    published: Option<&str>,
    published_allowlist: &HostAllowlist,
) -> Option<String> {
    if configured.is_some() {
        return None;
    }
    let (candidate, allowlist) = match from_env {
        Some(value) => (value, operator_allowlist),
        None => (published?, published_allowlist),
    };
    let candidate = candidate.trim();
    validate_inference_receipt_endpoint(candidate, allowlist).ok()?;
    Some(candidate.to_string())
}

/// Validate an explicitly configured receipt service before trust-bootstrap
/// persistence or admission preparation. No backend-derived URL is accepted.
pub(crate) fn validate_inference_receipt_endpoint(
    endpoint: &str,
    allowlist: &HostAllowlist,
) -> Result<()> {
    let denied = || anyhow::anyhow!("inference_receipt_endpoint_invalid");
    let url = reqwest::Url::parse(endpoint).map_err(|_| denied())?;
    if !allowlist.is_enforcing()
        || url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(denied());
    }
    allowlist.check(&url).map_err(|_| denied())
}

/// `TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION`.
pub const TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION: &str =
    "TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION";

/// Read the attestation-check switch from the environment, for a client
/// that has not written it into its config file. Only the literal `true`
/// (after trimming, case-insensitive) turns it on; anything else, including
/// absence, is off. A switch that sends a second request naming the model
/// and a nonce must not turn itself on by a typo.
pub fn inference_receipt_check_attestation_from_env() -> bool {
    std::env::var(TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION)
        .ok()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// Build the allowlist to enforce for issuer/ingest requests: the `allowed_hosts`
/// CSV when set (config's `allowed_hosts` field, or a pre-enrollment CLI
/// flag), otherwise the `TRACE_COMMONS_ALLOWED_HOSTS` env fallback. Shared by
/// every call site that builds an operator-client (`login`, issuer minting,
/// and ingest uploads/status) so none of them can drift into skipping env
/// enforcement.
pub fn allowlist_for(allowed_hosts: Option<&str>) -> HostAllowlist {
    match allowed_hosts {
        Some(csv) => HostAllowlist::from_csv(csv),
        None => HostAllowlist::from_env(),
    }
}

/// Resolve a root-relative `path` (which may carry a query) against the
/// ORIGIN of `ingest_url`: its scheme, host and port, and nothing else.
///
/// `ingest_url` is the upload endpoint, and a configured one carries a path
/// (`https://host/v1/traces`). Every other ingest route -- the account login
/// page, the community roster -- is an absolute path on the same origin, so
/// appending to the configured string produces `/v1/traces/account/login`,
/// which 404s. The operator client already does this with `set_path`; this is
/// the same rule for the few URLs built outside it.
///
/// Refuses anything that is not a plain root-relative path, and checks that
/// the result is still on the ingest origin: `//host`, a WHATWG `/\host`, or a
/// full URL would otherwise let the joined path name another host.
pub fn ingest_origin_url(ingest_url: &str, path: &str) -> Result<reqwest::Url> {
    if !path.starts_with('/') || path.starts_with("//") || path.contains('#') {
        anyhow::bail!("ingest_path_not_root_relative");
    }
    let mut origin = reqwest::Url::parse(ingest_url).context("ingest_url_invalid")?;
    if origin.cannot_be_a_base() || origin.host_str().is_none() {
        anyhow::bail!("ingest_url_invalid");
    }
    origin.set_path("/");
    origin.set_query(None);
    origin.set_fragment(None);
    let _ = origin.set_username("");
    let _ = origin.set_password(None);
    let joined = origin.join(path).context("ingest_path_not_root_relative")?;
    if joined.origin() != origin.origin() {
        anyhow::bail!("ingest_path_not_root_relative");
    }
    Ok(joined)
}

/// Shape check for a wallet tenant id: the `near-` namespace plus 64 lowercase
/// hex characters.
///
/// This used to be `tenant_id == format!("near-{}", &anchor_hash[7..])`, and it
/// stopped being true when the server salted the anchor. The tenant id is now
/// drawn from the OS RNG and is a function of nothing -- that is the point of
/// the change, since the old binding let anyone who knew a NEAR account name
/// compute its tenant id offline. The client cannot re-derive it, so shape is
/// all there is to check here; the value is authenticated by the session token
/// issued alongside it, not by its own contents.
///
/// Lives here, rather than beside either caller, because a second copy of a
/// namespace rule is how the two callers come to disagree about what a wallet
/// tenant is.
#[must_use]
pub fn is_near_tenant_id(tenant_id: &str) -> bool {
    tenant_id.strip_prefix("near-").is_some_and(|suffix| {
        suffix.len() == 64
            && suffix
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

/// The allowlist to enforce for calls to hosts an enrolled config already
/// names: ingest, issuer, witness, and the inference receipt endpoint.
///
/// [`allowlist_for`] returns a PERMISSIVE list when neither `allowed_hosts`
/// nor `TRACE_COMMONS_ALLOWED_HOSTS` is set, and the paths that matter refuse
/// on a non-enforcing list -- `admission_setup`'s endpoint gate and
/// [`validate_inference_receipt_endpoint`] both do. No shipped application
/// sets either, and wallet signup deliberately persists `allowed_hosts: None`,
/// so a wallet-enrolled contributor could not prepare a bound session at all.
///
/// The fix is not a stored list. A stored list has to be maintained, and it
/// drifts from the config the moment a host enters the config by another
/// route -- a witness configured in Settings, a receipt endpoint set after
/// enrollment. Instead the list is a FUNCTION of the config:
///
/// 1. `cfg.allowed_hosts` when it names anything -- operator or CLI, wins.
/// 2. Otherwise `TRACE_COMMONS_ALLOWED_HOSTS` when set -- operator, wins.
/// 3. Otherwise exactly the hosts this config already points at.
///
/// # Optional fields
///
/// `witness` and `inference_receipt_endpoint` are `Option`, and a field that
/// is unset is **skipped**: it contributes no host and is not an error. A
/// contributor with no witness configured has no witness to dial, so a shorter
/// list is the correct list. The two things deliberately NOT done here are
/// returning a non-enforcing list (which would make an unset optional field
/// silently authorize every host) and refusing outright (which would break
/// paths that work today because an optional field is unset). An unparseable
/// or host-less value is skipped for the same reason -- it names no host to
/// authorize -- and the endpoint gates that follow still refuse it on shape.
///
/// So it cannot drift: a host is on the list precisely because the config
/// names it, and a host the config does not name was never going to be
/// dialled. It widens only when the config widens, never because a server
/// said so. And it never degrades to permissive -- [`HostAllowlist::from_hosts`]
/// treats an empty set as "nothing", not "everything", so a config with no
/// parseable host refuses everything rather than allowing everything.
///
/// Deliberately NOT a change to [`allowlist_for`], which keeps its current
/// meaning for `--attest-post`. That flag refuses outright when no allowlist
/// is configured, because its target comes from the command line rather than
/// from enrollment; a config-derived fallback there would make `is_enforcing`
/// true and silently permit a collector that happened to equal the ingest
/// host.
#[must_use]
pub fn config_allowlist(cfg: &ContributorConfig) -> HostAllowlist {
    derive_config_allowlist(&allowlist_for(cfg.allowed_hosts.as_deref()), cfg)
}

pub(crate) fn derive_config_allowlist(
    configured: &HostAllowlist,
    cfg: &ContributorConfig,
) -> HostAllowlist {
    if configured.is_enforcing() {
        return configured.clone();
    }
    let named = [
        Some(cfg.issuer_url.as_str()),
        Some(cfg.ingest_url.as_str()),
        cfg.witness.as_ref().map(|witness| witness.url.as_str()),
        cfg.inference_receipt_endpoint.as_deref(),
    ];
    HostAllowlist::from_hosts(named.into_iter().flatten().filter_map(|url| {
        reqwest::Url::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_string))
    }))
}

/// A hash-only record of a submitted trace. Never contains paths or content./// A hash-only record of a submitted trace. Never contains paths or content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub submission_id: Uuid,
    pub session_hash: String,
    pub source: String,
    pub submitted_at: DateTime<Utc>,
    pub status: String,
    /// Whether the queue entry this receipt was minted for reached upload
    /// without the contributor deciding (`QueueEntry::approved_unattended`),
    /// i.e. an armed folder sent it rather than a person approving it.
    ///
    /// Set once, at upload time, by whoever drove the upload
    /// (`SubmitContext::set_upload_provenance`): `daemon::uploader` with the
    /// entry's own flag, and the CLI's `submit` command with `Some(false)`,
    /// since a person typed it.
    ///
    /// `None` means UNRECORDED: a receipt written before this field existed,
    /// or a path that never said. It must never be rendered as "you
    /// approved" -- an old receipt may well have been sent by an armed
    /// folder, and a consent label that guesses in the reassuring direction
    /// is the unsafe default.
    ///
    /// `#[serde(default)]` so a receipts file written before this field
    /// existed still parses, as `None`.
    #[serde(default)]
    pub approved_unattended: Option<bool>,
    /// The contributor's verdict at approval time (`worked` / `partly` /
    /// `failed`), carried from `QueueEntry::approved_verdict`. `None` when
    /// no verdict was given, or when this receipt predates the field.
    ///
    /// `#[serde(default)]` for the same reason as `approved_unattended`.
    #[serde(default)]
    pub approved_verdict: Option<String>,
    /// The serialized size, in bytes, of the redacted envelope this receipt's
    /// submission actually sent (K10) -- the witness's own
    /// `envelope_bytes.len()` when a witnessed response carried the upload,
    /// or `envelope::envelope_size` on the final, grant-stamped envelope
    /// otherwise. Recorded once, at upload time, in `submit_loaded`: the
    /// figure does not exist any earlier, because redaction and scope
    /// stamping both still have to run.
    ///
    /// Not the raw session's size on disk (`QueueEntry::size_bytes`) and not
    /// the estimate a preview showed before upload
    /// (`QueueEntry::would_send_bytes`) -- this is the one number that
    /// describes bytes that actually left the machine.
    ///
    /// `None` when the figure could not be measured (an unreadable envelope),
    /// or when this receipt predates the field.
    ///
    /// `#[serde(default)]` for the same reason as `approved_unattended`.
    #[serde(default)]
    pub uploaded_bytes: Option<u64>,
}

/// The state directory's name under whichever per-user base the platform
/// uses: the channel's (`crate::channel`), so a staging build never opens
/// production's directory by default.
const STATE_DIR_NAME: &str = crate::channel::STATE_DIR_NAME;

/// The default state directory for this platform.
///
/// Everywhere except Windows this is `dirs::config_dir()/trace-commons`:
/// `~/.config/trace-commons` on Linux, `~/Library/Application
/// Support/trace-commons` on macOS, matching what the native shells use.
///
/// Windows deliberately does *not* use `dirs::config_dir()`, which there is
/// roaming AppData. Two reasons, and either alone is enough:
///
/// - Roaming profiles copy that directory between machines. It holds a
///   device-bound Ed25519 key, a queue of local work, and a lock file. The
///   server treats one device key as one device, so roaming it puts a single
///   enrolled identity on several machines at once.
/// - The native Windows application has always hosted its daemon out of
///   LocalAppData (`DaemonHost.DefaultConfigDir`). While the CLI used roaming,
///   the two disagreed about where "this machine's enrollment" lives: enrolling
///   in one left the other reporting no enrollment at all, on the same account,
///   on the same machine.
///
/// So on Windows the preferred directory is LocalAppData, and an enrollment
/// left behind in the roaming location is migrated on the next run. See
/// [`adopt_state_dir`].
pub(crate) fn platform_default_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    {
        let preferred = dirs::config_local_dir()
            .context("could not determine a local config directory for this platform")?
            .join(STATE_DIR_NAME);
        let legacy = dirs::config_dir()
            .context("could not determine a config directory for this platform")?
            .join(STATE_DIR_NAME);
        Ok(adopt_state_dir(&preferred, &legacy))
    }
    #[cfg(not(windows))]
    {
        Ok(dirs::config_dir()
            .context("could not determine a config directory for this platform")?
            .join(STATE_DIR_NAME))
    }
}

/// Read-only counterpart of Windows enrollment adoption. Keep a running
/// legacy daemon addressable without moving its socket or account state.
#[cfg(any(windows, test))]
fn existing_state_dir(preferred: &Path, legacy: &Path) -> PathBuf {
    if preferred.join(CONFIG_FILE).exists() || !legacy.join(CONFIG_FILE).exists() {
        preferred.to_path_buf()
    } else {
        legacy.to_path_buf()
    }
}

/// Pick between the preferred state directory and a legacy one, migrating an
/// enrollment out of the legacy location when it is safe to do so.
///
/// "Enrolled" means the directory holds a `contributor.json`; a bare directory
/// counts for nothing, since both the CLI and the app create theirs on first
/// run whether or not anyone has logged in.
///
/// The migration is a single directory rename, so it either happens entirely
/// or not at all. It is skipped when the preferred directory already holds
/// state of its own, because merging two state directories is not atomic and a
/// half-merged one -- a config from here, a device key from there -- is worse
/// than one that simply has not moved yet. In that case the enrolled legacy
/// directory keeps being used and the caller is none the wiser.
#[cfg(any(windows, test))]
fn adopt_state_dir(preferred: &Path, legacy: &Path) -> PathBuf {
    if preferred.join(CONFIG_FILE).exists() || !legacy.join(CONFIG_FILE).exists() {
        return preferred.to_path_buf();
    }
    // An empty preferred directory is the ordinary case (the app makes one on
    // first run), and it is the only thing allowed to be in the way. Removing
    // it fails harmlessly if it holds anything at all.
    let _ = std::fs::remove_dir(preferred);
    if let Some(parent) = preferred.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::rename(legacy, preferred) {
        Ok(()) => preferred.to_path_buf(),
        Err(_) => legacy.to_path_buf(),
    }
}

/// The other channel's default state directories on this platform: where a
/// build of that channel keeps its enrollment when no override is set. On
/// Windows that is both the LocalAppData directory and the roaming one it
/// migrates from. Computing them has no side effect; [`adopt_state_dir`] is
/// never run for the other channel.
fn other_channel_default_dirs() -> Result<Vec<PathBuf>> {
    let name = crate::channel::OTHER_STATE_DIR_NAME;
    Ok(vec![
        #[cfg(windows)]
        dirs::config_local_dir()
            .context("could not determine a local config directory for this platform")?
            .join(name),
        dirs::config_dir()
            .context("could not determine a config directory for this platform")?
            .join(name),
    ])
}

/// The fixed refusal for a state directory override that resolves to the
/// other channel's default state directory or anything inside it. It names
/// no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("state-dir-other-channel")]
pub struct OtherChannelStateDir;

/// `path` with symlinks resolved, including for a path that does not exist
/// yet: the nearest existing ancestor is canonicalized and the rest is
/// re-appended with `.` dropped and `..` applied, so a missing tail cannot
/// step back out past the comparison.
fn resolve_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let components: Vec<Component> = absolute.components().collect();
    // The longest prefix that exists anchors the result; what follows it does
    // not exist, so it holds no symlink and its `..` steps are lexical.
    let (mut resolved, rest) = (0..=components.len())
        .rev()
        .find_map(|split| {
            let prefix: PathBuf = components[..split].iter().collect();
            let real = if split == 0 {
                Some(PathBuf::new())
            } else {
                prefix.canonicalize().ok()
            };
            real.map(|real| (real, &components[split..]))
        })
        .unwrap_or_default();
    for component in rest {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            other => resolved.push(other.as_os_str()),
        }
    }
    resolved
}

/// Refuse `dir`, a state directory named by the channel's override variable,
/// when it resolves to one of `other_defaults` or a path inside one. Both
/// sides are resolved first ([`resolve_path`]) and compared by path
/// component, so `trace-commons-staging` is not inside `trace-commons`.
///
/// The channels already keep apart by default: different directory names,
/// different override variables, separate keychain services and a refusal of
/// the other channel's hosts. This covers the one remaining case, an override
/// set by hand to the other channel's directory.
pub(crate) fn refuse_other_channel_state_dir(
    dir: &Path,
    other_defaults: &[PathBuf],
) -> Result<(), OtherChannelStateDir> {
    let dir = resolve_path(dir);
    for other in other_defaults {
        if path_is_within(&dir, &resolve_path(other)) {
            return Err(OtherChannelStateDir);
        }
    }
    Ok(())
}

/// Whether `path` is `base` or inside it, compared component by component.
///
/// On macOS and Windows a component matches ignoring ASCII case, because
/// their default filesystems (APFS, NTFS) treat `Trace-Commons` and
/// `trace-commons` as one directory. [`resolve_path`] canonicalizes only the
/// part that exists, so without this an override differing in case from a
/// directory that is not there yet would pass, and then be the same folder
/// once the other channel creates it. Elsewhere the comparison is exact.
fn path_is_within(path: &Path, base: &Path) -> bool {
    let mut path = path.components();
    base.components().all(|want| {
        path.next()
            .is_some_and(|have| component_matches(have.as_os_str(), want.as_os_str()))
    })
}

#[cfg(any(target_os = "macos", windows))]
fn component_matches(have: &std::ffi::OsStr, want: &std::ffi::OsStr) -> bool {
    have.as_encoded_bytes()
        .eq_ignore_ascii_case(want.as_encoded_bytes())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn component_matches(have: &std::ffi::OsStr, want: &std::ffi::OsStr) -> bool {
    have == want
}

/// The state directory [`ConfigStore::resolve`] would open, without opening
/// or creating it (on Windows the platform default may still move a legacy
/// enrollment, `adopt_state_dir`). Precedence:
/// 1. `explicit`, used as given
/// 2. `override_dir`, the value of the channel's override variable,
///    refused with [`OtherChannelStateDir`] when it resolves to the other
///    channel's default directory or inside it
/// 3. the platform default, see `platform_default_dir`
///
/// The C ABI's `tc_resolve_state_dir` calls this, so the macOS app, which picks its
/// directory in Swift, gets the same refusal as the CLI.
pub fn resolve_state_dir(
    explicit: Option<PathBuf>,
    override_dir: Option<PathBuf>,
) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        return Ok(dir);
    }
    if let Some(dir) = override_dir {
        refuse_other_channel_state_dir(&dir, &other_channel_default_dirs()?)?;
        return Ok(dir);
    }
    platform_default_dir()
}

/// Filesystem-backed store for contributor config, device key, and receipts.
#[derive(Clone)]
pub struct ConfigStore {
    dir: PathBuf,
    /// Runtime-only: set by an embedder that uses just the core's chat
    /// surface. Never persisted. See [`ConfigStore::into_chat_only`].
    chat_only: bool,
}

/// Test-lowered envelope limits, by state directory. See
/// `ConfigStore::lower_envelope_limit_for_tests`.
#[cfg(any(test, feature = "test-credential-store"))]
fn test_envelope_limits() -> &'static std::sync::Mutex<std::collections::HashMap<PathBuf, usize>> {
    static LIMITS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<PathBuf, usize>>,
    > = std::sync::OnceLock::new();
    LIMITS.get_or_init(Default::default)
}

/// A config naming the other channel's issuer or ingest is neither loaded nor
/// saved: a production build never talks to the staging server, nor the
/// reverse, whether the address came from an invite or a hand edit.
fn refuse_other_channel_services(cfg: &ContributorConfig) -> Result<()> {
    for url in [&cfg.issuer_url, &cfg.ingest_url] {
        crate::channel::refuse_other_channel_origin(url)?;
    }
    Ok(())
}

impl ConfigStore {
    /// Resolve the contributor state directory using precedence:
    /// 1. `explicit` flag
    /// 2. the channel's override variable, `crate::channel::STATE_DIR_ENV`
    ///    (`TRACE_COMMONS_CONTRIBUTOR_DIR` in a production build); a staging
    ///    build ignores the production variable. A value that resolves to
    ///    the other channel's default directory, or inside it, is refused
    ///    ([`refuse_other_channel_state_dir`])
    /// 3. the platform default, see [`platform_default_dir`]
    ///
    /// Creates the directory (mode 0700 on unix) if it does not exist.
    pub fn resolve(explicit: Option<PathBuf>) -> Result<Self> {
        let override_dir = std::env::var(crate::channel::STATE_DIR_ENV)
            .ok()
            .map(PathBuf::from);
        Self::open(resolve_state_dir(explicit, override_dir)?)
    }

    /// Locate state for an already-running daemon without creating a directory,
    /// changing permissions, or migrating a legacy Windows enrollment.
    /// A missing directory remains missing; the socket client reports it unreachable.
    pub(crate) fn resolve_existing(explicit: Option<PathBuf>) -> Result<Self> {
        let override_dir = std::env::var(crate::channel::STATE_DIR_ENV)
            .ok()
            .map(PathBuf::from);
        let dir = if explicit.is_some() || override_dir.is_some() {
            resolve_state_dir(explicit, override_dir)?
        } else {
            #[cfg(windows)]
            {
                let preferred = dirs::config_local_dir()
                    .context("config-state-dir-unavailable")?
                    .join(STATE_DIR_NAME);
                let legacy = dirs::config_dir()
                    .context("config-state-dir-unavailable")?
                    .join(STATE_DIR_NAME);
                existing_state_dir(&preferred, &legacy)
            }
            #[cfg(not(windows))]
            {
                platform_default_dir()?
            }
        };
        Ok(Self {
            dir,
            chat_only: false,
        })
    }

    /// Mark this store, and every clone of it, as belonging to a chat-only
    /// daemon. In memory only: nothing is written to the state directory.
    /// `DaemonSettings::source_roots` reads it, so a claude or codex source
    /// the contributor never declared resolves to `Off` rather than to the
    /// conventional per-user folder. A declared `Watch` root is unaffected.
    pub fn into_chat_only(mut self) -> Self {
        self.chat_only = true;
        self
    }

    /// Whether this store belongs to a chat-only daemon.
    pub fn is_chat_only(&self) -> bool {
        self.chat_only
    }

    /// Open (creating if necessary) the given directory as a contributor
    /// state store. Does not consult the environment.
    pub fn open(dir: PathBuf) -> Result<Self> {
        if !dir.exists() {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("creating contributor state dir {}", dir.display()))?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
                .with_context(|| format!("setting permissions on {}", dir.display()))?;
        }
        Ok(Self {
            dir,
            chat_only: false,
        })
    }

    /// The directory backing this store.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The envelope size every check against this state directory refuses
    /// over: the preview's `envelope-too-large` label, `approve`, the stored
    /// approved envelope, and `submit`'s and the witness path's size
    /// refusals all read it from here, so they cannot disagree.
    ///
    /// `MAX_ENVELOPE_BYTES` in every shipped build. Only a test build can
    /// lower it, per directory, with [`Self::lower_envelope_limit_for_tests`].
    pub fn envelope_limit_bytes(&self) -> usize {
        #[cfg(any(test, feature = "test-credential-store"))]
        if let Some(limit) = test_envelope_limits()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&self.dir)
        {
            return *limit;
        }
        crate::envelope::MAX_ENVELOPE_BYTES
    }

    /// Lowers [`Self::envelope_limit_bytes`] for this state directory, so a
    /// test can drive the oversized path without building a 256 MiB session.
    /// Every store opened on the same directory sees it, and no other
    /// directory does, so tests running in parallel do not see each other's
    /// limits. The directory is matched as the store was opened: a store
    /// opened under another spelling of the same path sees
    /// `MAX_ENVELOPE_BYTES`, which admits the test's oversized payload and
    /// fails its refusal assertion rather than passing it. Compiled only into
    /// test builds (`cfg(test)`, or the test-only
    /// `test-credential-store` feature; see `Cargo.toml`).
    #[cfg(any(test, feature = "test-credential-store"))]
    pub fn lower_envelope_limit_for_tests(&self, limit: usize) {
        assert!(
            limit <= crate::envelope::MAX_ENVELOPE_BYTES,
            "a test may lower the envelope limit, never raise it"
        );
        test_envelope_limits()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(self.dir.clone(), limit);
    }

    fn config_path(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE)
    }

    pub fn load_config(&self) -> Result<Option<ContributorConfig>> {
        let path = self.config_path();
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let cfg: ContributorConfig =
            serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
        refuse_other_channel_services(&cfg)?;
        Ok(Some(cfg))
    }

    pub fn save_config(&self, cfg: &ContributorConfig) -> Result<()> {
        refuse_other_channel_services(cfg)?;
        let body = serde_json::to_vec_pretty(cfg).context("serializing contributor config")?;
        crate::daemon::commons_credentials::save_config(self, cfg, &body)
    }

    /// Path to the device key file. Does not imply the file exists.
    pub fn device_key_path(&self) -> PathBuf {
        self.dir.join(DEVICE_KEY_FILE)
    }

    pub fn save_device_key(&self, pkcs8_der: &[u8]) -> Result<()> {
        use crate::daemon::commons_credentials::{self, Kind};
        let expected = commons_credentials::snapshot(self, Kind::Device)?;
        if self.device_key_path().exists() {
            anyhow::bail!("commons_device_identity_exists");
        }
        commons_credentials::replace(self, &expected, pkcs8_der, None)
    }

    pub fn load_device_key(&self) -> Result<Option<Vec<u8>>> {
        crate::daemon::commons_credentials::load(
            self,
            crate::daemon::commons_credentials::Kind::Device,
        )
    }

    fn receipts_path(&self) -> PathBuf {
        self.dir.join(RECEIPTS_FILE)
    }

    pub fn append_receipt(&self, r: &Receipt) -> Result<()> {
        let path = self.receipts_path();
        let existed = path.exists();
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| format!("opening {}", path.display()))?;
        if !existed {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))
                    .with_context(|| format!("setting permissions on {}", path.display()))?;
            }
        }
        let mut line = serde_json::to_string(r).context("serializing receipt")?;
        line.push('\n');
        file.write_all(line.as_bytes())
            .with_context(|| format!("writing {}", path.display()))?;
        Ok(())
    }

    pub fn load_receipts(&self) -> Result<Vec<Receipt>> {
        let path = self.receipts_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut receipts = Vec::new();
        let mut skipped = 0usize;
        for line in raw.lines() {
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Receipt>(line) {
                Ok(r) => receipts.push(r),
                Err(_) => skipped += 1,
            }
        }
        if skipped > 0 {
            tracing::warn!(skipped, "skipped unparseable receipt lines");
        }
        Ok(receipts)
    }

    /// Path to a daemon state file inside this store. Daemon state lives in
    /// the same 0700 directory as the device key, so the directory
    /// permissions are the single enforcing control for all of it.
    pub fn daemon_path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Atomically write a daemon state file at 0600.
    pub fn write_daemon_file(&self, name: &str, body: &[u8]) -> Result<()> {
        if name == ACCOUNT_SESSION_FILE {
            use crate::daemon::commons_credentials::{self, Kind};
            let expected = commons_credentials::snapshot(self, Kind::Account)?;
            return commons_credentials::replace(self, &expected, body, None);
        }
        let path = self.daemon_path(name);
        write_atomic_0600(&self.dir, &path, body)
    }

    /// Read a daemon state file, or `None` when it does not exist yet.
    pub fn read_daemon_file(&self, name: &str) -> Result<Option<Vec<u8>>> {
        if name == ACCOUNT_SESSION_FILE {
            return crate::daemon::commons_credentials::load(
                self,
                crate::daemon::commons_credentials::Kind::Account,
            );
        }
        let path = self.daemon_path(name);
        match std::fs::read(&path) {
            Ok(body) => Ok(Some(body)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Delete files only an older daemon wrote and nothing reads any more.
    /// A file that is already gone is not an error.
    pub(crate) fn remove_retired_files(&self) -> Result<()> {
        self.remove_daemon_file(RETIRED_REMEMBERED_CREDENTIALS_FILE)
    }

    /// Remove a daemon runtime file (socket, lock). Missing is not an error.
    pub fn remove_daemon_file(&self, name: &str) -> Result<()> {
        if name == ACCOUNT_SESSION_FILE {
            return crate::daemon::commons_credentials::clear(
                self,
                &[crate::daemon::commons_credentials::Kind::Account],
            );
        }
        let path = self.daemon_path(name);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("removing {}", path.display())),
        }
    }

    /// Remove all local contributor state (logout).
    ///
    /// Also sweeps orphaned atomic-write temp files (`.{name}.tmp-{uuid}`)
    /// that can be left behind if the process crashes between creating the
    /// temp file and renaming it into place in `write_atomic_0600`.
    pub fn wipe(&self) -> Result<()> {
        use crate::daemon::commons_credentials::{self, Kind};
        commons_credentials::clear_with(self, &Kind::ALL, || self.wipe_files())?;
        // The local state is gone even if the native service is locked. Keep
        // its cleanup journal for retry rather than restoring either secret.
        let _ = commons_credentials::cleanup(self);
        Ok(())
    }

    /// Remove the plain files of one enrollment ([`ENROLLMENT_FILES`]), their
    /// orphaned atomic-write temp files, and every stored approved envelope
    /// with its temp files. Missing is not an error.
    ///
    /// The credential references are not touched here: `unenroll` runs this
    /// inside `commons_credentials::clear_with`, which removes those first,
    /// under the same commit lock -- see `daemon::unenroll` for why that
    /// order is the fail-closed one.
    pub(crate) fn remove_enrollment_files(&self) -> Result<()> {
        // Stored envelopes are stamped with this enrollment's identity, so
        // they go with it -- see `wipe_files` below.
        self.remove_files_and_temps(&ENROLLMENT_FILES, |file_name| {
            file_name.starts_with(DAEMON_APPROVED_ENVELOPE_PREFIX)
                || file_name.starts_with(&format!(".{DAEMON_APPROVED_ENVELOPE_PREFIX}"))
        })
    }

    /// Remove `names` from this directory, with the temp files an atomic
    /// write of any of them left behind (`.{name}.tmp-*`), and every other
    /// entry `also` names. Missing is not an error.
    pub(crate) fn remove_files_and_temps(
        &self,
        names: &[&str],
        also: impl Fn(&str) -> bool,
    ) -> Result<()> {
        for name in names {
            let path = self.dir.join(name);
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("removing {}", path.display())),
            }
        }
        let tmp_prefixes: Vec<String> = names.iter().map(|name| format!(".{name}.tmp-")).collect();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(e).with_context(|| format!("reading dir {}", self.dir.display()));
            }
        };
        for entry in entries {
            let entry = entry.with_context(|| format!("reading dir {}", self.dir.display()))?;
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if also(&file_name)
                || tmp_prefixes
                    .iter()
                    .any(|prefix| file_name.starts_with(prefix))
            {
                let path = entry.path();
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
            }
        }
        Ok(())
    }

    fn wipe_files(&self) -> Result<()> {
        // Everything an enrollment owns goes first, through the one list
        // `unenroll` uses, so a file added there can never survive a logout.
        self.remove_enrollment_files()?;
        // The NEAR AI login record, under its own lock, so a write in flight
        // cannot bring it back.
        crate::daemon::nearai_credential::login_record::remove(self)?;
        // Token review payloads belong to this enrollment. Never traverse a
        // substituted link into an agent's session directory. Remaining raw
        // capture leases expire independently in Ironwire's bounded spool.
        // Collected exports belong to this contributor, while the native
        // agent profiles remain local session history. Never follow a
        // substituted staging symlink into someone else's files.
        for directory in [
            crate::managed::opencode::STAGING,
            crate::managed::native_collection::STAGING,
            crate::managed::session_binding::DIRECTORY,
            crate::managed::collection_plan::DIRECTORY,
            DAEMON_CHAT_ROUTE_DIR,
            DAEMON_CHAT_ATTACHMENTS_DIR,
        ] {
            let staged = self.dir.join(directory);
            match std::fs::symlink_metadata(&staged) {
                Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
                    std::fs::remove_dir_all(&staged).context("removing managed exports")?
                }
                Ok(_) => std::fs::remove_file(&staged).context("removing managed export link")?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).context("reading managed exports"),
            }
        }
        let bundles = self.dir.join("token-bundles");
        match std::fs::symlink_metadata(&bundles) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
                std::fs::remove_dir_all(&bundles).context("removing token review journal")?
            }
            Ok(_) => std::fs::remove_file(&bundles).context("removing token review link")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("reading token review journal"),
        }
        for name in [
            CONFIG_FILE,
            DEVICE_KEY_FILE,
            RECEIPTS_FILE,
            NEAR_AI_NOTICE_MARKER_FILE,
            DAEMON_SETTINGS_FILE,
            DAEMON_CLAUDE_DESKTOP_CONNECTION_FILE,
            DAEMON_SETUP_COMPLETION_FILE,
            DAEMON_STATE_FILE,
            DAEMON_PROJECTS_FILE,
            DAEMON_QUEUE_FILE,
            DAEMON_HISTORY_FILE,
            DAEMON_AUDIT_FILE,
            ACCOUNT_SESSION_FILE,
            DAEMON_INFERENCE_CONNECTION_FILE,
            DAEMON_PAYOUT_LINK_FILE,
            DAEMON_PAYOUT_ORG_NAMES_FILE,
            STAGED_DEVICE_KEY_FILE,
            IDENTITY_SWITCH_JOURNAL_FILE,
            LEGACY_INVITE_LINK_FILE,
            INVITE_SUBJECT_FILE,
            LEGACY_INVITE_REFUSAL_FILE,
            RETIRED_REMEMBERED_CREDENTIALS_FILE,
            DAEMON_SETTLEMENT_FEATURES_FILE,
            DAEMON_CHAT_DB_FILE,
            "chat.sqlite-wal",
            "chat.sqlite-shm",
            crate::daemon::terms_state::TERMS_STATE_FILE,
        ] {
            let path = self.dir.join(name);
            if path.exists() {
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
            }
        }

        let tmp_prefixes: Vec<String> = [
            CONFIG_FILE,
            DEVICE_KEY_FILE,
            RECEIPTS_FILE,
            DAEMON_SETTINGS_FILE,
            DAEMON_SETUP_COMPLETION_FILE,
            DAEMON_STATE_FILE,
            DAEMON_PROJECTS_FILE,
            DAEMON_QUEUE_FILE,
            DAEMON_HISTORY_FILE,
            DAEMON_AUDIT_FILE,
            ACCOUNT_SESSION_FILE,
            DAEMON_INFERENCE_CONNECTION_FILE,
            DAEMON_PAYOUT_LINK_FILE,
            DAEMON_PAYOUT_ORG_NAMES_FILE,
            STAGED_DEVICE_KEY_FILE,
            IDENTITY_SWITCH_JOURNAL_FILE,
            LEGACY_INVITE_LINK_FILE,
            INVITE_SUBJECT_FILE,
            LEGACY_INVITE_REFUSAL_FILE,
            RETIRED_REMEMBERED_CREDENTIALS_FILE,
            DAEMON_SETTLEMENT_FEATURES_FILE,
            DAEMON_CHAT_DB_FILE,
            crate::daemon::terms_state::TERMS_STATE_FILE,
        ]
        .into_iter()
        .map(|name| format!(".{name}.tmp-"))
        .collect();
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(e).with_context(|| format!("reading dir {}", self.dir.display()));
            }
        };
        for entry in entries {
            let entry = entry.with_context(|| format!("reading dir {}", self.dir.display()))?;
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            // Stored approved envelopes are one file per queue entry, so they
            // cannot be named in the fixed list above. They are redacted trace
            // content at rest and must not outlive the enrollment that
            // produced them -- see `daemon::approved_envelope`. Their temp
            // files share the same prefix and are swept by the same test.
            let is_approved_envelope = file_name.starts_with(DAEMON_APPROVED_ENVELOPE_PREFIX)
                || file_name.starts_with(&format!(".{DAEMON_APPROVED_ENVELOPE_PREFIX}"));
            if is_approved_envelope
                || tmp_prefixes
                    .iter()
                    .any(|prefix| file_name.starts_with(prefix))
            {
                let path = entry.path();
                std::fs::remove_file(&path)
                    .with_context(|| format!("removing orphaned temp file {}", path.display()))?;
            }
        }
        Ok(())
    }
}

/// Test-only helpers shared with the daemon modules, which all need a
/// throwaway store rooted in a tempdir.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::ConfigStore;
    use sha2::Digest as _;

    /// A loopback address that refuses connections and that no test can be
    /// handed. A port bound and released goes back to the pool, and a
    /// server another test binds to port 0 could take it and answer
    /// (#1759). Port 1 (tcpmux) is below every ephemeral range, nothing
    /// listens there, and the refusal is immediate on every platform; a
    /// socket bound and never listening is refused on Linux but silently
    /// dropped on macOS.
    pub(crate) fn refusing_addr() -> std::net::SocketAddr {
        std::net::SocketAddr::from(([127, 0, 0, 1], 1))
    }

    pub(crate) fn temp_store() -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        crate::daemon::cloud_credential_test_support::install(&store);
        (dir, store)
    }

    /// A wallet account in the shape V61 leaves behind: a tenant id and an
    /// account anchor with no arithmetic relationship to each other.
    ///
    /// Returns `(tenant_id, anchor)`, where `anchor` is the 64 hex characters
    /// an admission binding carries -- the stored `anchor_hash` without its
    /// `sha256:` prefix.
    ///
    /// # Why this exists, and why writing the literal instead is a bug
    ///
    /// Four fixtures in this workspace built `format!("near-{}", anchor)`:
    /// `daemon::approved_envelope`, `witness::transport`,
    /// `daemon::admission_setup`, and `daemon::account_onboarding`. That is the
    /// shape V58's `CHECK (tenant_id = 'near-' || substring(anchor_hash from
    /// 8))` produced; V61 made the anchor a keyed blind index and the tenant id
    /// 32 random bytes, and V62 dropped the constraint. Since then the two are
    /// equal for no real account.
    ///
    /// A fixture in the old shape is not merely unrealistic -- it is the only
    /// world in which the retired coupling holds, so a test written against it
    /// **cannot fail** when production code still assumes that coupling. That
    /// is not hypothetical: `verify_admission_context` read a tenant id as an
    /// account anchor on the live upload path and refused every
    /// admission-bearing submission, while
    /// `signed_admission_must_match_our_account_challenge_and_exact_receipt` --
    /// a test named for exactly that property, with a ten-field mutation matrix
    /// over the evidence -- passed throughout, because its fixture supplied the
    /// coupled pair. Correcting the fixture was the whole of what made it fail.
    ///
    /// # What the assertion below can and cannot catch
    ///
    /// Two independently drawn 32-byte values are never equal in practice, so
    /// the check never fires on the values themselves. That is not what it is
    /// for. It fires when a maintainer later edits **this function** to derive
    /// one side from the other -- `format!("near-{anchor}")` being the obvious
    /// and historically attested way to do it -- which is the mutation that
    /// would silently re-couple every caller at once.
    ///
    /// It is containment rather than equality, matching
    /// `near_account_identity::tenant_id_is_independent_of_every_public_input`
    /// on the server side, so a tenant id that merely *embeds* the anchor is
    /// caught too.
    ///
    /// It still cannot catch a derivation that transforms the anchor -- a
    /// reversed or re-encoded digest would pass. Nothing cheap can, short of
    /// the newtype in #794 that makes the coupling unrepresentable. So the
    /// doc comment above, which names the sites and the failure, is doing more
    /// of the work here than the assertion is; treat it as the primary control
    /// and the assertion as the backstop, not the other way round.
    pub(crate) fn v61_account() -> (String, String) {
        let anchor = hex::encode(<[u8; 32]>::from(sha2::Sha256::digest(
            uuid::Uuid::new_v4().as_bytes(),
        )));
        let tenant = format!(
            "near-{}",
            hex::encode(<[u8; 32]>::from(sha2::Sha256::digest(
                uuid::Uuid::new_v4().as_bytes()
            )))
        );
        assert!(
            !tenant.contains(&anchor) && !anchor.contains(tenant.trim_start_matches("near-")),
            "v61_account derived one side from the other; the whole point of \
             this constructor is that a tenant id and an account anchor share \
             no value. See #794."
        );
        (tenant, anchor)
    }

    #[cfg(test)]
    mod tests {
        /// The constructor is a control, so it gets a test that can go red in
        /// CI rather than only an assertion that fires if someone edits it.
        ///
        /// Modelled on the server's
        /// `tenant_id_is_independent_of_every_public_input`: draw repeatedly,
        /// and require that no draw repeats and that neither side ever
        /// contains the other. A `v61_account` rewritten to couple the two
        /// fails here, with a name that says what broke.
        #[test]
        fn v61_account_draws_the_two_halves_independently() {
            let mut tenants = std::collections::BTreeSet::new();
            let mut anchors = std::collections::BTreeSet::new();
            for _ in 0..64 {
                let (tenant, anchor) = super::v61_account();
                let suffix = tenant
                    .strip_prefix("near-")
                    .expect("a wallet tenant id keeps the namespace consumers match on");
                assert_eq!(suffix.len(), 64, "{tenant}");
                assert_eq!(anchor.len(), 64, "{anchor}");
                assert_ne!(suffix, anchor, "the two halves are the same value");
                assert!(
                    !tenant.contains(&anchor) && !anchor.contains(suffix),
                    "one half embeds the other"
                );
                assert!(tenants.insert(tenant), "a tenant id repeated across draws");
                assert!(anchors.insert(anchor), "an anchor repeated across draws");
            }
        }
    }
}

/// Write `body` to `path` atomically (temp file in the same dir, then
/// rename), setting 0600 permissions on unix.
///
/// The implementation, its Windows retry and its tests live in the platform
/// crate, which the Insights store shares; re-exported at its old path.
pub(crate) use trace_commons_contributor_platform::local_files::write_atomic_0600;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    /// Only scheme, host and port survive from `ingest_url`: not its path,
    /// query, fragment, or any userinfo someone put in the configured string.
    #[test]
    fn ingest_origin_url_keeps_only_the_origin_of_the_ingest_url() {
        for ingest in [
            "https://commons.example/v1/traces",
            "https://commons.example/v1/traces/",
            "https://commons.example/v1/traces?x=1#frag",
            "https://user:secret@commons.example/v1/traces",
            "https://commons.example",
        ] {
            assert_eq!(
                ingest_origin_url(ingest, "/v1/community/leaderboard")
                    .unwrap()
                    .as_str(),
                "https://commons.example/v1/community/leaderboard",
                "ingest_url = {ingest}"
            );
        }
        assert_eq!(
            ingest_origin_url("https://commons.example:8443/v1/traces", "/a?b=c")
                .unwrap()
                .as_str(),
            "https://commons.example:8443/a?b=c"
        );
        assert!(ingest_origin_url("not a url", "/a").is_err());
        assert!(ingest_origin_url("https://commons.example", "/a#frag").is_err());
    }

    fn store() -> (tempfile::TempDir, ConfigStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().to_path_buf()).unwrap();
        (dir, store)
    }

    /// A tempdir's path with symlinks resolved (on macOS `/var` is a link to
    /// `/private/var`), so expected paths compare like the check's own.
    fn real_root() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let real = root.path().canonicalize().unwrap();
        (root, real)
    }

    fn refused_as_other_channel(candidate: &Path, other_default: &Path) -> bool {
        match refuse_other_channel_state_dir(candidate, &[other_default.to_path_buf()]) {
            Ok(()) => false,
            Err(err) => {
                assert_eq!(err.to_string(), "state-dir-other-channel");
                true
            }
        }
    }

    #[test]
    fn an_override_naming_the_other_channel_default_is_refused() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        // Whether or not the other channel has ever run here.
        assert!(refused_as_other_channel(&other, &other));
        std::fs::create_dir_all(&other).unwrap();
        assert!(refused_as_other_channel(&other, &other));
        assert!(refused_as_other_channel(&other.join(""), &other));
    }

    #[test]
    fn an_override_inside_the_other_channel_default_is_refused() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        std::fs::create_dir_all(other.join("nested")).unwrap();
        assert!(refused_as_other_channel(&other.join("nested"), &other));
    }

    #[test]
    fn an_override_under_a_missing_child_of_the_other_channel_default_is_refused() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        std::fs::create_dir_all(&other).unwrap();
        assert!(refused_as_other_channel(
            &other.join("not-yet").join("deeper"),
            &other
        ));
        // `..` is resolved, not compared as text, in both directions.
        assert!(refused_as_other_channel(
            &root
                .join("elsewhere")
                .join("..")
                .join(crate::channel::OTHER_STATE_DIR_NAME),
            &other
        ));
        assert!(!refused_as_other_channel(
            &other.join("not-yet").join("..").join(".."),
            &other
        ));
    }

    #[cfg(unix)]
    #[test]
    fn an_override_symlinked_to_the_other_channel_default_is_refused() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        std::fs::create_dir_all(&other).unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert!(refused_as_other_channel(&link, &other));
        assert!(refused_as_other_channel(&link.join("missing"), &other));
        // The other default reached through a link of its own.
        let (_second, second) = real_root();
        let other_link = second.join(crate::channel::OTHER_STATE_DIR_NAME);
        std::os::unix::fs::symlink(&other, &other_link).unwrap();
        assert!(refused_as_other_channel(&other, &other_link));
    }

    /// Paths compare by component: `trace-commons` and
    /// `trace-commons-staging` share a prefix and nothing else.
    #[test]
    fn a_sibling_sharing_the_other_channel_name_prefix_is_allowed() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        let own = root.join(crate::channel::STATE_DIR_NAME);
        let longer = root.join(format!("{}-x", crate::channel::OTHER_STATE_DIR_NAME));
        for dir in [&other, &own, &longer] {
            std::fs::create_dir_all(dir).unwrap();
        }
        assert!(!refused_as_other_channel(&own, &other));
        assert!(!refused_as_other_channel(&longer, &other));
        assert!(!refused_as_other_channel(&root, &other));
        assert!(refused_as_other_channel(&other, &other));
    }

    /// APFS and NTFS are case-insensitive by default, so on macOS and
    /// Windows a case variant of the other channel's directory is that
    /// directory, whether or not it exists yet. Linux compares exactly.
    #[test]
    fn a_case_variant_of_a_missing_other_channel_default_follows_the_platform() {
        let (_root, root) = real_root();
        let other = root.join(crate::channel::OTHER_STATE_DIR_NAME);
        let upper = root.join(crate::channel::OTHER_STATE_DIR_NAME.to_ascii_uppercase());
        assert!(!other.exists() && !upper.exists());
        let case_insensitive = cfg!(any(target_os = "macos", windows));
        assert_eq!(refused_as_other_channel(&upper, &other), case_insensitive);
        assert_eq!(
            refused_as_other_channel(&upper.join("nested"), &other),
            case_insensitive
        );
        // Still by component: a case variant of a longer sibling is not it.
        let longer = root.join(format!(
            "{}-X",
            crate::channel::OTHER_STATE_DIR_NAME.to_ascii_uppercase()
        ));
        assert!(!refused_as_other_channel(&longer, &other));
    }

    #[test]
    fn resolve_state_dir_takes_explicit_then_override_then_the_default() {
        let other = other_channel_default_dirs().unwrap().remove(0);
        // An explicit directory is the caller's own choice and is not checked.
        assert_eq!(
            resolve_state_dir(Some(other.clone()), Some(PathBuf::from("/elsewhere"))).unwrap(),
            other
        );
        let (_root, root) = real_root();
        let own = root.join("own");
        assert_eq!(resolve_state_dir(None, Some(own.clone())).unwrap(), own);
        assert_eq!(
            resolve_state_dir(None, None).unwrap(),
            platform_default_dir().unwrap()
        );
    }

    #[test]
    fn resolve_state_dir_refuses_an_override_naming_the_other_channel_default() {
        for other in other_channel_default_dirs().unwrap() {
            for candidate in [other.clone(), other.join("nested")] {
                let err = resolve_state_dir(None, Some(candidate)).unwrap_err();
                assert!(err.downcast_ref::<OtherChannelStateDir>().is_some());
                assert_eq!(err.to_string(), "state-dir-other-channel");
            }
        }
    }

    #[test]
    fn the_other_channel_default_dirs_carry_the_other_channel_name() {
        let dirs = other_channel_default_dirs().unwrap();
        assert!(!dirs.is_empty());
        for dir in dirs {
            assert_eq!(
                dir.file_name().unwrap(),
                std::ffi::OsStr::new(crate::channel::OTHER_STATE_DIR_NAME)
            );
        }
        assert_ne!(
            crate::channel::OTHER_STATE_DIR_NAME,
            crate::channel::STATE_DIR_NAME
        );
    }

    /// A directory that looks enrolled: what `adopt_state_dir` keys off.
    fn enrolled_dir(path: &Path) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join(CONFIG_FILE), b"{}").unwrap();
    }

    #[test]
    fn state_dir_is_the_preferred_one_when_it_holds_the_enrollment() {
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");
        enrolled_dir(&preferred);
        enrolled_dir(&legacy);

        // Both enrolled is the ambiguous case, and moving the legacy one over
        // the top would destroy an enrollment. The preferred directory wins
        // and the legacy one is left exactly where it was.
        assert_eq!(adopt_state_dir(&preferred, &legacy), preferred);
        assert!(legacy.join(CONFIG_FILE).exists());
    }

    #[test]
    fn state_dir_migrates_an_enrollment_left_in_the_legacy_location() {
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");
        enrolled_dir(&legacy);
        std::fs::write(legacy.join(DEVICE_KEY_FILE), b"key").unwrap();

        assert_eq!(adopt_state_dir(&preferred, &legacy), preferred);
        assert!(preferred.join(CONFIG_FILE).exists());
        // The whole directory moved, not just the config: a device key left
        // behind is an enrollment that cannot upload.
        assert_eq!(
            std::fs::read(preferred.join(DEVICE_KEY_FILE)).unwrap(),
            b"key"
        );
        assert!(!legacy.exists());
    }

    #[test]
    fn state_dir_migrates_past_an_empty_preferred_directory() {
        // The app creates its state directory on first run whether or not
        // anyone has enrolled, so an empty directory in the way is the normal
        // case, not an exotic one.
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");
        std::fs::create_dir_all(&preferred).unwrap();
        enrolled_dir(&legacy);

        assert_eq!(adopt_state_dir(&preferred, &legacy), preferred);
        assert!(preferred.join(CONFIG_FILE).exists());
        assert!(!legacy.exists());
    }

    #[test]
    fn state_dir_keeps_using_the_legacy_one_rather_than_splitting_state() {
        // Preferred holds something but no enrollment (daemon settings from
        // the app, say). Merging two directories is not atomic, and a
        // half-merged state directory is worse than an unmigrated one, so
        // this keeps using the enrolled directory where it is.
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");
        std::fs::create_dir_all(&preferred).unwrap();
        std::fs::write(preferred.join(DAEMON_SETTINGS_FILE), b"{}").unwrap();
        enrolled_dir(&legacy);

        assert_eq!(adopt_state_dir(&preferred, &legacy), legacy);
        assert!(legacy.join(CONFIG_FILE).exists());
        assert!(preferred.join(DAEMON_SETTINGS_FILE).exists());
    }

    #[test]
    fn state_dir_is_the_preferred_one_when_nothing_is_enrolled_anywhere() {
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");

        assert_eq!(adopt_state_dir(&preferred, &legacy), preferred);
        assert!(!legacy.exists());
    }

    fn sample_config() -> ContributorConfig {
        ContributorConfig {
            inference_receipt_endpoint: None,
            consent_scopes_chosen: Some(false),
            witness_origin: None,
            account_identity: None,
            inference_receipt_check_attestation: false,
            schema_version: CONTRIBUTOR_CONFIG_SCHEMA_VERSION.to_string(),
            issuer_url: "https://issuer.example".into(),
            ingest_url: "https://ingest.example".into(),
            audience: "trace-commons-upload".into(),
            tenant_id: "tenant-abc".into(),
            instance_id: "instance-1".into(),
            user_subject: "user-1".into(),
            device_key_id: "sha256:00".into(),
            consent_scopes: vec!["debugging_evaluation".into()],
            allowed_hosts: None,
            display_handle: None,
            public_bio: None,
            public_since: None,
            witness: None,
        }
    }

    #[test]
    fn config_round_trip_and_permissions() {
        let (_d, store) = store();
        assert!(store.load_config().unwrap().is_none());
        store.save_config(&sample_config()).unwrap();
        let loaded = store.load_config().unwrap().unwrap();
        assert_eq!(loaded.tenant_id, "tenant-abc");
        // Unix permission bits do not exist on Windows; the file's mode is
        // only meaningful to assert on unix.
        #[cfg(unix)]
        {
            let mode = std::fs::metadata(store_path(&store, "contributor.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    /// A config written before this field existed reads as off. The
    /// check must never switch itself on for an existing install.
    fn identity_cfg(tenant: &str, recorded: Option<&str>) -> ContributorConfig {
        let mut value = serde_json::json!({
            "schema_version": "1", "issuer_url": "https://i", "ingest_url": "https://g",
            "audience": "a", "tenant_id": tenant, "instance_id": "i", "user_subject": "s",
            "device_key_id": "d", "consent_scopes": []
        });
        if let Some(recorded) = recorded {
            value["account_identity"] = recorded.into();
        }
        serde_json::from_value(value).unwrap()
    }

    /// F10 decision 4: the recorded identity kind decides how an account in
    /// either namespace signs in; with none recorded, the namespace decides
    /// as it did; outside both namespaces nothing does.
    #[test]
    fn the_recorded_identity_kind_decides_how_an_account_signs_in() {
        use trace_commons_protocol::account_login_change::IdentityKind::{NearAiLogin, Wallet};
        let near = format!("near-{}", "ab".repeat(32));
        let near_ai = format!("nearai-{}", "ab".repeat(32));
        let cases = [
            (near.as_str(), None, Some(Wallet)),
            (near.as_str(), Some("wallet"), Some(Wallet)),
            (near.as_str(), Some("near_ai_login"), Some(NearAiLogin)),
            (near_ai.as_str(), None, Some(NearAiLogin)),
            (near_ai.as_str(), Some("near_ai_login"), Some(NearAiLogin)),
            ("tenant-abc", None, None),
            ("tenant-abc", Some("near_ai_login"), None),
            ("near-short", Some("near_ai_login"), None),
        ];
        for (tenant, recorded, expected) in cases {
            let cfg = identity_cfg(tenant, recorded);
            assert_eq!(cfg.signs_in_with(), expected, "{tenant} {recorded:?}");
            assert_eq!(
                cfg.signs_in_with_near_ai(),
                expected == Some(NearAiLogin),
                "{tenant} {recorded:?}"
            );
        }
    }

    /// The one-off migration records the namespace's answer on a config
    /// that has none, never overwrites a recorded kind, and leaves a tenant
    /// outside both namespaces alone. An absent kind is not written out.
    #[test]
    fn the_identity_kind_is_recorded_once_from_the_namespace() {
        use trace_commons_protocol::account_login_change::IdentityKind::{NearAiLogin, Wallet};
        let near = format!("near-{}", "ab".repeat(32));
        let mut unrecorded = identity_cfg(&near, None);
        let json = serde_json::to_value(&unrecorded).unwrap();
        assert!(
            json.get("account_identity").is_none(),
            "absent stays absent"
        );
        assert!(unrecorded.record_identity_from_namespace());
        assert_eq!(unrecorded.account_identity, Some(Wallet));
        assert!(!unrecorded.record_identity_from_namespace(), "once");

        let mut changed = identity_cfg(&near, Some("near_ai_login"));
        assert!(!changed.record_identity_from_namespace());
        assert_eq!(changed.account_identity, Some(NearAiLogin));

        let mut invite = identity_cfg("tenant-abc", None);
        assert!(!invite.record_identity_from_namespace());
        assert_eq!(invite.account_identity, None);
    }

    #[test]
    fn the_attestation_check_is_off_for_a_config_that_predates_it() {
        let json = r#"{"schema_version":"1","issuer_url":"https://i","ingest_url":"https://g","audience":"a","tenant_id":"t","instance_id":"i","user_subject":"s","device_key_id":"d","consent_scopes":[]}"#;
        let cfg: ContributorConfig = serde_json::from_str(json).unwrap();
        assert!(!cfg.inference_receipt_check_attestation);
    }

    /// R7: a config written before the scope choice was recorded holds no
    /// choice, so the Flow 1 grant stays refused until the picker runs.
    #[test]
    fn a_config_that_predates_the_scope_choice_record_holds_no_choice() {
        let json = r#"{"schema_version":"1","issuer_url":"https://i","ingest_url":"https://g","audience":"a","tenant_id":"t","instance_id":"i","user_subject":"s","device_key_id":"d","consent_scopes":["debugging_evaluation"]}"#;
        let cfg: ContributorConfig = serde_json::from_str(json).unwrap();
        assert_ne!(cfg.consent_scopes_chosen, Some(true));
        assert!(crate::flow1::grant_precondition(true, Some(&cfg)).is_err());
    }

    /// The migration rule. No released client ever wrote the scope-choice
    /// record, so a config without the key belongs to someone who joined
    /// before it existed, and sends as it always did. Only an enrollment that
    /// records `false` -- every enrollment made since -- is held.
    #[test]
    fn a_config_that_predates_the_scope_choice_record_is_not_held() {
        let json = r#"{"schema_version":"1","issuer_url":"https://i","ingest_url":"https://g","audience":"a","tenant_id":"t","instance_id":"i","user_subject":"s","device_key_id":"d","consent_scopes":["debugging_evaluation"]}"#;
        let cfg: ContributorConfig = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.consent_scopes_chosen, None);
        assert_eq!(consent_hold(Some(&cfg)), None);
    }

    #[test]
    fn an_enrolment_whose_scopes_nobody_chose_is_held() {
        let mut cfg = sample_config();
        cfg.consent_scopes_chosen = Some(false);
        assert_eq!(consent_hold(Some(&cfg)), Some(CONSENT_SCOPES_NOT_CHOSEN));
        assert_eq!(CONSENT_SCOPES_NOT_CHOSEN, "consent-scopes-not-chosen");
        cfg.consent_scopes_chosen = Some(true);
        assert_eq!(consent_hold(Some(&cfg)), None);
        // No enrollment, nothing to send under: not this hold's to answer.
        assert_eq!(consent_hold(None), None);
    }

    /// Absence survives a save, so rewriting a legacy config for any other
    /// reason does not turn it into an unchosen enrollment.
    #[test]
    fn a_legacy_config_keeps_no_record_across_a_save() {
        let (_d, store) = store();
        let mut cfg = sample_config();
        cfg.consent_scopes_chosen = None;
        store.save_config(&cfg).unwrap();
        let raw = std::fs::read_to_string(store_path(&store, "contributor.json")).unwrap();
        assert!(!raw.contains("consent_scopes_chosen"));
        assert_eq!(
            store.load_config().unwrap().unwrap().consent_scopes_chosen,
            None
        );

        cfg.consent_scopes_chosen = Some(false);
        store.save_config(&cfg).unwrap();
        assert_eq!(
            store.load_config().unwrap().unwrap().consent_scopes_chosen,
            Some(false)
        );
    }

    #[test]
    fn device_key_round_trip_and_permissions() {
        let (_d, store) = store();
        assert!(store.load_device_key().unwrap().is_none());
        store.save_device_key(b"fake-der-bytes").unwrap();
        assert_eq!(store.load_device_key().unwrap().unwrap(), b"fake-der-bytes");
        // Unix permission bits do not exist on Windows; the file's mode is
        // only meaningful to assert on unix.
        #[cfg(unix)]
        {
            let mode = std::fs::metadata(store.device_key_path())
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn receipts_append_load_and_skip_garbage() {
        let (_d, store) = store();
        let r = Receipt {
            submission_id: uuid::Uuid::new_v4(),
            session_hash: "sha256:aa".into(),
            source: "claude-code".into(),
            submitted_at: chrono::Utc::now(),
            status: "accepted".into(),
            approved_unattended: None,
            approved_verdict: None,
            uploaded_bytes: None,
        };
        store.append_receipt(&r).unwrap();
        // Simulate a corrupt line.
        std::fs::write(
            store_path(&store, "receipts.jsonl"),
            format!("{}\nnot-json\n", serde_json::to_string(&r).unwrap()),
        )
        .unwrap();
        let loaded = store.load_receipts().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].session_hash, "sha256:aa");
    }

    /// K7: a receipts line written before `approved_unattended` /
    /// `approved_verdict` existed must still load -- and load as UNRECORDED
    /// (`None`, `None`), never as "you approved", rather than being skipped
    /// as garbage.
    #[test]
    fn a_receipt_line_written_before_provenance_existed_still_loads() {
        let (_d, store) = store();
        let old_line = serde_json::json!({
            "submission_id": uuid::Uuid::new_v4(),
            "session_hash": "sha256:aa",
            "source": "claude-code",
            "submitted_at": chrono::Utc::now(),
            "status": "accepted",
        });
        std::fs::write(
            store_path(&store, "receipts.jsonl"),
            format!("{}\n", serde_json::to_string(&old_line).unwrap()),
        )
        .unwrap();
        let loaded = store.load_receipts().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].approved_unattended, None);
        assert_eq!(loaded[0].approved_verdict, None);
    }

    /// K10: a receipts line written before `uploaded_bytes` existed must
    /// still load.
    #[test]
    fn a_receipt_line_written_before_uploaded_bytes_existed_still_loads() {
        let (_d, store) = store();
        let old_line = serde_json::json!({
            "submission_id": uuid::Uuid::new_v4(),
            "session_hash": "sha256:aa",
            "source": "claude-code",
            "submitted_at": chrono::Utc::now(),
            "status": "accepted",
        });
        std::fs::write(
            store_path(&store, "receipts.jsonl"),
            format!("{}\n", serde_json::to_string(&old_line).unwrap()),
        )
        .unwrap();
        let loaded = store.load_receipts().unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].uploaded_bytes, None);
    }

    #[test]
    fn an_old_config_naming_the_retired_scan_loads_and_drops_it_on_save() {
        // Any value, not only "near-ai": the whole key is retired.
        for value in ["near-ai", "bogus"] {
            let (_d, store) = store();
            store.save_config(&sample_config()).unwrap();
            let path = store_path(&store, CONFIG_FILE);
            let mut raw: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            raw["pii_filter"] = serde_json::json!(value);
            std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();

            let cfg = store.load_config().unwrap().expect("an old config loads");
            assert_eq!(cfg.tenant_id, "tenant-abc");
            store.save_config(&cfg).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(saved.get("pii_filter").is_none(), "{value}: {saved}");
        }
    }

    #[test]
    fn wipe_removes_the_settlement_feature_cache_and_its_temp_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path().join("state")).unwrap();
        store
            .write_daemon_file(DAEMON_SETTLEMENT_FEATURES_FILE, b"{}")
            .unwrap();
        let orphan = dir
            .path()
            .join("state")
            .join(format!(".{DAEMON_SETTLEMENT_FEATURES_FILE}.tmp-synthetic"));
        std::fs::write(&orphan, b"{}").unwrap();
        store.wipe().unwrap();
        assert!(
            store
                .read_daemon_file(DAEMON_SETTLEMENT_FEATURES_FILE)
                .unwrap()
                .is_none(),
            "wipe() left the settlement feature cache"
        );
        assert!(!orphan.exists(), "wipe() left a settlement cache temp file");
    }

    #[test]
    fn wipe_removes_state() {
        let (_d, store) = store();
        store.save_config(&sample_config()).unwrap();
        store.save_device_key(b"k").unwrap();
        // A marker the retired NEAR AI notice left behind.
        std::fs::write(store_path(&store, NEAR_AI_NOTICE_MARKER_FILE), b"").unwrap();
        store.wipe().unwrap();
        assert!(store.load_config().unwrap().is_none());
        assert!(store.load_device_key().unwrap().is_none());
        // Logout also sweeps the retired notice's marker an older build left.
        assert!(!store_path(&store, NEAR_AI_NOTICE_MARKER_FILE).exists());
    }

    #[test]
    fn wipe_removes_token_reviews_and_preserves_agent_sources() {
        let (_d, store) = store();
        std::fs::create_dir_all(store.dir.join("token-bundles")).unwrap();
        std::fs::write(store.dir.join("token-bundles/review.json"), b"private").unwrap();
        std::fs::write(store.dir.join("agent-session.jsonl"), b"original").unwrap();
        store.wipe().unwrap();
        assert!(!store.dir.join("token-bundles").exists());
        assert_eq!(
            std::fs::read(store.dir.join("agent-session.jsonl")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn wipe_removes_managed_exports_but_keeps_native_profiles() {
        let (_d, store) = store();
        let staged = store.dir.join(crate::managed::opencode::STAGING);
        std::fs::create_dir(&staged).unwrap();
        std::fs::write(staged.join("trace.json"), b"private").unwrap();
        let native_staged = store.dir.join(crate::managed::native_collection::STAGING);
        std::fs::create_dir(&native_staged).unwrap();
        std::fs::write(native_staged.join("trace.jsonl"), b"private").unwrap();
        let plans = store.dir.join(crate::managed::collection_plan::DIRECTORY);
        std::fs::create_dir(&plans).unwrap();
        std::fs::write(plans.join("plan.json"), b"private").unwrap();
        let profile = store.dir.join("managed-profiles");
        std::fs::create_dir(&profile).unwrap();
        std::fs::write(profile.join("native-session"), b"original").unwrap();
        store.wipe().unwrap();
        assert!(!staged.exists());
        assert!(!native_staged.exists());
        assert!(!plans.exists());
        assert_eq!(
            std::fs::read(profile.join("native-session")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn wipe_removes_daemon_state() {
        // Daemon state outliving a logout would hand the next person to
        // enroll on this machine the previous contributor's auto-upload
        // opt-ins and their contribution history.
        let (_d, store) = store();
        let names = [
            DAEMON_SETTINGS_FILE,
            DAEMON_SETUP_COMPLETION_FILE,
            DAEMON_STATE_FILE,
            DAEMON_PROJECTS_FILE,
            DAEMON_QUEUE_FILE,
            DAEMON_HISTORY_FILE,
            DAEMON_AUDIT_FILE,
            ACCOUNT_SESSION_FILE,
            DAEMON_INFERENCE_CONNECTION_FILE,
            DAEMON_PAYOUT_LINK_FILE,
            DAEMON_PAYOUT_ORG_NAMES_FILE,
            JOINED_BY_CODE_FILE,
            DEVICE_KEY_REVOKED_FILE,
            DAEMON_NEAR_AI_LOGIN_FILE,
        ];
        for name in names {
            store.write_daemon_file(name, b"{}").unwrap();
        }
        store.wipe().unwrap();
        for name in names {
            assert!(
                store.read_daemon_file(name).unwrap().is_none(),
                "{name} survived logout"
            );
        }
    }

    #[test]
    fn wipe_removes_chat_state_while_unenroll_preserves_it() {
        let (_d, store) = store();
        store
            .write_daemon_file(DAEMON_CHAT_DB_FILE, b"sqlite")
            .unwrap();
        store.write_daemon_file("chat.sqlite-wal", b"wal").unwrap();
        store.write_daemon_file("chat.sqlite-shm", b"shm").unwrap();
        let route_dir = store.dir().join(DAEMON_CHAT_ROUTE_DIR);
        std::fs::create_dir_all(&route_dir).unwrap();
        std::fs::write(route_dir.join("ledger.sqlite"), b"ledger").unwrap();
        let attachments_dir = store.dir().join(DAEMON_CHAT_ATTACHMENTS_DIR);
        std::fs::create_dir_all(&attachments_dir).unwrap();
        std::fs::write(attachments_dir.join("note.txt"), b"note").unwrap();

        // Unenroll must keep local Gateway Chat files intact.
        store.remove_enrollment_files().unwrap();
        assert!(store.dir().join(DAEMON_CHAT_DB_FILE).exists());
        assert!(store.dir().join("chat.sqlite-wal").exists());
        assert!(store.dir().join("chat.sqlite-shm").exists());
        assert!(route_dir.join("ledger.sqlite").exists());
        assert!(attachments_dir.join("note.txt").exists());

        // Full wipe removes every chat file and directory.
        store.wipe().unwrap();
        assert!(!store.dir().join(DAEMON_CHAT_DB_FILE).exists());
        assert!(!store.dir().join("chat.sqlite-wal").exists());
        assert!(!store.dir().join("chat.sqlite-shm").exists());
        assert!(!route_dir.exists());
        assert!(!attachments_dir.exists());
    }

    #[test]
    fn unenroll_removes_the_joined_by_code_marker() {
        // A marker that outlived its enrollment would make a later NEAR AI
        // enrollment renew by device key, which the commons refuses.
        let (_d, store) = store();
        store
            .write_daemon_file(JOINED_BY_CODE_FILE, b"1\n")
            .unwrap();
        store.remove_enrollment_files().unwrap();
        assert!(
            store
                .read_daemon_file(JOINED_BY_CODE_FILE)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn wipe_removes_orphaned_daemon_temp_files() {
        let (_d, store) = store();
        let orphan = store.dir().join(".daemon-queue.jsonl.tmp-deadbeef");
        std::fs::write(&orphan, b"leftover").unwrap();
        store.wipe().unwrap();
        assert!(!orphan.exists());
    }

    #[test]
    fn wipe_removes_orphaned_temp_files() {
        let (_d, store) = store();
        let orphan = store.dir().join(".device.pk8.tmp-deadbeef");
        std::fs::write(&orphan, b"leftover-key-material").unwrap();
        assert!(orphan.exists());
        store.wipe().unwrap();
        assert!(!orphan.exists());
    }

    // Test helper: expose the file path for assertions.
    fn store_path(store: &ConfigStore, name: &str) -> std::path::PathBuf {
        store.dir().join(name)
    }
    #[test]
    fn native_receipt_endpoint_requires_explicit_https_allowed_host_without_credentials() {
        let allowed = HostAllowlist::from_csv("receipts.example");
        assert!(
            validate_inference_receipt_endpoint("https://receipts.example/v1", &allowed).is_ok()
        );
        for value in [
            "http://receipts.example/v1",
            "https://other.example/v1",
            "https://user:secret@receipts.example/v1",
            "https://receipts.example/v1?token=secret",
            "https://receipts.example/v1#fragment",
            "not a URL",
            "",
        ] {
            assert!(validate_inference_receipt_endpoint(value, &allowed).is_err());
        }
        assert!(
            validate_inference_receipt_endpoint(
                "https://receipts.example/v1",
                &HostAllowlist::permissive()
            )
            .is_err()
        );
    }

    /// The endpoint a contributor has no basis to type arrives from the
    /// commons, exactly as the witness already does. The environment stays
    /// ahead of it so an operator running the daemon on a host they control
    /// keeps the last word.
    #[test]
    fn an_operator_environment_endpoint_outranks_the_published_one() {
        let operator = HostAllowlist::from_csv("receipts.example");
        let derived = HostAllowlist::from_csv("published.example");
        assert_eq!(
            receipt_endpoint_to_adopt(
                None,
                Some("https://receipts.example/v1"),
                &operator,
                Some("https://published.example/v1"),
                &derived
            )
            .as_deref(),
            Some("https://receipts.example/v1")
        );
    }

    /// The whole point: a contributor who exported nothing still ends up with
    /// an endpoint.
    #[test]
    fn a_published_endpoint_is_adopted_when_the_environment_says_nothing() {
        let derived = HostAllowlist::from_csv("published.example");
        assert_eq!(
            receipt_endpoint_to_adopt(
                None,
                None,
                &HostAllowlist::permissive(),
                Some("https://published.example/v1"),
                &derived
            )
            .as_deref(),
            Some("https://published.example/v1"),
            "a published value is vetted by the list its own source derived, not by the \
             environment list that happens to be permissive on every shipped app"
        );
    }

    /// A saved endpoint is a decision already taken -- by an operator, or by
    /// an earlier signup. Adoption fills a hole; it does not overwrite an
    /// answer.
    #[test]
    fn an_endpoint_already_saved_is_never_replaced() {
        let allowed = HostAllowlist::from_csv("receipts.example,published.example");
        assert_eq!(
            receipt_endpoint_to_adopt(
                Some("https://receipts.example/v1"),
                Some("https://published.example/v1"),
                &allowed,
                Some("https://published.example/v1"),
                &allowed
            ),
            None,
            "nothing to adopt means nothing to write"
        );
    }

    /// The commons publishes this value and the commons is not trusted to
    /// pick it: a published endpoint runs the same gauntlet an operator's
    /// does, against the list its own source derived, or it is not adopted.
    #[test]
    fn a_published_endpoint_the_derived_list_refuses_is_not_adopted() {
        let derived = HostAllowlist::from_csv("published.example");
        for refused in [
            "http://published.example/v1",
            "https://elsewhere.example/v1",
            "https://user:secret@published.example/v1",
            "https://published.example/v1?token=secret",
            "https://published.example/v1#fragment",
            "not a URL",
            "",
            "   ",
        ] {
            assert_eq!(
                receipt_endpoint_to_adopt(
                    None,
                    None,
                    &HostAllowlist::permissive(),
                    Some(refused),
                    &derived
                ),
                None,
                "{refused} was adopted"
            );
        }
    }

    /// The gate that would otherwise be decorative.
    ///
    /// If a published endpoint were vetted by the environment allowlist, it
    /// would be vetted by nothing on every machine where no operator set
    /// `TRACE_COMMONS_ALLOWED_HOSTS` -- which is the default for every shipped
    /// app. A non-enforcing list must refuse, not wave through.
    #[test]
    fn a_permissive_list_admits_no_endpoint_from_either_source() {
        let permissive = HostAllowlist::permissive();
        assert_eq!(
            receipt_endpoint_to_adopt(
                None,
                None,
                &permissive,
                Some("https://whatever-the-server-said.example/v1"),
                &permissive
            ),
            None,
            "a capabilities response would otherwise name any host it liked"
        );
        assert_eq!(
            receipt_endpoint_to_adopt(
                None,
                Some("https://receipts.example/v1"),
                &permissive,
                None,
                &permissive
            ),
            None
        );
    }

    /// An operator endpoint is validated too, and is refused rather than
    /// silently falling through to the published one: a typo in an operator's
    /// own variable must not quietly hand the choice back to the server.
    #[test]
    fn a_bad_environment_endpoint_does_not_fall_through_to_the_published_one() {
        let operator = HostAllowlist::from_csv("receipts.example");
        let derived = HostAllowlist::from_csv("published.example");
        assert_eq!(
            receipt_endpoint_to_adopt(
                None,
                Some("http://typo.example/v1"),
                &operator,
                Some("https://published.example/v1"),
                &derived
            ),
            None
        );
    }

    // `inference_receipt_check_attestation_from_env` reads process-wide env;
    // serialize the mutating tests so they do not race each other.
    static ATTESTATION_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[allow(unsafe_code)]
    fn set_attestation_env(value: Option<&str>) {
        // SAFETY: serialized through ATTESTATION_ENV_LOCK.
        unsafe {
            match value {
                Some(v) => std::env::set_var(TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION, v),
                None => std::env::remove_var(TRACE_COMMONS_INFERENCE_RECEIPT_CHECK_ATTESTATION),
            }
        }
    }

    #[test]
    fn attestation_check_env_only_the_literal_true_turns_it_on() {
        let _guard = ATTESTATION_ENV_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());

        set_attestation_env(Some("true"));
        assert!(inference_receipt_check_attestation_from_env());

        set_attestation_env(Some(" TRUE "));
        assert!(inference_receipt_check_attestation_from_env());

        set_attestation_env(Some("1"));
        assert!(!inference_receipt_check_attestation_from_env());

        set_attestation_env(Some("yes"));
        assert!(!inference_receipt_check_attestation_from_env());

        set_attestation_env(Some(""));
        assert!(!inference_receipt_check_attestation_from_env());

        set_attestation_env(None);
        assert!(!inference_receipt_check_attestation_from_env());
    }

    // -----------------------------------------------------------------
    // WitnessSettings::configure (K6 of #1173): one validator, used by
    // Tauri's configure_witness and the C ABI's tc_witness_configure,
    // instead of each shell checking the URL, the signing address and the
    // pin list by hand.
    // -----------------------------------------------------------------

    fn valid_pin() -> String {
        format!("mrtd={}", "ab".repeat(48))
    }

    #[test]
    fn configure_builds_a_pinned_witness_from_valid_input() {
        let settings =
            WitnessSettings::configure(true, "https://witness.example", "0xab", vec![valid_pin()])
                .expect("valid input configures");
        assert!(settings.admission_evidence);
        assert_eq!(settings.url, "https://witness.example");
        assert_eq!(settings.signing_address, "0xab");
        assert!(settings.trust().unwrap().is_pinned());
    }

    #[test]
    fn configure_trims_surrounding_whitespace() {
        let settings = WitnessSettings::configure(
            false,
            "  https://witness.example  ",
            "  0xab  ",
            vec![format!("  {}  ", valid_pin())],
        )
        .expect("valid input configures");
        assert_eq!(settings.url, "https://witness.example");
        assert_eq!(settings.signing_address, "0xab");
        assert_eq!(settings.expected_measurements, vec![valid_pin()]);
    }

    #[test]
    fn configure_refuses_a_url_with_no_scheme_or_host() {
        for bad_url in ["witness.example", "https://", "https:// space.example"] {
            assert_eq!(
                WitnessSettings::configure(false, bad_url, "0xab", vec![valid_pin()]),
                Err(ERR_WITNESS_URL_INVALID),
                "{bad_url:?} should have been refused"
            );
        }
    }

    #[test]
    fn configure_refuses_a_blank_signing_address() {
        for bad_address in ["", "   "] {
            assert_eq!(
                WitnessSettings::configure(
                    false,
                    "https://witness.example",
                    bad_address,
                    vec![valid_pin()],
                ),
                Err(ERR_WITNESS_SIGNING_ADDRESS_INVALID)
            );
        }
    }

    #[test]
    fn configure_will_not_write_an_unpinned_witness() {
        // Empty, and entries that are blank after trimming: both collapse
        // to no pin at all, and this call refuses to write one.
        for measurements in [vec![], vec!["   ".to_owned(), String::new()]] {
            assert_eq!(
                WitnessSettings::configure(false, "https://witness.example", "0xab", measurements,),
                Err(ERR_WITNESS_PIN_REQUIRED)
            );
        }
    }

    #[test]
    fn configure_refuses_a_pin_this_build_cannot_parse() {
        assert_eq!(
            WitnessSettings::configure(
                false,
                "https://witness.example",
                "0xab",
                vec!["not-a-measurement".to_owned()],
            ),
            Err(ERR_WITNESS_PIN_MALFORMED)
        );
    }

    // -----------------------------------------------------------------
    // Where the witness came from (K11 of the connect-and-forget design)
    // -----------------------------------------------------------------

    fn origin_witness(url: &str) -> WitnessSettings {
        WitnessSettings {
            admission_evidence: false,
            url: url.into(),
            signing_address: "0xab".into(),
            expected_measurements: vec!["mrtd=aa".into()],
        }
    }

    #[test]
    fn no_witness_has_no_origin() {
        assert_eq!(sample_config().witness_origin_view(), None);
    }

    #[test]
    fn a_witness_set_with_an_origin_reports_that_origin() {
        for origin in [
            WitnessOrigin::PublishedAtJoin,
            WitnessOrigin::ConnectedInference,
            WitnessOrigin::Settings,
            WitnessOrigin::Environment,
        ] {
            let mut cfg = sample_config();
            cfg.set_witness(origin_witness("https://w.example"), origin);
            assert_eq!(
                cfg.witness_origin_view(),
                Some(WitnessOriginView::Recorded(origin))
            );
        }
    }

    /// A config written before the record existed, or a witness written by
    /// a path that does not record one, is not attributed to anything.
    #[test]
    fn a_witness_without_a_record_is_not_recorded_never_guessed() {
        let mut cfg = sample_config();
        cfg.witness = Some(origin_witness("https://w.example"));
        assert_eq!(
            cfg.witness_origin_view(),
            Some(WitnessOriginView::NotRecorded)
        );
    }

    /// The record names the witness it was written for. A witness changed
    /// by a path that does not record an origin must not inherit the old
    /// one: that would tell a contributor the commons published a witness
    /// somebody typed in.
    #[test]
    fn a_witness_changed_behind_the_record_is_not_recorded() {
        let mut cfg = sample_config();
        cfg.set_witness(
            origin_witness("https://w.example"),
            WitnessOrigin::PublishedAtJoin,
        );
        for change in [
            |w: &mut WitnessSettings| w.url = "https://other.example".into(),
            |w: &mut WitnessSettings| w.signing_address = "0xcd".into(),
            |w: &mut WitnessSettings| w.expected_measurements.push("mrtd=bb".into()),
        ] {
            let mut changed = cfg.clone();
            change(changed.witness.as_mut().unwrap());
            assert_eq!(
                changed.witness_origin_view(),
                Some(WitnessOriginView::NotRecorded)
            );
        }
        // Admission evidence is a mode of the same witness, not a new one.
        let mut toggled = cfg.clone();
        toggled.witness.as_mut().unwrap().admission_evidence = true;
        assert_eq!(
            toggled.witness_origin_view(),
            Some(WitnessOriginView::Recorded(WitnessOrigin::PublishedAtJoin))
        );
    }

    #[test]
    fn an_environment_witness_is_recorded_as_environment() {
        assert_eq!(environment_witness_origin(None), None);
        let witness = origin_witness("https://w.example");
        let mut cfg = sample_config();
        cfg.witness_origin = environment_witness_origin(Some(&witness));
        cfg.witness = Some(witness);
        assert_eq!(
            cfg.witness_origin_view(),
            Some(WitnessOriginView::Recorded(WitnessOrigin::Environment))
        );
    }

    #[test]
    fn origin_labels_round_trip_and_an_unknown_one_is_not_guessed() {
        for view in [
            WitnessOriginView::Recorded(WitnessOrigin::PublishedAtJoin),
            WitnessOriginView::Recorded(WitnessOrigin::ConnectedInference),
            WitnessOriginView::Recorded(WitnessOrigin::Settings),
            WitnessOriginView::Recorded(WitnessOrigin::Environment),
            WitnessOriginView::NotRecorded,
        ] {
            let wire = serde_json::to_value(view).unwrap();
            assert_eq!(wire, serde_json::json!(view.label()));
            assert_eq!(
                serde_json::from_value::<WitnessOriginView>(wire).unwrap(),
                view
            );
        }
        assert_eq!(WitnessOriginView::from_label("operator"), None);
    }

    #[test]
    fn clearing_the_witness_clears_its_origin() {
        let mut cfg = sample_config();
        cfg.set_witness(origin_witness("https://w.example"), WitnessOrigin::Settings);
        cfg.clear_witness();
        assert!(cfg.witness.is_none());
        assert!(cfg.witness_origin.is_none());
        assert_eq!(cfg.witness_origin_view(), None);
    }

    #[test]
    fn the_origin_record_round_trips_and_is_absent_from_an_old_file() {
        let (_d, store) = store();
        let mut cfg = sample_config();
        cfg.set_witness(
            origin_witness("https://w.example"),
            WitnessOrigin::ConnectedInference,
        );
        store.save_config(&cfg).unwrap();
        let loaded = store.load_config().unwrap().unwrap();
        assert_eq!(
            loaded.witness_origin_view(),
            Some(WitnessOriginView::Recorded(
                WitnessOrigin::ConnectedInference
            ))
        );
        // A config with no witness writes no key, so a file an older
        // release reads is byte-for-byte what it would have written.
        let plain = serde_json::to_value(sample_config()).unwrap();
        assert!(plain.get("witness_origin").is_none());
        // The record holds a digest, never the URL or signing address.
        let value = serde_json::to_value(&cfg).unwrap();
        let record = value["witness_origin"].to_string();
        assert!(!record.contains("w.example"), "{record}");
        assert!(!record.contains("0xab"), "{record}");
    }
}

#[cfg(test)]
mod existing_state_tests {
    use super::*;

    #[test]
    fn read_only_resolution_never_migrates_legacy_enrollment() {
        let root = tempfile::tempdir().unwrap();
        let preferred = root.path().join("local");
        let legacy = root.path().join("roaming");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join(CONFIG_FILE), b"legacy").unwrap();
        assert_eq!(existing_state_dir(&preferred, &legacy), legacy);
        assert!(!preferred.exists());
        assert_eq!(std::fs::read(legacy.join(CONFIG_FILE)).unwrap(), b"legacy");
        std::fs::create_dir(&preferred).unwrap();
        std::fs::write(preferred.join(CONFIG_FILE), b"current").unwrap();
        assert_eq!(existing_state_dir(&preferred, &legacy), preferred);
    }
}
