//! Daemon configuration: the knobs governing how patient, how chatty, and how
//! autonomous the background uploader is.
//!
//! These are persisted rather than read from the process environment because a
//! daemon started by a service manager inherits none of the user's shell
//! environment. Settings read from env would leave every upload refusing with
//! `pii-filter-unavailable` under systemd while working perfectly by hand.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::{ConfigStore, DAEMON_SETTINGS_FILE};

pub const DAEMON_SETTINGS_SCHEMA: &str = "trace_commons.daemon_settings.v1";

/// How long a session must go unwritten before it counts as finished.
const DEFAULT_QUIESCENCE_SECS: u64 = 1800;
/// How often the watcher stats the session roots. Much finer than the
/// quiescence window, so the poll rate costs nothing in responsiveness.
const DEFAULT_POLL_INTERVAL_SECS: u64 = 60;
/// Minimum gap between digest notifications, so a busy day is one interruption
/// rather than a dozen. Only meaningful under `DigestSchedule::Interval`.
const DEFAULT_DIGEST_INTERVAL_SECS: u64 = 14_400;
/// The local hour `DigestSchedule::Evening` fires at when a contributor does
/// not choose one -- the open decision #5 in #1118 is interval vs. a fixed
/// evening time, and this is the "evening" side's default.
const DEFAULT_DIGEST_EVENING_HOUR: u8 = 18;
const DEFAULT_QUEUE_TTL_DAYS: i64 = 14;
/// A resumed session must grow by this factor to be worth re-uploading.
const DEFAULT_GROWTH_FACTOR: f64 = 2.0;
/// ...or by this many absolute bytes, which is what actually catches growth on
/// an already-large session.
const DEFAULT_GROWTH_MIN_NEW_BYTES: u64 = 65_536;
/// A session re-uploads at most this many times. Each re-upload re-sends the
/// whole file, so an unbounded count would pay the privacy-filter bill
/// repeatedly over the same text and dilute the contributor's own credit
/// through server-side duplicate clustering.
const DEFAULT_MAX_REUPLOADS: u32 = 3;
const DEFAULT_MAX_QUEUE_ENTRIES: usize = 500;
const DEFAULT_HISTORY_POLL_SECS: u64 = 1800;
/// How often the public community roster is fetched. The server serves a
/// pre-rendered snapshot and refuses to serve one older than fifteen minutes,
/// so polling faster than that only re-fetches a body the server has not
/// recomputed. Fifteen minutes is the roster's own cadence, and this follows
/// it rather than inventing a second one.
const DEFAULT_COMMUNITY_POLL_SECS: u64 = 900;
/// A privacy-filter self-test from days ago proves nothing about the filter
/// now, so a long-lived process re-checks on this interval.
const DEFAULT_CANARY_INTERVAL_SECS: u64 = 3600;
/// How long an approval is held before the uploader will touch it, which is
/// how long a contributor's "Undo" really lasts.
///
/// The designed affordance is a five-second undo after approving. Five
/// seconds is therefore the floor, not the target: the client's countdown
/// starts when it renders the response, which is already after the approval
/// was stamped, and the cancel that ends it has to travel back over the
/// socket. Ten leaves room for both, plus the second or two of clock skew
/// between an application counting in its own process and a daemon deciding
/// in another, and costs nothing that matters -- uploads are unattended
/// background work on a 60-second poll, so an armed project's traces still
/// go out on the very next tick.
///
/// Zero disables the hold, restoring the old behaviour for anyone who wants
/// it; a client is expected to stop offering an undo when
/// `approve` reports no `hold_until`.
const DEFAULT_APPROVAL_HOLD_SECS: u64 = 10;

/// Whether in-app suggestions (suggestion cards and the panel row) are on for a
/// settings file that never chose. DRAFT, owner decision 14 in the nudge
/// decisions list.
pub const DEFAULT_SUGGESTIONS_ENABLED: bool = true;

/// Whether the settlement estimate ("Estimate what traces on this Mac are
/// worth") is on for a settings file that never chose. On by default, per
/// the settlement estimate design.
pub const DEFAULT_SETTLEMENT_ESTIMATE_ENABLED: bool = true;

/// "Notifications from Trace Commons", the master switch, for a settings
/// file that never chose. DRAFT. Not an owner decision: on is today's
/// behaviour, since the digest posts today with no switch at all.
pub const DEFAULT_NOTIFICATIONS_ENABLED: bool = true;
/// The menu-bar news mark (and the halo) for a settings file that never
/// chose. DRAFT, owner decision 19 in the nudge decisions list ("the
/// default (spec: on, with its own Settings switch)").
pub const DEFAULT_MENU_BAR_MARK_ENABLED: bool = true;
/// Anonymous usage counts (`daemon::usage_analytics`) for a settings file
/// that never chose. DRAFT, NEEDS APPROVAL (2026-11-04): on, and effective
/// only while the commons places this computer's IP address in the United
/// States.
pub const DEFAULT_SHARE_USAGE_DATA: bool = true;
/// `notify.digest`. DRAFT. Not an owner decision: on is today's behaviour.
pub const DEFAULT_NOTIFY_DIGEST: bool = true;
/// `notify.idle_sessions` (N1) on a NEW install. DRAFT, owner decision 7.
/// An existing install gets [`UPGRADE_NOTIFY_IDLE_SESSIONS`] instead.
pub const DEFAULT_NOTIFY_IDLE_SESSIONS: bool = true;
/// `notify.idle_sessions` on an install that existed before the kind did.
/// DRAFT, owner decision 7 and constraint 12 (a new kind is never switched
/// on silently for an existing install; it is offered, via
/// `idle_offer_pending`).
pub const UPGRADE_NOTIFY_IDLE_SESSIONS: bool = false;
/// `notify.verdicts_landed` (N2) on a NEW install. DRAFT, owner decision 3.
/// An existing install gets [`UPGRADE_NOTIFY_VERDICTS_LANDED`] instead.
pub const DEFAULT_NOTIFY_VERDICTS_LANDED: bool = true;
/// `notify.verdicts_landed` on an install that existed before the kind did.
/// DRAFT, owner decision 3 and constraint 12 (offered via
/// `verdicts_offer_pending`).
pub const UPGRADE_NOTIFY_VERDICTS_LANDED: bool = false;
/// `notify.weekly_recap` (N3). DRAFT, owner decision 1: U3 is held for the
/// gamification ruling, and once ruled it is offered from the recap card.
pub const DEFAULT_NOTIFY_WEEKLY_RECAP: bool = false;
/// `notify.settlement_estimate` (N5). DRAFT, NEEDS APPROVAL: on by default,
/// like the estimate switch it sits under.
pub const DEFAULT_NOTIFY_SETTLEMENT_ESTIMATE: bool = true;
/// `notify.near_ai_credit` (N6): on, for a new install and an existing one
/// alike -- the owner asked for this notification (2026-10-23). DRAFT,
/// owner review.
pub const DEFAULT_NOTIFY_NEAR_AI_CREDIT: bool = true;
/// `notify.insights_tip` (N4). DRAFT, owner decision 25: Insights decides;
/// the recommendation is off as a notification.
pub const DEFAULT_NOTIFY_INSIGHTS_TIP: bool = false;

/// How patient the watcher may be told to be, in seconds. Above the ceiling
/// "done" never arrives in any practical session -- an unbounded value would
/// let a session sit in `Writing` forever, which is the open-ended footgun
/// this range exists to close. Zero is in range: a session counts as
/// finished the instant it stops growing, which a test harness relies on to
/// avoid racing a real-time window (`a_claude_root_override_is_scanned_from_
/// the_first_tick`), and which is merely eager, not unsafe, for a real
/// contributor. A shell's own minute-granularity control (1..=240 minutes)
/// is free to offer a coarser minimum than this.
pub const QUIESCENCE_SECS_MIN: u64 = 0;
pub const QUIESCENCE_SECS_MAX: u64 = 14_400;
/// How long an approved upload may be held before the uploader touches it.
/// Zero is in range -- see `DEFAULT_APPROVAL_HOLD_SECS`'s doc for why zero
/// disables the hold rather than being refused -- and five minutes is far
/// past any undo a person could need to press.
pub const APPROVAL_HOLD_SECS_MIN: u64 = 0;
pub const APPROVAL_HOLD_SECS_MAX: u64 = 300;
/// How often a digest notification may repeat, on `DigestSchedule::Interval`.
/// Mirrors a shell's hour-granularity control (1..=24 hours).
pub const DIGEST_INTERVAL_SECS_MIN: u64 = 3_600;
pub const DIGEST_INTERVAL_SECS_MAX: u64 = 86_400;
/// A validated numeric setting's bounds, in the unit `set_settings` itself
/// stores and checks -- seconds or bytes, never the minutes, hours or
/// megabytes a shell's control is scaled in. One definition, read by every
/// shell's control instead of each one transcribing its own copy of the
/// same two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SettingRange {
    pub min: u64,
    pub max: u64,
}

impl SettingRange {
    const fn new(min: u64, max: u64) -> Self {
        Self { min, max }
    }

    /// Whether `value` is in `self.min..=self.max`.
    fn contains(&self, value: u64) -> bool {
        (self.min..=self.max).contains(&value)
    }

    /// `value`, pulled inside `self.min..=self.max` if it is not already
    /// there. Used to repair a value already on disk from before this range
    /// existed; a *write* refuses an out-of-range value outright (see
    /// `parse_ranged_u64`) rather than silently rewriting what a caller
    /// asked for.
    fn clamp(&self, value: u64) -> u64 {
        value.clamp(self.min, self.max)
    }
}

/// Every numeric setting's range, for a shell to draw its control's bounds
/// from -- the ranges [`apply_settings_object`] itself enforces, so a shell
/// cannot offer a control wider than what `set_settings` will actually
/// accept.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SettingsRanges {
    pub quiescence_secs: SettingRange,
    pub approval_hold_secs: SettingRange,
    pub digest_interval_secs: SettingRange,
}

impl SettingsRanges {
    /// Each range with its key and its agent-facing description. Destructured
    /// without `..`, so a range added to the struct does not compile until it
    /// is listed here with its text.
    pub(crate) fn described(&self) -> [(&'static str, SettingRange, &'static str); 3] {
        let Self {
            quiescence_secs,
            approval_hold_secs,
            digest_interval_secs,
        } = *self;
        [
            (
                "quiescence_secs",
                quiescence_secs,
                "Seconds without writes before a trace is considered finished.",
            ),
            (
                "approval_hold_secs",
                approval_hold_secs,
                "Seconds before an approved upload can start; zero removes the undo hold.",
            ),
            (
                "digest_interval_secs",
                digest_interval_secs,
                "Seconds between interval notifications.",
            ),
        ]
    }
}

/// The ranges [`apply_settings_object`] validates every numeric setting
/// against. See [`SettingsRanges`].
#[must_use]
pub fn settings_ranges() -> SettingsRanges {
    SettingsRanges {
        quiescence_secs: SettingRange::new(QUIESCENCE_SECS_MIN, QUIESCENCE_SECS_MAX),
        approval_hold_secs: SettingRange::new(APPROVAL_HOLD_SECS_MIN, APPROVAL_HOLD_SECS_MAX),
        digest_interval_secs: SettingRange::new(DIGEST_INTERVAL_SECS_MIN, DIGEST_INTERVAL_SECS_MAX),
    }
}

/// A minted NEAR AI inference credential, as persisted.
///
/// The service returns the plaintext key exactly once, at creation, so there
/// is no re-reading it: this record is the only copy the contributor has, and
/// losing it means minting another. Everything beside the key is context the
/// service itself renders in its own key list -- the prefix, the ids -- and is
/// safe to show; the key never is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NearAiInferenceCredential {
    /// The `sk-` key. Never rendered, never logged, never crosses the socket.
    pub key: String,
    /// The service's own id for the key, which is what revoking it needs.
    pub key_id: String,
    /// The leading characters the service shows in its key list, so a
    /// contributor can tell which of their keys this is without seeing it.
    pub key_prefix: String,
    pub organization_id: String,
    pub workspace_id: String,
    pub minted_at: DateTime<Utc>,
}

impl std::fmt::Debug for NearAiInferenceCredential {
    /// Hand-written because `DaemonSettings` derives `Debug`: a derived impl
    /// here would put the key in every `{:?}` of the whole settings document.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NearAiInferenceCredential")
            .field("key", &"<redacted>")
            .field("key_id", &self.key_id)
            .field("key_prefix", &self.key_prefix)
            .field("organization_id", &self.organization_id)
            .field("workspace_id", &self.workspace_id)
            .field("minted_at", &self.minted_at)
            .finish()
    }
}

/// The NEAR AI **session** this daemon retained after the credential
/// ceremony, kept for one reason: reading the account balance.
///
/// **This is a wider credential than the inference key beside it, and the
/// difference is not cosmetic.** The `sk-` key in
/// [`NearAiInferenceCredential`] buys inference and nothing else -- every
/// management route on cloud-api refuses it. A refresh token buys a session,
/// and a session can mint further API keys, read organization and workspace
/// state, and enumerate and delete the account's own tokens. A contributor
/// who obtained inference has, by keeping this, given the daemon on their
/// machine authority over their NEAR AI account that the inference key alone
/// would never have carried.
///
/// It is retained anyway, deliberately, because the balance is
/// session-authenticated and there is no narrower credential that can read
/// it: `GET /v1/organizations/{org}/usage/balance` is `session_token`-only,
/// as is every other management route, and an `sk-` key answers 401 on all of
/// them. Showing a contributor what their account has left is worth the
/// wider credential; pretending the credential is not wider would not be.
///
/// Only the refresh token is stored. The access token it buys is short-lived
/// and lives in memory for as long as one daemon process runs -- there is
/// nothing to gain from putting a second credential on disk, and the exchange
/// route (`POST /v1/users/me/access-tokens`) is authenticated by the refresh
/// token itself rather than by an access token, so a stale access token is
/// never a reason to go back to the browser.
///
/// The refresh token **rotates**: every exchange returns a new one and the
/// old one stops working. So this record is rewritten on each refresh, and a
/// rotation that is minted but not persisted locks the contributor out until
/// they re-run the ceremony. That is why the write happens before the new
/// access token is used for anything.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NearAiSession {
    /// The `rt_` refresh token. Never rendered, never logged, never crosses
    /// the socket.
    pub refresh_token: String,
    /// When the service last said this refresh token stops working, if it has
    /// said. `None` is "not known" -- the OAuth finish hands the token back in
    /// a URL fragment with no expiry beside it, so the first exchange is what
    /// populates this. It is never treated as "does not expire": the refresh
    /// route is the only thing that can tell us, and a refusal is what a
    /// contributor is actually shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token_expires_at: Option<DateTime<Utc>>,
    /// When this record was last written, which after a rotation is when the
    /// current token was issued rather than when the ceremony ran.
    pub stored_at: DateTime<Utc>,
    /// The User-Agent of whoever created this session, which the service
    /// matches -- normalized -- on every refresh.
    ///
    /// It is part of the credential, not a description of it. For the OAuth
    /// providers the creator is the *browser* that completed the redirect, so
    /// this is that browser's agent, reported by the bounce page. For the NEAR
    /// wallet flow the creating request is this client's own, so it is
    /// `api::USER_AGENT`. Presenting the wrong one is answered `401` with an
    /// empty body and is indistinguishable from a spent token.
    ///
    /// Empty for a session stored before this field existed. Those cannot be
    /// refreshed -- nothing recorded what would match -- and the ceremony has
    /// to run once more.
    #[serde(default)]
    pub user_agent: String,
}

impl std::fmt::Debug for NearAiSession {
    /// Hand-written for the same reason as [`NearAiInferenceCredential`]'s:
    /// `DaemonSettings` derives `Debug`, and a derived impl here would put a
    /// live refresh token -- the wider of the two credentials in this
    /// document -- into every `{:?}` of the whole settings blob.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NearAiSession")
            .field("refresh_token", &"<redacted>")
            .field("refresh_token_expires_at", &self.refresh_token_expires_at)
            .field("stored_at", &self.stored_at)
            .finish()
    }
}

/// See [`DaemonSettings::scrub_check`]. On the wire: `"automatic"` or
/// `"manual"`, and nothing else. The default is `Automatic`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrubCheck {
    /// Unsure sessions wait; the rest of an armed folder sends on its own.
    #[default]
    Automatic,
    /// Everything waits for a person.
    Manual,
}

impl ScrubCheck {
    /// The wire value.
    pub fn label(self) -> &'static str {
        match self {
            ScrubCheck::Automatic => "automatic",
            ScrubCheck::Manual => "manual",
        }
    }

    /// From the wire value. Anything else is `None`: a mistyped mode must
    /// be refused, never read as either one.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "automatic" => Some(ScrubCheck::Automatic),
            "manual" => Some(ScrubCheck::Manual),
            _ => None,
        }
    }
}

/// Why the stored Cloud credential could not be loaded at startup.
///
/// Each one is a different thing to tell the contributor, and the old single
/// "unlock your credential store and restart" was false for two of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CloudStorageFailure {
    /// The store did not answer: locked, denied, or a platform error. Unlock
    /// and restart is the advice, and it is true.
    #[default]
    Unavailable,
    /// This binary is not entitled to the store at all. Permanent for this
    /// build; restarting changes nothing.
    Unentitled,
    /// macOS only: the store answered, and has nothing under the reference
    /// settings name. A build from before the data-protection move kept it
    /// in the legacy keychain, which is the only other place it can be. Not
    /// confirmed by reading the legacy keychain -- that read can prompt, and
    /// startup is not a moment the contributor chose -- so the move is
    /// offered, and the move does the one read.
    LegacyOnly,
}

/// `scrub_check` as it is read from a settings file: absent (a file written
/// before the key existed) and `null` (what the build before the Automatic
/// default wrote for "never chosen") both load as the default, Automatic, so
/// an upgraded install gets the hold as a fresh one does. A chosen value
/// loads as itself; anything else fails the load, as a mistyped mode must.
fn scrub_check_or_default<'de, D>(deserializer: D) -> std::result::Result<ScrubCheck, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<ScrubCheck>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonSettings {
    /// Opaque OS entry and Cloud metadata. Legacy documents omit this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_credentials: Option<crate::daemon::stored_cloud_credentials::StoredCloudCredentials>,
    /// Runtime-only failure, never a credential or a platform error string.
    #[serde(skip)]
    pub cloud_storage_unavailable: bool,
    /// Why, when `cloud_storage_unavailable` is set. Runtime-only, like it.
    /// The boolean stays the gate every credential use checks; this only
    /// chooses which state, and so which sentence, a contributor is shown.
    #[serde(skip)]
    pub cloud_storage_failure: CloudStorageFailure,
    pub schema_version: String,
    pub poll_interval_secs: u64,
    pub quiescence_secs: u64,
    pub digest_interval_secs: u64,
    /// Open decision #5 in #1118: whether the digest fires on the interval
    /// above or once a day at a fixed local hour. `#[serde(default)]` so a
    /// settings file written before this field existed loads as
    /// `Interval` -- the unchanged, shipped behaviour.
    #[serde(default)]
    pub digest_schedule: DigestSchedule,
    pub queue_ttl_days: i64,
    pub growth_factor: f64,
    pub growth_min_new_bytes: u64,
    pub max_reuploads: u32,
    pub max_queue_entries: usize,
    pub history_poll_secs: u64,
    /// How often the public community roster is fetched. `#[serde(default)]`
    /// so a settings file written before this field existed loads with the
    /// poll on its published cadence rather than failing to parse.
    #[serde(default = "default_community_poll_secs")]
    pub community_poll_secs: u64,
    pub canary_interval_secs: u64,
    /// How long after an approval the uploader must leave the entry alone,
    /// so the undo a client offers is real rather than a race against the
    /// next upload pass. See `DEFAULT_APPROVAL_HOLD_SECS` and
    /// `queue::QueueEntry::approved_at`.
    ///
    /// `#[serde(default = ...)]` so a settings file written before this
    /// field existed loads with the hold on rather than off: a missing key
    /// must not silently mean "no undo window".
    #[serde(default = "default_approval_hold_secs")]
    pub approval_hold_secs: u64,
    /// Whether the daemon itself renders OS notifications. Off by default:
    /// the native applications render their own, and the daemon's shell-out
    /// path needs a desktop session it may not have.
    pub local_notifications: bool,
    // `near_ai`, the credential of the retired client-side NEAR AI second
    // scan, is gone. An older file that still holds it loads (unknown keys
    // are ignored), the credential is never read, and the next save drops it
    // from disk. See `crate::retired_second_scan`.
    /// The NEAR AI **inference** credential this daemon obtained for the
    /// contributor. Older files may also carry `near_ai`, the credential of
    /// the retired privacy scan, which answered a different service and is
    /// ignored.
    ///
    /// This slot is the daemon's, and that is the point. The rule this module
    /// keeps elsewhere -- never act on a slot the contributor owns -- is about
    /// IronWire's own `config.json`, which a contributor may edit and which
    /// `StartupProbes::Configured` exists to respect. Writing a minted key
    /// into that file would be exactly the violation the rule forbids. So the
    /// credential is resolved here in memory from the OS store. Settings
    /// persist only `cloud_credentials` metadata after verified migration;
    /// this field remains readable for upgrades from the old plaintext format.
    ///
    /// `#[serde(default)]` so a settings file written before this field
    /// existed loads without one rather than failing to parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near_ai_inference: Option<NearAiInferenceCredential>,
    /// The session retained alongside the credential above, so the account
    /// balance can be read. See [`NearAiSession`] for what this is authority
    /// over, which is considerably more than the key beside it.
    ///
    /// Two NEAR-AI-shaped keys in one document, answering two different
    /// questions: `near_ai_inference` is the key inference calls carry, and
    /// this is the session that management reads need. Forgetting the credential clears
    /// this too -- see `nearai_credential::disconnect` -- because a
    /// contributor who believes they revoked the daemon's access and left a
    /// session behind has been told something false.
    ///
    /// `#[serde(default)]` so a settings file written before this field
    /// existed loads without one rather than failing to parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near_ai_session: Option<NearAiSession>,
    /// What the contributor said about each agent's sessions.
    ///
    /// `None` is "never asked", and it is the ONLY state that still falls
    /// back to the conventional per-user location -- which is why the
    /// application shells refuse to start on it. `Some(Off)` is a real
    /// answer and is never a fallback; see [`SourceDeclaration`].
    #[serde(default)]
    pub claude_source: Option<SourceDeclaration>,
    #[serde(default)]
    pub codex_source: Option<SourceDeclaration>,
    /// Added after every desktop client had shipped, which is why an absent
    /// value here means "no gemini adapter" rather than "the conventional
    /// `~/.gemini`" -- see [`crate::source::SourceRoots`] and
    /// [`roots_declared`].
    #[serde(default)]
    pub gemini_source: Option<SourceDeclaration>,
    /// Added after every desktop client had shipped; absent means "no cline
    /// adapter", never the conventional `~/.cline` -- see [`gemini_source`]
    /// for the reasoning, which is identical.
    ///
    /// [`gemini_source`]: DaemonSettings::gemini_source
    #[serde(default)]
    pub cline_source: Option<SourceDeclaration>,
    /// Explicit OpenCode export directory. Absent/null and Off construct no
    /// adapter; there is no conventional native database or export location.
    #[serde(default)]
    pub opencode_source: Option<SourceDeclaration>,
    /// Antigravity transcript store (`~/.gemini/antigravity*/brain`). Absent/null
    /// and Off construct no adapter; see [`gemini_source`].
    #[serde(default)]
    pub antigravity_source: Option<SourceDeclaration>,
    /// A folder of exported trajectory files the contributor chose, read
    /// with the strict trajectory reader alongside the staging folder.
    ///
    /// Absent/null and Off both add no folder: there is no conventional
    /// location, so an undeclared value builds nothing (the staging folder
    /// is still read either way -- placing a file THERE is its own opt-in).
    /// Deliberately not part of [`roots_declared`]: an absent folder reads
    /// nothing, so it cannot gate starting. Sessions found here are never
    /// armed for automatic upload; they always wait for a person (see the
    /// trajectory check in `daemon::watcher`).
    #[serde(default)]
    pub trajectory_source: Option<SourceDeclaration>,

    /// An explicit local proxy declaration. Off refuses metadata; Watch
    /// keeps its endpoint. Absent permits the daemon to derive metadata only
    /// from explicitly enabled hosting it owns; see [`IronWireDeclaration`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ironwire: Option<IronWireDeclaration>,

    /// Whether the final inference call's verbatim request and response
    /// bodies are carried to a witness.
    ///
    /// **A second answer, never a consequence of the field above.** The
    /// declaration says "read this proxy's ledger": numbers about calls --
    /// how many, how much they cost, which backend served them. This says
    /// "and send that call's content", which is the contributor's own
    /// prompt, in the clear, to a remote process. A contributor who wanted
    /// cost attribution has not thereby agreed to publish a prompt, so
    /// declaring the proxy must never switch this on and this is a separate
    /// key on the wire. The directory is *derived* from the declaration --
    /// see [`attested_bodies_dir_for`] -- because two configured paths that
    /// have to agree is a bug waiting to happen; the switch is what stays
    /// separate.
    ///
    /// `#[serde(default)]` so a settings file written before this field
    /// existed loads with it off. An upgrade must not start sending prompt
    /// bodies on its own.
    ///
    /// Off is fully inert: nothing is read, nothing is carried, and a
    /// contributor with no witness configured is unaffected either way --
    /// the bodies only ever reach a witness (`witness::transport`), never a
    /// queued or submitted envelope.
    #[serde(default)]
    pub ironwire_attested_bodies: bool,
    /// Separate consent to include filtered token probabilities in explicit reviews.
    #[serde(default)]
    pub token_distributions_contribution: bool,
    #[serde(default)]
    pub token_capture_enabled: Option<bool>,

    /// Run IronWire inside this daemon, so tools can send inference through
    /// it. Off by default and never turned on by discovery: finding
    /// IronWire's pointer on disk means someone else is running it, which is
    /// a different fact from the contributor asking us to.
    ///
    /// Turning this on does not repoint any agent. Which tools route through
    /// IronWire stays a per-tool declaration. With no explicit `ironwire`
    /// declaration, the owned proxy supplies metadata routing only; body
    /// collection remains a separate opt-in requiring an explicit Watch.
    ///
    /// `#[serde(default)]` so a settings file written before this field
    /// existed loads with it off. An upgrade must never start a proxy on a
    /// contributor's machine because the key was absent.
    #[serde(default)]
    pub private_inference: bool,

    /// Whether the contributor has been asked about the switch above.
    ///
    /// Written by *either* answer, so "Not now" is remembered exactly as
    /// "Turn it on" is, and a shell that asked once does not ask again on
    /// every launch. It records that a question was put, never what the
    /// answer was: the answer is the boolean above, and reading this one as
    /// consent to anything would be reading a receipt as a signature.
    ///
    /// It lives beside the switch, in the daemon, rather than in each
    /// shell's own state file, because the fact belongs to the machine and
    /// not to a window: on Linux the GTK shell attaches to a daemon that
    /// outlives it, and a contributor who answered in one shell has answered.
    ///
    /// `#[serde(default)]` is load-bearing rather than incidental. A settings
    /// file written before this key existed loads unanswered, which is what
    /// makes the offer appear on the first start after an upgrade as well as
    /// on a fresh install -- the two cases the design asks for, from one
    /// default.
    #[serde(default)]
    pub private_inference_offer_seen: bool,

    /// The Scrub check (K4 of #1118): whether a session in a folder set to
    /// share automatically may leave without a person, and which ones.
    ///
    /// - [`ScrubCheck::Automatic`] -- armed folders send unattended, **except**
    ///   a session `second_look::second_look_reasons` flags (nothing matched,
    ///   looks unsure, or trimmed to fit). That one is held for a person under
    ///   `second_look::REASON_SECOND_LOOK_REVIEW_REQUIRED` and never moves on
    ///   its own. The uploader decides the hold from the envelope it has just
    ///   built, after redaction and before anything is sent, so a session
    ///   nobody has scrubbed is never taken as fine. See
    ///   `Uploader::upload_entry`.
    /// - [`ScrubCheck::Manual`] -- every session waits for a person, armed
    ///   folders included. The watcher approves nothing on anyone's behalf,
    ///   and the uploader holds anything already approved that way.
    ///
    /// **The default is Automatic** (Zaki's decision on #1139): the
    /// protection is on unless the contributor chooses Manual, which holds
    /// more. There is no "never chosen" state. A settings file written before
    /// this key existed, or by the build that wrote `null` for "never
    /// chosen", loads as Automatic (`scrub_check_or_default`), so an
    /// upgraded install gets the hold as a fresh one does; an explicit
    /// `"manual"` loads as Manual. `get_settings` always reports the string.
    ///
    /// The field is not an `Option` resolved at each use on purpose: every
    /// reader compares the one stored value, so no reader can mistake an
    /// unset value for "no hold".
    #[serde(default, deserialize_with = "scrub_check_or_default")]
    pub scrub_check: ScrubCheck,

    /// The stored choice was absent/null when Automatic became the default.
    /// Kept across unrelated preference writes so startup can announce the
    /// changed behavior of folders that were already armed.
    #[serde(default)]
    pub scrub_check_defaulted_on_upgrade: bool,

    /// Whether Insights may read the proxy ledger's token counters (feed L):
    /// `insights_glance`, the `tokens` on `inference_calls`, and the
    /// `usage_changed` event. Off, nothing reads the ledger for Insights.
    /// Starts as `insights::analytics_constants::LEDGER_FEED_DEFAULT_ON`:
    /// on (owner decision D3, settled 2026-10-09). A settings file without
    /// the key loads it on; a saved `false` stays off.
    #[serde(default = "default_insights_ledger_feed")]
    pub insights_ledger_feed: bool,

    /// The context, in tokens, the user chose for the context tip. **No
    /// default**: unset until the user sets it, so the tip reports a counter
    /// against the user's own limit and never one this daemon picked. The tip
    /// itself is held by owner decision D2, open. Serialized as `null` when
    /// unset, so a shell can tell "unset" from an older daemon.
    #[serde(default)]
    pub insights_context_threshold: Option<u32>,

    /// Whether the watcher runs the Insights counter pass (feed T) over the
    /// sessions it finds, after quiescence, and `insights_week` answers from
    /// its store. Off, the pass never runs and nothing is read for Insights.
    /// Starts as `insights::analytics_constants::COUNTER_PASS_DEFAULT_ON`
    /// (on; product owner, 2026-10-29).
    #[serde(default = "default_insights_counter_pass")]
    pub insights_counter_pass: bool,

    /// Whether `insights_counter_pass` was turned on by the 2026-10-29
    /// default change. A file saved before it lacks this and is turned on
    /// once when loaded; after that a saved `false` (unenroll, or an agent
    /// writing `set_settings`) stays off.
    #[serde(default)]
    pub insights_counter_pass_defaulted_on: bool,

    /// Whether the Insights window shows the weekly summary card on the first
    /// open after a week closes. The card's only on/off: there is no switch
    /// for it in the Insights store. It needs feed T, so it shows nothing
    /// while `insights_counter_pass` is off. Starts as
    /// `insights::analytics_constants::RECAP_CARD_DEFAULT_ON`, owner
    /// decisions D1 and D4, open.
    #[serde(default = "default_insights_recap_card_enabled")]
    pub insights_recap_card_enabled: bool,

    /// Whether Refresh may read native Codex subscription usage; display
    /// only. On by default since 2026-10-27 (owner): like Claude, nothing is
    /// read until Refresh. A saved `false` stays off; no migration.
    #[serde(default = "default_subscription_usage_on")]
    pub subscription_usage_codex_enabled: bool,
    /// Whether Refresh may read Claude subscription usage. On by default; the
    /// Settings switch turns it off (owner, 2026-10-27).
    #[serde(default = "default_subscription_usage_on")]
    pub subscription_usage_claude_on: bool,
    /// Whether Refresh may read Gemini CLI subscription usage. On by default;
    /// the Settings switch turns it off.
    #[serde(default = "default_subscription_usage_on")]
    pub subscription_usage_gemini_on: bool,
    /// Legacy cleanup flag; Claude usage no longer requires an opt-in.
    #[serde(default)]
    pub subscription_usage_claude_enabled: bool,

    /// Nudge: whether the app may show in-app suggestions -- the cards on
    /// Traces and History and the menu-bar panel row (`status.nudge`).
    /// Defaults to [`DEFAULT_SUGGESTIONS_ENABLED`]; a settings file written
    /// before this key existed loads with that default. It governs no
    /// notification and no menu-bar mark: those have switches of their own.
    #[serde(default = "default_suggestions_enabled")]
    pub suggestions_enabled: bool,

    /// The settlement estimate's switch: whether the daemon scans this
    /// Mac's traces for an estimate and shows it anywhere. Defaults to
    /// [`DEFAULT_SETTLEMENT_ESTIMATE_ENABLED`]; a settings file written
    /// before this key existed loads with that default. Off stops any scan
    /// in progress, hides every surface, and deletes the feature cache.
    #[serde(default = "default_settlement_estimate_enabled")]
    pub settlement_estimate_enabled: bool,

    /// Whether missions are shown anywhere (owner decision 2026-10-16:
    /// hidden for now). Off, the daemon does not fetch the activity-mission
    /// catalogue, empties the one it holds, draws no `mission_fit` on
    /// `status.nudge`, `list_pending` rows or the idle notification, and
    /// refuses the mission IPC methods with `missions-disabled`. On restores
    /// the behaviour that shipped before the switch existed, exactly.
    ///
    /// No shell offers a row for it: it is flipped only through
    /// `set_settings`. `#[serde(default)]` so a settings file written before
    /// this key existed loads with missions hidden.
    #[serde(default)]
    pub missions_enabled: bool,

    /// Nudge: "Notifications from Trace Commons", the master switch over
    /// the digest and every re-engagement kind. Defaults to
    /// [`DEFAULT_NOTIFICATIONS_ENABLED`]. The OS permission stays a separate,
    /// outer switch. Not [`Self::local_notifications`], which only says
    /// whether the daemon itself renders.
    ///
    /// Stored and reported here; the digest and the arbiter consult it
    /// (through [`Self::notify_snapshot`]) from their own slices.
    #[serde(default = "default_notifications_enabled")]
    pub notifications_enabled: bool,

    /// Nudge: the menu-bar news mark and the idle halo. Defaults to
    /// [`DEFAULT_MENU_BAR_MARK_ENABLED`]. Separate from every notification
    /// switch: a person can keep the calm mark and silence notifications, or
    /// the reverse.
    #[serde(default = "default_menu_bar_mark_enabled")]
    pub menu_bar_mark_enabled: bool,

    /// "Share anonymous usage data": weekly counts of screens opened and
    /// controls used, with an anonymous random install id, sent only from
    /// the United States (`daemon::usage_analytics`). Defaults to
    /// [`DEFAULT_SHARE_USAGE_DATA`]. Turning it off deletes the counts not yet
    /// sent and the install id.
    #[serde(default = "default_share_usage_data")]
    pub share_usage_data: bool,

    /// The terminal app managed sessions open in, one of this platform's
    /// (`managed::terminal::TerminalApp::offered`). A file written before
    /// this key existed loads as the platform's default, the shipped
    /// behaviour on macOS and Windows. A value this build does not know
    /// loads as `Unrecognized`, which refuses a launch rather than becoming
    /// the default (see `managed::terminal::TerminalSetting`).
    #[serde(default)]
    pub managed_terminal: crate::managed::terminal::TerminalSetting,

    /// Whether the person has chosen `managed_terminal` themselves. False
    /// until a write names a terminal, which sets it; nothing clears it. A
    /// shell asks for a terminal in the launch dialog while this is false
    /// and more than one is installed. Not writable on its own.
    #[serde(default)]
    pub managed_terminal_chosen: bool,

    /// "Group sessions in herdr" (owner decision D4, 2026-11-03): managed
    /// sessions open as tabs of herdr's "NEAR AI Gateway" workspace, with
    /// `managed_terminal` hosting herdr when no herdr client is running.
    /// Off by default and in a file written before the key existed.
    #[serde(default)]
    pub managed_herdr: bool,

    /// NEAR AI model ids the person starred, which the Launch sheet's model
    /// picker lists first (`managed_model_catalogue`'s `favorites`). Order
    /// is not meaningful: shells show them in NEAR AI's order. Written only
    /// through [`apply_settings_object`], which checks each id and bounds
    /// the list ([`MAX_FAVORITE_MODELS`], [`MAX_FAVORITE_MODEL_ID_BYTES`]).
    #[serde(default)]
    pub managed_favorite_models: Vec<String>,

    /// Per-agent argv text for new managed coding sessions. Omitted tools
    /// keep their existing values during partial configuration updates.
    #[serde(default)]
    pub managed_cli_options: BTreeMap<crate::managed::ToolId, String>,
    #[serde(default)]
    pub managed_folder_settings: Vec<crate::managed::folder::FolderSettings>,

    /// Folders the user picked for Gateway Chat local file tools.
    #[serde(default)]
    pub chat_tool_folders: Vec<crate::daemon::chat::tools::folders::ChatToolFolder>,

    /// How many times each source declaration has been written through
    /// [`apply_settings_object`], by its settings key (`claude_source` for
    /// `claude_root` too). A shell compares two reads to tell that a
    /// declaration landed while the tool's mode stayed "watch" -- a folder
    /// declared from a terminal for a tool the daemon already watches --
    /// which the mode alone cannot say; the declaration's path is never
    /// reported (`ipc::redacted_settings`), and a count names none.
    /// `#[serde(default)]`: a file from before it loads with none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_revisions: BTreeMap<String, u64>,

    /// Nudge: one switch per notification kind. Each governs both the
    /// sentence folded into a due digest and the standalone notification.
    /// Revision 2's `digest_enabled` is `notify.digest`, and no
    /// `digest_extras_enabled` exists.
    ///
    /// A file written before this existed is an existing install:
    /// [`DaemonSettings::load`] gives it the upgrade values for the new kinds
    /// and sets their one-time offers, per kind (see
    /// [`DaemonSettings::apply_notify_upgrade`]). With no file at all the
    /// install is new and gets `NotifyKinds::default()`, unless a project
    /// policy or daemon state file an older build wrote says otherwise
    /// (its `notify_kinds_known` unset); then it gets the upgrade too.
    #[serde(
        default = "NotifyKinds::upgraded",
        deserialize_with = "notify_or_upgraded"
    )]
    pub notify: NotifyKinds,

    /// Nudge: the one-time History-card offer for `notify.verdicts_landed`,
    /// shown to an install that existed before the kind (constraint 12).
    /// Cleared when the person answers the kind either way. Not written
    /// while false, so a new install's file does not grow the key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verdicts_offer_pending: bool,

    /// Nudge: the one-time Traces-card offer for `notify.idle_sessions`,
    /// as `verdicts_offer_pending` is for verdicts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub idle_offer_pending: bool,

    /// Legacy spellings, read on load and never written.
    ///
    /// Settings files written before source declarations existed carry
    /// `claude_root` / `codex_root` strings meaning "watch this path".
    /// [`DaemonSettings::load`] folds them into the fields above so an
    /// install that already declared its roots is not asked again. They are
    /// `skip_serializing` so a file rewritten by this version stops carrying
    /// two spellings of the same fact.
    /// Public only because `DaemonSettings { .. }` literals live in other
    /// crates; treat it as private. Read by `load` and never written.
    #[serde(default, rename = "claude_root", skip_serializing)]
    pub legacy_claude_root: Option<PathBuf>,
    /// See `legacy_claude_root`.
    #[serde(default, rename = "codex_root", skip_serializing)]
    pub legacy_codex_root: Option<PathBuf>,
}

/// The per-kind notification switches (`notify` in the settings file).
///
/// Every named kind has its own serde default, so a `notify` object that
/// lacks one still loads. Those defaults are the conservative ones (the
/// digest on, every newer kind off); [`DaemonSettings::load`] then decides
/// the upgrade per kind from the raw file, which is what sets the one-time
/// offers. `NotifyKinds::default()` is the new-install answer.
///
/// `other` keeps every key this build does not know -- a later Insights
/// kind written by a newer build -- so an older daemon loading and saving
/// the file does not drop that setting. Unknown keys survive reads; a
/// write naming one is refused (`apply_settings_object`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NotifyKinds {
    /// N0, the digest.
    #[serde(default = "default_notify_digest")]
    pub digest: bool,
    /// N1, idle sessions (U4).
    #[serde(default)]
    pub idle_sessions: bool,
    /// N2, verdicts landed (U2).
    #[serde(default)]
    pub verdicts_landed: bool,
    /// N3, the weekly recap (U3), held for the gamification ruling.
    #[serde(default)]
    pub weekly_recap: bool,
    /// N4, Insights tips.
    #[serde(default)]
    pub insights_tip: bool,
    /// N5, the settlement estimate.
    #[serde(default = "default_notify_settlement_estimate")]
    pub settlement_estimate: bool,
    /// N6, NEAR AI credit received.
    #[serde(default = "default_notify_near_ai_credit")]
    pub near_ai_credit: bool,
    /// Kind keys this build does not know, kept verbatim.
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

impl Default for NotifyKinds {
    /// A new install: owner decisions 3, 7, 1 and 25.
    fn default() -> Self {
        Self {
            digest: DEFAULT_NOTIFY_DIGEST,
            idle_sessions: DEFAULT_NOTIFY_IDLE_SESSIONS,
            verdicts_landed: DEFAULT_NOTIFY_VERDICTS_LANDED,
            weekly_recap: DEFAULT_NOTIFY_WEEKLY_RECAP,
            insights_tip: DEFAULT_NOTIFY_INSIGHTS_TIP,
            settlement_estimate: DEFAULT_NOTIFY_SETTLEMENT_ESTIMATE,
            near_ai_credit: DEFAULT_NOTIFY_NEAR_AI_CREDIT,
            other: BTreeMap::new(),
        }
    }
}

impl NotifyKinds {
    /// An install that existed before these switches: the digest as today,
    /// and no new kind on (constraint 12).
    #[must_use]
    pub fn upgraded() -> Self {
        Self {
            idle_sessions: UPGRADE_NOTIFY_IDLE_SESSIONS,
            verdicts_landed: UPGRADE_NOTIFY_VERDICTS_LANDED,
            ..Self::default()
        }
    }

    /// The switch for a kind label (`digest` or an arbiter kind label), or
    /// `None` for a label this build does not know.
    #[must_use]
    pub fn get(&self, label: &str) -> Option<bool> {
        Some(*self.slot(label)?)
    }

    fn get_mut(&mut self, label: &str) -> Option<&mut bool> {
        match label {
            "digest" => Some(&mut self.digest),
            "idle_sessions" => Some(&mut self.idle_sessions),
            "verdicts_landed" => Some(&mut self.verdicts_landed),
            "weekly_recap" => Some(&mut self.weekly_recap),
            "insights_tip" => Some(&mut self.insights_tip),
            "settlement_estimate" => Some(&mut self.settlement_estimate),
            "near_ai_credit" => Some(&mut self.near_ai_credit),
            _ => None,
        }
    }

    fn slot(&self, label: &str) -> Option<&bool> {
        match label {
            "digest" => Some(&self.digest),
            "idle_sessions" => Some(&self.idle_sessions),
            "verdicts_landed" => Some(&self.verdicts_landed),
            "weekly_recap" => Some(&self.weekly_recap),
            "insights_tip" => Some(&self.insights_tip),
            "settlement_estimate" => Some(&self.settlement_estimate),
            "near_ai_credit" => Some(&self.near_ai_credit),
            _ => None,
        }
    }
}

/// Every kind label `notify` and `set_notify_kind` accept: the digest, then
/// each arbiter kind as `attention::Kind::label` spells it. One list, so the
/// request, the settings key and the arbiter cannot disagree on a name.
#[must_use]
pub fn notify_kind_labels() -> Vec<&'static str> {
    let mut labels = vec!["digest"];
    labels.extend(super::attention::Kind::ALL.iter().map(|k| k.label()));
    labels
}

/// `notify: null` reads as an absent `notify`: an upgrade, never an error
/// that would refuse the whole settings file.
fn notify_or_upgraded<'de, D>(deserializer: D) -> std::result::Result<NotifyKinds, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<NotifyKinds>::deserialize(deserializer)?.unwrap_or_else(NotifyKinds::upgraded))
}

fn default_notify_settlement_estimate() -> bool {
    DEFAULT_NOTIFY_SETTLEMENT_ESTIMATE
}

fn default_notify_near_ai_credit() -> bool {
    DEFAULT_NOTIFY_NEAR_AI_CREDIT
}

fn default_notify_digest() -> bool {
    DEFAULT_NOTIFY_DIGEST
}

fn default_notifications_enabled() -> bool {
    DEFAULT_NOTIFICATIONS_ENABLED
}

fn default_menu_bar_mark_enabled() -> bool {
    DEFAULT_MENU_BAR_MARK_ENABLED
}

fn default_share_usage_data() -> bool {
    DEFAULT_SHARE_USAGE_DATA
}

/// When the digest fires: the interval behaviour that shipped first, or once
/// a day at a fixed local hour.
///
/// K9 (#1118): the WYSIWYG design's Flow 2/3 alerts show a single evening
/// digest ("1 trace contributed from orchard-api. 6.0 credit pending."),
/// and the issue's open decision #5 asks whether that is a fixed evening
/// time or the interval this daemon already had. Both stay supported --
/// `Interval` is the default and unchanged, so no existing install's
/// behaviour moves under it -- and this is the choice, not the answer.
///
/// Serialized tagged, like [`SourceDeclaration`], so a shell reads `mode`
/// without guessing at a bare string, and `Evening` has somewhere to put its
/// hour.
///
/// ```json
/// "digest_schedule": { "mode": "interval" }
/// "digest_schedule": { "mode": "evening", "hour": 18 }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DigestSchedule {
    /// One digest every `digest_interval_secs`, whatever the local time.
    Interval,
    /// One digest a day, computed in the contributor's local timezone at
    /// `hour` (0-23), defaulting to [`DEFAULT_DIGEST_EVENING_HOUR`] (18:00
    /// local) when a caller sends `{"mode":"evening"}` with no hour of its
    /// own. See `daemon::notify::evening_window_elapsed` for how DST and a
    /// missed day are handled.
    Evening {
        #[serde(default = "default_digest_evening_hour")]
        hour: u8,
    },
}

impl DigestSchedule {
    /// Whether an `Evening` hour is a real hour of the day. `Interval` is
    /// always valid.
    #[must_use]
    pub fn is_valid(self) -> bool {
        match self {
            DigestSchedule::Interval => true,
            DigestSchedule::Evening { hour } => hour <= 23,
        }
    }
}

fn default_digest_evening_hour() -> u8 {
    DEFAULT_DIGEST_EVENING_HOUR
}

impl Default for DigestSchedule {
    /// `Interval` -- the behaviour every install already has. K9 adds the
    /// alternative; it does not change anyone's default.
    fn default() -> Self {
        DigestSchedule::Interval
    }
}

/// What the contributor said about one agent's session store.
///
/// Defined in the sources crate beside `SourceRoots`, which is keyed on it,
/// and re-exported here so settings code and serialized settings keep the
/// same type at the same path. See its own documentation for the tri-state
/// and the serialized form.
pub use crate::source::SourceDeclaration;

/// What the contributor said about a local inference proxy.
///
/// Deliberately NOT the same tri-state semantics as [`SourceDeclaration`].
/// There, `None` means "never asked" and falls back to the conventional
/// per-user location. Here `None` supplies no endpoint and never triggers
/// discovery. The daemon may separately derive metadata from its own proxy
/// after accepted `private_inference` opt-in; explicit Off always refuses it.
///
/// A session root has a conventional location to fall back to. A local service
/// does not: connecting to `127.0.0.1:8463` because nobody said otherwise is a
/// probe of a service the contributor never mentioned, which is exactly the
/// error the source tri-state was introduced to stop making about their files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum IronWireDeclaration {
    /// Read the proxy's ledger on this loopback port.
    Watch {
        port: u16,
        /// Where the proxy writes `control.token`, when the contributor
        /// said. Absent means fall back to the discovery pointer, then
        /// `IRONWIRE_HOME`, then `~/.ironwire`; see [`ironwire_ledger_for`].
        ///
        /// The *directory*, never the token. The token is a credential for
        /// an API that can rewrite the contributor's agent configuration; it
        /// is read at call time and never enters our settings file.
        ///
        /// `#[serde(default)]` because every settings file already on disk
        /// was written before this field existed, and `skip_serializing_if`
        /// so a file rewritten by this version does not grow a null key.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token_dir: Option<PathBuf>,
    },
    /// The contributor said they do not use it. Nothing is read.
    Off,
}

/// Whether this build may talk to an IronWire on `port`: any port in
/// production, only the staging IronWire's fixed port in staging.
#[must_use]
pub fn ironwire_port_in_channel(port: u16) -> bool {
    crate::channel::IRONWIRE_CONTROL_PORT.is_none_or(|own| own == port)
}

/// The file the proxy writes its control-API token to, inside whichever
/// directory [`ironwire_token_path`] resolves.
pub const IRONWIRE_TOKEN_FILE: &str = "control.token";

/// The subdirectory of the proxy's home holding the verbatim bodies it
/// captured, one pair per exchange as `<body_ref>.req` / `<body_ref>.res`.
///
/// IronWire's own name for it, and the only place this crate spells it.
pub const IRONWIRE_BODIES_SUBDIR: &str = "bodies";

impl IronWireDeclaration {
    /// The port to read, or `None` when the proxy is off.
    ///
    /// Also `None` in a staging build for any port but the staging
    /// IronWire's own ([`crate::channel::IRONWIRE_CONTROL_PORT`]): a
    /// declaration naming production's proxy reads as no proxy at all, for
    /// every reader at once (staging design 4.2, S10). Production has no
    /// fixed port and reads whatever port was declared.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        match self {
            IronWireDeclaration::Watch { port, .. } => {
                ironwire_port_in_channel(*port).then_some(*port)
            }
            IronWireDeclaration::Off => None,
        }
    }

    /// The declared directory holding `control.token`, when there is one.
    #[must_use]
    pub fn token_dir(&self) -> Option<&std::path::Path> {
        match self {
            IronWireDeclaration::Watch { token_dir, .. } => token_dir.as_deref(),
            IronWireDeclaration::Off => None,
        }
    }
}

/// The file `control.token` would be read from, given a declared directory.
///
/// Factored out of [`ironwire_ledger_for`] rather than duplicated because a
/// probe that reports a different path from the one the reader actually uses
/// is worse than no probe: it would send a contributor to fix a file nothing
/// reads. Both callers resolve through this one function, so they cannot
/// drift. The resolution order it encodes is documented on
/// [`ironwire_ledger_for`].
///
/// Reads the discovery pointer at call time, so a proxy started after the
/// daemon is found without a restart, and one stopped cleanly stops being
/// consulted. See [`super::ironwire_pointer`] for why a missing or unusable
/// pointer is not an error.
///
/// `None` only when nothing at all resolves -- no declared directory, no
/// pointer, no `IRONWIRE_HOME`, and no discoverable home directory.
#[must_use]
pub fn ironwire_token_path(declared: Option<&std::path::Path>) -> Option<PathBuf> {
    ironwire_token_path_with(declared, super::ironwire_pointer::read_pointer().as_ref())
}

/// [`ironwire_token_path`] against a pointer supplied by the caller.
///
/// The whole resolution order in one pure function, so a test can state it
/// without a home directory to write into.
#[must_use]
pub(crate) fn ironwire_token_path_with(
    declared: Option<&std::path::Path>,
    pointer: Option<&super::ironwire_pointer::IronWirePointer>,
) -> Option<PathBuf> {
    if let Some(declared) = declared {
        let token = declared.join(IRONWIRE_TOKEN_FILE);
        // A staging build reads no token outside its own IronWire home, so a
        // folder declared in settings cannot reach production's (staging
        // design 4.2, S10). Canonicalized on both sides, so neither `..` nor
        // a symlink walks out; a token that is not there resolves nothing,
        // which is the same "no proxy" state a missing token already is.
        if crate::channel::near_ai_staging() {
            return super::ironwire_pointer::confine_token_path(
                &token,
                ironwire_default_token_dir()?.as_path(),
            );
        }
        return Some(token);
    }
    // The pointer names a *file*, not a directory, and is used as written.
    // A running daemon's own statement of where it put its token is better
    // evidence than a convention, and strictly better evidence than
    // `IRONWIRE_HOME`, which a GUI application launched from Finder, the
    // Dock or a desktop entry never sees.
    //
    // Taken only when the file is actually there, and this is the one place
    // in this function that falls through on a miss. It is deliberately the
    // opposite of the declared-directory rule directly above, and for the
    // same underlying reason. A *declared* directory that holds no token
    // must not fall through, because falling through would enrich the
    // contributor from a proxy they did not name. A *pointer* is not a
    // thing the contributor named; it is a file a crashed daemon can leave
    // behind. Honouring a stale one to the point of refusing the token
    // `IRONWIRE_HOME` still names would make discovery turn a working
    // configuration into a broken one -- a stale pointer strictly worse
    // than no pointer, which is the thing it must never be. Falling
    // through leaves that machine exactly where it was before this file
    // was ever read.
    //
    // A file that exists and cannot be read does not fall through: it
    // yields that path, the read fails, and there is no reader -- the same
    // state as no proxy, and the state the probe reports as
    // `token_unreadable` naming this path, which is the fixable fact.
    //
    // The existence check races a daemon shutting down. Losing that race
    // costs a token read that fails, which is a state every caller here
    // already treats as "no proxy".
    //
    // `trustworthy_file` rather than `is_file`: this is the one branch whose
    // path came out of a file anything on the machine can write, so the
    // token it names must also be a regular file this user owns and nobody
    // else can write. `read_pointer` has already confined the path to the
    // token directory; this is the check on the file at the end of it.
    if let Some(from_pointer) = pointer.and_then(|p| p.token_path.as_ref())
        && super::ironwire_pointer::trustworthy_file(from_pointer).is_some()
    {
        return Some(from_pointer.clone());
    }
    Some(ironwire_default_token_dir()?.join(IRONWIRE_TOKEN_FILE))
}

/// The folder the token is read from when nothing has been declared.
///
/// `$IRONWIRE_HOME`, else `~/.ironwire`: the last step of
/// [`ironwire_token_path_with`]'s order, and the only step that is a fixed
/// convention rather than something a contributor or a running daemon said.
///
/// Exported because it is also what the settings screen's folder field means
/// by "the usual place". That sentence used to name nothing, and a
/// contributor sent to the field by a failure line had no way to learn which
/// folder it was about. Resolved here rather than in the copy so the
/// sentence cannot name one folder while this function reads another.
#[must_use]
pub fn ironwire_default_token_dir() -> Option<PathBuf> {
    // The channel's home: a staging build never names production's folder.
    // One resolver, so an empty variable means "unset" here exactly as it
    // does for the home the embedded proxy runs out of.
    super::private_inference::ironwire_home()
}

/// Build a routing ledger for a declaration, or nothing.
///
/// The `control.token` to read resolves in this order:
///
/// 1. `control.token` in the directory declared in settings,
/// 2. the `token_path` in IronWire's discovery pointer, when that file is
///    actually there,
/// 3. `$IRONWIRE_HOME/control.token`,
/// 4. `~/.ironwire/control.token`.
///
/// Settings come first because a declaration is an explicit human
/// instruction, and because they are the only one of the four a GUI
/// contributor can actually set: an app launched from Finder, the Dock or a
/// desktop entry inherits the session manager's environment, not a shell
/// profile's, so `IRONWIRE_HOME` is not a configuration mechanism for the
/// desktop applications at all. It stays supported, third, so a CLI started
/// from a shell keeps working.
///
/// The pointer sits second, above the environment, because it is the
/// running daemon's own statement of fact about where it put its token,
/// written by the process that wrote the token. `IRONWIRE_HOME` is a guess
/// about that same daemon made by whoever launched this app -- and on the
/// desktop, nobody.
///
/// # The port is not discovered here
///
/// The pointer also states a port, and this function ignores it. A declared
/// port is left alone, always, and an *undeclared* proxy is still not read.
///
/// A declared port is a human instruction; the pointer is a file left on
/// disk that survives the daemon that wrote it. IronWire removes it on a
/// clean stop, so a crash leaves it behind -- and the failure mode of
/// letting it win is not "one refused connection". It is a contributor who
/// declared 8463, whose stale pointer says 9000, and whose traces quietly
/// carry either nothing or the routing data of whatever else is on 9000,
/// with the settings file still reading 8463 and the probe -- which is
/// handed the port by the caller -- still agreeing with it. That is a
/// confidently wrong answer, which is the one thing a stale pointer must
/// not be able to produce.
///
/// And leaving an undeclared proxy unread is the tri-state on
/// [`IronWireDeclaration`]: connecting to a local service nobody named is
/// exactly the error the declaration exists to stop.
///
/// So discovery of the *port* is offered to the declaring flow instead, by
/// the `discover_routing` IPC method: the app pre-fills what the machine
/// already knows and the contributor confirms it, which removes the
/// question without removing the consent. The token path needs no such
/// confirmation because it is only ever consulted for a proxy the
/// contributor already declared.
///
/// The token itself is read here at build time and never copied into our
/// settings file. An unreadable token yields no reader: absence and failure
/// are the same state at this layer, and a declared directory that turns out
/// to hold no token does *not* fall through to the environment -- falling
/// through would enrich the contributor from a proxy they did not name.
#[must_use]
pub fn ironwire_ledger_for(
    declaration: Option<&IronWireDeclaration>,
) -> Option<std::sync::Arc<crate::routing::ironwire::IronWireLedger>> {
    let declaration = declaration?;
    let port = declaration.port()?;
    let path = ironwire_token_path(declaration.token_dir())?;
    // The token is a credential for an API that can rewrite the
    // contributor's agent configuration, and this process is about to put it
    // on the wire. A file another principal could have written is not one to
    // send anywhere, whichever of the four resolution steps produced it.
    super::ironwire_pointer::trustworthy_file(&path)?;
    let token = std::fs::read_to_string(&path).ok()?;
    Some(std::sync::Arc::new(
        crate::routing::ironwire::IronWireLedger::new(port, token.trim().to_string()),
    ))
}

/// Where the proxy's verbatim body store is, for a deployment that carries
/// attested bodies -- and `None` for every deployment that does not.
///
/// Two independent conditions, both required, and the separation between
/// them is the point:
///
/// 1. `enabled` -- the contributor's answer to "carry the call's content",
///    which is [`DaemonSettings::ironwire_attested_bodies`] and nothing
///    else. A routing declaration alone never satisfies it.
/// 2. a declared, watched proxy -- because the bodies are located through
///    the ledger rows joined to a session, so a body store with no ledger
///    names nothing.
///
/// The path is **derived**, not configured. It resolves through
/// [`ironwire_token_path`] and takes the home that produced the token, so
/// the store this reads and the token the ledger reads always come from the
/// same proxy. A second configured path would be a second thing to keep in
/// agreement, and the failure of that agreement is silent: a body store
/// belonging to some other proxy would be read as this one's.
///
/// Fail-closed everywhere. No declaration, a declaration of `Off`, a switch
/// left off, or nothing at all resolving -- every one of them is `None`, no
/// error and nothing carried, which is exactly the state a machine with no
/// proxy is in. A directory that does not exist or cannot be read is not
/// checked here either: `routing::attested` refuses on the read, by name,
/// and refusing there keeps every "could not carry" answer in one place.
#[must_use]
pub fn attested_bodies_dir_for(
    declaration: Option<&IronWireDeclaration>,
    enabled: bool,
) -> Option<PathBuf> {
    if !enabled {
        return None;
    }
    let declaration = declaration?;
    // `Off` answers `None` here, which is the refusal.
    declaration.port()?;
    let token = ironwire_token_path(declaration.token_dir())?;
    Some(token.parent()?.join(IRONWIRE_BODIES_SUBDIR))
}

fn default_insights_ledger_feed() -> bool {
    crate::insights::analytics_constants::LEDGER_FEED_DEFAULT_ON
}

fn default_insights_counter_pass() -> bool {
    crate::insights::analytics_constants::COUNTER_PASS_DEFAULT_ON
}

fn default_subscription_usage_on() -> bool {
    true
}

fn default_insights_recap_card_enabled() -> bool {
    crate::insights::analytics_constants::RECAP_CARD_DEFAULT_ON
}

/// The smallest context threshold the tip accepts.
pub const INSIGHTS_CONTEXT_THRESHOLD_MIN: u32 = 1_000;
/// The largest context threshold the tip accepts.
pub const INSIGHTS_CONTEXT_THRESHOLD_MAX: u32 = 10_000_000;

fn default_suggestions_enabled() -> bool {
    DEFAULT_SUGGESTIONS_ENABLED
}

fn default_settlement_estimate_enabled() -> bool {
    DEFAULT_SETTLEMENT_ESTIMATE_ENABLED
}

fn default_approval_hold_secs() -> u64 {
    DEFAULT_APPROVAL_HOLD_SECS
}

fn default_community_poll_secs() -> u64 {
    DEFAULT_COMMUNITY_POLL_SECS
}

impl Default for DaemonSettings {
    fn default() -> Self {
        Self {
            schema_version: DAEMON_SETTINGS_SCHEMA.to_string(),
            poll_interval_secs: DEFAULT_POLL_INTERVAL_SECS,
            quiescence_secs: DEFAULT_QUIESCENCE_SECS,
            digest_interval_secs: DEFAULT_DIGEST_INTERVAL_SECS,
            digest_schedule: DigestSchedule::Interval,
            queue_ttl_days: DEFAULT_QUEUE_TTL_DAYS,
            growth_factor: DEFAULT_GROWTH_FACTOR,
            growth_min_new_bytes: DEFAULT_GROWTH_MIN_NEW_BYTES,
            max_reuploads: DEFAULT_MAX_REUPLOADS,
            max_queue_entries: DEFAULT_MAX_QUEUE_ENTRIES,
            history_poll_secs: DEFAULT_HISTORY_POLL_SECS,
            community_poll_secs: DEFAULT_COMMUNITY_POLL_SECS,
            canary_interval_secs: DEFAULT_CANARY_INTERVAL_SECS,
            approval_hold_secs: DEFAULT_APPROVAL_HOLD_SECS,
            local_notifications: false,
            near_ai_inference: None,
            near_ai_session: None,
            cloud_credentials: None,
            cloud_storage_unavailable: false,
            cloud_storage_failure: CloudStorageFailure::default(),
            claude_source: None,
            codex_source: None,
            gemini_source: None,
            cline_source: None,
            opencode_source: None,
            antigravity_source: None,
            trajectory_source: None,
            ironwire: None,
            ironwire_attested_bodies: false,
            token_distributions_contribution: false,
            token_capture_enabled: None,
            private_inference: false,
            private_inference_offer_seen: false,
            insights_ledger_feed: default_insights_ledger_feed(),
            insights_context_threshold: None,
            insights_counter_pass: default_insights_counter_pass(),
            insights_counter_pass_defaulted_on: true,
            insights_recap_card_enabled: default_insights_recap_card_enabled(),
            subscription_usage_codex_enabled: default_subscription_usage_on(),
            subscription_usage_claude_on: default_subscription_usage_on(),
            subscription_usage_gemini_on: default_subscription_usage_on(),
            subscription_usage_claude_enabled: false,
            scrub_check: ScrubCheck::Automatic,
            scrub_check_defaulted_on_upgrade: false,
            suggestions_enabled: DEFAULT_SUGGESTIONS_ENABLED,
            settlement_estimate_enabled: DEFAULT_SETTLEMENT_ESTIMATE_ENABLED,
            missions_enabled: false,
            notifications_enabled: DEFAULT_NOTIFICATIONS_ENABLED,
            menu_bar_mark_enabled: DEFAULT_MENU_BAR_MARK_ENABLED,
            share_usage_data: DEFAULT_SHARE_USAGE_DATA,
            managed_terminal: Default::default(),
            managed_terminal_chosen: false,
            managed_herdr: false,
            managed_favorite_models: Vec::new(),
            managed_cli_options: Default::default(),
            managed_folder_settings: Default::default(),
            chat_tool_folders: Vec::new(),
            source_revisions: BTreeMap::new(),
            notify: NotifyKinds::default(),
            verdicts_offer_pending: false,
            idle_offer_pending: false,
            legacy_claude_root: None,
            legacy_codex_root: None,
        }
    }
}

impl DaemonSettings {
    /// May prompt for OS storage. Call on a blocking worker before starting
    /// Cloud consumers.
    pub fn load_with_cloud_credentials(store: &ConfigStore) -> Result<Self> {
        crate::daemon::cloud_credential_lifecycle::load_for_runtime(store)
    }

    /// Preserve existing metadata during preference edits without requiring an
    /// available OS entry. Legacy plaintext must migrate before the next save.
    /// Call on a blocking worker: migration may prompt for OS storage.
    pub fn load_for_preferences(store: &ConfigStore) -> Result<Self> {
        let settings = Self::load(store)?;
        if settings.near_ai_inference.is_some() || settings.near_ai_session.is_some() {
            Self::load_with_cloud_credentials(store)
        } else {
            Ok(settings)
        }
    }
    /// Load persisted settings, falling back to defaults when the daemon has
    /// never been configured on this machine.
    pub fn load(store: &ConfigStore) -> Result<Self> {
        let Some(body) = store.read_daemon_file(DAEMON_SETTINGS_FILE)? else {
            // Older installs can arm folders without ever writing settings.
            // Preserve that evidence even if a preferences writer runs before
            // daemon startup. New-format policies already know this default.
            let policy = super::policy::ProjectPolicy::load(store)?;
            let mut settings = Self {
                scrub_check_defaulted_on_upgrade: !policy.scrub_check_upgrade_recorded
                    && policy.projects.iter().any(|(key, entry)| {
                        key != super::policy::UNKNOWN_PROJECT_KEY
                            && entry.mode == super::policy::ProjectMode::AutoUpload
                    }),
                ..Self::default()
            };
            // A policy an older build wrote says the install predates the
            // notification kinds, so they get the upgrade a file without
            // them gets. Whatever its folders' modes, and whether or not
            // that build already marked the Scrub check migration: an Ask
            // me install that ran a build after #1162 has
            // `scrub_check_upgrade_recorded` set and no settings file, and
            // constraint 12 protects it as much as an armed one. An
            // old-format policy holding a folder counts as well, as it did
            // before the marker existed.
            let old_format_with_a_folder = !policy.scrub_check_upgrade_recorded
                && policy
                    .projects
                    .keys()
                    .any(|key| key != super::policy::UNKNOWN_PROJECT_KEY);
            // An install whose daemon only ever watched -- no folder
            // answered, nothing contributed -- has no policy file, but its
            // daemon wrote a state file while watching. One an older build
            // wrote, or one this build cannot read, is the same evidence.
            let state_from_an_older_build = store
                .read_daemon_file(crate::config::DAEMON_STATE_FILE)?
                .is_some_and(|body| {
                    #[derive(serde::Deserialize)]
                    struct Marker {
                        #[serde(default)]
                        notify_kinds_known: bool,
                    }
                    serde_json::from_slice::<Marker>(&body)
                        .map_or(true, |marker| !marker.notify_kinds_known)
                });
            if !policy.notify_kinds_known || old_format_with_a_folder || state_from_an_older_build {
                settings.apply_notify_upgrade(&serde_json::Value::Null);
            }
            return Ok(settings);
        };
        // The serde context stays for local stderr and journals, where the
        // parser's own "missing field `schema_version` at line 1 column 65"
        // is the whole diagnosis. `StartFailure` rides alongside it so a
        // caller across the C ABI -- which must not receive that text, since
        // the file it names is in the contributor's home directory -- can
        // still tell this apart from every other start failure.
        let mut settings: Self = serde_json::from_slice(&body)
            .context("parsing daemon settings")
            .context(crate::daemon::StartFailure::SettingsUnreadable)?;
        let stored: serde_json::Value = serde_json::from_slice(&body)?;
        settings.scrub_check_defaulted_on_upgrade |= stored
            .get("scrub_check")
            .is_none_or(serde_json::Value::is_null);
        settings.apply_notify_upgrade(&stored);
        if !settings.insights_counter_pass_defaulted_on {
            settings.insights_counter_pass = true;
            settings.insights_counter_pass_defaulted_on = true;
        }
        settings.absorb_legacy_roots();
        settings.validate_digest_schedule();
        for field in settings.clamp_numeric_ranges() {
            // Label-only, like `validate_digest_schedule`: the field name,
            // never the value or anything from the file.
            tracing::warn!(
                field,
                "daemon setting out of range in the saved file; clamped into range"
            );
        }
        Ok(settings)
    }

    /// Pull `quiescence_secs`, `approval_hold_secs` and `digest_interval_secs`
    /// back into the ranges [`apply_settings_object`] enforces on a write,
    /// for a value a FILE already holds from before those ranges existed, or
    /// from a hand edit, or from a future build with a wider range than
    /// this one knows.
    ///
    /// Clamped, not refused: refusing here would mean a value `set_settings`
    /// used to accept -- and which is sitting in a real contributor's file
    /// right now -- bricks every `load` from here on, including the very
    /// next `set_settings` call that would have fixed it. A write is a
    /// choice being made right now and is held to the range; a load is
    /// reading back a choice that was already made, by this build or an
    /// older one, and the honest repair is to bring it inside the range this
    /// build enforces, not to make the whole settings file unreadable.
    ///
    /// Returns the name of each field it moved, so `load` says so rather
    /// than clamping silently -- the next unrelated `set_settings` saves
    /// the whole file and makes the clamped value permanent.
    fn clamp_numeric_ranges(&mut self) -> Vec<&'static str> {
        let ranges = settings_ranges();
        let mut moved = Vec::new();
        let mut clamp = |name: &'static str, range: &SettingRange, value: &mut u64| {
            let clamped = range.clamp(*value);
            if clamped != *value {
                *value = clamped;
                moved.push(name);
            }
        };
        clamp(
            "quiescence_secs",
            &ranges.quiescence_secs,
            &mut self.quiescence_secs,
        );
        clamp(
            "approval_hold_secs",
            &ranges.approval_hold_secs,
            &mut self.approval_hold_secs,
        );
        clamp(
            "digest_interval_secs",
            &ranges.digest_interval_secs,
            &mut self.digest_interval_secs,
        );
        moved
    }

    /// Nudge A2, constraint 12: decide, per kind, whether this file
    /// predates the `verdicts_landed` and `idle_sessions` switches, from the
    /// raw file (serde has already filled defaults, so the struct cannot
    /// tell). A kind the file does not hold is an upgrade: it is written
    /// off and its one-time offer is set. A kind the file holds is a choice
    /// and is kept, with no offer.
    ///
    /// Like `scrub_check_defaulted_on_upgrade`, this sets memory and the
    /// next save persists it. Until then every load decides the same way, so
    /// a restart in between changes nothing.
    ///
    /// A missing file reaches here, with a `Null` stored value, only when
    /// the daemon's own files say the install is old: a policy file an
    /// older build wrote (`ProjectPolicy::notify_kinds_known` unset),
    /// whatever its folders and its Scrub check marker; an old-format
    /// policy (`scrub_check_upgrade_recorded` unset) holding a folder; or,
    /// for an install that only ever watched and so has no policy file, a
    /// state file an older build wrote (`DaemonState::notify_kinds_known`
    /// unset) or one this build cannot read. A missing file with no such
    /// evidence is a new install and keeps `NotifyKinds::default()`. Daemon
    /// startup saves the file whenever an offer is pending and no file
    /// exists, so the decision is on disk from the first start.
    fn apply_notify_upgrade(&mut self, stored: &serde_json::Value) {
        let held = |kind: &str| {
            stored
                .get("notify")
                .and_then(|n| n.get(kind))
                .is_some_and(|v| !v.is_null())
        };
        if !held("verdicts_landed") {
            self.notify.verdicts_landed = UPGRADE_NOTIFY_VERDICTS_LANDED;
            self.verdicts_offer_pending = true;
        }
        if !held("idle_sessions") {
            self.notify.idle_sessions = UPGRADE_NOTIFY_IDLE_SESSIONS;
            self.idle_offer_pending = true;
        }
    }

    /// The notification settings the arbiter (`attention::arbitrate`) reads,
    /// built from this file in one place. `renderer` is whether a live
    /// subscriber declared it can draw `reengage_due`, which is not a setting.
    #[must_use]
    pub fn notify_snapshot(&self, renderer: bool) -> super::attention::NotifySettings {
        super::attention::NotifySettings {
            master: self.notifications_enabled,
            digest: self.notify.digest,
            idle_sessions: self.notify.idle_sessions,
            insights_tip: self.notify.insights_tip,
            verdicts_landed: self.notify.verdicts_landed,
            weekly_recap: self.notify.weekly_recap,
            settlement_estimate: self.notify.settlement_estimate,
            near_ai_credit: self.notify.near_ai_credit,
            renderer,
        }
    }

    /// Refuse an evening `hour` outside 0..=23 read from the file (a hand
    /// edit, or a future build's value), rather than letting
    /// `daemon::notify` clamp it silently -- a clamped 99 fires at 23:00 and
    /// nobody learns why. The schedule falls back to `Interval`, the
    /// shipped default, and says so in a label-only log line; the rest of
    /// the file still loads, since a notification schedule is no reason to
    /// refuse to start.
    fn validate_digest_schedule(&mut self) {
        if !self.digest_schedule.is_valid() {
            tracing::warn!(
                "digest_schedule hour out of range in daemon settings; using interval schedule"
            );
            self.digest_schedule = DigestSchedule::Interval;
        }
    }

    /// Fold `claude_root` / `codex_root` from an older file into the source
    /// declarations. A legacy path means "watch this"; it never means off,
    /// because off could not be expressed before this existed.
    ///
    /// An explicit declaration always wins, so a file carrying both (written
    /// by a version in between, or edited by hand) is not downgraded.
    fn absorb_legacy_roots(&mut self) {
        if self.claude_source.is_none()
            && let Some(path) = self.legacy_claude_root.take()
        {
            self.claude_source = Some(SourceDeclaration::Watch { path });
        }
        if self.codex_source.is_none()
            && let Some(path) = self.legacy_codex_root.take()
        {
            self.codex_source = Some(SourceDeclaration::Watch { path });
        }
        self.legacy_claude_root = None;
        self.legacy_codex_root = None;
        // A home declared by any spelling is read at its store, as
        // `apply_settings_object` reads it: a file saved before the store
        // existed, or by an older build, loads at the store now there.
        self.claude_source =
            read_at_store(crate::source::SOURCE_CLAUDE_CODE, self.claude_source.take());
        self.codex_source = read_at_store(crate::source::SOURCE_CODEX, self.codex_source.take());
    }

    /// What the contributor declared, in the shape `crate::source::all_sources`
    /// takes.
    ///
    /// The named fields stay the serialised shape -- a `daemon-settings.json`
    /// written by any previous version parses unchanged -- and the map is
    /// built from them here, in one place, so adding an adapter does not
    /// touch the daemon, the watcher, the preview scheduler or the CLI.
    ///
    /// No WORKING-DIRECTORY trajectory scope: a daemon's working directory
    /// is whatever a service manager handed it, so auto-discovery would
    /// mean nothing there.
    ///
    /// The STAGING directory is a different thing and is included. It is a
    /// fixed path under the contributor's own state directory, resolved
    /// through `ConfigStore`, created 0700 and cleared by `logout`, holding
    /// only what `import-antigravity` put there on an explicit command.
    ///
    /// That distinction was previously collapsed: this method took neither,
    /// under one reason that covers only the first. The cost was that every
    /// imported conversation was invisible to all three desktop apps -- no
    /// entry, no error, no empty state naming it -- while the CLI, which
    /// builds its own roots, could see them the whole time.
    ///
    /// No routing overlay either, and deliberately not yet: settings
    /// describe the IronWire *declaration*, not the ledger *instance*.
    /// [`ironwire_ledger_for`] builds a fresh, cold `IronWireLedger` on every
    /// call, so wiring it in here would hand every caller its own
    /// never-refreshed snapshot -- the overlay would compile but never
    /// produce a row. The instance needs a single long-lived owner that
    /// refreshes it on a schedule, which is a separate, reviewed piece of
    /// work; see [`crate::source::SourceRoots::with_routing`].
    pub fn source_roots(&self, store: &ConfigStore) -> crate::source::SourceRoots {
        let mut roots = crate::source::SourceRoots::new()
            .with_managed_opencode(store.dir().join(crate::managed::opencode::STAGING))
            // A home is read at its store on every pass, so a store made
            // after the home was declared is read once it is there.
            .declare(
                crate::source::SOURCE_CLAUDE_CODE,
                read_at_store(
                    crate::source::SOURCE_CLAUDE_CODE,
                    self.claude_source.clone(),
                ),
            )
            .declare(
                crate::source::SOURCE_CODEX,
                read_at_store(crate::source::SOURCE_CODEX, self.codex_source.clone()),
            )
            .declare(crate::source::SOURCE_GEMINI_CLI, self.gemini_source.clone())
            .declare(crate::source::SOURCE_CLINE, self.cline_source.clone())
            .declare(crate::source::SOURCE_OPENCODE, self.opencode_source.clone())
            .declare(
                crate::source::SOURCE_ANTIGRAVITY,
                self.antigravity_source.clone(),
            )
            .declare(
                crate::source::SOURCE_TRAJECTORY,
                self.trajectory_source.clone(),
            )
            .with_trajectory(crate::source::TrajectorySelection::Auto {
                working_dir: None,
                staging_dir: Some(store.dir().join(crate::source::TRAJECTORY_STAGING_SUBDIR)),
            });
        // A chat-only daemon (`ConfigStore::into_chat_only`) never asked the
        // contributor about any session folder, so every source with no
        // declaration is an explicit `Off`, not its conventional per-user
        // folder (which the settlement estimate would otherwise add). A
        // declared `Watch` still stands. The roots rule itself stays in
        // `roots_declared` / the FFI's `roots_refusal`.
        if store.is_chat_only() {
            for name in crate::source::declarable_source_names() {
                if !roots.is_declared(name) {
                    roots = roots.declare(name, Some(SourceDeclaration::Off));
                }
            }
        }
        // Only explicit post-exit exports join discovery. Private account
        // profiles also contain opted-out sessions and must never be scanned.
        for (tool, source) in [
            (
                crate::managed::ToolId::Claude,
                crate::source::SOURCE_CLAUDE_CODE,
            ),
            (crate::managed::ToolId::Codex, crate::source::SOURCE_CODEX),
            (
                crate::managed::ToolId::RedTeam,
                crate::source::SOURCE_OPENCODE,
            ),
        ] {
            for path in crate::managed::native_collection::roots(store, tool) {
                roots = roots.with_managed_native_root(source, path);
            }
        }
        roots
    }

    /// The "keychain" block of the private-AI credential status (the
    /// contributor-facing answer `near_ai_credential_status` extends with
    /// what this machine's own credential store holds). Moved here from
    /// Tauri (K7, #1173) so every shell -- Tauri today, macOS over the C ABI
    /// -- assembles the identical fields the identical way.
    ///
    /// Labels and booleans only, per the repo's hash-only / label-only rule:
    /// never the inference key, never the session's refresh token, never an
    /// account id. `key_prefix` is the service's own truncated display
    /// prefix, not a secret; see [`NearAiInferenceCredential::key_prefix`].
    ///
    /// `key_prefix` and `minted_at` are present only alongside an inference
    /// credential, and `session_expires_at` only alongside a session that
    /// has reported an expiry -- a key absent from the object, not `null`,
    /// is how "nothing to show" is spelled here.
    pub fn keychain_status_json(&self) -> serde_json::Value {
        let mut keychain = serde_json::json!({
            "state": if self.cloud_storage_unavailable {
                "unavailable"
            } else if self.cloud_credentials.is_some() {
                "present"
            } else {
                "empty"
            },
            "inference_present": self.near_ai_inference.is_some(),
            "session_present": self.near_ai_session.is_some(),
            "migration": if self.cloud_credentials.is_some() { "native-v1" } else { "none" },
        });
        if let Some(inference) = self.near_ai_inference.as_ref() {
            keychain["key_prefix"] = serde_json::Value::String(inference.key_prefix.clone());
            keychain["minted_at"] = serde_json::Value::String(inference.minted_at.to_rfc3339());
        }
        if let Some(session) = self.near_ai_session.as_ref()
            && let Some(expires_at) = session.refresh_token_expires_at
        {
            keychain["session_expires_at"] = serde_json::Value::String(expires_at.to_rfc3339());
        }
        keychain
    }

    pub fn save(&self, store: &ConfigStore) -> Result<()> {
        let locks = crate::daemon::nearai_credential::session::coordination(store.dir())?;
        let _commit = locks.commit.lock()?;
        // A preference writer may not restore a connection replaced since
        // its snapshot was read. Credential mutations use the lifecycle.
        crate::daemon::cloud_credential_lifecycle::ensure_current(&Self::load(store)?, self)?;
        self.save_locked(store)
    }

    pub(crate) fn save_locked(&self, store: &ConfigStore) -> Result<()> {
        let has_secrets = self.near_ai_inference.is_some() || self.near_ai_session.is_some();
        if has_secrets
            && !self.cloud_credentials.as_ref().is_some_and(|metadata| {
                metadata.matches(
                    self.near_ai_inference.as_ref(),
                    self.near_ai_session.as_ref(),
                )
            })
        {
            return Err(anyhow::anyhow!(
                "near_ai_credential_storage_migration_required"
            ));
        }
        let mut persisted = self.clone();
        persisted.near_ai_inference = None;
        persisted.near_ai_session = None;
        let body = serde_json::to_vec_pretty(&persisted).context("serializing daemon settings")?;
        store.write_daemon_file(DAEMON_SETTINGS_FILE, &body)
    }
}

/// [`DaemonSettings::keychain_status_json`]'s answer when the settings
/// document could not even be loaded (an unreadable config directory, or a
/// document `load_with_cloud_credentials` refused). The daemon's own
/// `near_ai_credential_status` IPC answer already names a storage failure it
/// can detect -- `migration_available`, `storage_unentitled`,
/// `storage_unavailable` -- with the action that goes with it; this is only
/// the fallback for the one case where this process cannot even open the
/// document, and it must read as "nothing here", never as an error a
/// contributor cannot act on.
pub fn keychain_status_unavailable_json() -> serde_json::Value {
    serde_json::json!({
        "state": "unavailable",
        "inference_present": false,
        "session_present": false,
        "migration": "none",
    })
}

/// A partial-settings object held nothing this function recognizes.
pub const ERR_SETTINGS_NOT_OBJECT: &str = "settings-not-object";
/// A partial-settings object had a top-level key this function does not
/// recognize.
pub const ERR_SETTINGS_UNKNOWN_FIELD: &str = "settings-unknown-field";
/// A recognized key held a value of the wrong JSON type (or, for
/// `claude_root`/`codex_root`, a JSON type other than string/null), or a
/// value of the right type but outside its [`SettingRange`]. One fixed label
/// covers both failure
/// shapes deliberately: the point of the label is that it never carries
/// the caller's value, and "wrong type" vs. "right type, wrong range" is
/// not a distinction a fail-closed caller needs to branch on.
pub const ERR_SETTINGS_INVALID_VALUE: &str = "settings-invalid-value";

/// The most favorite models one settings file keeps.
pub const MAX_FAVORITE_MODELS: usize = 32;
/// The longest favorite model id, in UTF-8 bytes. NEAR AI's ids are a
/// fraction of this.
pub const MAX_FAVORITE_MODEL_ID_BYTES: usize = 256;

/// Whether `id` can be a favorite model id: non-empty, bounded, and free of
/// whitespace and control characters. Says nothing about whether NEAR AI
/// offers it; `managed_model_favorite_set` checks that against the catalogue.
pub fn valid_favorite_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_FAVORITE_MODEL_ID_BYTES
        && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}
/// A `notify` object named a kind this build does not know. A fixed label:
/// the caller's key never enters it.
pub const ERR_SETTINGS_UNKNOWN_NOTIFY_KIND: &str = "settings-unknown-notify-kind";

/// The `daemon-settings.json` key carrying one adapter's declaration.
///
/// The mapping exists because the adapter names are wire names
/// (`gemini-cli`) and the settings keys are field names (`gemini_source`);
/// a shell that renders one candidate per discovered source needs to turn
/// the first into the second without transcribing a table of its own. An
/// unrecognised source answers `None` rather than inventing a key, so a
/// caller that has fallen behind this crate refuses rather than writing a
/// field `apply_settings_object` will reject.
pub fn source_settings_key(source: &str) -> Option<&'static str> {
    match source {
        crate::source::SOURCE_CLAUDE_CODE => Some("claude_source"),
        crate::source::SOURCE_CODEX => Some("codex_source"),
        crate::source::SOURCE_GEMINI_CLI => Some("gemini_source"),
        crate::source::SOURCE_CLINE => Some("cline_source"),
        crate::source::SOURCE_OPENCODE => Some("opencode_source"),
        crate::source::SOURCE_ANTIGRAVITY => Some("antigravity_source"),
        crate::source::SOURCE_TRAJECTORY => Some("trajectory_source"),
        _ => None,
    }
}

/// Whether the contributor has said which session folders to watch.
///
/// BOTH, not either. `claude_root: None` does not mean "no Claude source" --
/// `DaemonSettings` documents it as meaning the conventional per-user
/// location, so an undeclared root is the real `~/.claude` or `~/.codex`.
/// Half a declaration therefore buys none of the protection while reading as
/// though it had, which is why an `||` here would be a fail-open.
///
/// This is the ONLY place the rule is written. The application shells consult
/// it -- macOS and Windows through the C ABI's start functions, the GTK shell
/// by calling it directly -- rather than each transcribing the predicate into
/// its own language, because three copies of a rule that decides whether a
/// developer's source tree gets scanned is three chances for one of them to
/// drift. Compare `tc_daemon_start_with_settings`, which shares
/// `set_settings`' validator for exactly this reason.
///
/// The daemon core does not consult it: `trace-commons-contributor daemon` is
/// someone typing a command on purpose, and the CLI keeps its defaults.
pub fn roots_declared(settings: &DaemonSettings) -> bool {
    settings.claude_source.is_some() && settings.codex_source.is_some()
}

/// Whether the contributor has been asked about their Gemini CLI sessions.
///
/// Deliberately NOT a third conjunct in `roots_declared`. That predicate
/// decides whether the daemon may start, and every desktop client already
/// installed declares claude and codex and has no gemini field: a third
/// conjunct would stop the daemon starting on every one of them. An absent
/// gemini declaration is not disqualifying because it is not dangerous --
/// it constructs no adapter and scans nothing (`crate::source::Undeclared`)
/// -- which is exactly the property the fail-closed-roots rule turns on.
///
/// So this is a question about what a shell should OFFER to ask, not a gate
/// on starting.
pub fn gemini_declared(settings: &DaemonSettings) -> bool {
    settings.gemini_source.is_some()
}

/// A settings key retired with the daily upload limit.
fn is_retired_key(key: &str) -> bool {
    matches!(key, "max_uploads_per_day" | "max_bytes_per_day")
}

/// Apply a partial settings object -- the shape `tc_call(handle,
/// "set_settings", ...)` takes over the socket, and the shape
/// `tc_daemon_start_with_settings` takes over the C ABI before the daemon's
/// first supervisor tick -- onto `settings` in place. One function, so
/// both callers share one definition of "a valid settings object" rather
/// than two that can drift.
///
/// Every top-level key must be one this function recognizes; an
/// unrecognized key is rejected outright (`Err(ERR_SETTINGS_UNKNOWN_FIELD)`)
/// rather than silently ignored. Silently ignoring a misspelled
/// `claude_root` is exactly the bug this exists to prevent: a caller that
/// meant to redirect the watcher and typo'd the key would otherwise get no
/// signal at all, and the daemon would quietly go on scanning wherever it
/// was already pointed.
///
/// Every error is a fixed, content-free `&'static str` label. In
/// particular, a bad `claude_root`/`codex_root` value never appears in the
/// label -- only the recognized field name distinguishes one failure from
/// another, and the field *names* are a small, fixed, known set, never
/// caller-supplied text. The values themselves (which is where a
/// filesystem path lives) never cross into an error string.
///
/// Returns whether anything was applied. A key whose value happens to match
/// the current setting still reports `true` -- this always applies every
/// live key it accepts. `Ok(false)` means no live key was present, which is
/// one of two cases:
///
/// - the object had no keys at all, which `set_settings` and the agent
///   preview refuse as `no-known-setting-supplied` (an empty or accidental
///   call), and `tc_daemon_start_with_settings` treats as its documented
///   "nothing to override" no-op;
/// - every key was a retired one (below), which every caller treats as
///   accepted with nothing to change: no save, no error.
///
/// `max_uploads_per_day` and `max_bytes_per_day` are retired: accepted,
/// whatever the value, and ignored. The daemon has no daily upload limit,
/// and a shell built while it had one may still send them.
pub fn apply_settings_object(
    settings: &mut DaemonSettings,
    params: &serde_json::Value,
) -> std::result::Result<bool, &'static str> {
    apply_settings_object_in(settings, params, None)
}

/// [`apply_settings_object`] for a running daemon whose state directory is
/// `state_dir`. A `chat_tool_folders` add is checked against that directory,
/// and is refused when it is `None` (fail closed); a remove needs no
/// directory.
pub fn apply_settings_object_in(
    settings: &mut DaemonSettings,
    params: &serde_json::Value,
    state_dir: Option<&std::path::Path>,
) -> std::result::Result<bool, &'static str> {
    let obj = params.as_object().ok_or(ERR_SETTINGS_NOT_OBJECT)?;
    let mut changed = false;
    for (key, value) in obj {
        // Retired with the daily upload limit. Accepted, whatever the value,
        // and ignored, so a shell built while the limit existed can still
        // save its other settings. Outside the marked region below: the
        // agent schema and the IPC doc's key lists name settable keys only.
        if is_retired_key(key) {
            continue;
        }
        // SET-SETTINGS-KEYS-BEGIN
        //
        // `docs/contributor-daemon-ipc-v1_1.md` lists these keys twice, and
        // drifted to eight while this match accepted twelve -- a Task author
        // reading the doc would have concluded `ironwire` was not settable.
        // `the_ipc_doc_lists_every_key_this_match_accepts` walks the region
        // between these markers via `include_str!`. **Adding a key outside
        // them makes that test cover nothing**, which is the exact failure it
        // replaces.
        match key.as_str() {
            "quiescence_secs" => {
                settings.quiescence_secs = parse_ranged_u64(
                    value,
                    SettingRange::new(QUIESCENCE_SECS_MIN, QUIESCENCE_SECS_MAX),
                )?;
            }
            "digest_interval_secs" => {
                settings.digest_interval_secs = parse_ranged_u64(
                    value,
                    SettingRange::new(DIGEST_INTERVAL_SECS_MIN, DIGEST_INTERVAL_SECS_MAX),
                )?;
            }
            // `{"mode":"interval"}` or `{"mode":"evening","hour":0..=23}`.
            // See `DigestSchedule`; K9 (#1118), open decision #5.
            "digest_schedule" => {
                settings.digest_schedule = parse_digest_schedule(value)?;
            }
            "approval_hold_secs" => {
                settings.approval_hold_secs = parse_ranged_u64(
                    value,
                    SettingRange::new(APPROVAL_HOLD_SECS_MIN, APPROVAL_HOLD_SECS_MAX),
                )?;
            }
            "local_notifications" => {
                settings.local_notifications = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The path spellings. A string declares "watch this"; null
            // clears the declaration back to never-asked, which is what the
            // application shells refuse to start on. Kept because the C ABI
            // documents these exact keys and both native shells send them.
            "claude_root" => {
                settings.claude_source = read_at_store(
                    crate::source::SOURCE_CLAUDE_CODE,
                    parse_optional_root(value)?,
                );
            }
            "codex_root" => {
                settings.codex_source =
                    read_at_store(crate::source::SOURCE_CODEX, parse_optional_root(value)?);
            }
            // The full declaration, including the one thing a path cannot
            // say: off.
            "claude_source" => {
                settings.claude_source = read_at_store(
                    crate::source::SOURCE_CLAUDE_CODE,
                    parse_source_declaration(value)?,
                );
            }
            "codex_source" => {
                settings.codex_source = read_at_store(
                    crate::source::SOURCE_CODEX,
                    parse_source_declaration(value)?,
                );
            }
            "gemini_source" => {
                settings.gemini_source = parse_source_declaration(value)?;
            }
            "cline_source" => {
                settings.cline_source = parse_source_declaration(value)?;
            }
            "opencode_source" => {
                settings.opencode_source = parse_source_declaration(value)?;
            }
            "antigravity_source" => {
                settings.antigravity_source = parse_source_declaration(value)?;
            }
            "trajectory_source" => {
                let declaration = parse_source_declaration(value)?;
                if let Some(path) = declaration.as_ref().and_then(SourceDeclaration::path)
                    && !names_a_trajectory_folder(path)
                {
                    return Err(ERR_SETTINGS_INVALID_VALUE);
                }
                settings.trajectory_source = declaration;
            }
            // Unlike the source roots above, `null` here means **off**, not
            // "never asked" -- see `IronWireDeclaration`'s doc comment for
            // why the tri-state does not apply to a local service with no
            // conventional fallback location.
            "ironwire" => {
                settings.ironwire = parse_ironwire_declaration(value)?;
            }
            // A SECOND question, deliberately not folded into the key
            // above. Declaring the proxy is consent to read metadata about
            // calls; this is consent to send one call's content to a
            // witness. A shell that sets `ironwire` and not this one gets
            // routing telemetry and no bodies, which is the answer most
            // contributors mean.
            "token_distributions_contribution" => {
                settings.token_distributions_contribution =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "ironwire_attested_bodies" => {
                settings.ironwire_attested_bodies =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // A THIRD question, and the only one that starts a process.
            // `ironwire` says "read the proxy running over there"; this
            // says "be the proxy". Setting it never repoints a tool, and
            // clearing it stops only the instance this daemon started --
            // an IronWire someone else is running is never touched by
            // either value.
            "token_capture_enabled" => {
                settings.token_capture_enabled =
                    Some(value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?);
            }
            "private_inference" => {
                settings.private_inference = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // NOT a fourth answer -- a record that the question was asked.
            // A shell writes it on either button, and nothing in the daemon
            // reads it except a shell deciding whether to ask again. It
            // starts nothing and stops nothing.
            "private_inference_offer_seen" => {
                settings.private_inference_offer_seen =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The Scrub check: `automatic` or `manual`. Anything else is
            // refused rather than read as either, because a typo read as
            // `automatic` would send what the contributor meant to hold.
            // `null` is refused too: it is not a mode, and a caller meaning
            // "the default" says `automatic`. Accepting it would let a shell
            // that dropped the field clear a Manual choice by accident.
            // Nudge: in-app suggestions on or off. Also reachable as the
            // dedicated `set_suggestions_enabled` request, which writes
            // through here. Either way the daemon publishes `status_changed`,
            // because `status.nudge` reads it.
            "suggestions_enabled" => {
                settings.suggestions_enabled = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The settlement estimate's switch. `set_settings` turns the
            // scan and every surface off (deleting the feature cache) or
            // back on (a full scan); see `daemon::settlement_estimate`.
            "settlement_estimate_enabled" => {
                settings.settlement_estimate_enabled =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Missions on or off. No shell has a row for it; `set_settings`
            // publishes `status_changed` on a change because `status.nudge`
            // and `list_pending` carry `mission_fit` only while it is on.
            "missions_enabled" => {
                settings.missions_enabled = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Nudge A2: the master notification switch and the news mark.
            // Also reachable as `set_notifications_enabled` and
            // `set_menu_bar_mark_enabled`, which write through here.
            "notifications_enabled" => {
                settings.notifications_enabled =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "menu_bar_mark_enabled" => {
                settings.menu_bar_mark_enabled =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Anonymous usage counts, US only. Off deletes the unsent
            // counts at the next daemon pass (`usage_analytics::tick`).
            "share_usage_data" => {
                settings.share_usage_data = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The terminal app managed sessions open in. One of this
            // platform's fixed ids; anything else, `null` included, is refused,
            // never read as an app name or a command. Also reachable as
            // `set_managed_terminal`, which writes through here. A write is
            // the person's choice, so it also marks the terminal chosen.
            "managed_terminal" => {
                settings.managed_terminal = value
                    .as_str()
                    .and_then(crate::managed::terminal::TerminalApp::parse)
                    .ok_or(ERR_SETTINGS_INVALID_VALUE)?
                    .into();
                settings.managed_terminal_chosen = true;
            }
            // "Group sessions in herdr". Also reachable as
            // `set_managed_herdr`, which writes through here.
            "managed_herdr" => {
                settings.managed_herdr = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Favorite models merge like `notify`: `{"<id>": true}` stars an
            // id, `false` unstars it, omitted ids stay. One bad entry, or a
            // patch that grows the list past the bound, refuses the whole
            // patch. A removal is never refused for the bound, so a person
            // can always tidy a full list, nor for the id's shape: removing
            // an exact stored string is always safe, and an older or
            // hand-edited file may hold one the star check refuses. Also
            // reachable as
            // `managed_model_favorite_set`, which writes through here.
            "managed_favorite_models" => {
                let entries = value.as_object().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
                let mut candidate = settings.managed_favorite_models.clone();
                for (id, on) in entries {
                    let on = on.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
                    if on && !valid_favorite_model_id(id) {
                        return Err(ERR_SETTINGS_INVALID_VALUE);
                    }
                    if !on {
                        candidate.retain(|kept| kept != id);
                    }
                }
                for (id, on) in entries {
                    if on.as_bool() == Some(true) && !candidate.contains(id) {
                        candidate.push(id.clone());
                    }
                }
                if candidate.len() > MAX_FAVORITE_MODELS
                    && candidate.len() > settings.managed_favorite_models.len()
                {
                    return Err(ERR_SETTINGS_INVALID_VALUE);
                }
                settings.managed_favorite_models = candidate;
            }
            "managed_folder_settings" => {
                crate::managed::folder::apply_patch(settings, value)?;
            }
            "chat_tool_folders" => {
                use crate::daemon::chat::tools::folders;
                // Only an add is checked against the forbidden dirs; a remove
                // works without knowing them.
                let forbidden = if value.get("add").is_some() {
                    folders::forbidden_dirs(state_dir).map_err(|e| e.label())?
                } else {
                    Vec::new()
                };
                folders::apply_patch(&mut settings.chat_tool_folders, value, &forbidden)?;
            }
            "managed_cli_options" => {
                let options = value.as_object().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
                let mut candidate = settings.managed_cli_options.clone();
                for (tool, text) in options {
                    let tool: crate::managed::ToolId =
                        serde_json::from_value(serde_json::json!(tool))
                            .map_err(|_| ERR_SETTINGS_INVALID_VALUE)?;
                    let text = text.as_str().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
                    crate::managed::options::parse(tool, text)
                        .map_err(|_| "managed-cli-options-invalid")?;
                    candidate.insert(tool, text.to_owned());
                }
                settings.managed_cli_options = candidate;
            }
            // A partial object of kind switches; see `apply_notify_object`.
            // Also reachable as `set_notify_kind`.
            "notify" => {
                apply_notify_object(settings, value)?;
            }
            // The one-time offers. Answering a kind through `notify` clears
            // its offer; these clear one without answering it (the macOS
            // permission was denied, say).
            "verdicts_offer_pending" => {
                settings.verdicts_offer_pending =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "idle_offer_pending" => {
                settings.idle_offer_pending = value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "scrub_check" => {
                settings.scrub_check = value
                    .as_str()
                    .and_then(ScrubCheck::parse)
                    .ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Insights feed L (owner decision D3, settled 2026-10-09). On by
            // default; this is how a contributor turns it off.
            "insights_ledger_feed" => {
                settings.insights_ledger_feed =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // Current provider allowances; each reader has its own switch,
            // on by default, and reads only on Refresh.
            "subscription_usage_codex_enabled" => {
                settings.subscription_usage_codex_enabled =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "subscription_usage_claude_on" => {
                settings.subscription_usage_claude_on =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "subscription_usage_gemini_on" => {
                settings.subscription_usage_gemini_on =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            "subscription_usage_claude_enabled" => {
                // Keep false available to clear earlier preferences, but never
                // revive an obsolete opt-in flag; explicit Refresh controls the read.
                if value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)? {
                    return Err(ERR_SETTINGS_INVALID_VALUE);
                }
                settings.subscription_usage_claude_enabled = false;
            }
            // Insights feed T. On by default (product owner, 2026-10-29).
            "insights_counter_pass" => {
                settings.insights_counter_pass =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The weekly summary card's only switch (owner decisions D1
            // and D4, open). On by default; it needs feed T to show anything.
            "insights_recap_card_enabled" => {
                settings.insights_recap_card_enabled =
                    value.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
            }
            // The context tip's threshold: a number in range, or `null` to
            // unset it. There is no default to fall back to.
            "insights_context_threshold" => {
                settings.insights_context_threshold = match value {
                    serde_json::Value::Null => None,
                    _ => Some(parse_ranged_u64(
                        value,
                        SettingRange::new(
                            u64::from(INSIGHTS_CONTEXT_THRESHOLD_MIN),
                            u64::from(INSIGHTS_CONTEXT_THRESHOLD_MAX),
                        ),
                    )? as u32),
                };
            }
            _ => return Err(ERR_SETTINGS_UNKNOWN_FIELD),
        }
        // SET-SETTINGS-KEYS-END
        changed = true;
    }
    // Every declaration written counts, whether or not its folder moved:
    // a command run for the folder already watched has landed too.
    for key in obj.keys() {
        let declaration = match key.as_str() {
            "claude_root" => "claude_source",
            "codex_root" => "codex_source",
            other => match crate::source::declarable_source_names()
                .filter_map(source_settings_key)
                .find(|declared| *declared == other)
            {
                Some(declared) => declared,
                None => continue,
            },
        };
        *settings
            .source_revisions
            .entry(declaration.to_string())
            .or_insert(0) += 1;
    }
    Ok(changed)
}

/// A partial `notify` object: `{kind: bool, ...}`. Every key must be one of
/// [`notify_kind_labels`] (`ERR_SETTINGS_UNKNOWN_NOTIFY_KIND` otherwise) and
/// every value a boolean (`ERR_SETTINGS_INVALID_VALUE`). The whole object is
/// checked before anything is applied. Answering `verdicts_landed` or
/// `idle_sessions`, either way, ends that kind's one-time offer: the person
/// has said.
///
/// Kept outside the `SET-SETTINGS-KEYS` region on purpose: the doc sweep
/// reads every quoted match arm there as a top-level key.
fn apply_notify_object(
    settings: &mut DaemonSettings,
    value: &serde_json::Value,
) -> std::result::Result<(), &'static str> {
    let obj = value.as_object().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
    let mut answers = Vec::with_capacity(obj.len());
    for (kind, on) in obj {
        if settings.notify.get(kind).is_none() {
            return Err(ERR_SETTINGS_UNKNOWN_NOTIFY_KIND);
        }
        answers.push((
            kind.as_str(),
            on.as_bool().ok_or(ERR_SETTINGS_INVALID_VALUE)?,
        ));
    }
    for (kind, on) in answers {
        if let Some(slot) = settings.notify.get_mut(kind) {
            *slot = on;
        }
        match kind {
            "verdicts_landed" => settings.verdicts_offer_pending = false,
            "idle_sessions" => settings.idle_offer_pending = false,
            _ => {}
        }
    }
    Ok(())
}

/// A `u64` field restricted to `range` (inclusive both ends). Every numeric
/// field `apply_settings_object` accepts is validated through this one
/// function, so there is one definition of "a valid range" rather than one
/// embedded in each match arm.
fn parse_ranged_u64(
    value: &serde_json::Value,
    range: SettingRange,
) -> std::result::Result<u64, &'static str> {
    let n = value.as_u64().ok_or(ERR_SETTINGS_INVALID_VALUE)?;
    if range.contains(n) {
        Ok(n)
    } else {
        Err(ERR_SETTINGS_INVALID_VALUE)
    }
}

/// A Claude Code or Codex watch declaration, read where the chooser reads
/// the same folder (`discovery::declared_store`): a tool's home at the
/// store inside it, anything else as declared. The old-portal command
/// declares the terminal's folder, and a terminal opened in the folder a
/// person picked is in the home, not the store.
fn read_at_store(
    source: &str,
    declaration: Option<SourceDeclaration>,
) -> Option<SourceDeclaration> {
    match declaration {
        Some(SourceDeclaration::Watch { path }) => Some(SourceDeclaration::Watch {
            path: crate::source::discovery::declared_store(source, &path),
        }),
        other => other,
    }
}

/// `null` clears the override (falls back to the conventional per-user
/// location); an absolute path sets it; anything else, a relative or empty
/// path included, is refused ([`watches_an_absolute_path`]). Never formats
/// `value` into the error -- see `apply_settings_object`'s doc.
fn parse_optional_root(
    value: &serde_json::Value,
) -> std::result::Result<Option<SourceDeclaration>, &'static str> {
    let declaration = match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(SourceDeclaration::Watch {
            path: PathBuf::from(s),
        }),
        _ => return Err(ERR_SETTINGS_INVALID_VALUE),
    };
    watches_an_absolute_path(declaration)
}

/// A watch declaration names a folder from the root: a relative path would
/// be read against whatever directory a service manager started the daemon
/// in, and an empty one is not a folder. Off and no declaration pass.
/// `has_root`, which is `is_absolute` on Unix; on Windows it also takes a
/// path from the root of the current drive (`\x`, `/x`).
fn watches_an_absolute_path(
    declaration: Option<SourceDeclaration>,
) -> std::result::Result<Option<SourceDeclaration>, &'static str> {
    match declaration.as_ref().and_then(SourceDeclaration::path) {
        Some(path) if !path.has_root() => Err(ERR_SETTINGS_INVALID_VALUE),
        _ => Ok(declaration),
    }
}

/// Refusal for an `ironwire` `Watch` port of zero. Shared by every caller
/// that validates a routing port: `set_settings`'s own `ironwire` field
/// (through [`parse_ironwire_declaration`]) and the Tauri shell's
/// `configure_routing`/`probe_routing`/`probe_routed_tools` commands. Before
/// this existed, only Tauri's command layer carried this check -- a raw
/// `set_settings` caller (another shell, or a future one) had no floor
/// between it and a persisted port of zero.
pub const ERR_ROUTING_PORT_INVALID: &str = "routing-port-invalid";
/// Refusal for a `token_dir` that is not an absolute path. A relative path
/// would be resolved against whatever directory happens to be the reading
/// process' current one, which a contributor typing a path into a settings
/// field has no way to predict or control.
pub const ERR_ROUTING_TOKEN_DIR_MUST_BE_ABSOLUTE: &str = "routing-token-dir-must-be-absolute";

/// A routing port: non-zero. Port 0 is the ask-the-kernel sentinel, never a
/// port a proxy actually listens on.
pub fn validate_routing_port(port: u16) -> std::result::Result<(), &'static str> {
    if port == 0 {
        Err(ERR_ROUTING_PORT_INVALID)
    } else {
        Ok(())
    }
}

/// `token_dir` as a shell collects it: trimmed, with an absent or
/// empty-after-trim value collapsing to "not declared" (falls back to the
/// discovery pointer, then `IRONWIRE_HOME`, then the conventional home --
/// see [`ironwire_token_path`]), and anything else required to be absolute.
pub fn validate_routing_token_dir(
    token_dir: Option<&str>,
) -> std::result::Result<Option<String>, &'static str> {
    let Some(token_dir) = token_dir else {
        return Ok(None);
    };
    let token_dir = token_dir.trim();
    if token_dir.is_empty() {
        return Ok(None);
    }
    if !std::path::Path::new(token_dir).is_absolute() {
        return Err(ERR_ROUTING_TOKEN_DIR_MUST_BE_ABSOLUTE);
    }
    Ok(Some(token_dir.to_owned()))
}

/// `IronWireDeclaration::Watch`'s port must be non-zero, and its `token_dir`
/// -- when present and non-empty -- must be absolute. An empty `token_dir`
/// is normalized to `None`, the same "not declared" state a shell's own
/// collection already collapses it to (see [`validate_routing_token_dir`]).
fn validate_ironwire_declaration(
    declaration: IronWireDeclaration,
) -> std::result::Result<IronWireDeclaration, &'static str> {
    match declaration {
        IronWireDeclaration::Watch { port, token_dir } => {
            validate_routing_port(port)?;
            let token_dir = match token_dir {
                Some(dir) if dir.as_os_str().is_empty() => None,
                Some(dir) if !dir.is_absolute() => {
                    return Err(ERR_ROUTING_TOKEN_DIR_MUST_BE_ABSOLUTE);
                }
                other => other,
            };
            Ok(IronWireDeclaration::Watch { port, token_dir })
        }
        off @ IronWireDeclaration::Off => Ok(off),
    }
}

/// `{"mode":"watch","port":8463}` or null to turn it off. `{"mode":"off"}`
/// is also accepted since it round-trips `IronWireDeclaration::Off`, but null
/// is the documented way to reach the same state over IPC. Never formats
/// `value` into the error -- see `apply_settings_object`'s doc.
fn parse_ironwire_declaration(
    value: &serde_json::Value,
) -> std::result::Result<Option<IronWireDeclaration>, &'static str> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Object(_) => {
            let declaration: IronWireDeclaration =
                serde_json::from_value(value.clone()).map_err(|_| ERR_SETTINGS_INVALID_VALUE)?;
            validate_ironwire_declaration(declaration).map(Some)
        }
        _ => Err(ERR_SETTINGS_INVALID_VALUE),
    }
}

/// `{"mode":"watch","path":"<absolute>"}`, `{"mode":"off"}`, or null to clear the
/// declaration back to never-asked. Never formats `value` into the error --
/// see `apply_settings_object`'s doc; a declaration carries a path.
fn parse_source_declaration(
    value: &serde_json::Value,
) -> std::result::Result<Option<SourceDeclaration>, &'static str> {
    match value {
        serde_json::Value::Null => Ok(None),
        serde_json::Value::Object(_) => serde_json::from_value(value.clone())
            .map_err(|_| ERR_SETTINGS_INVALID_VALUE)
            .and_then(|declaration| watches_an_absolute_path(Some(declaration))),
        _ => Err(ERR_SETTINGS_INVALID_VALUE),
    }
}

/// Whether `path` names one particular folder a trajectory declaration may
/// read. Only the trajectory arm is checked: the five tool declarations are
/// read by adapters with their own layout, whereas a declared trajectory
/// folder's every `.json`/`.jsonl` child is offered. So a relative path
/// (resolved against `/` under launchd), the root, and the home directory
/// itself are refused -- the trajectory adapter deliberately has no scope
/// that means `$HOME`. An empty path is not absolute.
fn names_a_trajectory_folder(path: &std::path::Path) -> bool {
    path.is_absolute() && path.parent().is_some() && path != crate::source::home_dir()
}

/// `{"mode":"interval"}` or `{"mode":"evening","hour":0..=23}`. An `hour`
/// outside that range is refused rather than clamped -- a silently clamped
/// 25 would fire at midnight and the caller would never learn why. Never
/// formats `value` into the error, as `apply_settings_object`'s doc requires,
/// though a schedule carries no secret either way.
fn parse_digest_schedule(
    value: &serde_json::Value,
) -> std::result::Result<DigestSchedule, &'static str> {
    let schedule: DigestSchedule =
        serde_json::from_value(value.clone()).map_err(|_| ERR_SETTINGS_INVALID_VALUE)?;
    if !schedule.is_valid() {
        return Err(ERR_SETTINGS_INVALID_VALUE);
    }
    Ok(schedule)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests_support::temp_store;

    /// A settings file from a build that had a daily upload limit still
    /// loads, and the next save drops the limit's keys: nothing reads them.
    #[test]
    fn a_settings_file_with_the_retired_daily_limits_loads_and_drops_them() {
        let (_dir, store) = temp_store();
        let mut legacy = serde_json::to_value(DaemonSettings::default()).unwrap();
        legacy["max_uploads_per_day"] = 7.into();
        legacy["max_bytes_per_day"] = 1_024.into();
        legacy["max_uploads_per_day_explicit"] = true.into();
        legacy["max_bytes_per_day_explicit"] = serde_json::Value::Null;
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&legacy).unwrap())
            .unwrap();
        let settings = DaemonSettings::load(&store).expect("a legacy settings file loads");
        settings.save(&store).unwrap();
        let stored: serde_json::Value = serde_json::from_slice(
            &std::fs::read(store.daemon_path(DAEMON_SETTINGS_FILE)).unwrap(),
        )
        .unwrap();
        for key in [
            "max_uploads_per_day",
            "max_bytes_per_day",
            "max_uploads_per_day_explicit",
            "max_bytes_per_day_explicit",
        ] {
            assert!(stored.get(key).is_none(), "{key}: {stored}");
        }
    }

    /// A file an older build wrote may hold `near_ai`, the plaintext
    /// credential of the retired client-side NEAR AI second scan. It loads,
    /// and the next save takes the credential off disk.
    #[test]
    fn a_settings_file_with_the_retired_scan_credential_loads_and_drops_it() {
        let (_dir, store) = temp_store();
        let mut legacy = serde_json::to_value(DaemonSettings::default()).unwrap();
        legacy["near_ai"] = serde_json::json!({
            "api_key": "legacy-secret-key",
            "base_url": "https://classifier.example",
            "model": null,
        });
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&legacy).unwrap())
            .unwrap();
        let settings = DaemonSettings::load(&store).expect("a legacy settings file loads");
        settings.save(&store).unwrap();
        let stored = std::fs::read(store.daemon_path(DAEMON_SETTINGS_FILE)).unwrap();
        let stored_json: serde_json::Value = serde_json::from_slice(&stored).unwrap();
        assert!(stored_json.get("near_ai").is_none(), "{stored_json}");
        assert!(
            !String::from_utf8_lossy(&stored).contains("legacy-secret-key"),
            "the retired credential must leave the disk on save"
        );
    }

    /// A shell built while the daily limit existed may still send its two
    /// keys. They are accepted, whatever the value, and change nothing, so
    /// the rest of that shell's save still lands. Alone they apply nothing,
    /// so nothing is saved for them.
    #[test]
    fn the_retired_daily_limit_keys_are_accepted_and_ignored() {
        let mut s = DaemonSettings::default();
        let before = serde_json::to_value(&s).unwrap();
        for params in [
            serde_json::json!({"max_uploads_per_day": 200}),
            serde_json::json!({"max_bytes_per_day": 0}),
            serde_json::json!({"max_bytes_per_day": "lots"}),
            serde_json::json!({"max_uploads_per_day": null, "max_bytes_per_day": null}),
        ] {
            assert_eq!(
                apply_settings_object(&mut s, &params),
                Ok(false),
                "{params}"
            );
        }
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({})),
            Ok(false)
        );
        assert_eq!(serde_json::to_value(&s).unwrap(), before);
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"max_uploads_per_day": 100, "quiescence_secs": 60}),
            ),
            Ok(true)
        );
        assert_eq!(s.quiescence_secs, 60);
        // An unknown key beside a retired one is still refused outright.
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"max_uploads_per_day": 100, "nonsense": 1}),
            ),
            Err(ERR_SETTINGS_UNKNOWN_FIELD)
        );
        for key in ["max_uploads_per_day_explicit", "max_bytes_per_day_explicit"] {
            let mut params = serde_json::Map::new();
            params.insert(key.to_owned(), false.into());
            assert_eq!(
                apply_settings_object(&mut s, &params.into()),
                Err(ERR_SETTINGS_UNKNOWN_FIELD)
            );
        }
    }

    fn credential() -> NearAiInferenceCredential {
        NearAiInferenceCredential {
            key: "sk-super-secret-key".into(),
            key_id: "key-1".into(),
            key_prefix: "sk-sup".into(),
            organization_id: "org-1".into(),
            workspace_id: "ws-1".into(),
            minted_at: Utc::now(),
        }
    }

    fn session() -> NearAiSession {
        NearAiSession {
            refresh_token: "rt_super_secret_refresh_token".into(),
            refresh_token_expires_at: Some(Utc::now()),
            stored_at: Utc::now(),
            user_agent: "test-agent".into(),
        }
    }

    /// Nothing in the store: empty, and nothing is present.
    #[test]
    fn keychain_status_reports_empty_with_nothing_stored() {
        let value = DaemonSettings::default().keychain_status_json();
        assert_eq!(value["state"], "empty");
        assert_eq!(value["inference_present"], false);
        assert_eq!(value["session_present"], false);
        assert_eq!(value["migration"], "none");
        assert!(value.get("key_prefix").is_none());
        assert!(value.get("minted_at").is_none());
        assert!(value.get("session_expires_at").is_none());
    }

    /// An inference credential and a session with a known expiry: present,
    /// with the labels and the one non-secret prefix, but never the key or
    /// the refresh token itself.
    #[test]
    fn keychain_status_reports_present_fields_with_no_secret_material() {
        let credential = credential();
        let session = session();
        let expires_at = session.refresh_token_expires_at.unwrap();
        let settings = DaemonSettings {
            near_ai_inference: Some(credential.clone()),
            near_ai_session: Some(session),
            ..Default::default()
        };
        let value = settings.keychain_status_json();
        assert_eq!(value["state"], "empty"); // no cloud_credentials metadata yet
        assert_eq!(value["inference_present"], true);
        assert_eq!(value["session_present"], true);
        assert_eq!(value["key_prefix"], "sk-sup");
        assert_eq!(value["minted_at"], credential.minted_at.to_rfc3339());
        assert_eq!(value["session_expires_at"], expires_at.to_rfc3339());
        let rendered = value.to_string();
        assert!(!rendered.contains("sk-super-secret-key"));
        assert!(!rendered.contains("rt_super_secret_refresh_token"));
    }

    /// A session with no known expiry omits the field rather than writing
    /// `null` -- the convention this surface uses throughout.
    #[test]
    fn keychain_status_omits_session_expiry_when_unknown() {
        let mut session = session();
        session.refresh_token_expires_at = None;
        let settings = DaemonSettings {
            near_ai_session: Some(session),
            ..Default::default()
        };
        let value = settings.keychain_status_json();
        assert_eq!(value["session_present"], true);
        assert!(value.get("session_expires_at").is_none());
    }

    /// Storage the daemon could not reach reports `unavailable`, not
    /// `empty`, so a contributor sees "can't reach it" rather than "there's
    /// nothing here".
    #[test]
    fn keychain_status_reports_unavailable_when_storage_is_unreachable() {
        let settings = DaemonSettings {
            cloud_storage_unavailable: true,
            near_ai_inference: Some(credential()),
            ..Default::default()
        };
        let value = settings.keychain_status_json();
        assert_eq!(value["state"], "unavailable");
        // The state names the storage failure; presence of secrets this
        // process did load is still reported truthfully.
        assert_eq!(value["inference_present"], true);
    }

    /// Migrated metadata (`cloud_credentials`) is what marks `present` and
    /// `native-v1`, independent of whether this process also holds the
    /// in-memory secret right now.
    #[test]
    fn keychain_status_present_and_migration_follow_cloud_credentials_metadata() {
        let (metadata, _bundle) =
            crate::daemon::stored_cloud_credentials::StoredCloudCredentials::from_secrets(
                crate::daemon::credential_store::CredentialReference::allocate(),
                Some(&credential()),
                None,
            )
            .unwrap();
        // `present`/`native-v1` follow the persisted metadata, not whether
        // this process currently holds the secret in memory -- so leave
        // `near_ai_inference` unset here on purpose.
        let settings = DaemonSettings {
            cloud_credentials: Some(metadata),
            ..Default::default()
        };
        let value = settings.keychain_status_json();
        assert_eq!(value["state"], "present");
        assert_eq!(value["migration"], "native-v1");
        assert_eq!(value["inference_present"], false);
    }

    /// The fallback for a settings document this process could not even
    /// load: unavailable, with nothing present, so a contributor is shown
    /// "can't reach it" instead of an error with no button.
    #[test]
    fn keychain_status_unavailable_fallback_has_nothing_present() {
        let value = keychain_status_unavailable_json();
        assert_eq!(value["state"], "unavailable");
        assert_eq!(value["inference_present"], false);
        assert_eq!(value["session_present"], false);
        assert_eq!(value["migration"], "none");
    }

    /// `DaemonSettings` derives `Debug`, so a derived `Debug` on the
    /// credential would put a live inference key into every `{:?}` of the
    /// whole settings document -- one `tracing::debug!` from a log file.
    #[test]
    fn the_inference_key_is_not_printable_through_the_settings_it_lives_in() {
        let mut settings = DaemonSettings::default();
        assert!(settings.near_ai_inference.is_none(), "off by default");
        settings.near_ai_inference = Some(credential());
        let rendered = format!("{settings:?}");
        assert!(!rendered.contains("sk-super-secret-key"), "{rendered}");
        // The prefix is what the service itself shows in its key list, and is
        // how a contributor tells which of their keys this is.
        assert!(rendered.contains("sk-sup"), "{rendered}");
    }

    /// The credential survives the 0600 settings file, and a file written
    /// before the field existed still loads.
    #[test]
    fn the_credential_round_trips_and_an_older_settings_file_still_loads() {
        let (_dir, store) = temp_store();
        let mut settings = DaemonSettings {
            near_ai_inference: Some(credential()),
            ..Default::default()
        };
        settings.save_for_test(&store).unwrap();
        assert_eq!(
            DaemonSettings::load_with_cloud_credentials(&store)
                .unwrap()
                .near_ai_inference,
            settings.near_ai_inference
        );

        let mut older: serde_json::Value =
            serde_json::from_slice(&std::fs::read(store.dir().join(DAEMON_SETTINGS_FILE)).unwrap())
                .unwrap();
        older.as_object_mut().unwrap().remove("near_ai_inference");
        older.as_object_mut().unwrap().remove("cloud_credentials");
        std::fs::write(
            store.dir().join(DAEMON_SETTINGS_FILE),
            serde_json::to_vec(&older).unwrap(),
        )
        .unwrap();
        assert!(
            DaemonSettings::load(&store)
                .unwrap()
                .near_ai_inference
                .is_none()
        );
    }

    /// The daemon reads the staging directory `import-antigravity` writes to.
    ///
    /// It did not, and the reason given covered only half of what it
    /// excluded: a service manager's working directory means nothing to a
    /// daemon, which says nothing about a fixed path under the
    /// contributor's own 0700 state directory. A contributor who imported
    /// and then opened a desktop app saw nothing at all -- no entry, no
    /// error, no empty state naming Antigravity.
    #[test]
    fn the_daemon_reads_the_trajectory_staging_directory() {
        let (_d, store) = temp_store();
        let s = DaemonSettings::default();

        let names: Vec<&str> = crate::source::all_sources(&s.source_roots(&store))
            .iter()
            .map(|s| s.name())
            .collect();
        assert!(
            names.contains(&crate::source::SOURCE_TRAJECTORY),
            "the daemon must construct a trajectory source; got {names:?}"
        );
    }

    /// What the DAEMON CORE does when the contributor has declared nothing.
    ///
    /// Not a fail-closed path, and deliberately so: `roots_declared` gates
    /// the three application shells, never `daemon run`. So this is the
    /// exposure that remains, and it is worth pinning as a fact rather than
    /// leaving as a property somebody has to re-derive from `Undeclared`:
    /// a daemon started from the CLI (which on Linux is the systemd user
    /// unit `daemon install` writes) with a fresh `daemon-settings.json`
    /// constructs claude and codex adapters over the contributor's real
    /// `~/.claude/projects` and `~/.codex/sessions`.
    ///
    /// Gemini is absent from the same settings and constructs nothing,
    /// which is the contrast that makes the first two a choice rather than
    /// an accident. See `crate::source::Undeclared`.
    ///
    /// Documenting, not aspirational. If the CLI's undeclared fallback is
    /// ever closed, this test is what should be changed, alongside the
    /// `Undeclared::Conventional` rows it mirrors.
    #[test]
    fn an_undeclared_daemon_still_builds_the_conventional_claude_and_codex_adapters() {
        let (_d, store) = temp_store();
        let s = DaemonSettings::default();
        assert!(
            !roots_declared(&s),
            "a fresh settings file must not read as declared"
        );

        let names: Vec<&str> = crate::source::all_sources(&s.source_roots(&store))
            .iter()
            .map(|s| s.name())
            .collect();
        let home = dirs::home_dir().unwrap_or_default();
        assert!(
            names.contains(&crate::source::SOURCE_CLAUDE_CODE),
            "an undeclared claude source still reaches {}; got {names:?}",
            home.join(".claude/projects").display()
        );
        assert!(
            names.contains(&crate::source::SOURCE_CODEX),
            "an undeclared codex source still reaches {}; got {names:?}",
            home.join(".codex/sessions").display()
        );
        assert!(
            !names.contains(&crate::source::SOURCE_GEMINI_CLI),
            "but an undeclared gemini source constructs nothing; got {names:?}"
        );
    }

    /// And ONLY the staging directory. The working-directory half of
    /// `TrajectorySelection::Auto` stays off, which is what the original
    /// exclusion was actually about: a daemon's working directory is
    /// whatever a service manager handed it.
    #[test]
    fn the_daemon_does_not_read_its_own_working_directory() {
        let (_d, store) = temp_store();
        let s = DaemonSettings::default();
        let roots = s.source_roots(&store);

        match roots.trajectory_selection() {
            crate::source::TrajectorySelection::Auto {
                working_dir,
                staging_dir,
            } => {
                assert!(
                    working_dir.is_none(),
                    "the daemon must not scan its own working directory"
                );
                assert_eq!(
                    staging_dir.as_deref(),
                    Some(
                        store
                            .dir()
                            .join(crate::source::TRAJECTORY_STAGING_SUBDIR)
                            .as_path()
                    )
                );
            }
            other => panic!("expected an Auto staging selection, got {other:?}"),
        }
    }

    #[test]
    fn settings_round_trip_through_the_store() {
        let (_d, store) = temp_store();
        let s = DaemonSettings {
            quiescence_secs: 60,
            ..Default::default()
        };
        s.save(&store).unwrap();
        assert_eq!(DaemonSettings::load(&store).unwrap().quiescence_secs, 60);
    }

    // `DaemonSettings::schema_version` has no `#[serde(default)]`, so a bare
    // `{}` does not exercise the field under test -- it fails to parse at
    // all, for an unrelated reason. Every case below starts from a full
    // `DaemonSettings::default()` value and edits just the `ironwire` key,
    // matching the pattern `a_settings_file_written_before_gemini_existed_
    // loads_with_it_absent` already uses for the same reason.

    #[test]
    fn a_contributor_who_never_mentioned_the_proxy_is_not_probed() {
        // The divergence from SourceDeclaration, and the reason for it. For a
        // session root, `None` falls back to the conventional location. There is
        // no conventional location for a local service: connecting to 127.0.0.1
        // unasked is a probe of something the contributor never mentioned, which
        // is the same mistake the source tri-state exists to have fixed.
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("ironwire");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(settings.ironwire.is_none());
        assert!(
            ironwire_ledger_for(settings.ironwire.as_ref()).is_none(),
            "no declaration means no reader is built at all"
        );
    }

    #[test]
    fn a_proxy_declared_off_builds_no_reader() {
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["ironwire"] = serde_json::json!({"mode": "off"});
        let settings: DaemonSettings = serde_json::from_value(v).expect("loads");
        assert!(ironwire_ledger_for(settings.ironwire.as_ref()).is_none());
    }

    /// Also the back-compatibility case: every settings file already on disk
    /// was written before `token_dir` existed, and this JSON has no such
    /// key. It must load with no declared directory rather than fail.
    #[test]
    fn a_watched_proxy_round_trips_its_port() {
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["ironwire"] = serde_json::json!({"mode": "watch", "port": 8463});
        let settings: DaemonSettings = serde_json::from_value(v).expect("loads");
        assert_eq!(
            settings.ironwire,
            Some(IronWireDeclaration::Watch {
                port: 8463,
                token_dir: None
            })
        );
    }

    /// Port 0 used to deserialize fine through `set_settings` -- only
    /// Tauri's `configure_routing` command refused it before the call ever
    /// reached the daemon. A raw caller had no such floor. Port 0 is the
    /// ask-the-kernel sentinel, never a port a proxy actually listens on.
    #[test]
    fn set_settings_refuses_a_routing_port_of_zero() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"ironwire": {"mode": "watch", "port": 0}}),
            ),
            Err(ERR_ROUTING_PORT_INVALID)
        );
        assert!(
            s.ironwire.is_none(),
            "a rejected declaration changes nothing"
        );
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"ironwire": {"mode": "watch", "port": 1}}),
            ),
            Ok(true)
        );
    }

    /// A relative `token_dir` used to persist fine through `set_settings`;
    /// again, only Tauri's command layer refused it. A relative path would
    /// be resolved against whatever directory the daemon happens to be
    /// running from, which a contributor typing a path into a settings
    /// field has no way to predict.
    #[test]
    fn set_settings_refuses_a_relative_routing_token_dir() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({
                    "ironwire": {"mode": "watch", "port": 8463, "token_dir": "relative/dir"},
                }),
            ),
            Err(ERR_ROUTING_TOKEN_DIR_MUST_BE_ABSOLUTE)
        );
        assert!(s.ironwire.is_none());
    }

    /// An empty `token_dir` collapses to "not declared", the same leniency
    /// a shell's own collection already applies, rather than being refused
    /// as a relative path.
    #[test]
    fn set_settings_treats_an_empty_token_dir_as_not_declared() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({
                    "ironwire": {"mode": "watch", "port": 8463, "token_dir": ""},
                }),
            ),
            Ok(true)
        );
        assert_eq!(
            s.ironwire,
            Some(IronWireDeclaration::Watch {
                port: 8463,
                token_dir: None,
            })
        );
    }

    /// [`validate_routing_token_dir`] is the exact function the Tauri shell
    /// calls from `configure_routing`/`probe_routing`/`probe_routed_tools`;
    /// pinned here against the behaviour that file used to implement
    /// locally.
    #[test]
    fn validate_routing_token_dir_is_optional_but_never_relative() {
        assert_eq!(validate_routing_token_dir(None).unwrap(), None);
        assert_eq!(validate_routing_token_dir(Some("  ")).unwrap(), None);
        let absolute = std::env::temp_dir()
            .join("ironwire")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            validate_routing_token_dir(Some(&absolute)).unwrap(),
            Some(absolute)
        );
        assert_eq!(
            validate_routing_token_dir(Some(".ironwire")).unwrap_err(),
            ERR_ROUTING_TOKEN_DIR_MUST_BE_ABSOLUTE
        );
    }

    use super::super::ironwire_pointer::test_support::IronWireAt;

    /// A directory holding a `control.token` with exactly this text.
    fn token_dir_holding(token: &str) -> tempfile::TempDir {
        let d = tempfile::tempdir().expect("tempdir");
        std::fs::write(d.path().join("control.token"), format!("{token}\n")).expect("write token");
        d
    }

    /// The whole point of the task: a GUI-launched app has no shell
    /// environment, so the declared path is the only one of the three a
    /// contributor could have set. It must therefore win.
    ///
    /// Asserts *which* token the ledger was built with. "A ledger was built"
    /// would pass under either precedence and prove nothing.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn a_declared_token_directory_wins_over_the_environment() {
        let declared = token_dir_holding("token-from-settings");
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());

        let declaration = IronWireDeclaration::Watch {
            port: 8463,
            token_dir: Some(declared.path().to_path_buf()),
        };
        let ledger = ironwire_ledger_for(Some(&declaration))
            .expect("a declared directory holding a token builds a reader");

        assert_eq!(
            ledger.token_for_test(),
            "token-from-settings",
            "the declared directory must win over IRONWIRE_HOME"
        );
    }

    /// The CLI case. `IRONWIRE_HOME` stays supported so an install that
    /// already relies on it keeps working.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn the_environment_is_still_honoured_when_no_path_is_declared() {
        let environment = token_dir_holding("token-from-environment");
        // Pins both halves: `IRONWIRE_HOME` here, and "no pointer". A
        // discovery test on another thread must not be able to set either
        // underneath this one -- with the environment loose it would resolve
        // against another test's directory, and with the override loose it
        // would resolve that test's pointer's token instead.
        let _at = IronWireAt::home(environment.path());

        let declaration = IronWireDeclaration::Watch {
            port: 8463,
            token_dir: None,
        };
        let ledger = ironwire_ledger_for(Some(&declaration))
            .expect("IRONWIRE_HOME must still build a reader when nothing is declared");

        assert_eq!(ledger.token_for_test(), "token-from-environment");
    }

    /// Absence and failure stay the same state at this layer -- and a
    /// declared directory that turned out to be wrong must NOT silently fall
    /// through to the environment, or the contributor is enriched from a
    /// proxy they did not name. The difference between "off" and "declared
    /// but unreadable" is reported by the probe in Task 2, not here.
    #[test]
    fn a_declared_directory_with_no_token_yields_no_reader() {
        let declared = tempfile::tempdir().expect("tempdir");
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());

        let declaration = IronWireDeclaration::Watch {
            port: 8463,
            token_dir: Some(declared.path().to_path_buf()),
        };

        assert!(
            ironwire_ledger_for(Some(&declaration)).is_none(),
            "a declared directory with no token yields no reader, and never \
             falls back to the environment"
        );
    }

    // --- the attested-bodies switch ------------------------------------

    /// The separation, stated as a test: declaring the proxy for routing
    /// telemetry carries no bodies. Cost attribution is not consent to send
    /// a prompt, so the switch is a second, independent answer and the
    /// declaration alone never implies it.
    #[test]
    fn a_declared_proxy_alone_carries_no_attested_bodies() {
        let home = token_dir_holding("token");
        let declaration = watch(Some(home.path()));
        assert!(
            attested_bodies_dir_for(Some(&declaration), false).is_none(),
            "a routing declaration must never switch on body capture"
        );
    }

    /// And where the directory comes from: the SAME home the token resolved
    /// in, never a second configured path that could disagree with it.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn the_bodies_directory_is_derived_from_the_declared_proxy_home() {
        let home = token_dir_holding("token");
        let declaration = watch(Some(home.path()));
        assert_eq!(
            attested_bodies_dir_for(Some(&declaration), true),
            Some(home.path().join(IRONWIRE_BODIES_SUBDIR)),
            "the body store sits beside the control token, in the one home \
             the contributor named"
        );
    }

    /// Fail-closed on every absent or refused declaration, switch or no
    /// switch.
    #[test]
    fn no_declaration_carries_no_attested_bodies() {
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());
        assert!(
            attested_bodies_dir_for(None, true).is_none(),
            "an undeclared proxy is not read, and its bodies least of all"
        );
        assert!(
            attested_bodies_dir_for(Some(&IronWireDeclaration::Off), true).is_none(),
            "a proxy the contributor declared off carries nothing"
        );
    }

    /// A settings file written before the switch existed loads with it off.
    /// An upgrade must never start sending prompt bodies on its own.
    #[test]
    fn a_settings_file_written_before_the_switch_existed_loads_with_it_off() {
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("ironwire_attested_bodies");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(
            !settings.ironwire_attested_bodies,
            "an absent switch is off, never on"
        );
    }

    /// Nudge S3, owner decision 14: in-app suggestions are on unless the
    /// person turns them off, including for a settings file written before
    /// the switch existed. `set_settings` takes a boolean and nothing else.
    #[test]
    fn suggestions_default_on_and_take_only_a_boolean() {
        assert!(DaemonSettings::default().suggestions_enabled);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(v["suggestions_enabled"], true);
        v.as_object_mut().unwrap().remove("suggestions_enabled");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(settings.suggestions_enabled, "an absent switch is on");

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"suggestions_enabled": false})),
            Ok(true)
        );
        assert!(!s.suggestions_enabled);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"suggestions_enabled": "on"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.suggestions_enabled, "a refused value changes nothing");
    }

    /// Missions are hidden unless turned on through `set_settings`, including
    /// for a settings file written before the switch existed. The switch
    /// takes a boolean and nothing else.
    #[test]
    fn missions_default_off_and_take_only_a_boolean() {
        assert!(!DaemonSettings::default().missions_enabled);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(v["missions_enabled"], false);
        v.as_object_mut().unwrap().remove("missions_enabled");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(!settings.missions_enabled, "an absent switch is off");

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"missions_enabled": true})),
            Ok(true)
        );
        assert!(s.missions_enabled);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"missions_enabled": "off"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(s.missions_enabled, "a refused value changes nothing");
        let round: DaemonSettings =
            serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert!(
            round.missions_enabled,
            "the switch survives a save and load"
        );
    }

    /// The settlement estimate is on unless the person turns it off,
    /// including for a settings file written before the switch existed, and
    /// `set_settings` takes a boolean and nothing else. The change persists.
    #[test]
    fn settings_round_trip_the_estimate_switch() {
        assert!(DaemonSettings::default().settlement_estimate_enabled);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(v["settlement_estimate_enabled"], true);
        v.as_object_mut()
            .unwrap()
            .remove("settlement_estimate_enabled");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(
            settings.settlement_estimate_enabled,
            "an absent switch is on"
        );

        let (_dir, store) = crate::config::tests_support::temp_store();
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"settlement_estimate_enabled": false})
            ),
            Ok(true)
        );
        assert!(!s.settlement_estimate_enabled);
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"settlement_estimate_enabled": "off"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(
            !s.settlement_estimate_enabled,
            "a refused value changes nothing"
        );
        s.save(&store).unwrap();
        assert!(
            !DaemonSettings::load(&store)
                .unwrap()
                .settlement_estimate_enabled,
            "off persists"
        );
    }

    /// Nudge A2: a new install (no settings file) gets the decision-3 and
    /// decision-7 defaults, the master and mark on, and no one-time offer.
    #[test]
    fn a_new_install_gets_the_new_install_notification_defaults() {
        let (_d, store) = temp_store();
        let s = DaemonSettings::load(&store).expect("no file loads defaults");
        assert_eq!(s.notifications_enabled, DEFAULT_NOTIFICATIONS_ENABLED);
        assert_eq!(s.menu_bar_mark_enabled, DEFAULT_MENU_BAR_MARK_ENABLED);
        assert!(s.notifications_enabled && s.menu_bar_mark_enabled);
        assert!(s.notify.digest);
        assert_eq!(s.notify.idle_sessions, DEFAULT_NOTIFY_IDLE_SESSIONS);
        assert_eq!(s.notify.verdicts_landed, DEFAULT_NOTIFY_VERDICTS_LANDED);
        assert_eq!(s.notify.weekly_recap, DEFAULT_NOTIFY_WEEKLY_RECAP);
        assert_eq!(s.notify.insights_tip, DEFAULT_NOTIFY_INSIGHTS_TIP);
        assert!(!s.verdicts_offer_pending && !s.idle_offer_pending);
        assert_eq!(s, DaemonSettings::default());
        let v = serde_json::to_value(&s).unwrap();
        assert!(
            v.get("verdicts_offer_pending").is_none() && v.get("idle_offer_pending").is_none(),
            "an install with no offer writes no offer keys: {v}"
        );
    }

    /// Nudge A2, constraint 12: an existing settings file written before
    /// the notification kinds existed loads with the two new kinds off and
    /// their one-time offers pending -- and the answer survives a save, so
    /// a restart neither re-derives it differently nor turns a kind on.
    #[test]
    fn an_upgraded_settings_file_gets_the_new_kinds_off_and_both_offers() {
        for written in [
            serde_json::json!({}),
            {
                let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
                let o = v.as_object_mut().unwrap();
                for key in [
                    "notify",
                    "notifications_enabled",
                    "menu_bar_mark_enabled",
                    "verdicts_offer_pending",
                    "idle_offer_pending",
                ] {
                    o.remove(key);
                }
                v
            },
            serde_json::json!({"notify": null}),
        ] {
            let (_d, store) = temp_store();
            let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
            for (k, val) in written.as_object().unwrap() {
                v[k] = val.clone();
            }
            for key in ["notify", "verdicts_offer_pending", "idle_offer_pending"] {
                if written.get(key).is_none() {
                    v.as_object_mut().unwrap().remove(key);
                }
            }
            store
                .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
                .unwrap();
            let loaded = DaemonSettings::load(&store).expect("an older file loads");
            assert!(loaded.notify.digest, "the digest is today's behaviour");
            assert_eq!(loaded.notify.idle_sessions, UPGRADE_NOTIFY_IDLE_SESSIONS);
            assert_eq!(
                loaded.notify.verdicts_landed,
                UPGRADE_NOTIFY_VERDICTS_LANDED
            );
            assert!(!loaded.notify.idle_sessions && !loaded.notify.verdicts_landed);
            assert!(loaded.verdicts_offer_pending && loaded.idle_offer_pending);
            assert!(loaded.notifications_enabled && loaded.menu_bar_mark_enabled);

            loaded.save(&store).unwrap();
            let reloaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(reloaded, loaded, "a save keeps the upgrade answer");
        }
    }

    /// Per kind, not per object: a file whose `notify` already holds one of
    /// the two kinds upgrades only the other, and keeps what was chosen.
    #[test]
    fn an_upgrade_is_decided_per_kind() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["notify"] = serde_json::json!({"digest": false, "verdicts_landed": true});
        v.as_object_mut().unwrap().remove("verdicts_offer_pending");
        v.as_object_mut().unwrap().remove("idle_offer_pending");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert!(!loaded.notify.digest, "a stored choice is kept");
        assert!(loaded.notify.verdicts_landed, "a stored choice is kept");
        assert!(!loaded.verdicts_offer_pending, "nothing to offer");
        assert!(!loaded.notify.idle_sessions);
        assert!(loaded.idle_offer_pending);
    }

    /// Unknown kind keys -- Insights' later kinds, written by a newer build --
    /// survive a load and a save by this one.
    #[test]
    fn unknown_notify_kind_keys_survive_a_round_trip() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["notify"]["future_kind"] = serde_json::json!(true);
        v["notify"]["future_shape"] = serde_json::json!({"cadence": "weekly"});
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        loaded.save(&store).unwrap();
        let body = store
            .read_daemon_file(DAEMON_SETTINGS_FILE)
            .unwrap()
            .unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(saved["notify"]["future_kind"], true);
        assert_eq!(saved["notify"]["future_shape"]["cadence"], "weekly");
        // And through `set_settings`, which edits a clone of the same struct.
        let mut s = loaded.clone();
        apply_settings_object(&mut s, &serde_json::json!({"notify": {"digest": false}})).unwrap();
        assert_eq!(
            serde_json::to_value(&s).unwrap()["notify"]["future_kind"],
            true
        );
    }

    /// The managed-session terminal takes one of this platform's ids and
    /// nothing else; a stored value this build does not know loads as
    /// unrecognized and stays so across a save, never becoming the default.
    #[test]
    fn the_managed_terminal_takes_only_this_platforms_ids() {
        use crate::managed::terminal::{TerminalApp, TerminalSetting};
        let mut s = DaemonSettings::default();
        assert_eq!(s.managed_terminal, TerminalSetting::default());
        assert!(!s.managed_terminal_chosen);
        for bad in [
            serde_json::json!({"managed_terminal_chosen": true}),
            serde_json::json!({"managed_terminal": "Ghostty"}),
        ] {
            assert!(apply_settings_object(&mut s, &bad).is_err(), "{bad}");
            assert!(!s.managed_terminal_chosen, "{bad}");
        }
        for app in TerminalApp::offered().iter().rev() {
            assert_eq!(
                apply_settings_object(&mut s, &serde_json::json!({"managed_terminal": app.id()})),
                Ok(true)
            );
            assert_eq!(s.managed_terminal, TerminalSetting::from(*app));
            assert!(s.managed_terminal_chosen);
        }
        let mut bad = vec![
            serde_json::json!({"managed_terminal": "Ghostty"}),
            serde_json::json!({"managed_terminal": "unrecognized"}),
            serde_json::json!({"managed_terminal": "/Applications/Warp.app"}),
            serde_json::json!({"managed_terminal": "open -a Calculator"}),
            serde_json::json!({"managed_terminal": null}),
            serde_json::json!({"managed_terminal": 1}),
        ];
        // Another platform's app is refused here too.
        bad.extend(
            TerminalApp::ALL
                .into_iter()
                .filter(|app| !TerminalApp::offered().contains(app))
                .map(|app| serde_json::json!({"managed_terminal": app.id()})),
        );
        for bad in bad {
            assert_eq!(
                apply_settings_object(&mut s.clone(), &bad),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{bad}"
            );
        }

        let home = tempfile::tempdir().unwrap();
        let store = crate::config::ConfigStore::open(home.path().to_path_buf()).unwrap();
        let mut stored = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(
            stored["managed_terminal"],
            TerminalSetting::default().app().unwrap().id()
        );
        assert_eq!(stored["managed_terminal_chosen"], false);
        stored["managed_terminal"] = serde_json::json!("hyper");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&stored).unwrap())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.managed_terminal, TerminalSetting::Unrecognized);
        loaded.save(&store).unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().managed_terminal,
            TerminalSetting::Unrecognized
        );
    }

    /// A stored id that would fail the star check (from an older or
    /// hand-edited file) is still removed by `false`: removing an exact
    /// stored string is always safe, and the entry must not hold one of the
    /// 32 places for good (#1754 review). Starring it stays refused.
    #[test]
    fn a_malformed_stored_favorite_can_be_unstarred() {
        let long = "m".repeat(MAX_FAVORITE_MODEL_ID_BYTES + 1);
        for bad in ["a one", "a/\u{0007}", "", long.as_str()] {
            let mut s = DaemonSettings {
                managed_favorite_models: vec!["a/one".into(), bad.into()],
                ..DaemonSettings::default()
            };
            assert_eq!(
                apply_settings_object(
                    &mut s,
                    &serde_json::json!({"managed_favorite_models": { bad: true }})
                ),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{bad:?}"
            );
            assert_eq!(
                apply_settings_object(
                    &mut s,
                    &serde_json::json!({"managed_favorite_models": { bad: false }})
                ),
                Ok(true),
                "{bad:?}"
            );
            assert_eq!(s.managed_favorite_models, ["a/one"], "{bad:?}");
        }
    }

    /// Favorite models merge like `notify`: `true` stars an id, `false`
    /// unstars it, omitted ids stay. Every id is checked, the whole patch is
    /// refused on one bad entry, and the list is bounded. A file written
    /// before the key existed loads with none.
    #[test]
    fn favorite_models_merge_and_refuse_bad_ids() {
        let mut s = DaemonSettings::default();
        assert!(s.managed_favorite_models.is_empty());
        let patch =
            |entries: serde_json::Value| serde_json::json!({ "managed_favorite_models": entries });
        assert_eq!(
            apply_settings_object(
                &mut s,
                &patch(serde_json::json!({"b/two": true, "a/one": true}))
            ),
            Ok(true)
        );
        // Starring again and unstarring an absent id change nothing.
        assert_eq!(
            apply_settings_object(
                &mut s,
                &patch(serde_json::json!({"a/one": true, "c/three": false}))
            ),
            Ok(true)
        );
        let mut starred = s.managed_favorite_models.clone();
        starred.sort();
        assert_eq!(starred, ["a/one", "b/two"]);
        assert_eq!(
            apply_settings_object(&mut s, &patch(serde_json::json!({"b/two": false}))),
            Ok(true)
        );
        assert_eq!(s.managed_favorite_models, ["a/one"]);

        let long = "m".repeat(MAX_FAVORITE_MODEL_ID_BYTES + 1);
        for bad in [
            serde_json::json!(["a/one"]),
            serde_json::json!("a/one"),
            serde_json::json!(null),
            serde_json::json!({"a/one": 1}),
            serde_json::json!({"a/one": null}),
            serde_json::json!({"": true}),
            serde_json::json!({" a/one": true}),
            serde_json::json!({"a one": true}),
            serde_json::json!({"a/one\n": true}),
            serde_json::json!({"a/\u{0007}": true}),
            serde_json::json!({ long.clone(): true }),
            // One bad entry refuses the good one beside it.
            serde_json::json!({"z/ok": true, "": true}),
        ] {
            let mut candidate = s.clone();
            assert_eq!(
                apply_settings_object(&mut candidate, &patch(bad.clone())),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{bad}"
            );
            assert_eq!(candidate.managed_favorite_models, ["a/one"], "{bad}");
        }

        let mut full = DaemonSettings::default();
        let many: serde_json::Map<_, _> = (0..MAX_FAVORITE_MODELS)
            .map(|n| (format!("m/{n}"), serde_json::json!(true)))
            .collect();
        assert_eq!(
            apply_settings_object(&mut full, &patch(serde_json::Value::Object(many))),
            Ok(true)
        );
        assert_eq!(full.managed_favorite_models.len(), MAX_FAVORITE_MODELS);
        assert_eq!(
            apply_settings_object(
                &mut full.clone(),
                &patch(serde_json::json!({"m/extra": true}))
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        // At the bound, one out and one in within the same patch is fine.
        assert_eq!(
            apply_settings_object(
                &mut full,
                &patch(serde_json::json!({"m/0": false, "m/extra": true}))
            ),
            Ok(true)
        );
        assert_eq!(full.managed_favorite_models.len(), MAX_FAVORITE_MODELS);

        // A list already past the bound (only a hand-edited file holds one)
        // can always shrink, never grow.
        let mut over = DaemonSettings {
            managed_favorite_models: (0..MAX_FAVORITE_MODELS + 8)
                .map(|n| format!("m/{n}"))
                .collect(),
            ..DaemonSettings::default()
        };
        assert_eq!(
            apply_settings_object(&mut over, &patch(serde_json::json!({"m/0": false}))),
            Ok(true)
        );
        assert_eq!(over.managed_favorite_models.len(), MAX_FAVORITE_MODELS + 7);
        assert_eq!(
            apply_settings_object(
                &mut over.clone(),
                &patch(serde_json::json!({"m/1": false, "m/new": true, "m/newer": true}))
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        // Swapping one for one keeps it the same length: allowed.
        assert_eq!(
            apply_settings_object(
                &mut over,
                &patch(serde_json::json!({"m/1": false, "m/new": true}))
            ),
            Ok(true)
        );
        assert_eq!(over.managed_favorite_models.len(), MAX_FAVORITE_MODELS + 7);

        let home = tempfile::tempdir().unwrap();
        let store = crate::config::ConfigStore::open(home.path().to_path_buf()).unwrap();
        let mut stored = serde_json::to_value(DaemonSettings::default()).unwrap();
        stored
            .as_object_mut()
            .unwrap()
            .remove("managed_favorite_models");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&stored).unwrap())
            .unwrap();
        assert!(
            DaemonSettings::load(&store)
                .unwrap()
                .managed_favorite_models
                .is_empty()
        );
        s.save(&store).unwrap();
        assert_eq!(
            DaemonSettings::load(&store)
                .unwrap()
                .managed_favorite_models,
            ["a/one"]
        );
    }

    /// Anonymous usage counts: on in a file that never chose, a boolean
    /// only on write.
    #[test]
    fn share_usage_data_defaults_on_and_takes_only_a_boolean() {
        assert!(DaemonSettings::default().share_usage_data);
        let old: DaemonSettings = serde_json::from_value({
            let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
            v.as_object_mut().unwrap().remove("share_usage_data");
            v
        })
        .unwrap();
        assert!(old.share_usage_data, "a file from before the key reads on");
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"share_usage_data": false})),
            Ok(true)
        );
        assert!(!s.share_usage_data);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"share_usage_data": "no"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.share_usage_data, "a refused write changes nothing");
    }

    /// `set_settings` takes the master, the mark, partial `notify` objects
    /// and the two offer markers, booleans only. An unknown kind is refused
    /// on write (it survives reads, not writes), and a refused object changes
    /// nothing. Answering a kind clears its one-time offer.
    #[test]
    fn notification_settings_take_only_booleans_and_known_kinds() {
        let mut s = DaemonSettings {
            verdicts_offer_pending: true,
            idle_offer_pending: true,
            ..DaemonSettings::default()
        };
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"notifications_enabled": false, "menu_bar_mark_enabled": false})
            ),
            Ok(true)
        );
        assert!(!s.notifications_enabled && !s.menu_bar_mark_enabled);

        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"notify": {"verdicts_landed": false, "weekly_recap": true}})
            ),
            Ok(true)
        );
        assert!(!s.notify.verdicts_landed && s.notify.weekly_recap);
        assert!(
            !s.verdicts_offer_pending,
            "answering the kind ends its offer"
        );
        assert!(s.idle_offer_pending, "the other offer stays");

        let before = s.clone();
        for bad in [
            serde_json::json!({"notifications_enabled": "yes"}),
            serde_json::json!({"menu_bar_mark_enabled": 1}),
            serde_json::json!({"notify": true}),
            serde_json::json!({"notify": {"digest": "off"}}),
            serde_json::json!({"notify": {"idle_sessions": true, "digest": null}}),
            serde_json::json!({"idle_offer_pending": "no"}),
        ] {
            assert_eq!(
                apply_settings_object(&mut s.clone(), &bad),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{bad}"
            );
        }
        let mut probe = s.clone();
        assert_eq!(
            apply_settings_object(
                &mut probe,
                &serde_json::json!({"notify": {"future_kind": true}})
            ),
            Err(ERR_SETTINGS_UNKNOWN_NOTIFY_KIND)
        );
        assert_eq!(probe, before, "a refused kind changes nothing");

        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"idle_offer_pending": false})),
            Ok(true)
        );
        assert!(!s.idle_offer_pending, "a declined offer can be cleared");
    }

    /// The arbiter's input is built here, from these settings, rather than
    /// by hand at each caller.
    #[test]
    fn the_notify_snapshot_mirrors_the_settings() {
        let mut s = DaemonSettings::default();
        s.notify.weekly_recap = true;
        s.notify.idle_sessions = false;
        s.notifications_enabled = false;
        let snap = s.notify_snapshot(true);
        assert!(!snap.master && snap.digest && snap.renderer);
        assert!(!snap.idle_sessions && snap.weekly_recap);
        assert_eq!(snap.verdicts_landed, s.notify.verdicts_landed);
        assert_eq!(snap.insights_tip, s.notify.insights_tip);
        assert!(!s.notify_snapshot(false).renderer);
    }

    /// Every kind label `set_notify_kind` accepts: the digest plus each
    /// arbiter kind, spelled as the arbiter spells it.
    #[test]
    fn notify_kind_labels_are_the_digest_plus_every_arbiter_kind() {
        let mut expected = vec!["digest"];
        expected.extend(super::super::attention::Kind::ALL.iter().map(|k| k.label()));
        assert_eq!(notify_kind_labels(), expected);
        for label in notify_kind_labels() {
            assert!(NotifyKinds::default().get(label).is_some(), "{label}");
        }
        assert!(NotifyKinds::default().get("future_kind").is_none());
    }

    /// The offer marker is written by *either* answer, and a settings file
    /// written before it existed loads unanswered.
    ///
    /// That default is the whole mechanism behind "the offer appears on the
    /// first start after an upgrade as well as on a fresh install": an
    /// installed 0.9.0 has a settings file with no such key, so the first
    /// build that knows the key reads it as false and asks.
    #[test]
    fn the_offer_marker_defaults_to_unanswered_and_takes_either_answer() {
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("private_inference_offer_seen");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(
            !settings.private_inference_offer_seen,
            "an absent marker means nobody has been asked yet"
        );

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"private_inference_offer_seen": true})
            ),
            Ok(true)
        );
        assert!(s.private_inference_offer_seen);
        assert!(
            !s.private_inference,
            "recording that the offer was answered must never start anything"
        );
    }

    /// The Insights ledger feed (owner decision D3, settled 2026-10-09)
    /// starts on, a settings file without the key (one written by any build
    /// before this one) loads it on, an explicit `false` stays off, and it
    /// takes a boolean only.
    #[test]
    fn the_insights_ledger_feed_starts_on_and_takes_a_boolean() {
        assert!(DaemonSettings::default().insights_ledger_feed);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("insights_ledger_feed");
        let settings: DaemonSettings = serde_json::from_value(v.clone()).expect("settings load");
        assert!(settings.insights_ledger_feed, "absent reads as the default");
        v.as_object_mut()
            .unwrap()
            .insert("insights_ledger_feed".into(), serde_json::json!(false));
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(!settings.insights_ledger_feed, "a saved off stays off");

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"insights_ledger_feed": false})),
            Ok(true)
        );
        assert!(!s.insights_ledger_feed);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"insights_ledger_feed": "on"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.insights_ledger_feed);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"insights_ledger_feed": true})),
            Ok(true)
        );
        assert!(s.insights_ledger_feed);
    }

    /// The Insights counter pass (feed T) starts on (product owner,
    /// 2026-10-29, settling owner decision D4), a file that never had the
    /// field loads it on, and it takes a boolean only.
    #[test]
    fn the_insights_counter_pass_starts_on_and_takes_a_boolean() {
        assert!(DaemonSettings::default().insights_counter_pass);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(
            v.get("insights_counter_pass"),
            Some(&serde_json::json!(true))
        );
        v.as_object_mut().unwrap().remove("insights_counter_pass");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(settings.insights_counter_pass);

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"insights_counter_pass": false})),
            Ok(true)
        );
        assert!(!s.insights_counter_pass);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"insights_counter_pass": 1})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.insights_counter_pass);
    }

    /// A fresh install starts counting, with the one-time marker already
    /// set, so nothing is migrated later.
    #[test]
    fn a_fresh_default_counts_with_the_marker_set() {
        let s = DaemonSettings::default();
        assert!(s.insights_counter_pass);
        assert!(s.insights_counter_pass_defaulted_on);
        let (_d, store) = temp_store();
        let loaded = DaemonSettings::load(&store).expect("no file loads the defaults");
        assert!(loaded.insights_counter_pass);
        assert!(loaded.insights_counter_pass_defaulted_on);
    }

    /// A file saved before the 2026-10-29 default change, with counting
    /// off and no marker, loads on, once, with the marker set.
    #[test]
    fn an_older_file_with_counting_off_loads_on_once() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("insights_counter_pass_defaulted_on");
        v["insights_counter_pass"] = serde_json::json!(false);
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();

        let loaded = DaemonSettings::load(&store).expect("an older file loads");
        assert!(loaded.insights_counter_pass);
        assert!(loaded.insights_counter_pass_defaulted_on);
    }

    /// Once the marker is set, a saved `false` (unenroll turns counting off)
    /// stays off across loads.
    #[test]
    fn a_saved_off_after_the_marker_stays_off() {
        let (_d, store) = temp_store();
        let s = DaemonSettings {
            insights_counter_pass: false,
            ..DaemonSettings::default()
        };
        s.save(&store).unwrap();
        let loaded = DaemonSettings::load(&store).expect("a saved file loads");
        assert!(!loaded.insights_counter_pass);
        assert!(loaded.insights_counter_pass_defaulted_on);
        let again = DaemonSettings::load(&store).expect("a saved file loads");
        assert!(!again.insights_counter_pass);
    }

    /// Codex usage reading starts on (owner, 2026-10-27), like Claude: it
    /// reads credentials only on Refresh. A file that never had the field
    /// loads it on, a saved `false` stays off, and turning it off sticks.
    #[test]
    fn codex_subscription_usage_starts_on_and_a_saved_off_stays_off() {
        assert!(DaemonSettings::default().subscription_usage_codex_enabled);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("subscription_usage_codex_enabled");
        let settings: DaemonSettings = serde_json::from_value(v.clone()).expect("settings load");
        assert!(settings.subscription_usage_codex_enabled);
        v.as_object_mut().unwrap().insert(
            "subscription_usage_codex_enabled".into(),
            serde_json::json!(false),
        );
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(!settings.subscription_usage_codex_enabled);
    }

    /// Claude has its own switch, on by default, and an older file loads it on.
    #[test]
    fn claude_subscription_usage_has_a_switch_that_starts_on() {
        assert!(DaemonSettings::default().subscription_usage_claude_on);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("subscription_usage_claude_on");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(settings.subscription_usage_claude_on);
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"subscription_usage_claude_on": false})
            ),
            Ok(true)
        );
        assert!(!s.subscription_usage_claude_on);
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"subscription_usage_claude_on": "on"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
    }

    /// Gemini has its own switch, on by default, and an older file loads it on.
    #[test]
    fn gemini_subscription_usage_has_a_switch_that_starts_on() {
        assert!(DaemonSettings::default().subscription_usage_gemini_on);
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut()
            .unwrap()
            .remove("subscription_usage_gemini_on");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert!(settings.subscription_usage_gemini_on);
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"subscription_usage_gemini_on": false})
            ),
            Ok(true)
        );
        assert!(!s.subscription_usage_gemini_on);
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"subscription_usage_gemini_on": "on"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
    }

    /// The weekly summary card starts as its constant says (owner decisions
    /// D1 and D4, open), an older settings file loads it the same way, and it
    /// takes a boolean only.
    #[test]
    fn the_insights_recap_card_follows_its_default_and_takes_a_boolean() {
        use crate::insights::analytics_constants::RECAP_CARD_DEFAULT_ON;
        assert_eq!(
            DaemonSettings::default().insights_recap_card_enabled,
            RECAP_CARD_DEFAULT_ON
        );
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(
            v.get("insights_recap_card_enabled"),
            Some(&serde_json::json!(RECAP_CARD_DEFAULT_ON))
        );
        v.as_object_mut()
            .unwrap()
            .remove("insights_recap_card_enabled");
        let settings: DaemonSettings = serde_json::from_value(v).expect("settings load");
        assert_eq!(settings.insights_recap_card_enabled, RECAP_CARD_DEFAULT_ON);

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"insights_recap_card_enabled": false})
            ),
            Ok(true)
        );
        assert!(!s.insights_recap_card_enabled);
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"insights_recap_card_enabled": "on"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.insights_recap_card_enabled);
        // "Hide" is undone by the Settings switch.
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"insights_recap_card_enabled": true})
            ),
            Ok(true)
        );
        assert!(s.insights_recap_card_enabled);
    }

    /// The context threshold has no default; it is a number in range or
    /// `null`, and `get_settings` reports it either way.
    #[test]
    fn the_insights_context_threshold_has_no_default() {
        let defaults = DaemonSettings::default();
        assert_eq!(defaults.insights_context_threshold, None);
        let v = serde_json::to_value(&defaults).unwrap();
        assert_eq!(
            v.get("insights_context_threshold"),
            Some(&serde_json::Value::Null),
            "unset is reported as null, not left out"
        );
        let mut older = v.clone();
        older
            .as_object_mut()
            .unwrap()
            .remove("insights_context_threshold");
        let settings: DaemonSettings = serde_json::from_value(older).expect("settings load");
        assert_eq!(settings.insights_context_threshold, None);

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"insights_context_threshold": 200_000})
            ),
            Ok(true)
        );
        assert_eq!(s.insights_context_threshold, Some(200_000));
        for bad in [
            serde_json::json!(0),
            serde_json::json!(INSIGHTS_CONTEXT_THRESHOLD_MIN - 1),
            serde_json::json!(u64::from(INSIGHTS_CONTEXT_THRESHOLD_MAX) + 1),
            serde_json::json!("200000"),
            serde_json::json!(-5),
        ] {
            assert_eq!(
                apply_settings_object(
                    &mut s,
                    &serde_json::json!({"insights_context_threshold": bad})
                ),
                Err(ERR_SETTINGS_INVALID_VALUE)
            );
            assert_eq!(s.insights_context_threshold, Some(200_000));
        }
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"insights_context_threshold": null})
            ),
            Ok(true)
        );
        assert_eq!(s.insights_context_threshold, None);
    }

    /// The marker is a boolean and nothing else, refused by the same label
    /// every other mistyped value gets.
    #[test]
    fn the_offer_marker_refuses_a_non_boolean() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"private_inference_offer_seen": "yes"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!s.private_inference_offer_seen);
    }

    /// The Scrub check starts Automatic and is written as the string, and
    /// only the two wire values are accepted; `null` is not a mode. (Files
    /// that never chose are
    /// `a_settings_file_that_never_chose_a_scrub_check_loads_as_automatic`.)
    #[test]
    fn the_scrub_check_starts_automatic_and_takes_only_its_two_values() {
        let v = serde_json::to_value(DaemonSettings::default()).unwrap();
        assert_eq!(v["scrub_check"], "automatic");
        assert_eq!(DaemonSettings::default().scrub_check, ScrubCheck::Automatic);

        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"scrub_check": "manual"})),
            Ok(true)
        );
        assert_eq!(s.scrub_check, ScrubCheck::Manual);
        for bad in [
            serde_json::json!("Manual"),
            serde_json::json!("auto"),
            serde_json::json!(true),
            serde_json::json!(null),
        ] {
            assert_eq!(
                apply_settings_object(&mut s, &serde_json::json!({ "scrub_check": bad })),
                Err(ERR_SETTINGS_INVALID_VALUE)
            );
            assert_eq!(
                s.scrub_check,
                ScrubCheck::Manual,
                "a refusal changes nothing"
            );
        }
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"scrub_check": "automatic"})),
            Ok(true)
        );
        assert_eq!(s.scrub_check, ScrubCheck::Automatic);
    }

    /// Zaki's decision on #1139: an install upgraded from before the
    /// default changed gets the protection. A settings file without the key,
    /// or with the `null` the previous build wrote for "never chosen", loads
    /// as Automatic.
    #[test]
    fn a_settings_file_that_never_chose_a_scrub_check_loads_as_automatic() {
        for unset in [None, Some(serde_json::Value::Null)] {
            let (_d, store) = temp_store();
            let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
            let object = v.as_object_mut().unwrap();
            object.remove("scrub_check");
            if let Some(null) = unset.clone() {
                object.insert("scrub_check".to_string(), null);
            }
            store
                .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
                .unwrap();
            let loaded = DaemonSettings::load(&store).expect("an older file still loads");
            assert_eq!(
                serde_json::to_value(&loaded).unwrap()["scrub_check"],
                "automatic",
                "unset ({unset:?}) resolves to Automatic"
            );
            assert_eq!(
                serde_json::to_value(&loaded).unwrap()["scrub_check_defaulted_on_upgrade"],
                true
            );
            loaded.save(&store).unwrap();
            let reloaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(
                serde_json::to_value(&reloaded).unwrap()["scrub_check_defaulted_on_upgrade"],
                true
            );
        }
    }

    #[test]
    fn invalid_stored_scrub_checks_fail_closed() {
        for invalid in ["off", "Automatic"] {
            let (_d, store) = temp_store();
            let mut value = serde_json::to_value(DaemonSettings::default()).unwrap();
            value["scrub_check"] = serde_json::json!(invalid);
            store
                .write_daemon_file(DAEMON_SETTINGS_FILE, value.to_string().as_bytes())
                .unwrap();
            assert!(DaemonSettings::load(&store).is_err());
        }
    }

    #[test]
    fn an_old_armed_policy_without_settings_preserves_upgrade_provenance() {
        use crate::daemon::policy::{ProjectMode, ProjectPolicy};
        let (_d, store) = temp_store();
        assert!(
            !DaemonSettings::load(&store)
                .unwrap()
                .scrub_check_defaulted_on_upgrade
        );
        let mut policy = ProjectPolicy::new();
        policy
            .set_mode(
                "/tmp/legacy-armed",
                ProjectMode::AutoUpload,
                chrono::Utc::now(),
            )
            .unwrap();
        policy.scrub_check_upgrade_recorded = false;
        policy.save(&store).unwrap();
        let settings = DaemonSettings::load(&store).unwrap();
        assert!(settings.scrub_check_defaulted_on_upgrade);
        settings.save(&store).unwrap();
        assert!(
            DaemonSettings::load(&store)
                .unwrap()
                .scrub_check_defaulted_on_upgrade
        );
    }

    /// Constraint 12 for an install old enough to have armed (or answered)
    /// folders without ever writing settings: the new kinds load off with
    /// their offers pending, as a file without them does, whatever mode the
    /// folders are in.
    #[test]
    fn an_old_policy_without_settings_gets_the_notify_upgrade() {
        use crate::daemon::policy::{ProjectMode, ProjectPolicy};
        for mode in [
            ProjectMode::AutoUpload,
            ProjectMode::NotifyOnly,
            ProjectMode::Ignore,
        ] {
            let (_d, store) = temp_store();
            let mut policy = ProjectPolicy::new();
            policy
                .set_mode("/tmp/legacy", mode, chrono::Utc::now())
                .unwrap();
            policy.scrub_check_upgrade_recorded = false;
            policy.save(&store).unwrap();
            let loaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(loaded.notify, NotifyKinds::upgraded(), "{mode:?}");
            assert!(
                loaded.verdicts_offer_pending && loaded.idle_offer_pending,
                "{mode:?}"
            );
            loaded.save(&store).unwrap();
            let reloaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(reloaded.notify, NotifyKinds::upgraded(), "{mode:?}");
            assert!(
                reloaded.verdicts_offer_pending && reloaded.idle_offer_pending,
                "{mode:?}"
            );
        }
    }

    /// A policy file as a build from before the notification kinds wrote
    /// it: the same JSON, without the key that says this build created it.
    fn save_as_an_older_build(
        policy: &crate::daemon::policy::ProjectPolicy,
        store: &crate::config::ConfigStore,
    ) {
        let mut value = serde_json::to_value(policy).unwrap();
        value.as_object_mut().unwrap().remove("notify_kinds_known");
        store
            .write_daemon_file(
                crate::config::DAEMON_PROJECTS_FILE,
                value.to_string().as_bytes(),
            )
            .unwrap();
    }

    /// Kristi's #1300 review, finding 2: an install that ran a build after
    /// #1162 without ever writing settings has its policy marked migrated
    /// (`scrub_check_upgrade_recorded` set) by that build's startup. It is
    /// still an existing install, whatever its folders' modes, and gets the
    /// upgrade and both offers rather than the new kinds switched on.
    #[test]
    fn a_migrated_policy_from_an_older_build_without_settings_gets_the_notify_upgrade() {
        use crate::daemon::policy::{ProjectMode, ProjectPolicy};
        for mode in [ProjectMode::NotifyOnly, ProjectMode::Ignore] {
            let (_d, store) = temp_store();
            let mut policy = ProjectPolicy::new();
            policy
                .set_mode("/tmp/legacy-ask", mode, chrono::Utc::now())
                .unwrap();
            assert!(policy.scrub_check_upgrade_recorded);
            save_as_an_older_build(&policy, &store);
            let loaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(loaded.notify, NotifyKinds::upgraded(), "{mode:?}");
            assert!(
                loaded.verdicts_offer_pending && loaded.idle_offer_pending,
                "{mode:?}"
            );
            assert!(!loaded.scrub_check_defaulted_on_upgrade, "{mode:?}");
        }
    }

    /// An older build's policy file with no folder in it still says the
    /// install predates the kinds.
    #[test]
    fn an_older_builds_policy_without_folders_gets_the_notify_upgrade() {
        use crate::daemon::policy::ProjectPolicy;
        let (_d, store) = temp_store();
        save_as_an_older_build(&ProjectPolicy::new(), &store);
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.notify, NotifyKinds::upgraded());
        assert!(loaded.verdicts_offer_pending && loaded.idle_offer_pending);
    }

    /// A daemon state file as a build from before the notification kinds
    /// wrote it: the same JSON, without the key that says this build
    /// created it.
    fn save_state_as_an_older_build(store: &crate::config::ConfigStore) {
        let mut value = serde_json::to_value(crate::daemon::state::DaemonState::new()).unwrap();
        value.as_object_mut().unwrap().remove("notify_kinds_known");
        store
            .write_daemon_file(
                crate::config::DAEMON_STATE_FILE,
                value.to_string().as_bytes(),
            )
            .unwrap();
    }

    /// Kristi's #1300 review, finding 2 ("policy/queue evidence"): an older
    /// install that only ever watched -- no folder answered, nothing
    /// contributed -- has no policy file, so the policy marker cannot speak
    /// for it. Unlisted folders resolve to Ask, so its queue still holds
    /// idle candidates. The state file its daemon wrote while watching is
    /// the evidence: it gets the upgrade and both offers.
    #[test]
    fn a_watch_only_install_from_an_older_build_gets_the_notify_upgrade() {
        let (_d, store) = temp_store();
        save_state_as_an_older_build(&store);
        assert!(
            store
                .read_daemon_file(crate::config::DAEMON_PROJECTS_FILE)
                .unwrap()
                .is_none()
        );
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.notify, NotifyKinds::upgraded());
        assert!(loaded.verdicts_offer_pending && loaded.idle_offer_pending);
        assert!(!loaded.scrub_check_defaulted_on_upgrade);
    }

    /// A state file this build cannot read says nothing about its writer,
    /// so it is read as an older build's: offers, never kinds switched on
    /// unasked.
    #[test]
    fn an_unreadable_state_file_without_settings_gets_the_notify_upgrade() {
        let (_d, store) = temp_store();
        store
            .write_daemon_file(crate::config::DAEMON_STATE_FILE, b"{not json")
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.notify, NotifyKinds::upgraded());
        assert!(loaded.verdicts_offer_pending && loaded.idle_offer_pending);
    }

    /// The state file a new install's own daemon writes is not evidence of
    /// an older install.
    #[test]
    fn a_new_installs_own_state_file_keeps_the_notify_defaults() {
        let (_d, store) = temp_store();
        crate::daemon::state::DaemonState::new()
            .save(&store)
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.notify, NotifyKinds::default());
        assert!(!loaded.verdicts_offer_pending && !loaded.idle_offer_pending);
    }

    /// A new install -- no settings file, and no policy or only one this
    /// build's own first run wrote -- keeps the new-install defaults.
    #[test]
    fn a_new_install_without_settings_keeps_the_notify_defaults() {
        use crate::daemon::policy::{ProjectMode, ProjectPolicy};
        let (_d, store) = temp_store();
        let fresh = DaemonSettings::load(&store).unwrap();
        assert_eq!(fresh.notify, NotifyKinds::default());
        assert!(!fresh.verdicts_offer_pending && !fresh.idle_offer_pending);
        let mut policy = ProjectPolicy::new();
        policy
            .set_mode(
                "/tmp/new-armed",
                ProjectMode::AutoUpload,
                chrono::Utc::now(),
            )
            .unwrap();
        policy.save(&store).unwrap();
        let armed = DaemonSettings::load(&store).unwrap();
        assert_eq!(armed.notify, NotifyKinds::default());
        assert!(!armed.verdicts_offer_pending && !armed.idle_offer_pending);
    }

    #[test]
    fn a_new_armed_policy_without_settings_is_not_an_upgrade() {
        use crate::daemon::policy::{ProjectMode, ProjectPolicy};
        let (_d, store) = temp_store();
        let mut policy = ProjectPolicy::new();
        policy
            .set_mode(
                "/tmp/new-armed",
                ProjectMode::AutoUpload,
                chrono::Utc::now(),
            )
            .unwrap();
        policy.save(&store).unwrap();
        assert!(
            !DaemonSettings::load(&store)
                .unwrap()
                .scrub_check_defaulted_on_upgrade
        );
    }

    /// An explicit Manual choice is kept across a load and the daemon's own
    /// save: only an unset value becomes Automatic.
    #[test]
    fn an_explicit_manual_scrub_check_survives_a_load() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["scrub_check"] = serde_json::json!("manual");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(
            serde_json::to_value(&loaded).unwrap()["scrub_check"],
            "manual"
        );
        assert!(!loaded.scrub_check_defaulted_on_upgrade);
        loaded.save(&store).unwrap();
        let reloaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(
            serde_json::to_value(&reloaded).unwrap()["scrub_check"],
            "manual"
        );
    }

    // --- the discovery pointer -----------------------------------------

    use super::super::ironwire_pointer::IronWirePointer;

    /// A pointer naming a `control.token` holding exactly this text.
    /// Returns the directory, which must outlive the assertions.
    fn pointer_holding(token: &str) -> (tempfile::TempDir, IronWirePointer) {
        let d = tempfile::tempdir().expect("tempdir");
        let path = d.path().join("control.token");
        std::fs::write(&path, format!("{token}\n")).expect("write token");
        let pointer = IronWirePointer {
            port: 8463,
            token_path: Some(path),
        };
        (d, pointer)
    }

    fn watch(token_dir: Option<&std::path::Path>) -> IronWireDeclaration {
        IronWireDeclaration::Watch {
            port: 8463,
            token_dir: token_dir.map(std::path::Path::to_path_buf),
        }
    }

    /// A declaration is an explicit human instruction and outranks a file
    /// the machine wrote about itself.
    ///
    /// Asserts *which* token is resolved. "A path came back" would pass
    /// under either precedence and prove nothing.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn a_declared_directory_wins_over_the_pointer() {
        let declared = token_dir_holding("token-from-settings");
        let (_d, pointer) = pointer_holding("token-from-pointer");

        let path = ironwire_token_path_with(Some(declared.path()), Some(&pointer))
            .expect("a declared directory always resolves");

        assert_eq!(path, declared.path().join(IRONWIRE_TOKEN_FILE));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            "token-from-settings",
        );
    }

    /// A staging build reads no IronWire outside its own home (staging
    /// design 4.2, S10). A folder declared in settings is the one path the
    /// pointer and home rules do not cover, so a declaration naming
    /// production's folder, or production's port, must read nothing: not
    /// its token, not its ledger, not its bodies. A folder inside the
    /// staging home, on the staging port, still reads.
    #[cfg(feature = "near-ai-staging")]
    #[test]
    fn a_staging_build_refuses_a_declared_production_ironwire_folder() {
        let staging_home = token_dir_holding("token-from-staging");
        let production = token_dir_holding("token-from-production");
        let _at = IronWireAt::home(staging_home.path());
        let staging_port = crate::channel::IRONWIRE_CONTROL_PORT.expect("staging binds a port");

        assert_eq!(
            ironwire_token_path_with(Some(production.path()), None),
            None
        );
        let declared_production = IronWireDeclaration::Watch {
            port: staging_port,
            token_dir: Some(production.path().to_path_buf()),
        };
        assert!(ironwire_ledger_for(Some(&declared_production)).is_none());
        assert!(attested_bodies_dir_for(Some(&declared_production), true).is_none());

        // A path that only walks out of the home through `..` is outside it.
        let escape = staging_home
            .path()
            .join("..")
            .join(production.path().file_name().expect("a name"));
        assert_eq!(ironwire_token_path_with(Some(&escape), None), None);

        // Production's port is refused even with the staging folder.
        let production_port = IronWireDeclaration::Watch {
            port: 8463,
            token_dir: Some(staging_home.path().to_path_buf()),
        };
        assert_eq!(production_port.port(), None);
        assert!(ironwire_ledger_for(Some(&production_port)).is_none());

        // The staging home itself, on the staging port, still reads.
        let own = IronWireDeclaration::Watch {
            port: staging_port,
            token_dir: Some(staging_home.path().to_path_buf()),
        };
        assert_eq!(own.port(), Some(staging_port));
        let path = ironwire_token_path_with(own.token_dir(), None).expect("its own home resolves");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            "token-from-staging",
        );
        assert!(ironwire_ledger_for(Some(&own)).is_some());
    }

    /// Production keeps reading any declared folder on any declared port.
    #[cfg(not(feature = "near-ai-staging"))]
    #[test]
    fn a_production_build_reads_any_declared_ironwire_folder_and_port() {
        let home = token_dir_holding("token-from-home");
        let declared = token_dir_holding("token-from-settings");
        let _at = IronWireAt::home(home.path());
        assert_eq!(
            ironwire_token_path_with(Some(declared.path()), None),
            Some(declared.path().join(IRONWIRE_TOKEN_FILE)),
        );
        let elsewhere = IronWireDeclaration::Watch {
            port: 9000,
            token_dir: Some(declared.path().to_path_buf()),
        };
        assert_eq!(elsewhere.port(), Some(9000));
    }

    /// The running daemon's own statement of fact beats an environment
    /// variable no GUI application ever sees.
    #[test]
    fn the_pointer_wins_over_the_environment() {
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());
        let (_d, pointer) = pointer_holding("token-from-pointer");

        let path =
            ironwire_token_path_with(None, Some(&pointer)).expect("the pointer resolves a path");

        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim(),
            "token-from-pointer",
            "the pointer must outrank IRONWIRE_HOME",
        );
    }

    /// The pointer names a file. Joining `control.token` onto it would read
    /// `.../control.token/control.token` and find nothing, on every machine
    /// where IronWire put its token anywhere but the conventional name.
    #[test]
    fn the_pointer_path_is_used_as_a_file_not_joined_as_a_directory() {
        let d = tempfile::tempdir().expect("tempdir");
        let path = d.path().join("ironwire.tok");
        std::fs::write(&path, "tok\n").expect("write token");
        let pointer = IronWirePointer {
            port: 8463,
            token_path: Some(path.clone()),
        };

        assert_eq!(ironwire_token_path_with(None, Some(&pointer)), Some(path));
    }

    /// The rule that keeps discovery from ever making a machine worse: a
    /// pointer left behind by a crashed daemon, naming a token that is no
    /// longer there, must leave that machine exactly where it was.
    #[test]
    fn a_stale_pointer_falls_through_and_is_no_worse_than_no_pointer() {
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());

        let gone = tempfile::tempdir().expect("tempdir");
        let missing = gone.path().join("control.token");
        let stale = IronWirePointer {
            port: 8463,
            token_path: Some(missing),
        };

        let with_stale = ironwire_token_path_with(None, Some(&stale));
        let without = ironwire_token_path_with(None, None);

        assert_eq!(
            with_stale, without,
            "a stale pointer must resolve exactly what no pointer resolves",
        );
        assert_eq!(
            std::fs::read_to_string(with_stale.unwrap()).unwrap().trim(),
            "token-from-environment",
        );
    }

    /// A pointer that named no token path at all is not a reason to stop
    /// resolving one.
    #[test]
    fn a_pointer_with_no_token_path_still_falls_through() {
        let environment = token_dir_holding("token-from-environment");
        let _at = IronWireAt::home(environment.path());
        let pointer = IronWirePointer {
            port: 8463,
            token_path: None,
        };

        assert_eq!(
            ironwire_token_path_with(None, Some(&pointer)),
            ironwire_token_path_with(None, None),
        );
    }

    /// End to end through the real entry point, which reads the pointer off
    /// disk. Asserts the token the ledger was actually built with.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn a_discovered_token_builds_a_reader_for_a_declaration_that_named_no_directory() {
        let d = tempfile::tempdir().expect("tempdir");
        let token = d.path().join("control.token");
        std::fs::write(&token, "token-from-pointer\n").expect("write token");
        let endpoint = d.path().join("endpoint.json");
        std::fs::write(
            &endpoint,
            serde_json::to_string(&serde_json::json!({
                "control_url": "http://127.0.0.1:8463",
                "token_path": token,
            }))
            .expect("pointer serialises"),
        )
        .expect("write pointer");
        let _at = IronWireAt::pointer(&endpoint);

        let ledger = ironwire_ledger_for(Some(&watch(None)))
            .expect("a discovered token must build a reader");
        assert_eq!(ledger.token_for_test(), "token-from-pointer");
    }

    /// The judgement recorded on `ironwire_ledger_for`: the pointer's port
    /// is advisory and never overrides a declared one. A pointer left by a
    /// crashed daemon naming a live-but-unrelated port would otherwise send
    /// every read somewhere the contributor never named, with settings and
    /// the probe both still agreeing on the declared port.
    #[cfg(not(feature = "near-ai-staging"))] // declares an IronWire a staging build refuses (S10)
    #[test]
    fn a_pointer_port_never_overrides_a_declared_port() {
        let d = tempfile::tempdir().expect("tempdir");
        let token = d.path().join("control.token");
        std::fs::write(&token, "tok\n").expect("write token");
        let endpoint = d.path().join("endpoint.json");
        std::fs::write(
            &endpoint,
            serde_json::to_string(&serde_json::json!({
                "control_url": "http://127.0.0.1:9999",
                "token_path": token,
            }))
            .expect("pointer serialises"),
        )
        .expect("write pointer");
        let _at = IronWireAt::pointer(&endpoint);

        let declaration = IronWireDeclaration::Watch {
            port: 8463,
            token_dir: None,
        };
        let ledger =
            ironwire_ledger_for(Some(&declaration)).expect("a reader is built from the token");
        assert_eq!(
            ledger.port_for_test(),
            8463,
            "the declared port must survive a pointer naming another one",
        );
    }

    /// An undeclared proxy stays unread. Discovery reaches the *declaring*
    /// flow through `discover_routing`; it does not quietly start reading a
    /// local service nobody named, which is the error the declaration
    /// tri-state exists to prevent.
    #[test]
    fn a_discovered_proxy_is_not_read_without_a_declaration() {
        let d = tempfile::tempdir().expect("tempdir");
        let token = d.path().join("control.token");
        std::fs::write(&token, "tok\n").expect("write token");
        let endpoint = d.path().join("endpoint.json");
        std::fs::write(
            &endpoint,
            serde_json::to_string(&serde_json::json!({
                "control_url": "http://127.0.0.1:8463",
                "token_path": token,
            }))
            .expect("pointer serialises"),
        )
        .expect("write pointer");
        let _at = IronWireAt::pointer(&endpoint);

        assert!(
            ironwire_ledger_for(None).is_none(),
            "no declaration means nothing is read, however discoverable",
        );
        assert!(
            ironwire_ledger_for(Some(&IronWireDeclaration::Off)).is_none(),
            "off means off, however discoverable",
        );
    }

    #[test]
    fn a_declared_token_directory_round_trips_through_the_settings_file() {
        let (_d, store) = temp_store();
        let s = DaemonSettings {
            ironwire: Some(IronWireDeclaration::Watch {
                port: 8463,
                token_dir: Some(PathBuf::from("/declared/ironwire")),
            }),
            ..Default::default()
        };
        s.save(&store).unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().ironwire,
            Some(IronWireDeclaration::Watch {
                port: 8463,
                token_dir: Some(PathBuf::from("/declared/ironwire"))
            })
        );
    }

    /// `ironwire_ledger_for` and `SourceRoots::with_routing` are correct and
    /// are what a future task wires up. Neither is called from
    /// `source_roots` yet: `ironwire_ledger_for` builds a fresh, cold
    /// `IronWireLedger` on every call, so attaching one here would hand
    /// every caller its own never-refreshed snapshot -- it would compile and
    /// silently enrich nothing. Pinned so that regression does not sneak
    /// back in before the ledger has a single long-lived owner.
    #[test]
    fn source_roots_does_not_yet_attach_a_routing_overlay() {
        let (_d, store) = temp_store();
        let s = DaemonSettings {
            ironwire: Some(IronWireDeclaration::Watch {
                port: 8463,
                token_dir: None,
            }),
            ..Default::default()
        };
        assert!(!s.source_roots(&store).is_routed());
    }

    /// The A2 rule, at the gate it must not join.
    ///
    /// Every desktop client already installed declares claude and codex and
    /// has no gemini field. A third conjunct here would stop the daemon
    /// starting on every one of them.
    #[test]
    fn roots_declared_does_not_require_a_gemini_declaration() {
        let declared = |path: &str| {
            Some(SourceDeclaration::Watch {
                path: PathBuf::from(path),
            })
        };
        let s = DaemonSettings {
            claude_source: declared("/declared/claude"),
            codex_source: declared("/declared/codex"),
            ..Default::default()
        };
        assert!(
            roots_declared(&s),
            "an absent gemini declaration is not disqualifying"
        );
        assert!(
            !gemini_declared(&s),
            "but a shell can still ask whether to offer the question"
        );

        let asked = DaemonSettings {
            gemini_source: Some(SourceDeclaration::Off),
            ..s
        };
        assert!(roots_declared(&asked));
        assert!(
            gemini_declared(&asked),
            "off is an answer; it is not the absence of one"
        );
    }

    /// A settings file written before this source existed must load, and
    /// must construct no gemini adapter.
    #[test]
    fn a_settings_file_written_before_gemini_existed_loads_with_it_absent() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("gemini_source");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.gemini_source, None);
        assert!(
            !crate::source::all_sources(&loaded.source_roots(&store))
                .iter()
                .any(|s| s.name() == crate::source::SOURCE_GEMINI_CLI)
        );
    }

    #[test]
    fn a_chat_only_store_builds_no_claude_or_codex_adapter_unless_declared() {
        let (_dir, store) = temp_store();
        let chat = store.clone().into_chat_only();
        let names = |roots: crate::source::SourceRoots| {
            roots.source_identities().into_keys().collect::<Vec<_>>()
        };

        // Nothing declared: no conventional per-user folder is read, and the
        // settlement estimate's widening adds none.
        let roots = DaemonSettings::default().source_roots(&chat);
        // Only the trajectory source remains: it reads the store's own
        // staging folder, never a per-user location.
        let estimated = crate::daemon::settlement_scan::estimation_sources(&roots);
        assert!(
            estimated
                .iter()
                .all(|source| source.name() == crate::source::SOURCE_TRAJECTORY),
            "a chat-only core must scan no per-user source it was not told to"
        );
        let undeclared = names(roots);
        assert!(!undeclared.contains(&crate::source::SOURCE_CLAUDE_CODE));
        assert!(!undeclared.contains(&crate::source::SOURCE_CODEX));

        // A declared root is still honoured under the flag.
        let settings = DaemonSettings {
            claude_source: Some(SourceDeclaration::Watch {
                path: store.dir().join("declared-claude"),
            }),
            ..Default::default()
        };
        let declared = settings.source_roots(&chat).source_identities();
        assert!(declared.contains_key(crate::source::SOURCE_CLAUDE_CODE));
        assert!(!declared.contains_key(crate::source::SOURCE_CODEX));

        // The flag lives in memory only.
        assert!(!store.is_chat_only());
        assert!(
            !store
                .daemon_path(crate::config::DAEMON_SETTINGS_FILE)
                .exists()
        );
    }

    #[test]
    fn private_native_profiles_require_explicit_per_session_collection() {
        use crate::managed::{ConnectionKind, ToolId, accounts::AccountStore, signin};
        let (_dir, store) = temp_store();
        let mut accounts = AccountStore::open(&store).unwrap();
        let saved = accounts
            .add(ToolId::Claude, ConnectionKind::Subscription, "Claude")
            .unwrap();
        let settings = DaemonSettings {
            claude_source: Some(SourceDeclaration::Watch {
                path: store.dir().join("ordinary-claude"),
            }),
            codex_source: Some(SourceDeclaration::Watch {
                path: store.dir().join("ordinary-codex"),
            }),
            ..Default::default()
        };
        let before = settings.source_roots(&store).source_identities();
        for (tool, id, suffix) in [
            (ToolId::Claude, saved.id, "projects"),
            (
                ToolId::Claude,
                signin::account_id(ToolId::Claude).unwrap(),
                "projects",
            ),
            (
                ToolId::Codex,
                signin::account_id(ToolId::Codex).unwrap(),
                "sessions",
            ),
        ] {
            std::fs::create_dir_all(
                store
                    .dir()
                    .join("managed-profiles")
                    .join(id.to_string())
                    .join(suffix),
            )
            .unwrap();
            assert!(crate::managed::native_collection::roots(&store, tool).is_empty());
        }
        assert_eq!(
            before,
            settings.source_roots(&store).source_identities(),
            "account profiles include opted-out sessions and must never join passive discovery"
        );
    }

    #[cfg(unix)]
    #[test]
    fn managed_native_roots_refuse_symlinked_profile_components() {
        use crate::managed::{ConnectionKind, ToolId, accounts::AccountStore};
        for linked_component in 0..3 {
            let (_dir, store) = temp_store();
            let account = AccountStore::open(&store)
                .unwrap()
                .add(ToolId::Claude, ConnectionKind::Subscription, "Claude")
                .unwrap();
            let external = tempfile::tempdir().unwrap();
            let components = [
                "managed-profiles".to_owned(),
                account.id.to_string(),
                "projects".to_owned(),
            ];
            let mut path = store.dir().to_path_buf();
            for (index, component) in components.iter().enumerate() {
                path.push(component);
                if index == linked_component {
                    std::os::unix::fs::symlink(external.path(), &path).unwrap();
                } else {
                    std::fs::create_dir_all(&path).unwrap();
                }
            }
            let settings = DaemonSettings {
                claude_source: Some(SourceDeclaration::Watch {
                    path: store.dir().join("declared"),
                }),
                ..Default::default()
            };
            let identities = settings.source_roots(&store).source_identities();
            assert!(
                !identities[crate::source::SOURCE_CLAUDE_CODE].contains(&account.id.to_string())
            );
        }
    }

    /// The declarations reach `all_sources` as a map, so an adapter added
    /// later needs no call-site change anywhere in the daemon.
    #[test]
    fn source_roots_carries_every_declaration() {
        let s = DaemonSettings {
            claude_source: Some(SourceDeclaration::Off),
            codex_source: Some(SourceDeclaration::Off),
            gemini_source: Some(SourceDeclaration::Watch {
                path: PathBuf::from("/declared/gemini"),
            }),
            ..Default::default()
        };
        let (_d, store) = temp_store();
        let names: Vec<&str> = crate::source::all_sources(&s.source_roots(&store))
            .iter()
            .map(|s| s.name())
            .collect();
        // The trajectory source is always constructed now: the daemon reads
        // the staging directory `import-antigravity` writes to. It comes
        // last because `all_sources` appends it after the native adapters.
        assert_eq!(
            names,
            vec![
                crate::source::SOURCE_GEMINI_CLI,
                crate::source::SOURCE_TRAJECTORY
            ]
        );
    }

    #[test]
    fn the_gemini_declaration_is_settable_and_type_checked() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"gemini_source": {"mode": "off"}})
            ),
            Ok(true)
        );
        assert_eq!(s.gemini_source, Some(SourceDeclaration::Off));
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"gemini_source": "/a/path"})),
            Err(ERR_SETTINGS_INVALID_VALUE),
            "a bare string is the legacy *_root spelling, which this key \
             never had"
        );
    }

    #[test]
    fn opencode_export_declaration_is_explicit_and_old_settings_stay_off() {
        let (_dir, store) = temp_store();
        let mut value = serde_json::to_value(DaemonSettings::default()).unwrap();
        value.as_object_mut().unwrap().remove("opencode_source");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, value.to_string().as_bytes())
            .unwrap();
        let mut settings = DaemonSettings::load(&store).unwrap();
        let enabled = |s: &DaemonSettings| {
            crate::source::all_sources(&s.source_roots(&store))
                .iter()
                .any(|source| source.name() == crate::source::SOURCE_OPENCODE)
        };
        assert!(!enabled(&settings));
        assert_eq!(
            source_settings_key(crate::source::SOURCE_OPENCODE),
            Some("opencode_source")
        );
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"opencode_source":{"mode":"watch","path":"/synthetic/exports"}})
            ),
            Ok(true)
        );
        assert!(enabled(&settings));
        settings.save(&store).unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().opencode_source,
            settings.opencode_source
        );
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"opencode_source":"/bare/path"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"opencode_source":{"mode":"off"}})
            ),
            Ok(true)
        );
        assert!(!enabled(&settings));
        assert_eq!(
            apply_settings_object(&mut settings, &serde_json::json!({"opencode_source":null})),
            Ok(true)
        );
        assert!(!enabled(&settings));
    }

    /// A trajectory folder is read only when the contributor named it.
    ///
    /// Probed by what is read, not by whether a source called `trajectory`
    /// exists: the staging folder builds one on every daemon.
    #[test]
    fn trajectory_declaration_is_explicit_and_old_settings_stay_off() {
        let (_dir, store) = temp_store();
        let exports = tempfile::tempdir().unwrap();
        let exported = exports.path().join("exported.json");
        std::fs::write(
            &exported,
            serde_json::json!([
                {"role": "meta", "source": "letta", "cwd": "/synthetic/project"},
                {"role": "user", "content": "hello", "timestamp": "2026-08-30T10:00:00Z"}
            ])
            .to_string(),
        )
        .unwrap();
        let mut value = serde_json::to_value(DaemonSettings::default()).unwrap();
        value.as_object_mut().unwrap().remove("trajectory_source");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, value.to_string().as_bytes())
            .unwrap();
        let mut settings = DaemonSettings::load(&store).unwrap();
        let reads_the_folder = |s: &DaemonSettings| {
            crate::source::all_sources(&s.source_roots(&store))
                .iter()
                .filter(|source| source.name() == crate::source::SOURCE_TRAJECTORY)
                .flat_map(|source| source.discover().unwrap())
                .any(|r| r.path == exported)
        };
        assert_eq!(settings.trajectory_source, None);
        assert!(!reads_the_folder(&settings), "old settings read no folder");
        assert_eq!(
            source_settings_key(crate::source::SOURCE_TRAJECTORY),
            Some("trajectory_source")
        );
        let declaration = serde_json::json!({
            "trajectory_source": {"mode": "watch", "path": exports.path()}
        });
        assert_eq!(apply_settings_object(&mut settings, &declaration), Ok(true));
        assert!(reads_the_folder(&settings));
        assert!(
            crate::source::all_sources(&settings.source_roots(&store))
                .iter()
                .filter(|source| source.name() == crate::source::SOURCE_TRAJECTORY)
                .count()
                == 1,
            "one trajectory source carries both the staging and the declared folder"
        );
        settings.save(&store).unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().trajectory_source,
            settings.trajectory_source
        );
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"trajectory_source": "/bare/path"})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"trajectory_source": {"mode": "off"}})
            ),
            Ok(true)
        );
        assert!(!reads_the_folder(&settings));
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"trajectory_source": null})
            ),
            Ok(true)
        );
        assert!(!reads_the_folder(&settings));
    }

    /// A declared trajectory folder is read whole on every poll, so a path
    /// that names no particular folder is refused: a relative one (resolved
    /// against `/` under launchd), an empty one, the root, and the home
    /// directory itself -- the trajectory adapter has deliberately no scope
    /// that means `$HOME`. An absolute folder below them is accepted.
    #[test]
    fn a_trajectory_folder_that_names_no_particular_folder_is_refused() {
        let mut settings = DaemonSettings::default();
        let home = crate::source::home_dir();
        for path in [
            serde_json::json!(""),
            serde_json::json!("exports"),
            serde_json::json!("./exports"),
            serde_json::json!("/"),
            serde_json::json!(home),
            serde_json::json!(format!("{}/", home.display())),
        ] {
            assert_eq!(
                apply_settings_object(
                    &mut settings,
                    &serde_json::json!({"trajectory_source": {"mode": "watch", "path": path}})
                ),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{path}"
            );
            assert_eq!(settings.trajectory_source, None, "{path}");
        }
        let exports = tempfile::tempdir().unwrap();
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"trajectory_source": {"mode": "watch", "path": exports.path()}})
            ),
            Ok(true)
        );
    }

    /// The trajectory folder is offered, never required: an absent one reads
    /// nothing, so it neither satisfies nor blocks the start gate.
    #[test]
    fn roots_declared_ignores_the_trajectory_folder() {
        let declared = |path: &str| {
            Some(SourceDeclaration::Watch {
                path: PathBuf::from(path),
            })
        };
        let only_trajectory = DaemonSettings {
            trajectory_source: declared("/declared/exports"),
            ..Default::default()
        };
        assert!(!roots_declared(&only_trajectory));
        let without_trajectory = DaemonSettings {
            claude_source: declared("/declared/claude"),
            codex_source: Some(SourceDeclaration::Off),
            ..Default::default()
        };
        assert!(roots_declared(&without_trajectory));
    }

    #[test]
    fn the_cline_declaration_is_settable_and_type_checked() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            s.cline_source, None,
            "never asked, and undeclared constructs nothing"
        );
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"cline_source": {"mode": "off"}})
            ),
            Ok(true)
        );
        assert_eq!(s.cline_source, Some(SourceDeclaration::Off));
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"cline_source": {"mode": "watch", "path": "/declared/cline"}}),
            ),
            Ok(true)
        );
        assert_eq!(
            s.cline_source,
            Some(SourceDeclaration::Watch {
                path: PathBuf::from("/declared/cline")
            })
        );
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"cline_source": "/a/path"})),
            Err(ERR_SETTINGS_INVALID_VALUE),
            "a bare path is not a declaration"
        );
        assert_eq!(
            source_settings_key(crate::source::SOURCE_CLINE),
            Some("cline_source")
        );
    }

    /// A settings file written before this source existed must load, and
    /// must construct no cline adapter.
    #[test]
    fn a_settings_file_written_before_cline_existed_loads_with_it_absent() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("cline_source");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.cline_source, None);
        assert!(
            !crate::source::all_sources(&loaded.source_roots(&store))
                .iter()
                .any(|s| s.name() == crate::source::SOURCE_CLINE)
        );
    }

    /// Every source a shell can discover must have a settings key, and
    /// every one of those keys must be one `apply_settings_object` accepts.
    /// A source added to the table without both is a roots screen that
    /// silently discards the contributor's answer.
    #[test]
    fn every_discoverable_source_has_a_settings_key_that_round_trips() {
        let (_d, store) = temp_store();
        let home = std::env::temp_dir();
        for candidate in crate::source::discovery::probe(&home, |_| None) {
            let key = source_settings_key(&candidate.source)
                .unwrap_or_else(|| panic!("no settings key for {}", candidate.source));
            let mut s = DaemonSettings::default();
            assert_eq!(
                apply_settings_object(&mut s, &serde_json::json!({ key: {"mode": "off"} })),
                Ok(true),
                "{key} is not a key apply_settings_object accepts"
            );
            assert!(
                s.source_roots(&store)
                    .is_declared(candidate.source.as_str()),
                "{key} did not reach the declaration map"
            );
        }
    }

    #[test]
    fn settings_default_when_the_file_is_absent() {
        let (_d, store) = temp_store();
        let s = DaemonSettings::load(&store).unwrap();
        assert_eq!(s.quiescence_secs, DEFAULT_QUIESCENCE_SECS);
        assert_eq!(s.max_reuploads, DEFAULT_MAX_REUPLOADS);
        assert!(!s.local_notifications, "notifications must be opt-in");
    }

    #[test]
    fn token_collection_stays_opt_in_for_new_and_existing_settings() {
        let (_d, store) = temp_store();
        let fresh = DaemonSettings::load(&store).unwrap();
        assert!(!fresh.token_distributions_contribution);
        assert_eq!(fresh.token_capture_enabled, None);

        let mut legacy = serde_json::to_value(&fresh).unwrap();
        let object = legacy.as_object_mut().unwrap();
        object.remove("token_distributions_contribution");
        object.remove("token_capture_enabled");
        let upgraded: DaemonSettings = serde_json::from_value(legacy).unwrap();
        assert!(!upgraded.token_distributions_contribution);
        assert_eq!(upgraded.token_capture_enabled, None);
    }

    #[test]
    fn the_approval_hold_defaults_to_more_than_the_five_second_undo() {
        // The client-side undo is five seconds. A hold shorter than that
        // would leave the same race the hold exists to remove, so the
        // default is a floor with margin rather than an exact match.
        let s = DaemonSettings::default();
        assert_eq!(s.approval_hold_secs, DEFAULT_APPROVAL_HOLD_SECS);
        assert!(s.approval_hold_secs >= 5);
    }

    #[test]
    fn a_settings_file_written_before_the_hold_existed_loads_with_it_on() {
        // A missing key must not silently mean "no undo window".
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("approval_hold_secs");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().approval_hold_secs,
            DEFAULT_APPROVAL_HOLD_SECS
        );
    }

    #[test]
    fn the_approval_hold_is_settable_and_type_checked() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"approval_hold_secs": 30})),
            Ok(true)
        );
        assert_eq!(s.approval_hold_secs, 30);
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"approval_hold_secs": "30"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert_eq!(s.approval_hold_secs, 30, "a rejected value changes nothing");
    }

    /// `quiescence_secs`, `digest_interval_secs` and `approval_hold_secs`
    /// used to accept any `u64`, with only Tauri's command layer clamping to
    /// a sane range before the call ever reached `set_settings`. A raw
    /// caller -- another shell, or a future one -- had no such floor between
    /// it and the daemon. Each is now bounded in the core itself, and at the
    /// value exactly one past its exported ceiling, not a value this test
    /// invented separately.
    #[test]
    fn quiescence_digest_and_approval_hold_are_bounded_in_the_core() {
        let ranges = settings_ranges();
        let mut s = DaemonSettings::default();
        for (field, range) in [
            ("quiescence_secs", ranges.quiescence_secs),
            ("digest_interval_secs", ranges.digest_interval_secs),
            ("approval_hold_secs", ranges.approval_hold_secs),
        ] {
            assert_eq!(
                apply_settings_object(&mut s, &serde_json::json!({ field: range.max + 1 })),
                Err(ERR_SETTINGS_INVALID_VALUE),
                "{field} accepted a value past its exported ceiling"
            );
            assert_eq!(
                apply_settings_object(&mut s, &serde_json::json!({ field: range.max })),
                Ok(true),
                "{field} refused its own exported ceiling"
            );
        }
    }

    /// Zero is explicitly in range for `quiescence_secs` (instant) and
    /// `approval_hold_secs` (no hold); both are meaningful, not accidents of
    /// an absent floor. One past `digest_interval_secs`' floor is refused.
    #[test]
    fn a_meaningful_zero_stays_valid_and_digests_floor_is_enforced() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"quiescence_secs": 0})),
            Ok(true)
        );
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"approval_hold_secs": 0})),
            Ok(true)
        );
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_interval_secs": DIGEST_INTERVAL_SECS_MIN - 1}),
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_interval_secs": DIGEST_INTERVAL_SECS_MIN}),
            ),
            Ok(true)
        );
    }

    /// The exported ranges are not a second, hand-maintained copy of the
    /// bounds `apply_settings_object` enforces -- they are read from the
    /// same constants, so this just pins the shape.
    #[test]
    fn exported_ranges_match_the_constants_set_settings_enforces() {
        let ranges = settings_ranges();
        assert_eq!(ranges.quiescence_secs, SettingRange::new(0, 14_400));
        assert_eq!(ranges.approval_hold_secs, SettingRange::new(0, 300));
        assert_eq!(
            ranges.digest_interval_secs,
            SettingRange::new(3_600, 86_400)
        );
    }

    /// A value already on disk from before these ranges existed, or from a
    /// hand edit, must not brick the file: `load` repairs it into range
    /// rather than erroring. Covers all three bounded fields, one over each
    /// end of its range.
    #[test]
    fn load_clamps_an_out_of_range_saved_value_into_range() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        let ranges = settings_ranges();
        v["quiescence_secs"] = serde_json::json!(ranges.quiescence_secs.max + 1_000);
        v["approval_hold_secs"] = serde_json::json!(ranges.approval_hold_secs.max + 1_000);
        // Below the floor, not just above the ceiling: digest_interval_secs'
        // floor is non-zero, unlike the other two.
        v["digest_interval_secs"] = serde_json::json!(ranges.digest_interval_secs.min - 1);
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();

        let loaded = DaemonSettings::load(&store).expect("a saved out-of-range value still loads");
        assert_eq!(loaded.quiescence_secs, ranges.quiescence_secs.max);
        assert_eq!(loaded.approval_hold_secs, ranges.approval_hold_secs.max);
        assert_eq!(loaded.digest_interval_secs, ranges.digest_interval_secs.min);
    }

    /// The load-time clamp says which fields it moved, so `load` can log
    /// them -- the same "never clamp silently" rule `validate_digest_schedule`
    /// keeps -- and leaves an in-range file untouched and unreported.
    #[test]
    fn the_load_clamp_names_each_field_it_moved() {
        let ranges = settings_ranges();
        let mut s = DaemonSettings::default();
        assert!(s.clamp_numeric_ranges().is_empty(), "defaults are in range");
        s.quiescence_secs = ranges.quiescence_secs.max + 1;
        s.digest_interval_secs = ranges.digest_interval_secs.min - 1;
        assert_eq!(
            s.clamp_numeric_ranges(),
            vec!["quiescence_secs", "digest_interval_secs"]
        );
        assert!(
            s.clamp_numeric_ranges().is_empty(),
            "a second pass moves nothing"
        );
    }

    /// Clamping a saved value on load must not make `set_settings` quietly
    /// rewrite an *unrelated* field's out-of-range value back into range --
    /// the gate on a write stays a refusal (see
    /// `quiescence_digest_and_approval_hold_are_bounded_in_the_core`), and
    /// nothing about loading changes that. This also proves the clamp is
    /// load-time repair, not a standing exception swallowed by every write.
    #[test]
    fn a_write_still_refuses_out_of_range_even_after_a_clamped_load() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        let ranges = settings_ranges();
        v["quiescence_secs"] = serde_json::json!(ranges.quiescence_secs.max + 1_000);
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();

        let mut loaded = DaemonSettings::load(&store).expect("loads, clamped");
        assert_eq!(loaded.quiescence_secs, ranges.quiescence_secs.max);

        // An unrelated write must still see the now-clamped value, and must
        // still refuse an out-of-range value of its own.
        assert_eq!(
            apply_settings_object(
                &mut loaded,
                &serde_json::json!({"local_notifications": true})
            ),
            Ok(true)
        );
        assert_eq!(loaded.quiescence_secs, ranges.quiescence_secs.max);
        assert_eq!(
            apply_settings_object(
                &mut loaded,
                &serde_json::json!({"quiescence_secs": ranges.quiescence_secs.max + 1}),
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
    }

    #[test]
    fn a_source_can_be_declared_off_and_that_survives_a_round_trip() {
        // "I don't use Codex" has to be a durable, readable declaration --
        // distinguishable from "watching a path" AND from "never asked".
        // Before this existed the only way to express it was to leave the
        // field unset, which the daemon reads as the real ~/.codex: the
        // exact fail-open the refusal exists to prevent.
        let (_d, store) = temp_store();
        let s = DaemonSettings {
            claude_source: Some(SourceDeclaration::Watch {
                path: PathBuf::from("/somewhere/claude"),
            }),
            codex_source: Some(SourceDeclaration::Off),
            ..Default::default()
        };
        s.save(&store).unwrap();

        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.codex_source, Some(SourceDeclaration::Off));
        assert_eq!(
            loaded.claude_source,
            Some(SourceDeclaration::Watch {
                path: PathBuf::from("/somewhere/claude")
            })
        );
    }

    #[test]
    fn off_is_not_the_same_as_never_asked() {
        let never = DaemonSettings::default();
        assert_eq!(
            never.codex_source, None,
            "a fresh install has been asked nothing"
        );

        let off = DaemonSettings {
            codex_source: Some(SourceDeclaration::Off),
            ..Default::default()
        };
        assert_ne!(
            off.codex_source, never.codex_source,
            "an answered 'I don't use this' must not collapse into 'not answered'"
        );
    }

    #[test]
    fn a_legacy_settings_file_using_claude_root_still_loads() {
        // Built from a real serialized default so this fixture cannot drift
        // out of sync with the struct, then downgraded to the old spelling:
        // source declarations removed, claude_root / codex_root added back.
        let (_d, store) = temp_store();
        let mut legacy = serde_json::to_value(DaemonSettings::default()).unwrap();
        let obj = legacy.as_object_mut().unwrap();
        obj.remove("claude_source");
        obj.remove("codex_source");
        obj.insert(
            "claude_root".to_string(),
            serde_json::Value::String("/legacy/claude".to_string()),
        );
        obj.insert(
            "codex_root".to_string(),
            serde_json::Value::String("/legacy/codex".to_string()),
        );
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&legacy).unwrap())
            .unwrap();

        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(
            loaded.claude_source,
            Some(SourceDeclaration::Watch {
                path: PathBuf::from("/legacy/claude")
            })
        );
        assert!(
            roots_declared(&loaded),
            "an install that already declared both roots must not be re-asked"
        );

        // And the rewrite drops the old spelling rather than carrying two.
        loaded.save(&store).unwrap();
        let raw = String::from_utf8(
            store
                .read_daemon_file(DAEMON_SETTINGS_FILE)
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert!(
            !raw.contains("claude_root"),
            "legacy key must not be rewritten: {raw}"
        );
        assert!(raw.contains("claude_source"));
    }

    /// Homes with a session in their store, and a folder that is neither,
    /// for the declared-folder tests below.
    use serde_json::json;

    fn declared_folders() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("r3c");
        let project = claude.join("projects/-home-tc-code-app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("0e1d2c3b-4a59-4687-9b0a-1b2c3d4e5f60.jsonl"),
            b"{}\n",
        )
        .unwrap();
        let codex = dir.path().join("codex-home");
        let day = codex.join("sessions/2026/08/20");
        std::fs::create_dir_all(&day).unwrap();
        std::fs::write(day.join("rollout-2026-08-20T10-00-00-abc.jsonl"), b"{}\n").unwrap();
        let unrelated = dir.path().join("notes");
        std::fs::create_dir_all(&unrelated).unwrap();
        (dir, claude, codex, unrelated)
    }

    fn watched(path: &std::path::Path) -> Option<SourceDeclaration> {
        Some(SourceDeclaration::Watch {
            path: path.to_path_buf(),
        })
    }

    /// The old-portal command declares the terminal's folder: a Claude Code
    /// or Codex home is read at its store, as the chooser reads a home;
    /// a store and any other folder are read as they are (#2171 review,
    /// finding 4). Every spelling of the declaration takes the same rule.
    #[test]
    fn a_declared_tool_home_is_read_at_its_store() {
        let (_dir, claude, codex, unrelated) = declared_folders();
        let claude_store = claude.join("projects");
        let codex_store = codex.join("sessions");
        let cases = [
            ("claude_root", json!(claude), &claude_store),
            (
                "claude_source",
                json!({"mode":"watch","path":claude}),
                &claude_store,
            ),
            ("claude_root", json!(claude_store), &claude_store),
            (
                "claude_source",
                json!({"mode":"watch","path":claude_store}),
                &claude_store,
            ),
            ("claude_root", json!(unrelated), &unrelated),
            (
                "claude_source",
                json!({"mode":"watch","path":unrelated}),
                &unrelated,
            ),
            ("codex_root", json!(codex), &codex_store),
            (
                "codex_source",
                json!({"mode":"watch","path":codex}),
                &codex_store,
            ),
            ("codex_root", json!(codex_store), &codex_store),
            (
                "codex_source",
                json!({"mode":"watch","path":unrelated}),
                &unrelated,
            ),
        ];
        for (key, value, read_at) in cases {
            let mut settings = DaemonSettings::default();
            apply_settings_object(&mut settings, &json!({ key: value.clone() })).unwrap();
            let declared = if key.starts_with("claude") {
                settings.claude_source
            } else {
                settings.codex_source
            };
            assert_eq!(declared, watched(read_at), "{key} = {value}");
        }
        // Another tool's home is not this tool's: as it is.
        let mut settings = DaemonSettings::default();
        apply_settings_object(&mut settings, &json!({"codex_root": claude})).unwrap();
        assert_eq!(settings.codex_source, watched(&claude));
        // Off stays off.
        apply_settings_object(&mut settings, &json!({"claude_source": {"mode":"off"}})).unwrap();
        assert_eq!(settings.claude_source, Some(SourceDeclaration::Off));
    }

    /// A settings file from before declarations, naming a tool's home, is
    /// read at the store too.
    #[test]
    fn a_legacy_root_naming_a_tool_home_loads_at_its_store() {
        let (_dir, claude, codex, unrelated) = declared_folders();
        for (claude_root, codex_root, claude_at, codex_at) in [
            (
                &claude,
                &codex,
                claude.join("projects"),
                codex.join("sessions"),
            ),
            (&unrelated, &unrelated, unrelated.clone(), unrelated.clone()),
        ] {
            let (_d, store) = temp_store();
            let mut legacy = serde_json::to_value(DaemonSettings::default()).unwrap();
            let obj = legacy.as_object_mut().unwrap();
            obj.remove("claude_source");
            obj.remove("codex_source");
            obj.insert("claude_root".into(), json!(claude_root));
            obj.insert("codex_root".into(), json!(codex_root));
            store
                .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&legacy).unwrap())
                .unwrap();
            let loaded = DaemonSettings::load(&store).unwrap();
            assert_eq!(loaded.claude_source, watched(&claude_at));
            assert_eq!(loaded.codex_source, watched(&codex_at));
        }
    }

    /// A declaration written while the tool's mode stays "watch" -- a folder
    /// declared from a terminal for a tool the daemon already watches -- is
    /// told apart by its revision: a count of writes of that declaration,
    /// carried in the settings answer with no path (#2171 review 2,
    /// finding 4). Other settings leave it as it is.
    #[test]
    fn writing_a_declaration_counts_a_revision_the_settings_answer_carries() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("revision-folder-a");
        let b = dir.path().join("revision-folder-b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut s = DaemonSettings::default();
        assert!(s.source_revisions.is_empty());
        apply_settings_object(&mut s, &json!({"claude_root": a})).unwrap();
        assert_eq!(s.source_revisions.get("claude_source"), Some(&1));
        apply_settings_object(
            &mut s,
            &json!({"claude_source": {"mode": "watch", "path": b}}),
        )
        .unwrap();
        assert_eq!(s.source_revisions.get("claude_source"), Some(&2));
        apply_settings_object(&mut s, &json!({"local_notifications": false})).unwrap();
        assert_eq!(s.source_revisions.get("claude_source"), Some(&2));
        assert_eq!(s.source_revisions.get("codex_source"), None);
        apply_settings_object(&mut s, &json!({"codex_root": a})).unwrap();
        assert_eq!(s.source_revisions.get("codex_source"), Some(&1));

        let blob = super::super::ipc::redacted_settings(&s);
        assert_eq!(blob["source_revisions"]["claude_source"], 2);
        assert_eq!(blob["source_revisions"]["codex_source"], 1);
        assert!(!blob.to_string().contains("revision-folder"));
    }

    /// A settings file declaring a tool's home in `claude_source` /
    /// `codex_source`, not only in a legacy root, loads at the store. A
    /// home declared before it had a store is read at the store once the
    /// store is made, and a session written there is then found
    /// (#2171 review 2, finding 3).
    #[test]
    fn a_declared_home_is_read_at_its_store_on_load_and_once_the_store_appears() {
        let (_dir, claude, codex, _unrelated) = declared_folders();
        let (_d, store) = temp_store();
        let mut file = serde_json::to_value(DaemonSettings::default()).unwrap();
        file["claude_source"] = json!({"mode":"watch","path":claude});
        file["codex_source"] = json!({"mode":"watch","path":codex});
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, &serde_json::to_vec(&file).unwrap())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.claude_source, watched(&claude.join("projects")));
        assert_eq!(loaded.codex_source, watched(&codex.join("sessions")));

        let fresh = tempfile::tempdir().unwrap();
        let home = fresh.path().join("claude-home");
        std::fs::create_dir_all(&home).unwrap();
        let mut settings = DaemonSettings::default();
        apply_settings_object(
            &mut settings,
            &json!({"claude_source": {"mode":"watch","path":home}}),
        )
        .unwrap();
        assert_eq!(settings.claude_source, watched(&home));
        let claude_sessions = |settings: &DaemonSettings| {
            let roots = settings.source_roots(&store);
            let root = roots.source_identities()[crate::source::SOURCE_CLAUDE_CODE].clone();
            let found = crate::source::all_sources(&roots)
                .into_iter()
                .filter(|source| source.name() == crate::source::SOURCE_CLAUDE_CODE)
                .flat_map(|source| source.discover().unwrap())
                .count();
            (root, found)
        };
        assert_eq!(claude_sessions(&settings), (home.display().to_string(), 0));
        let project = home.join("projects/-home-tc-code-app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("0e1d2c3b-4a59-4687-9b0a-1b2c3d4e5f60.jsonl"),
            b"{}\n",
        )
        .unwrap();
        assert_eq!(
            claude_sessions(&settings),
            (home.join("projects").display().to_string(), 1)
        );
    }

    /// A watched folder is an absolute path: a relative or empty
    /// `*_root` or `*_source` path would be read against the daemon's
    /// working directory, so it is refused and nothing is stored. `null`
    /// still clears a root (#2171 review 2, finding 4).
    #[test]
    fn a_relative_or_empty_watch_path_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("traces");
        std::fs::create_dir_all(&folder).unwrap();
        let declared = |settings: &DaemonSettings| {
            [
                settings.claude_source.clone(),
                settings.codex_source.clone(),
                settings.gemini_source.clone(),
                settings.cline_source.clone(),
                settings.opencode_source.clone(),
                settings.trajectory_source.clone(),
            ]
        };
        let nothing: [Option<SourceDeclaration>; 6] = Default::default();
        for key in ["claude_root", "codex_root"] {
            for bad in ["", "relative", "./x", "null"] {
                let mut settings = DaemonSettings::default();
                assert_eq!(
                    apply_settings_object(&mut settings, &json!({ key: bad })),
                    Err(ERR_SETTINGS_INVALID_VALUE),
                    "{key}={bad:?}"
                );
                assert_eq!(declared(&settings), nothing, "{key}={bad:?}");
            }
            let mut settings = DaemonSettings::default();
            apply_settings_object(&mut settings, &json!({ key: folder })).unwrap();
            assert_ne!(declared(&settings), nothing);
            apply_settings_object(&mut settings, &json!({ key: null })).unwrap();
            assert_eq!(declared(&settings), nothing);
        }
        for key in [
            "claude_source",
            "codex_source",
            "gemini_source",
            "cline_source",
            "opencode_source",
            "trajectory_source",
        ] {
            for bad in ["", "relative"] {
                let mut settings = DaemonSettings::default();
                assert_eq!(
                    apply_settings_object(
                        &mut settings,
                        &json!({ key: {"mode":"watch","path":bad} })
                    ),
                    Err(ERR_SETTINGS_INVALID_VALUE),
                    "{key}={bad:?}"
                );
                assert_eq!(declared(&settings), nothing, "{key}={bad:?}");
            }
            let mut settings = DaemonSettings::default();
            apply_settings_object(
                &mut settings,
                &json!({ key: {"mode":"watch","path":folder} }),
            )
            .unwrap();
            assert_ne!(declared(&settings), nothing, "{key}");
            apply_settings_object(&mut settings, &json!({ key: {"mode":"off"} })).unwrap();
        }
    }

    #[test]
    fn roots_are_declared_only_when_both_are_set() {
        let mut s = DaemonSettings::default();
        assert!(
            !roots_declared(&s),
            "a fresh settings object declares neither source"
        );

        s.claude_source = Some(SourceDeclaration::Watch {
            path: PathBuf::from("/somewhere/claude"),
        });
        assert!(
            !roots_declared(&s),
            "half a declaration is the fail-open case: an undeclared codex \
             source means the daemon watches the real ~/.codex"
        );

        s.codex_source = Some(SourceDeclaration::Off);
        assert!(
            roots_declared(&s),
            "'I don't use Codex' is an answer. Declared-off is declared -- \
             that is the entire reason it has to be representable"
        );

        s.claude_source = None;
        assert!(!roots_declared(&s), "the rule is symmetric");
    }

    #[test]
    fn settings_are_written_readable_only_by_the_owner() {
        // The file can carry NEAR AI credential metadata.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let (_d, store) = temp_store();
            DaemonSettings::default().save(&store).unwrap();
            let meta = std::fs::metadata(store.daemon_path(DAEMON_SETTINGS_FILE)).unwrap();
            assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn digest_schedule_defaults_to_interval() {
        assert_eq!(
            DaemonSettings::default().digest_schedule,
            DigestSchedule::Interval
        );
    }

    #[test]
    fn digest_schedule_is_settable_to_evening_and_back() {
        let mut s = DaemonSettings::default();
        assert!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_schedule": {"mode": "evening", "hour": 18}})
            )
            .unwrap()
        );
        assert_eq!(s.digest_schedule, DigestSchedule::Evening { hour: 18 });
        assert!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_schedule": {"mode": "interval"}})
            )
            .unwrap()
        );
        assert_eq!(s.digest_schedule, DigestSchedule::Interval);
    }

    #[test]
    fn digest_schedule_evening_defaults_the_hour_to_18_local() {
        let mut s = DaemonSettings::default();
        assert!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_schedule": {"mode": "evening"}})
            )
            .unwrap()
        );
        assert_eq!(s.digest_schedule, DigestSchedule::Evening { hour: 18 });
    }

    #[test]
    fn digest_schedule_refuses_an_hour_outside_the_day() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut s,
                &serde_json::json!({"digest_schedule": {"mode": "evening", "hour": 24}})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert_eq!(s.digest_schedule, DigestSchedule::Interval);
    }

    /// A settings file written before K9 has no `digest_schedule` key and
    /// must load as `Interval`, the behaviour it already had.
    #[test]
    fn a_settings_file_written_before_the_digest_schedule_loads_as_interval() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v.as_object_mut().unwrap().remove("digest_schedule");
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.digest_schedule, DigestSchedule::Interval);
    }

    /// `hour: 99` in the file is refused on load, not clamped: the schedule
    /// falls back to `Interval` and every other setting still loads.
    #[test]
    fn an_out_of_range_evening_hour_in_the_file_is_refused_on_load() {
        let (_d, store) = temp_store();
        let mut v = serde_json::to_value(DaemonSettings::default()).unwrap();
        v["digest_schedule"] = serde_json::json!({"mode": "evening", "hour": 99});
        v["queue_ttl_days"] = serde_json::json!(3);
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        let loaded = DaemonSettings::load(&store).unwrap();
        assert_eq!(loaded.digest_schedule, DigestSchedule::Interval);
        assert_eq!(loaded.queue_ttl_days, 3);

        // A valid hour survives the same path untouched.
        v["digest_schedule"] = serde_json::json!({"mode": "evening", "hour": 23});
        store
            .write_daemon_file(DAEMON_SETTINGS_FILE, v.to_string().as_bytes())
            .unwrap();
        assert_eq!(
            DaemonSettings::load(&store).unwrap().digest_schedule,
            DigestSchedule::Evening { hour: 23 }
        );
    }

    #[test]
    fn digest_schedule_refuses_an_unknown_shape() {
        let mut s = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(&mut s, &serde_json::json!({"digest_schedule": "evening"})),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
    }

    /// Every key `apply_settings_object` accepts is documented, in both
    /// places the IPC doc lists them.
    ///
    /// This drift was real: the doc named eight keys while the match accepted
    /// twelve, so `claude_source`, `codex_source`, `gemini_source` and
    /// `ironwire` were settable and undocumented. A shell author reading the
    /// `set_settings` section rather than the changelog would have concluded
    /// `ironwire` could not be set at all.
    ///
    /// The key list is read from the source between the
    /// `SET-SETTINGS-KEYS-BEGIN` / `-END` markers rather than restated here,
    /// because a list restated in a test is a third place to drift.
    #[test]
    fn the_ipc_doc_lists_every_key_this_match_accepts() {
        let source = include_str!("settings.rs");
        let region = source
            .split_once("SET-SETTINGS-KEYS-BEGIN")
            .expect("begin marker present")
            .1
            .split_once("SET-SETTINGS-KEYS-END")
            .expect("end marker present")
            .0;

        let keys: Vec<&str> = region
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                let rest = line.strip_prefix('"')?;
                let (key, tail) = rest.split_once('"')?;
                tail.trim_start().starts_with("=>").then_some(key)
            })
            .collect();

        assert!(
            keys.len() >= 12,
            "the marked region yielded {} keys, so the sweep is covering \
             almost nothing -- did the match move out from between the \
             markers? {keys:?}",
            keys.len()
        );

        let doc = include_str!("../../../../docs/contributor-daemon-ipc-v1_1.md");
        let (table, body) = doc
            .split_once("### `set_settings`")
            .expect("the doc has a set_settings section");

        for key in &keys {
            let quoted = format!("`{key}`");
            assert!(
                table.contains(&quoted),
                "`{key}` is accepted by set_settings but missing from the \
                 method table in docs/contributor-daemon-ipc-v1_1.md"
            );
            assert!(
                body.contains(&quoted),
                "`{key}` is accepted by set_settings but missing from the \
                 `set_settings` section of docs/contributor-daemon-ipc-v1_1.md"
            );
        }
    }
    #[test]
    fn subscription_usage_claude_legacy_preference_is_cleanup_only() {
        let mut settings = DaemonSettings::default();
        assert_eq!(
            apply_settings_object(
                &mut settings,
                &serde_json::json!({"subscription_usage_claude_enabled":true})
            ),
            Err(ERR_SETTINGS_INVALID_VALUE)
        );
        assert!(!settings.subscription_usage_claude_enabled);
        settings.subscription_usage_claude_enabled = true;
        apply_settings_object(
            &mut settings,
            &serde_json::json!({"subscription_usage_claude_enabled":false}),
        )
        .unwrap();
        assert!(!settings.subscription_usage_claude_enabled);
    }
}
