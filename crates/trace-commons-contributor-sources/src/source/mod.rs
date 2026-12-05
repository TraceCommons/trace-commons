//! Source model: the `TraceSource` trait, session/transcript types shared by
//! per-agent adapters (Tasks 7-8), and deterministic hashing/id helpers.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

pub mod antigravity;
pub mod claude_code;
pub mod cline;
pub mod codex;
pub mod compressed;
pub mod discovery;
pub mod gemini_cli;
pub mod hermes_db;
mod multi_root;
pub mod opencode;
pub(crate) mod opencode_db;
pub mod trajectory;

/// A load declined because of what the session *is*, not because of what
/// the machine happened to be doing when it was asked.
///
/// The distinction is the whole point of the type. A source that refuses a
/// session over its own byte budget will refuse the same session on every
/// poll for the rest of its life, so the contributor has to be able to find
/// out; a read that failed because a file was momentarily unreadable will
/// very likely succeed sixty seconds later, and treating the two alike
/// means either flagging a healthy daemon over an IO blip or staying silent
/// about a session that is never going to be offered. The callers that care
/// downcast for this rather than matching on message text -- see
/// `daemon::watcher::visit_session`.
///
/// `label` is the refusal's existing wire name, carried on the type so the
/// message a source already emits does not change: `source::codex` says
/// `rollout-too-large`, and a shell or a log line that recognises that
/// string keeps recognising it.
///
/// Both byte counts describe the contributor's own file against a constant
/// compiled into this binary. Neither is operator-secret and both are safe
/// to state; the path is neither, and is deliberately absent.
#[derive(Debug, Clone, Copy, thiserror::Error)]
#[error("{label}: {declared_bytes} bytes exceeds the {budget_bytes}-byte budget")]
pub struct SessionTooLarge {
    pub label: &'static str,
    pub declared_bytes: u64,
    pub budget_bytes: u64,
}

/// The largest session, in raw bytes, the contributor reads, offers and
/// previews: 512 MiB. One number for the Claude Code group budget
/// (`claude_code::GROUP_RAW_BYTE_BUDGET`), the Codex rollout budget, the
/// bytes a compressed rollout may decompress to
/// (`compressed::MAX_DECOMPRESSED_BYTES`), and the daemon's preview
/// admission cap (`MAX_PREVIEW_SESSION_BYTES`), so a session one of them
/// admits is never refused by another for its size. For a `.zst` rollout it
/// counts decompressed bytes, never the file's own size.
///
/// Owner decision 2026-10-29, raised from 64 MB. The long agent sessions
/// are among the most valuable, and on the owner's machine over 28 days two
/// Claude Code sessions (largest 186 MB) and four Codex rollouts (largest
/// 432 MB) were over the old figure; over all time 14 Codex rollouts were
/// over 64 MB and 3 over 256 MB.
///
/// This bounds what is read, not what is sent. `MAX_TRACE_ENVELOPE_BYTES`
/// (256 MiB after redaction, raised from 16 MB on 2026-10-29) still refuses
/// an over-cap envelope locally, at approval, as `envelope-too-large`, and
/// the preview says so up front. At the measured median of about 3.4 raw
/// bytes per envelope byte, a session this size almost always builds an
/// envelope under that cap; the envelope cap decides whether it can be
/// sent.
///
/// Memory: measured on synthetic sessions in a release build, a preview's
/// peak resident set is about 3 times the session's raw bytes -- 1.2 to
/// 1.5 GB for a 450 MB Claude Code session or Codex rollout, plain or
/// compressed. The daemon runs two previews at once, so two sessions near
/// this cap in flight together can reach about 3 GB (see
/// `daemon::preview_scheduler::PREVIEW_WORKERS`).
pub const MAX_SESSION_BYTES: u64 = 512 * 1024 * 1024;

/// The budget for adapters that parse a session as one JSON document
/// (`gemini_cli`, `cline`, `trajectory`): 64 MB, the figure every adapter
/// shared before [`MAX_SESSION_BYTES`] was raised.
///
/// Kept apart on purpose. These adapters cannot stream: they read the
/// whole file and build a `serde_json::Value` tree of it, which costs
/// several times the file in memory, and trajectory auto-discovery parses
/// files that never claimed to be sessions. The raise was decided for the
/// Claude Code and Codex sessions measured above, and nothing measured any
/// of these sources near the old limit.
pub const DOCUMENT_SESSION_BYTE_BUDGET: u64 = 64_000_000;

#[cfg(test)]
mod session_cap_tests {
    /// One number, so the adapters and the decoder cannot drift apart. The
    /// daemon's preview admission cap is pinned to it in
    /// `daemon_ipc_contract.rs`.
    #[test]
    fn the_session_cap_is_512_mib_and_shared() {
        assert_eq!(super::MAX_SESSION_BYTES, 536_870_912);
        assert_eq!(
            super::claude_code::GROUP_RAW_BYTE_BUDGET,
            super::MAX_SESSION_BYTES
        );
        assert_eq!(
            super::compressed::MAX_DECOMPRESSED_BYTES,
            super::MAX_SESSION_BYTES
        );
        assert_eq!(super::DOCUMENT_SESSION_BYTE_BUDGET, 64_000_000);
    }
}

/// This machine's home directory, or an empty path when the platform will
/// not name one.
///
/// Preserve the adapters' existing empty-path fallback when the platform
/// cannot resolve a home. Joining a conventional suffix to that fallback
/// produces a relative path; this helper does not claim that such a path is
/// absent or replace the source-declaration and consent checks.
/// `read_dir` for `TraceSource::discover`: `Ok(None)` when the directory does
/// not exist, and an error for every other failure.
///
/// A listing that could not be read is not an empty one. Discovery used to
/// answer `Ok(empty)` for an unreadable root, and a pass that records what is
/// on disk -- for the automatic grant or an arming from now (K5) -- then
/// recorded that source as holding nothing, so every session already there
/// read as new and was approved unattended once the root came back. An error
/// leaves the source unrecorded for that pass, which holds everything from it:
/// fail closed. The message is a fixed label and the error kind, never a path.
pub(crate) fn read_dir_for_discovery(path: &Path) -> anyhow::Result<Option<std::fs::ReadDir>> {
    match std::fs::read_dir(path) {
        Ok(entries) => Ok(Some(entries)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::anyhow!(
            "discovery-listing-unreadable ({:?})",
            e.kind()
        )),
    }
}

/// Whether this build points every conventional-root fallback away from the
/// machine. True only in this crate's own unit tests and under the test-only
/// `test-credential-store` feature, which only test dev-dependencies enable
/// (see this crate's manifest).
const TEST_ISOLATED_HOME: bool = cfg!(any(test, feature = "test-credential-store"));

/// The home directory every conventional root, the undeclared Claude Code and
/// Codex fallback included, and `discovery::probe_this_machine` resolve
/// against: the real one in a shipped build.
///
/// In a test build it is [`test_home_dir`] instead, so a test that forgets
/// to declare its sources reads an empty folder rather than the developer's
/// real `~/.claude` and `~/.codex`.
#[doc(hidden)]
pub fn home_dir() -> PathBuf {
    if TEST_ISOLATED_HOME {
        return test_home_dir();
    }
    dirs::home_dir().unwrap_or_default()
}

/// The home directory of a test build: a per-process folder under the
/// system temporary directory that nothing creates, so every conventional
/// root below it is absent and discovery finds nothing.
#[doc(hidden)]
pub fn test_home_dir() -> PathBuf {
    std::env::temp_dir().join(format!("trace-commons-test-home-{}", std::process::id()))
}

/// The environment conventional roots read (`XDG_DATA_HOME`, a tool's own
/// home variable): the process's in a shipped build, none in a test build,
/// for the same reason as [`home_dir`].
pub(crate) fn machine_env(key: &str) -> Option<String> {
    if TEST_ISOLATED_HOME {
        return None;
    }
    std::env::var(key).ok()
}

/// Resolves a source's `conventional_root` against this machine's real home
/// and environment.
///
/// Each adapter keeps its own layout rule and takes `(home, env)` so a test
/// can hand it a temporary directory and a fake environment. This is the
/// shared bridge used by the adapter wrappers to supply the real pair; tests
/// can continue calling the adapter resolvers without reading process state.
pub(crate) fn conventional_root_on_this_machine(
    conventional_root: fn(&Path, fn(&str) -> Option<String>) -> PathBuf,
) -> PathBuf {
    conventional_root(&home_dir(), machine_env)
}

pub const SOURCE_CLAUDE_CODE: &str = "claude-code";
pub const SOURCE_CODEX: &str = "codex";
pub const SOURCE_TRAJECTORY: &str = "trajectory";
pub const SOURCE_GEMINI_CLI: &str = "gemini-cli";
pub const SOURCE_CLINE: &str = "cline";
pub const SOURCE_OPENCODE: &str = "opencode";
pub const SOURCE_ANTIGRAVITY: &str = "antigravity";
pub const SOURCE_HERMES: &str = "hermes";
/// Built-in Near AI Gateway Chat (`gateway-chat`). Matches `[a-z0-9-]` as
/// required by [`trajectory::validate_source_name`].
pub const SOURCE_GATEWAY_CHAT: &str = "gateway-chat";

/// Alias kept for imported Antigravity trajectory conversations (`meta.source`
/// on staged trajectory files, K13). Now shares the same `"antigravity"` slug
/// as the native [`SOURCE_ANTIGRAVITY`] adapter.
pub const DECLARED_SOURCE_ANTIGRAVITY: &str = SOURCE_ANTIGRAVITY;

/// The protocol family a native source's own tool answers with by default,
/// before any Private AI redirection changes where a call actually goes.
///
/// `None` covers two different things a contributor should not be told
/// apart from a label: a tool this build does not recognise, and a tool
/// recognised but known to have no single default -- Cline and OpenCode both
/// let a person point at more than one provider from the start, so naming
/// one here would be a guess dressed as a fact.
///
/// This is a fixed fact about the released tool's OWN documented default,
/// checked once against that tool's docs and pinned here -- never a claim
/// this daemon probed, verified, or confirmed for the copy actually running
/// on this machine. A contributor who changed their Claude Code
/// configuration to answer somewhere else is not contradicted by this
/// table, because the table never claimed to have looked.
///
/// `DECLARED_SOURCE_ANTIGRAVITY` is keyed here too (K13), alongside the
/// adapter names: this function is reached by `declared_source` as well as
/// by `source` wherever a session's tool is displayed (see
/// `daemon::watcher::resolve_cwd` and `daemon::ipc::sessions_seen_per_project`),
/// and Antigravity's own documented default is the same Google family
/// Gemini CLI's is -- the two tools are still told apart by the distinct
/// string each one answers to, never merged into one row.
///
/// See [`vendor_label`] for the word this turns into, and
/// `trace_commons_contributor::harness_state::built_in_family` for the same question asked
/// about the two tools this daemon can also connect -- kept as a separate
/// table because its two keys (`"claude"`, `"codex"`) are IronWire's ids,
/// not these adapter names.
#[must_use]
pub fn source_default_family(source: &str) -> Option<&'static str> {
    match source {
        SOURCE_CLAUDE_CODE => Some("anthropic"),
        SOURCE_CODEX => Some("openai"),
        SOURCE_GEMINI_CLI => Some("google"),
        DECLARED_SOURCE_ANTIGRAVITY => Some("google"),
        _ => None,
    }
}

/// The display word for a protocol family, e.g. `"Anthropic"` for
/// `"anthropic"`.
///
/// Fixed English, and the ONLY place either surface below spells a vendor's
/// name: `discovery::describe` reaches it through [`source_default_family`],
/// and `daemon::harness::handle_list` reaches it through
/// `trace_commons_contributor::harness_state::built_in_family`, so the two surfaces cannot
/// drift into two different words for the same vendor.
#[must_use]
pub fn vendor_label(family: &str) -> Option<&'static str> {
    match family {
        "anthropic" => Some("Anthropic"),
        "openai" => Some("OpenAI"),
        "google" => Some("Google"),
        _ => None,
    }
}

/// The "answers at <vendor>" word for a discovered source, or `None` when
/// the tool has no fixed default -- see [`source_default_family`], which
/// decides that and is not a claim this daemon verified.
#[must_use]
pub fn source_answers_at(source: &str) -> Option<&'static str> {
    vendor_label(source_default_family(source)?)
}

#[derive(Debug, Clone)]
pub struct SessionRef {
    pub source: &'static str,
    /// What the transcript says it came from, when discovery already knows
    /// it. Display only.
    ///
    /// `source` above is the ADAPTER, and has to stay that way: it is how a
    /// ref is paired back to something that can load it (`source_for`), so
    /// a ref claiming `antigravity` there would name an adapter that does
    /// not exist. But the adapter is not always what a contributor is
    /// looking at. An imported Antigravity conversation is staged as a
    /// trajectory file and read by the `trajectory` adapter, so `list` and
    /// the picker called it `trajectory` -- a word for how it is stored,
    /// not for where it came from, and not the word the contributor typed
    /// to collect it.
    ///
    /// `None` means discovery has no cheap answer, not that there is none:
    /// an explicitly named `--trajectory` path is offered without a parse.
    /// Every display falls back to `source` in that case.
    pub declared_source: Option<String>,
    pub path: PathBuf,
    pub project: Option<String>, // basename only, never a full path
    pub cwd: Option<String>, // true working dir if cheaply known at discovery; used for --project matching, NEVER serialized
    pub started_at: Option<DateTime<Utc>>,
    /// The total bytes this ref will hash and load: one file for most
    /// sources, a session file plus its subagent transcripts for
    /// claude-code. The daemon's eligibility check keys size stability on
    /// this, so it must describe everything `load` reads -- a ref whose
    /// size covered only its primary file would report a group quiescent
    /// while a sibling transcript was still growing.
    pub size_bytes: u64,
    /// The most recent mtime across every file this ref covers, when the
    /// source knows it cheaply. `None` means "no group; stat `path`", which
    /// is what every single-file source reports.
    ///
    /// Same reason as `size_bytes`: quiescence is judged on the whole group
    /// or it is judged on nothing. `path` stays the primary file so the
    /// queue, the upload state, and `find_session` all keep addressing a
    /// ref by one stable path, which is exactly why the parent's own mtime
    /// cannot be the thing quiescence is measured against.
    pub group_modified_at: Option<DateTime<Utc>>,
    /// How many additional transcripts beyond the primary file this ref
    /// covers. Zero for every single-file source. Surfaced on the queue
    /// entry so a card covering a hundred delegated transcripts can say so
    /// -- that is material to the consent decision, not decoration.
    pub group_member_count: u32,
}

impl SessionRef {
    /// Which tool this session reads as: what it declares itself to be when
    /// discovery knows, and otherwise the adapter that found it.
    ///
    /// The one rule every display and per-tool count uses -- the CLI's
    /// session table, `list_projects.tools` (via the watcher's cwd cache)
    /// and the queue's `QueueEntry` label -- so an imported Antigravity
    /// conversation is `antigravity` everywhere, never `trajectory` on one
    /// surface. Never a substitute for `source` when pairing a ref back to
    /// an adapter.
    ///
    /// For a staged import this is self-declared: `meta.source` in a file
    /// anyone can drop into the staging directory, bounded by
    /// `validate_source_name` but not verified. A trajectory claiming
    /// `claude-code` is counted, and shown as answering at Anthropic, as
    /// Claude Code. The effect is local display only; nothing here decides
    /// routing, consent or upload on it.
    #[must_use]
    pub fn displayed_source(&self) -> &str {
        self.declared_source.as_deref().unwrap_or(self.source)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum SessionEventKind {
    User,
    Assistant,
    Reasoning,
    ToolCall,
    ToolResult,
    /// The default for the same reason `SessionTranscript`'s is an empty
    /// one: a step nobody has described yet is a step this crate makes no
    /// claim about, and `Opaque` is exactly that claim. Every other variant
    /// asserts something about what happened.
    #[default]
    Opaque,
}

/// The provider's complete usage report for one step, minus the input and
/// output counts that [`SessionEvent::token_counts`] already carries.
///
/// `model` is the id the provider itself named for this step, not the
/// session's declared model: a session can be served by more than one model
/// (a cheaper one for a side task), and pricing one step at another step's
/// rate is exactly the confidently wrong number this must never produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedBy {
    pub model: String,
    pub cache_read_tokens: u32,
    /// Cache writes are split by cache duration because they are priced
    /// differently -- see `trace_commons_contributor::pricing::TokenUsage`.
    pub cache_write_5m_tokens: u32,
    pub cache_write_1h_tokens: u32,
}

#[derive(Debug, Clone, Default)]
pub struct SessionEvent {
    pub kind: SessionEventKind,
    pub timestamp: Option<DateTime<Utc>>,
    pub content: Option<String>,
    pub structured: serde_json::Value, // Value::Null when absent
    pub tool_name: Option<String>,
    pub token_counts: Option<(u32, u32)>, // (input, output)
    /// What the provider said served this step, where the transcript records
    /// it completely enough to price. Together with `token_counts` this is
    /// what `trace_commons_contributor::pricing` needs; on its own it is not enough, and
    /// neither is `token_counts` on its own.
    ///
    /// Setting this is a claim by the adapter that it read the provider's
    /// whole usage report for the step -- every count below is a figure the
    /// transcript stated, not a zero stood in for a field that was missing.
    /// An adapter that cannot make that claim leaves this `None`, and the
    /// step goes unpriced rather than underpriced.
    ///
    /// Nothing here is serialized into an envelope. The price it yields is.
    pub served_by: Option<ServedBy>,
    /// The harness's own id for the call: `tool_use.id` in Claude Code,
    /// `call_id` in Codex, `id`/`tool_call_id` in a trajectory file. Set on
    /// both halves of a call so a result can be paired with the call it
    /// answers -- every adapter read these ids and threw them away, which
    /// left array order as the only pairing signal (issue #298).
    pub tool_call_id: Option<String>,
    /// Whether the step did what it was asked, where the transcript says so.
    /// `None` means the harness did not record an outcome, which is not the
    /// same as failure.
    pub success: Option<bool>,
}

/// Common event shapes without inferred provenance, usage, or outcomes.
///
/// Fields not supplied by the adapter remain absent. Adapters that record
/// additional structure, `served_by`, or `token_counts` construct those
/// events explicitly so the observed claims stay visible at the call site.
impl SessionEvent {
    /// A user turn: what they said, and when, if the transcript dated it.
    pub fn user(content: impl Into<String>, timestamp: Option<DateTime<Utc>>) -> Self {
        Self {
            kind: SessionEventKind::User,
            timestamp,
            content: Some(content.into()),
            ..Default::default()
        }
    }

    /// A record the adapter recognised but does not model. The record's own
    /// type name is kept as structure; its body deliberately is not.
    pub fn opaque(record_type: &str, timestamp: Option<DateTime<Utc>>) -> Self {
        Self {
            kind: SessionEventKind::Opaque,
            timestamp,
            structured: serde_json::json!({ "record_type": record_type }),
            ..Default::default()
        }
    }

    /// The answering half of a tool call. `success` is the harness's own
    /// verdict where it recorded one; `None` is not failure.
    pub fn tool_result(
        timestamp: Option<DateTime<Utc>>,
        content: Option<String>,
        tool_call_id: Option<String>,
        success: Option<bool>,
    ) -> Self {
        Self {
            kind: SessionEventKind::ToolResult,
            timestamp,
            content,
            tool_call_id,
            success,
            ..Default::default()
        }
    }
}

/// `Default` exists for tests that only care about one or two fields and
/// want to fill the rest with something rather than hand-write every field
/// every time -- see the `..Default::default()` construction pattern used
/// throughout this crate's test modules. A defaulted transcript (empty
/// events, no source, no session hash) is not a real session and must never
/// be treated as one in production code.
#[derive(Debug, Clone, Default)]
pub struct SessionTranscript {
    /// Provenance: the harness that produced this session. For the native
    /// adapters this equals the adapter name; for trajectory files it is the
    /// file's own `meta.source`, so a session normalized from OpenHands is
    /// attributed to OpenHands rather than to the trajectory reader.
    /// Distinct from `SessionRef.source`, which is the adapter routing key.
    pub source: Cow<'static, str>,
    pub agent_version: Option<String>,
    pub model: Option<String>,
    pub project: Option<String>, // basename
    pub cwd: Option<String>, // full path; used for redactor prefixes + hashing, NEVER serialized
    pub started_at: Option<DateTime<Utc>>,
    pub session_hash: String, // "sha256:<hex>" of raw file bytes
    /// The source's own identifier for this session -- the on-disk stem
    /// each adapter already resolves to address the session (the Claude
    /// Code session uuid, the Codex rollout filename, the trajectory file
    /// name). Flows unchanged onto the envelope's `conversation_id`:
    /// attribution only, never a gate or scoring input (issue #298 S4a).
    /// `None` when a source cannot resolve one.
    pub conversation_id: Option<String>,
    /// Validated identity supplied only by a native loader, never attribution/import metadata.
    pub source_session: Option<trace_commons_protocol::trace_contribution::SourceSessionIdentity>,
    pub events: Vec<SessionEvent>,
    /// How many delegated transcripts were merged into this one, and how
    /// many were left out because the group exceeded the raw byte budget.
    ///
    /// These are load-time facts, not discovery-time ones: they describe
    /// what `session_hash` actually covers. A dropped member means the
    /// contributor is being shown a deliberately trimmed conversation, so
    /// the count travels with the transcript onto the queue entry rather
    /// than being decided again at send time.
    pub subagent_count: u32,
    pub subagents_dropped: u32,
    /// Routing and cost data for the inference hops behind this session, when
    /// a local proxy recorded them and the session could be joined to them.
    ///
    /// Empty is the normal state, not a failure: most contributors run no
    /// proxy, and a session that predates one is only partly covered even
    /// where one exists. The transcript is the single carrier of everything
    /// the envelope builder needs, which is why this lives here rather than
    /// being threaded through the four builders separately.
    pub routing: Vec<crate::routing::RoutedExchange>,
    /// The final inference call's verbatim bodies, when the proxy captured
    /// them and they could be carried faithfully.
    ///
    /// `None` in every other case, which is nearly all of them:
    /// `capture.bodies` is off by default, and a call whose bodies cannot be
    /// carried byte-for-byte is refused rather than approximated. See
    /// [`crate::routing::attested`].
    ///
    /// `Arc` rather than an owned value because a transcript is cloned on
    /// the queue path and these bodies are the largest thing on it -- up to
    /// [`crate::routing::attested::MAX_ATTESTED_BODY_BYTES`] each. Cloning
    /// them per queue entry would multiply the daemon's peak by the queue
    /// depth.
    pub attested_call: Option<Arc<crate::routing::attested::AttestedCall>>,
    /// Why [`Self::attested_call`] is `None`, when something actually
    /// refused.
    ///
    /// The refusal used to be discarded the instant it was produced -- the
    /// overlay wrote `attested_final_call(..).ok()` -- and with it went the
    /// only place the expensive checks are ever paid for. A surface that
    /// wants to tell a contributor *why* a session cannot be sent would
    /// otherwise have to re-read and re-hash every captured body to find out,
    /// which is exactly the cost the cheap/expensive split exists to avoid.
    /// Keeping the answer that was already computed costs one `Option`.
    ///
    /// `None` beside a `None` [`Self::attested_call`] means nothing refused,
    /// because nothing ran: no body store is configured, or this transcript
    /// never went through the overlay at all. That is a different fact from a
    /// refusal and must not be read as one.
    ///
    /// Label-only, like the variant itself: it carries no path, digest or
    /// identifier. See [`crate::routing::attested::Unattestable`].
    pub attested_refusal: Option<crate::routing::attested::Unattestable>,
}

/// `Send + Sync` because the background daemon holds source adapters across
/// await points on a multi-threaded runtime. Every adapter is stateless --
/// each one holds only a root path -- so this costs nothing.
pub trait TraceSource: Send + Sync {
    fn name(&self) -> &'static str;
    fn discover(&self) -> anyhow::Result<Vec<SessionRef>>;
    fn load(&self, r: &SessionRef) -> anyhow::Result<SessionTranscript>;

    /// Discovery that opens no transcript, for the settlement estimate,
    /// which must resolve a folder's Never mode before it reads any of that
    /// folder's traces. A ref it returns carries a `cwd` only when the
    /// source knows it without reading transcript bytes (a sidecar, a
    /// directory name, a metadata row); otherwise `cwd` is `None` and the
    /// caller treats the project as unknown.
    ///
    /// Fails closed: the default finds nothing, so a source whose
    /// `discover` reads transcripts is never reached through here until it
    /// says how to discover without doing so.
    fn discover_unopened(&self) -> anyhow::Result<Vec<SessionRef>> {
        Ok(Vec::new())
    }

    /// Which session, if any, a changed filesystem path belongs to.
    ///
    /// Event-driven watching learns that *a path* moved and has to turn
    /// that into *a session* before anything can be scanned. The answer is
    /// source-specific -- a Codex rollout is its own session, a Claude Code
    /// transcript under `<uuid>/subagents/` belongs to the parent -- so it
    /// belongs here, beside `discover`, rather than in the daemon where it
    /// would have to re-derive each adapter's layout.
    ///
    /// Returns the session's stable address: the same `PathBuf` that
    /// `SessionRef::path` carries, so the queue, the upload state and a
    /// scoped scan all keep addressing a session by one path. `None` means
    /// the path is not part of any session this source owns.
    ///
    /// **This is fed paths that came from the operating system**, so it is
    /// an addressing surface, not a convenience. Every implementation must
    /// refuse a path that is not really inside the declared root -- `..`
    /// traversal and symlinks included -- and must be at least as strict as
    /// the adapter's own discovery: a mapping laxer than discovery would be
    /// a way to name a file the contributor never agreed to watch.
    ///
    /// The default answers `None`, which is the correct answer for a source
    /// that cannot map paths at all: the reconciliation sweep still finds
    /// its sessions, just on the slow path.
    fn session_for_path(&self, _path: &Path) -> Option<PathBuf> {
        None
    }

    /// The full `SessionRef` for the session a changed path belongs to.
    ///
    /// `session_for_path` answers *which* session; this answers *what it
    /// looks like right now* -- size, group mtime, cwd -- which is what a
    /// scoped scan needs before it can judge eligibility. Resolving the
    /// address and describing the session are separate steps on purpose:
    /// the address rule is shared with the daemon's bookkeeping, while this
    /// is the part that touches the disk.
    ///
    /// The ref MUST be identical to the one `discover` produces for the
    /// same session. A scoped scan and a full sweep that disagreed about a
    /// session's size or group mtime would reach different eligibility
    /// decisions for the same bytes, which is the drift event-driven
    /// watching exists to avoid rather than introduce. Implementations
    /// therefore share one ref-construction function with `discover` rather
    /// than building a second one.
    ///
    /// `Ok(None)` covers both "not a session" and "was a session, is now
    /// gone": these paths come from filesystem events, so a session
    /// deleted between the event and this lookup is an ordinary race and
    /// not a failure. Errors are reserved for I/O failures that are not
    /// "it is gone".
    ///
    /// The default resolves the address and then finds it in `discover`,
    /// which is correct for any source and costs a full scan -- so a source
    /// that maps paths should override it, and one that does not
    /// (`session_for_path` returning `None`) never reaches the scan at all.
    fn session_at(&self, path: &Path) -> anyhow::Result<Option<SessionRef>> {
        let Some(address) = self.session_for_path(path) else {
            return Ok(None);
        };
        Ok(self
            .discover()?
            .into_iter()
            .find(|candidate| candidate.path == address))
    }
}

/// `path` if it is a real file genuinely inside `root`, otherwise `None`.
///
/// The one containment check every adapter's `session_for_path` runs
/// before it applies its own layout rule. Three refusals, and all three
/// have already happened to this codebase's discovery walks:
///
/// - **Not under the root at all**, including anything reachable only by
///   `..`. Components are inspected rather than the string compared, so
///   `<root>/proj/../../etc/x.jsonl` is refused even though it is spelled
///   with the root as a prefix.
/// - **A symlink anywhere in the chain below the root.** Every intermediate
///   component must be a real directory and the leaf a real file, checked
///   with `symlink_metadata`, which does not follow. This is the same rule
///   `push_group_if_jsonl` and `group_members_for` already enforce with
///   `DirEntry::file_type` and `symlink_metadata`: a symlink planted under
///   a session root by any same-user process must not steer collection at
///   files elsewhere on disk.
/// - **Anything that is not a regular file**, so a directory event never
///   becomes a session address.
///
/// The root itself is deliberately not required to be a real directory: it
/// is what the contributor declared, and a declared root that happens to be
/// a symlink is their choice, made once and explicitly. What must not
/// happen is a path *below* it leaving it.
pub(crate) fn real_file_within_root(root: &Path, path: &Path) -> Option<PathBuf> {
    let relative = path.strip_prefix(root).ok()?;
    let mut walked = root.to_path_buf();
    let mut components = relative.components().peekable();
    let mut any = false;
    while let Some(component) = components.next() {
        let name = match component {
            Component::Normal(name) => name,
            // `.` is inert; everything else -- `..`, a root, a Windows
            // prefix -- means this path does not describe a location under
            // `root` even though it was spelled with it as a prefix.
            Component::CurDir => continue,
            _ => return None,
        };
        walked.push(name);
        let metadata = std::fs::symlink_metadata(&walked).ok()?;
        let last = components.peek().is_none();
        if last {
            if !metadata.is_file() {
                return None;
            }
        } else if !metadata.is_dir() {
            return None;
        }
        any = true;
    }
    // An empty relative path means `path` IS the root; a root is not a
    // session file.
    any.then_some(walked)
}

/// Hash raw session bytes as "sha256:<hex>".
pub fn session_hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    format!("sha256:{}", hex::encode(digest))
}

/// The same hash, accumulated a chunk at a time.
///
/// `session_hash` needs the whole file in memory, which is exactly what the
/// adapters stopped doing: a rollout can be hundreds of megabytes, and
/// holding one whole to hash it -- then again as a lossy `String` -- is what
/// made a first scan cost gigabytes of resident memory. Feeding the same
/// bytes in file order produces the identical digest, so a streaming loader
/// and a whole-file one agree on the session id.
#[derive(Default)]
pub struct SessionHasher(Sha256);

impl SessionHasher {
    pub fn new() -> Self {
        Self(Sha256::new())
    }

    /// Feed the next chunk. Callers must pass the file's bytes in order and
    /// unmodified, terminators included, or the digest will not match what
    /// `session_hash` would have produced for the same file.
    pub fn update(&mut self, chunk: &[u8]) {
        self.0.update(chunk);
    }

    pub fn finish(self) -> String {
        format!("sha256:{}", hex::encode(self.0.finalize()))
    }
}

/// Deterministic submission id derived from the session hash string.
pub fn submission_id_for(session_hash: &str) -> uuid::Uuid {
    uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, session_hash.as_bytes())
}

/// Deterministic pre-enrollment preview id derived from the session hash.
///
/// Real submission ids are UUIDv5. Preview ids use UUIDv8 with an explicit
/// domain separator, so the UUID version bits make the two namespaces
/// structurally disjoint even for the same session hash.
pub fn preview_submission_id_for(session_hash: &str) -> uuid::Uuid {
    let mut hasher = Sha256::new();
    hasher.update(b"trace-commons:unenrolled-preview:v1\0");
    hasher.update(session_hash.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes)
}

/// What is constructed for a source the contributor has never been asked
/// about.
///
/// The two answers are not a style choice. `Conventional` is what the
/// claude-code and codex adapters have always done, and the application
/// shells are stopped from reaching it by
/// `trace_commons_contributor::daemon::settings::roots_declared`; only
/// `trace-commons-contributor daemon`, which is somebody typing a command
/// on purpose, still gets those defaults. A source added AFTER those shells
/// shipped cannot rely on that gate -- every installed client declares
/// claude and codex and has no field for anything newer -- so it takes
/// `Nothing`, and an absent declaration constructs no adapter and scans no
/// directory. A contributor who wants it says so, either by declaring it or
/// by using the CLI, which asks for [`SourceRoots::conventional`]
/// explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Undeclared {
    Conventional,
    Nothing,
}

/// One native adapter's row in the registration table.
///
/// Adding an adapter is a new module, a name constant and a row here. It is
/// deliberately not a parameter on [`all_sources`]: a positional parameter
/// per source made adapter N+1 cost a signature change plus every call site
/// in the daemon, the watcher, the preview scheduler and the CLI, which is
/// the reason a harness nobody had written an adapter for stayed
/// unsupported.
struct SourceSpec {
    name: &'static str,
    /// The per-user store to use when the contributor has never been asked
    /// and the caller accepts conventional locations.
    conventional_root: Option<fn() -> PathBuf>,
    build: fn(PathBuf) -> Box<dyn TraceSource>,
    undeclared: Undeclared,
}

/// Every native adapter, in the order sources are offered.
static NATIVE_SOURCES: &[SourceSpec] = &[
    SourceSpec {
        name: SOURCE_OPENCODE,
        // Discovery offers this location; old undeclared desktop settings stay off.
        conventional_root: Some(|| {
            opencode_db::conventional_root(&home_dir(), machine_env).join("opencode.db")
        }),
        build: |path| Box::new(opencode::OpenCodeSource::new(path)),
        undeclared: Undeclared::Nothing,
    },
    SourceSpec {
        name: SOURCE_CLAUDE_CODE,
        conventional_root: Some(|| home_dir().join(".claude/projects")),
        build: |path| Box::new(claude_code::ClaudeCodeSource::new(path)),
        undeclared: Undeclared::Conventional,
    },
    SourceSpec {
        name: SOURCE_CODEX,
        conventional_root: Some(|| home_dir().join(".codex/sessions")),
        build: |path| Box::new(codex::CodexSource::new(path)),
        undeclared: Undeclared::Conventional,
    },
    SourceSpec {
        name: SOURCE_GEMINI_CLI,
        conventional_root: Some(gemini_cli::conventional_root_this_machine),
        build: |path| Box::new(gemini_cli::GeminiCliSource::new(path)),
        // See `Undeclared`: every desktop client that has already shipped
        // declares claude and codex and carries no gemini field, so an
        // absent declaration must construct nothing rather than fall back
        // to the contributor's real `~/.gemini`.
        undeclared: Undeclared::Nothing,
    },
    SourceSpec {
        name: SOURCE_CLINE,
        conventional_root: Some(cline::conventional_root_this_machine),
        build: |path| Box::new(cline::ClineSource::new(path)),
        // Same reasoning as Gemini: every shipped shell declares claude and
        // codex and carries no cline field, so an absent declaration must
        // construct nothing rather than watch the contributor's real
        // `~/.cline`.
        undeclared: Undeclared::Nothing,
    },
    SourceSpec {
        name: SOURCE_ANTIGRAVITY,
        conventional_root: Some(antigravity::conventional_root_this_machine),
        build: antigravity::AntigravitySource::for_declared_path,
        // Same fail-closed policy as Gemini and Cline: an absent declaration
        // constructs no adapter until the contributor explicitly enables it.
        undeclared: Undeclared::Nothing,
    },
];

/// Registered adapters, including sources with no conventional location.
pub(crate) fn registered_source_names() -> impl Iterator<Item = &'static str> {
    NATIVE_SOURCES.iter().map(|spec| spec.name)
}

/// Every source a contributor can declare in settings: the registered
/// native adapters, and the trajectory folder.
#[doc(hidden)]
pub fn declarable_source_names() -> impl Iterator<Item = &'static str> {
    registered_source_names().chain(std::iter::once(SOURCE_TRAJECTORY))
}

/// The subdirectory of the contributor state directory that trajectory
/// files may be staged in. Placing a file there IS the opt-in, which is why
/// nothing in it needs a name suffix.
pub const TRAJECTORY_STAGING_SUBDIR: &str = "trajectories";

/// Which trajectory files, if any, this caller wants read.
///
/// Trajectory has no conventional per-user store, so unlike the native
/// adapters it is not a row in `NATIVE_SOURCES`; it is asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TrajectorySelection {
    /// No trajectory source at all. What the daemon asks for: its working
    /// directory is whatever a service manager gave it and means nothing.
    #[default]
    None,
    /// Exactly this file or directory, named by the contributor with
    /// `--trajectory`. A file here that fails to parse is a hard error,
    /// because the contributor said it was a trajectory.
    Declared(PathBuf),
    /// Bounded auto-discovery: the working directory, suffix-gated, plus
    /// the state directory's staging folder. Never `$HOME` at large and
    /// never a recursive walk. A file that fails to parse is skipped here,
    /// because it never claimed to be a trajectory.
    Auto {
        working_dir: Option<PathBuf>,
        staging_dir: Option<PathBuf>,
    },
}

/// What the contributor said about one agent's session store.
///
/// The tri-state this replaces was `Option<PathBuf>`, where `None` had to
/// carry both "never asked" and "I don't use this agent" -- and the daemon
/// resolved that ambiguity by watching the real `~/.claude` or `~/.codex`
/// (`crate::source::all_sources`). So the one answer a privacy-conscious
/// contributor is most likely to give was the one answer that silently
/// scanned their work.
///
/// Serialized tagged rather than as a bare string, so `off` can never be
/// mistaken for a path and a future third state has somewhere to go:
///
/// ```json
/// "claude_source": { "mode": "watch", "path": "/Users/x/.claude/projects" }
/// "codex_source":  { "mode": "off" }
/// ```
///
/// Deliberately NOT a sentinel path (an empty directory, a temp dir, "/dev/null").
/// A sentinel that is a real filesystem location is a lie every later reader
/// has to decode, and it stops being true the moment somebody creates that
/// directory.
///
/// Defined here rather than in the contributor's `daemon::settings`, which
/// re-exports it, because [`SourceRoots`] is keyed on it and this crate
/// must not depend on the daemon.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SourceDeclaration {
    /// Watch this directory. The contributor chose it.
    Watch { path: PathBuf },
    /// The contributor said they do not use this agent. Nothing is watched
    /// for it, and there is no fallback.
    Off,
}

impl SourceDeclaration {
    /// The directory to watch, or `None` when the source is off.
    pub fn path(&self) -> Option<&std::path::Path> {
        match self {
            SourceDeclaration::Watch { path } => Some(path.as_path()),
            SourceDeclaration::Off => None,
        }
    }
}

/// What the contributor declared, keyed by adapter name.
///
/// Three states per source, and the difference between two of them is the
/// whole point:
///
/// - `Some(Watch { path })` -- watch that directory.
/// - `Some(Off)` -- no automatic discovery for this agent, with no
///   conventional-root fallback. Separately opted-in managed exports remain
///   eligible for the ordinary review pipeline. This is the state
///   that previously did not exist, and its absence is what made "I don't
///   use Codex" indistinguishable from "nobody has asked yet" and therefore
///   equal to watching the real `~/.codex`.
/// - absent -- never asked. What happens then is the adapter's own
///   [`Undeclared`] policy, not one rule for everybody.
#[derive(Clone, Default)]
pub struct SourceRoots {
    managed_opencode: Option<PathBuf>,
    managed_native: BTreeMap<&'static str, Vec<PathBuf>>,
    additional_native: BTreeMap<&'static str, Vec<PathBuf>>,
    declared: BTreeMap<&'static str, SourceDeclaration>,
    trajectory: TrajectorySelection,
    /// A routing overlay to attach to every adapter these roots build.
    /// `None` -- the majority case -- leaves adapters bare. Not `Debug`: a
    /// trait object can hold anything a proprietary ledger implementation
    /// wants, so `SourceRoots` implements `Debug` by hand below rather than
    /// deriving it and requiring `dyn RoutingLedger: Debug`.
    routing: Option<Arc<dyn crate::routing::RoutingLedger>>,
    /// Where the proxy keeps verbatim bodies, when this deployment carries
    /// the final call's bodies into a trace.
    ///
    /// A second switch beside `routing`, not a consequence of it. A routing
    /// ledger carries metadata about calls; this carries the calls' content,
    /// and the two must be separately decidable -- a contributor who wants
    /// cost attribution has not thereby agreed to publish a prompt.
    attested_bodies_dir: Option<PathBuf>,
}

impl std::fmt::Debug for SourceRoots {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SourceRoots")
            .field("declared", &self.declared)
            .field("trajectory", &self.trajectory)
            .field("routing", &self.routing.is_some())
            // Presence, never the path: this is a local filesystem location
            // and `Debug` output is a place log lines come from.
            .field("attested_bodies", &self.attested_bodies_dir.is_some())
            .finish()
    }
}

impl SourceRoots {
    /// Add a launched native profile's transcript directory under the same
    /// per-tool declaration. Off remains authoritative; this grants no upload
    /// permission and does not enable proxy body capture.
    pub fn with_additional_native_root(mut self, name: &'static str, root: PathBuf) -> Self {
        if matches!(name, SOURCE_CLAUDE_CODE | SOURCE_CODEX) {
            let paths = self.additional_native.entry(name).or_default();
            paths.push(root);
            paths.sort();
            paths.dedup();
        }
        self
    }

    /// Explicit per-session exports do not enable broad native discovery.
    pub fn with_managed_native_root(mut self, name: &'static str, root: PathBuf) -> Self {
        if matches!(name, SOURCE_CLAUDE_CODE | SOURCE_CODEX | SOURCE_OPENCODE) && root.is_dir() {
            let paths = self.managed_native.entry(name).or_default();
            paths.push(root);
            paths.sort();
            paths.dedup();
        }
        self
    }

    /// Only exports explicitly requested at managed launch enter this folder.
    pub fn with_managed_opencode(mut self, root: PathBuf) -> Self {
        if root.is_dir() {
            self.managed_opencode = Some(root);
        }
        self
    }

    /// What each source these roots build reads from: its name and the root
    /// `all_sources` would give it. For the daemon's automatic grant, which
    /// records what is on disk per source, so a harness connected after the
    /// grant, or pointed at another root, is recorded before it can arm
    /// anything. Sources `all_sources` would not build are absent.
    pub fn source_identities(&self) -> BTreeMap<&'static str, String> {
        let mut out = BTreeMap::new();
        for spec in NATIVE_SOURCES {
            let root = match self.declared.get(spec.name) {
                Some(SourceDeclaration::Off) => None,
                Some(SourceDeclaration::Watch { path }) => Some(path.clone()),
                None => match spec.undeclared {
                    Undeclared::Conventional => spec.conventional_root.map(|root| root()),
                    Undeclared::Nothing => None,
                },
            };
            if let Some(root) = root {
                let mut identity = root.to_string_lossy().to_string();
                if let Some(additional) = self.additional_native.get(spec.name) {
                    identity.push_str(&format!(" additional:{additional:?}"));
                }
                out.insert(spec.name, identity);
            }
        }
        for (name, paths) in &self.managed_native {
            for path in paths {
                out.entry(name)
                    .or_default()
                    .push_str(&format!(" managed:{}", path.to_string_lossy()));
            }
        }
        if let Some(managed) = &self.managed_opencode {
            let identity = out.entry(SOURCE_OPENCODE).or_default();
            identity.push_str(&format!(" managed:{}", managed.to_string_lossy()));
        }
        let trajectory = match &self.trajectory {
            TrajectorySelection::None => None,
            TrajectorySelection::Declared(path) => Some(path.to_string_lossy().to_string()),
            TrajectorySelection::Auto {
                working_dir,
                staging_dir,
            } => Some(format!(
                "{:?} {:?}",
                working_dir.as_deref(),
                staging_dir.as_deref()
            )),
        };
        let trajectory = match (trajectory, self.declared_trajectory_folder()) {
            (Some(root), Some(folder)) => Some(format!("{root} {}", folder.to_string_lossy())),
            (None, Some(folder)) => Some(folder.to_string_lossy().to_string()),
            (root, None) => root,
        };
        if let Some(root) = trajectory {
            out.insert(SOURCE_TRAJECTORY, root);
        }
        out
    }

    /// For each declared Claude Code or Codex home whose store the tool has
    /// not made yet ([`discovery::store_to_come`]): that store, and the
    /// identity [`Self::source_identities`] will give the source once the
    /// store is made and the home is read there. The daemon's automatic
    /// grant records the home under this identity too, so the home and its
    /// store are one source (owner decision 2026-11-18). Every other source
    /// is absent.
    pub fn stores_to_come(&self) -> BTreeMap<&'static str, (PathBuf, String)> {
        let identities = self.source_identities();
        let mut out = BTreeMap::new();
        for spec in NATIVE_SOURCES {
            let Some(SourceDeclaration::Watch { path }) = self.declared.get(spec.name) else {
                continue;
            };
            let Some(store) = discovery::store_to_come(spec.name, path) else {
                continue;
            };
            let root = path.to_string_lossy();
            let Some(rest) = identities
                .get(spec.name)
                .and_then(|identity| identity.strip_prefix(root.as_ref()))
            else {
                continue;
            };
            let identity = format!("{}{rest}", store.to_string_lossy());
            out.insert(spec.name, (store, identity));
        }
        out
    }

    /// The trajectory folder the contributor declared, read alongside
    /// whatever [`TrajectorySelection`] this root set carries. `Off` and
    /// absent both add nothing: there is no conventional trajectory store.
    fn declared_trajectory_folder(&self) -> Option<&Path> {
        match self.declared.get(SOURCE_TRAJECTORY) {
            Some(SourceDeclaration::Watch { path }) => Some(path),
            Some(SourceDeclaration::Off) | None => None,
        }
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Attach a routing ledger, so every source built from these roots
    /// carries the routing overlay. `None` leaves sources bare -- the
    /// majority case.
    pub fn with_routing(mut self, ledger: Option<Arc<dyn crate::routing::RoutingLedger>>) -> Self {
        self.routing = ledger;
        self
    }

    /// Also carry the final inference call's verbatim bodies, read from the
    /// proxy's body store at `dir`.
    ///
    /// Has no effect without a routing ledger: the bodies are located through
    /// the rows the ledger joined to the session, so there is nothing to read
    /// without one.
    #[must_use]
    pub fn with_attested_bodies(mut self, dir: Option<PathBuf>) -> Self {
        self.attested_bodies_dir = dir;
        self
    }

    /// Whether a routing ledger is attached. Test-only: production code has
    /// no reason to branch on this, only to build sources from it, but a
    /// test pinning "nothing attaches a ledger yet" needs to see the field
    /// without constructing a session to prove it indirectly.
    ///
    /// Public but hidden only because those tests live in the contributor
    /// crate since the parsers moved here, and a dependency is never built
    /// with `cfg(test)`.
    #[doc(hidden)]
    pub fn is_routed(&self) -> bool {
        self.routing.is_some()
    }

    /// Record what the contributor said about one source. `None` leaves it
    /// undeclared rather than declaring it off -- they are different
    /// answers.
    pub fn declare(mut self, name: &'static str, declaration: Option<SourceDeclaration>) -> Self {
        match declaration {
            Some(d) => {
                self.declared.insert(name, d);
            }
            None => {
                self.declared.remove(name);
            }
        }
        self
    }

    pub fn with_trajectory(mut self, trajectory: TrajectorySelection) -> Self {
        self.trajectory = trajectory;
        self
    }

    /// Whether this source has been asked about at all.
    pub fn is_declared(&self, name: &str) -> bool {
        self.declared.contains_key(name)
    }

    /// Whether the contributor declared this source `Off`: an explicit "do
    /// not read", which every caller that widens the declared set (the
    /// settlement estimate's conventional roots) must still honour.
    pub fn is_off(&self, name: &str) -> bool {
        matches!(self.declared.get(name), Some(SourceDeclaration::Off))
    }

    /// The trajectory scope this root set carries.
    ///
    /// Read by callers that need to assert WHICH scope is in play, not
    /// merely that a trajectory source was constructed: the daemon takes
    /// the staging directory and deliberately not the working directory,
    /// and `all_sources` collapses both into the same source type.
    pub fn trajectory_selection(&self) -> &TrajectorySelection {
        &self.trajectory
    }

    /// Every native store at its conventional per-user location, declared
    /// explicitly.
    ///
    /// This is the CLI's answer, and it is spelled as a declaration rather
    /// than left to the undeclared fallback so that "the CLI keeps its
    /// defaults" is a decision one caller makes out loud, not a property a
    /// new adapter silently inherits.
    pub fn conventional() -> Self {
        let mut roots = Self::new();
        for spec in NATIVE_SOURCES {
            let Some(conventional_root) = spec.conventional_root else {
                continue;
            };
            roots = roots.declare(
                spec.name,
                Some(SourceDeclaration::Watch {
                    path: conventional_root(),
                }),
            );
        }
        roots
    }
}

/// Whether an *undeclared* source scans the contributor's conventional
/// location, by adapter name.
///
/// The settings screen has to say what an absent declaration actually does,
/// and that answer is per-adapter ([`Undeclared`]) rather than one rule for
/// everybody. Read off [`NATIVE_SOURCES`] rather than restated in
/// `trace_commons_contributor::source_copy`, so the sentence cannot come to disagree with the
/// table that decides it. An unknown name reads as `false`: this build
/// constructs no adapter for it, so nothing is scanned.
#[must_use]
pub fn undeclared_scans_conventional(name: &str) -> bool {
    NATIVE_SOURCES
        .iter()
        .any(|spec| spec.name == name && matches!(spec.undeclared, Undeclared::Conventional))
}

/// Construct the set of available `TraceSource` adapters from what the
/// contributor declared.
///
/// See [`SourceRoots`] for the three declaration states and [`Undeclared`]
/// for what an absent one means, which is per-adapter.
pub fn all_sources(roots: &SourceRoots) -> Vec<Box<dyn TraceSource>> {
    let mut sources: Vec<Box<dyn TraceSource>> = Vec::new();

    for spec in NATIVE_SOURCES {
        if spec.name == SOURCE_OPENCODE {
            let mut opencode_sources: Vec<Box<dyn TraceSource>> = Vec::new();
            if let Some(managed) = &roots.managed_opencode {
                let source = match roots.declared.get(spec.name) {
                    Some(SourceDeclaration::Watch { path }) => {
                        opencode::OpenCodeSource::new(path.clone()).also_managed(managed.clone())
                    }
                    _ => opencode::OpenCodeSource::managed(managed.clone()),
                };
                opencode_sources.push(Box::new(source));
            } else if let Some(SourceDeclaration::Watch { path }) = roots.declared.get(spec.name) {
                opencode_sources.push(Box::new(opencode::OpenCodeSource::new(path.clone())));
            }
            if let Some(managed_dbs) = roots.managed_native.get(spec.name) {
                for dir in managed_dbs {
                    let db = dir.join("opencode.db");
                    if db.is_file() {
                        opencode_sources.push(Box::new(opencode::OpenCodeSource::new(db)));
                    }
                }
            }
            match opencode_sources.len() {
                0 => {}
                1 => sources.push(opencode_sources.remove(0)),
                _ => sources.push(Box::new(multi_root::MultiRootSource::new(
                    spec.name,
                    opencode_sources,
                ))),
            }
            continue;
        }
        let primary = match roots.declared.get(spec.name) {
            Some(SourceDeclaration::Off) => None,
            Some(SourceDeclaration::Watch { path }) => Some(path.clone()),
            None => match spec.undeclared {
                Undeclared::Conventional => spec.conventional_root.map(|root| root()),
                Undeclared::Nothing => None,
            },
        };
        let mut paths = primary.into_iter().collect::<Vec<_>>();
        if !paths.is_empty() {
            if let Some(additional) = roots.additional_native.get(spec.name) {
                paths.extend(additional.iter().cloned());
            }
        }
        if let Some(managed) = roots.managed_native.get(spec.name) {
            paths.extend(managed.iter().cloned());
        }
        paths.sort();
        paths.dedup();
        match paths.len() {
            0 => {}
            1 => sources.push((spec.build)(paths.remove(0))),
            _ => sources.push(Box::new(multi_root::MultiRootSource::new(
                spec.name,
                paths.into_iter().map(spec.build).collect(),
            ))),
        }
    }

    let selected = match &roots.trajectory {
        TrajectorySelection::None => None,
        TrajectorySelection::Declared(path) => {
            Some(trajectory::TrajectorySource::new(path.clone()))
        }
        TrajectorySelection::Auto {
            working_dir,
            staging_dir,
        } => Some(trajectory::TrajectorySource::auto(
            working_dir.clone(),
            staging_dir.clone(),
        )),
    };
    // A declared trajectory folder joins the SAME source rather than a
    // second one: two sources both named `trajectory` would make a by-name
    // lookup answer for whichever came first.
    let trajectory = match (selected, roots.declared_trajectory_folder()) {
        (Some(source), Some(folder)) => Some(source.also_declared(folder.to_path_buf())),
        (None, Some(folder)) => Some(trajectory::TrajectorySource::new(folder.to_path_buf())),
        (source, None) => source,
    };
    if let Some(source) = trajectory {
        sources.push(Box::new(source));
    }

    // One insertion point for the whole overlay. Without a declared proxy the
    // adapters are returned bare, which is the majority case and costs one
    // branch.
    let Some(routing) = roots.routing.clone() else {
        return sources;
    };
    sources
        .into_iter()
        .map(|source| {
            Box::new(
                crate::routing::enriched::RoutingEnrichedSource::new(source, Arc::clone(&routing))
                    .with_attested_bodies(roots.attested_bodies_dir.clone()),
            ) as Box<dyn TraceSource>
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A declared home with no store yet names the identity the source
    /// will have once the store is made and the home is read there, the
    /// grant's carry-over (owner decision 2026-11-18). A home with its
    /// store, a store declared as itself, and an undeclared source name
    /// none.
    #[test]
    fn a_home_without_its_store_names_the_identity_its_store_will_have() {
        let dir = tempfile::tempdir().unwrap();
        let claude_home = dir.path().join("claude-home");
        let codex_store = dir.path().join("codex").join("sessions");
        std::fs::create_dir_all(&claude_home).unwrap();
        std::fs::create_dir_all(&codex_store).unwrap();
        let declared = |claude: PathBuf| {
            SourceRoots::new()
                .declare(
                    SOURCE_CLAUDE_CODE,
                    Some(SourceDeclaration::Watch { path: claude }),
                )
                .declare(
                    SOURCE_CODEX,
                    Some(SourceDeclaration::Watch {
                        path: codex_store.clone(),
                    }),
                )
                .declare(SOURCE_GEMINI_CLI, None)
        };
        let before = declared(claude_home.clone());
        let to_come = before.stores_to_come();
        assert_eq!(to_come.len(), 1, "{to_come:?}");
        let (store, identity) = to_come[SOURCE_CLAUDE_CODE].clone();
        assert_eq!(store, claude_home.join("projects"));
        assert_ne!(
            Some(&identity),
            before.source_identities().get(SOURCE_CLAUDE_CODE)
        );

        std::fs::create_dir(&store).unwrap();
        let after = declared(discovery::declared_store(SOURCE_CLAUDE_CODE, &claude_home));
        assert_eq!(after.source_identities()[SOURCE_CLAUDE_CODE], identity);
        assert!(after.stores_to_come().is_empty());
    }

    #[test]
    fn additional_native_roots_share_one_adapter_and_keep_off_authoritative() {
        for name in [SOURCE_CLAUDE_CODE, SOURCE_CODEX] {
            let dir = tempfile::tempdir().unwrap();
            let primary = dir.path().join("primary");
            let managed = dir.path().join("managed");
            for root in [&primary, &managed] {
                let folder = root.join("project");
                std::fs::create_dir_all(&folder).unwrap();
                let file = if name == SOURCE_CODEX {
                    "rollout-native.jsonl"
                } else {
                    "native.jsonl"
                };
                std::fs::write(folder.join(file), "{\"type\":\"user\",\"cwd\":\"/project\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n").unwrap();
            }
            let roots = SourceRoots::new()
                .declare(name, Some(SourceDeclaration::Watch { path: primary }))
                .with_additional_native_root(name, managed.clone());
            let sources = all_sources(&roots);
            let selected: Vec<_> = sources
                .iter()
                .filter(|source| source.name() == name)
                .collect();
            assert_eq!(selected.len(), 1);
            let source = selected[0];
            let found = source.discover().unwrap();
            assert_eq!(found.len(), 2);
            assert_eq!(source.discover_unopened().unwrap().len(), 2);
            for session in found {
                assert_eq!(
                    source.session_for_path(&session.path),
                    Some(session.path.clone())
                );
                assert_eq!(
                    source.session_at(&session.path).unwrap().unwrap().path,
                    session.path
                );
                assert_eq!(source.load(&session).unwrap().source, name);
            }
            let without = SourceRoots::new().declare(name, roots.declared.get(name).cloned());
            assert_ne!(
                roots.source_identities().get(name),
                without.source_identities().get(name)
            );
            let off = roots.declare(name, Some(SourceDeclaration::Off));
            assert!(!all_sources(&off).iter().any(|source| source.name() == name));
            assert!(!off.source_identities().contains_key(name));
        }
    }

    /// The streaming hash and the whole-file hash must agree.
    ///
    /// They name the same thing -- the session id every receipt, dedup check
    /// and prior-upload record is keyed on. If chunking changed the digest,
    /// every already-uploaded session would look new the day a loader
    /// started streaming, and the queue would re-offer the entire corpus.
    #[test]
    fn the_streaming_hash_matches_the_whole_file_hash() {
        let body: Vec<u8> = (0..40_000u32)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();

        for chunk in [1usize, 7, 512, 8192] {
            let mut hasher = SessionHasher::new();
            for part in body.chunks(chunk) {
                hasher.update(part);
            }
            assert_eq!(
                hasher.finish(),
                session_hash(&body),
                "chunking at {chunk} bytes changed the digest"
            );
        }
    }

    /// K5: every directory-backed source reports an unreadable root as a
    /// failed discovery, not as an empty one, and a missing root as empty.
    /// See `read_dir_for_discovery`.
    #[test]
    #[cfg(unix)]
    fn every_source_fails_discovery_on_an_unreadable_root() {
        use std::os::unix::fs::PermissionsExt;
        let makers: Vec<(&str, fn(PathBuf) -> Box<dyn TraceSource>)> = vec![
            ("cline", |r| Box::new(cline::ClineSource::new(r))),
            ("gemini-cli", |r| {
                Box::new(gemini_cli::GeminiCliSource::new(r))
            }),
            ("opencode", |r| Box::new(opencode::OpenCodeSource::new(r))),
            ("codex", |r| Box::new(codex::CodexSource::new(r))),
        ];
        for (name, make) in makers {
            let dir = tempfile::tempdir().unwrap();
            assert!(
                make(dir.path().join("absent"))
                    .discover()
                    .unwrap()
                    .is_empty(),
                "{name}: a missing root is empty"
            );
            let root = dir.path().join("root");
            std::fs::create_dir_all(&root).unwrap();
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o000)).unwrap();
            let bound = std::fs::read_dir(&root).is_err();
            let result = make(root.clone()).discover();
            std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
            if !bound {
                eprintln!("permission bits do not bind for this user; probe skipped");
                return;
            }
            assert!(
                result.is_err(),
                "{name}: an unreadable root must fail discovery, got {:?}",
                result.map(|r| r.len())
            );
        }
    }

    fn watch(path: &str) -> Option<SourceDeclaration> {
        Some(SourceDeclaration::Watch {
            path: PathBuf::from(path),
        })
    }

    /// The fail-open this slice closes, stated as a test.
    ///
    /// "I don't use Codex" used to be spelled `codex_root: None`, which
    /// `all_sources` turned into `~/.codex/sessions`. On a real machine that
    /// is thousands of session files the contributor never agreed to.
    #[test]
    fn a_source_declared_off_is_not_constructed_at_all() {
        let sources = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, watch("/declared/claude"))
                .declare(SOURCE_CODEX, Some(SourceDeclaration::Off)),
        );
        let names: Vec<&str> = sources.iter().map(|s| s.name()).collect();
        assert_eq!(
            names,
            vec![SOURCE_CLAUDE_CODE],
            "a source declared off must produce no adapter, and therefore \
             nothing that can discover or read a file"
        );
    }

    #[test]
    fn both_declared_off_watches_nothing() {
        let sources = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, Some(SourceDeclaration::Off))
                .declare(SOURCE_CODEX, Some(SourceDeclaration::Off)),
        );
        assert!(
            sources.is_empty(),
            "declaring every source off is a legitimate answer and must \
             watch nothing, not fall back to everything"
        );
    }

    /// A minimal, real Claude Code session file: one line, one project dir.
    /// Mirrors the record shape `claude_code.rs`'s own fixtures use, so this
    /// is a real adapter round trip (discover + load), not a stub.
    fn claude_code_fixture(session: &str) -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let project_dir = root.path().join("-Users-testuser-code-myproj");
        std::fs::create_dir_all(&project_dir).unwrap();
        let file = project_dir.join(format!("{session}.jsonl"));
        std::fs::write(
            &file,
            format!(
                "{{\"type\":\"user\",\"cwd\":\"/Users/testuser/code/myproj\",\
                 \"sessionId\":\"{session}\",\
                 \"message\":{{\"role\":\"user\",\"content\":\"hi\"}}}}\n"
            ),
        )
        .unwrap();
        (root, file)
    }

    #[test]
    fn without_a_declared_proxy_the_adapters_are_returned_bare() {
        // "Bare" has to be observed, not assumed from an empty source list --
        // the old version of this test declared both sources Off and checked
        // `is_empty()`, which passes whether or not the decoration branch
        // exists and never actually looks at a returned source.
        //
        // Declare one real source and load a real session through it twice:
        // once with no proxy declared, once with a proxy declared whose
        // ledger holds an exchange for exactly that session. `load` is the
        // only place a `RoutingEnrichedSource` differs observably from its
        // inner adapter -- it overwrites `transcript.routing` from the
        // ledger. So the routing-declared case must come back non-empty
        // (proving the wrapper ran and can see this session) while the
        // no-proxy case must come back empty -- proving only that no overlay
        // is attached in the bare case, not that the returned source is some
        // different concrete type: a wrapper over an empty ledger would pass
        // this half identically. The contrast with the wrapped arm below is
        // what actually carries the test.
        let session = "33333333-3333-3333-3333-333333333333";
        let (root, _file) = claude_code_fixture(session);
        let root_path = root.path().to_str().unwrap();

        let bare_sources = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, watch(root_path))
                .declare(SOURCE_CODEX, Some(SourceDeclaration::Off)),
        );
        assert_eq!(bare_sources.len(), 1);
        let bare_refs = bare_sources[0].discover().expect("discover succeeds");
        assert_eq!(
            bare_refs.len(),
            1,
            "fixture must produce exactly one session"
        );
        let bare_transcript = bare_sources[0].load(&bare_refs[0]).expect("load succeeds");
        assert!(
            bare_transcript.routing.is_empty(),
            "without a declared proxy the returned source must not attach \
             any routing overlay"
        );

        let ledger: Arc<dyn crate::routing::RoutingLedger> =
            Arc::new(crate::routing::FixedLedger::new(vec![
                crate::routing::RoutedExchange {
                    id: None,
                    started_at: chrono::Utc::now(),
                    client_session_id: Some(session.to_string()),
                    total_ms: Some(1200),
                    facade: "anthropic".to_string(),
                    backend: "claude-sub".to_string(),
                    requested_model: None,
                    served_model: None,
                    upstream_id: None,
                    request_sha256: None,
                    response_sha256: None,
                    body_ref: None,
                    rung: "same_model".to_string(),
                    attempts: 1,
                    input_tokens: Some(1000),
                    cache_read_tokens: None,
                    cache_write_tokens: None,
                    output_tokens: Some(200),
                    cost_usd: Some(0.02),
                    status: 200,
                    ..Default::default()
                },
            ]));
        let wrapped_sources = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, watch(root_path))
                .declare(SOURCE_CODEX, Some(SourceDeclaration::Off))
                .with_routing(Some(ledger)),
        );
        assert_eq!(wrapped_sources.len(), 1);
        let wrapped_refs = wrapped_sources[0].discover().expect("discover succeeds");
        let wrapped_transcript = wrapped_sources[0]
            .load(&wrapped_refs[0])
            .expect("load succeeds");
        assert_eq!(
            wrapped_transcript.routing.len(),
            1,
            "with a declared proxy the same session must come back enriched"
        );
    }

    #[test]
    fn a_declared_proxy_decorates_every_adapter_without_adding_one() {
        let ledger: Arc<dyn crate::routing::RoutingLedger> =
            Arc::new(crate::routing::FixedLedger::new(Vec::new()));
        let bare =
            all_sources(&SourceRoots::new().declare(SOURCE_CLAUDE_CODE, watch("/declared/claude")))
                .len();
        let wrapped = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, watch("/declared/claude"))
                .with_routing(Some(ledger)),
        )
        .len();
        assert_eq!(bare, wrapped, "decorating must not add or drop a source");
    }

    #[test]
    fn off_never_reaches_the_conventional_location() {
        // Pinned separately from the count above: the failure mode that
        // matters is not "an extra adapter appeared", it is "an adapter
        // appeared pointing at the contributor's real home directory".
        let home = super::home_dir();
        for sources in [
            all_sources(
                &SourceRoots::new()
                    .declare(SOURCE_CLAUDE_CODE, Some(SourceDeclaration::Off))
                    .declare(SOURCE_CODEX, Some(SourceDeclaration::Off)),
            ),
            all_sources(
                &SourceRoots::new()
                    .declare(SOURCE_CLAUDE_CODE, Some(SourceDeclaration::Off))
                    .declare(SOURCE_CODEX, watch("/declared/codex")),
            ),
        ] {
            for source in &sources {
                assert_ne!(
                    source.name(),
                    SOURCE_CLAUDE_CODE,
                    "claude was declared off; no claude adapter may exist, \
                     least of all one rooted at {}",
                    home.join(".claude/projects").display()
                );
            }
        }
    }

    #[test]
    fn never_asked_still_defaults_so_the_cli_is_unaffected() {
        // The application shells cannot reach this: roots_declared() gates
        // them. The CLI can, and deliberately keeps its defaults.
        let sources = all_sources(&SourceRoots::new());
        let names: Vec<&str> = sources.iter().map(|s| s.name()).collect();
        assert_eq!(names, vec![SOURCE_CLAUDE_CODE, SOURCE_CODEX]);
    }

    /// The A2 rule, stated as a test.
    ///
    /// Every desktop client that has already shipped declares claude and
    /// codex and has no gemini field at all. If an absent gemini
    /// declaration fell back to the conventional store the way an absent
    /// claude one does, the next release of those clients would start
    /// reading `~/.gemini` on machines whose owner was never asked.
    #[test]
    fn an_absent_gemini_declaration_constructs_no_adapter() {
        for roots in [
            SourceRoots::new(),
            SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, watch("/declared/claude"))
                .declare(SOURCE_CODEX, watch("/declared/codex")),
        ] {
            assert!(
                !all_sources(&roots)
                    .iter()
                    .any(|s| s.name() == SOURCE_GEMINI_CLI),
                "an undeclared gemini source must construct nothing, not \
                 fall back to {}",
                gemini_cli::conventional_root_this_machine().display()
            );
        }

        assert!(
            !all_sources(
                &SourceRoots::new().declare(SOURCE_GEMINI_CLI, Some(SourceDeclaration::Off))
            )
            .iter()
            .any(|s| s.name() == SOURCE_GEMINI_CLI),
            "and declaring it off must not construct one either"
        );
    }

    /// A declared gemini root IS watched, and the CLI -- which declares
    /// every conventional store explicitly rather than relying on the
    /// undeclared fallback -- gets one too.
    #[test]
    fn a_declared_gemini_root_is_watched_and_the_cli_declares_one() {
        let sources = all_sources(
            &SourceRoots::new()
                .declare(SOURCE_CLAUDE_CODE, Some(SourceDeclaration::Off))
                .declare(SOURCE_CODEX, Some(SourceDeclaration::Off))
                .declare(SOURCE_GEMINI_CLI, watch("/declared/gemini")),
        );
        let names: Vec<&str> = sources.iter().map(|s| s.name()).collect();
        assert_eq!(names, vec![SOURCE_GEMINI_CLI]);

        let names: Vec<&str> = all_sources(&SourceRoots::conventional())
            .iter()
            .map(|s| s.name())
            .collect();
        assert_eq!(
            names,
            vec![
                SOURCE_OPENCODE,
                SOURCE_CLAUDE_CODE,
                SOURCE_CODEX,
                SOURCE_GEMINI_CLI,
                SOURCE_CLINE,
                SOURCE_ANTIGRAVITY,
            ],
            "adding an adapter to the table must reach the CLI without a \
             call-site change"
        );
    }

    /// Cline shipped after Gemini did and on the same terms: no shell
    /// carries a cline field, so an absent declaration constructs nothing.
    #[test]
    fn an_undeclared_cline_source_constructs_nothing() {
        let roots = SourceRoots::new();
        let names: Vec<&str> = all_sources(&roots).iter().map(|s| s.name()).collect();
        assert!(!names.contains(&SOURCE_CLINE), "{names:?}");
        let roots = roots.declare(SOURCE_CLINE, watch("/declared/cline"));
        let names: Vec<&str> = all_sources(&roots).iter().map(|s| s.name()).collect();
        assert!(names.contains(&SOURCE_CLINE), "{names:?}");
    }

    /// Trajectory is asked for, never inferred: the daemon's working
    /// directory is whatever a service manager handed it.
    #[test]
    fn the_trajectory_source_is_only_constructed_when_it_is_asked_for() {
        let has_trajectory = |roots: &SourceRoots| {
            all_sources(roots)
                .iter()
                .any(|s| s.name() == SOURCE_TRAJECTORY)
        };
        assert!(!has_trajectory(&SourceRoots::new()));
        assert!(has_trajectory(&SourceRoots::new().with_trajectory(
            TrajectorySelection::Declared(PathBuf::from("/some/run.jsonl"))
        )));
        assert!(has_trajectory(&SourceRoots::new().with_trajectory(
            TrajectorySelection::Auto {
                working_dir: Some(PathBuf::from("/some/project")),
                staging_dir: None,
            }
        )));
    }

    /// K13: Antigravity's declared source answers at its own vendor word,
    /// distinct from the adapter that happens to store an imported
    /// conversation.
    #[test]
    fn antigravity_answers_at_google_under_its_own_declared_source() {
        assert_eq!(
            source_answers_at(DECLARED_SOURCE_ANTIGRAVITY),
            Some("Google"),
            "an imported Antigravity conversation must name its own vendor, \
             not fall through to None"
        );
        // Sharing a vendor family with gemini-cli must not collapse the two
        // into one tool: each is still looked up by its own distinct string.
        assert_eq!(source_answers_at(SOURCE_GEMINI_CLI), Some("Google"));
        assert_ne!(
            DECLARED_SOURCE_ANTIGRAVITY, SOURCE_GEMINI_CLI,
            "the two tools must remain distinct strings even though they \
             answer at the same vendor"
        );
    }

    #[test]
    fn session_hash_is_prefixed_and_deterministic() {
        let h = session_hash(b"abc");
        assert!(h.starts_with("sha256:"));
        assert_eq!(h, session_hash(b"abc"));
        assert_ne!(h, session_hash(b"abd"));
    }

    #[test]
    fn submission_id_is_deterministic_per_session() {
        let a = submission_id_for("sha256:aa");
        assert_eq!(a, submission_id_for("sha256:aa"));
        assert_ne!(a, submission_id_for("sha256:bb"));
    }

    #[test]
    fn preview_ids_are_deterministic_and_disjoint_from_submission_ids() {
        let preview = preview_submission_id_for("sha256:aa");
        assert_eq!(preview, preview_submission_id_for("sha256:aa"));
        assert_ne!(preview, preview_submission_id_for("sha256:bb"));
        assert_ne!(preview, submission_id_for("sha256:aa"));
        assert_eq!(preview.get_version_num(), 8);
        assert_eq!(submission_id_for("sha256:aa").get_version_num(), 5);
    }
}

/// Native adapters alone call this syntax validator. Imported attribution is not an identity.
#[doc(hidden)]
pub fn native_session_identity(
    adapter: &str,
    native_id: Option<&str>,
) -> Option<trace_commons_protocol::trace_contribution::SourceSessionIdentity> {
    let identity = trace_commons_protocol::trace_contribution::SourceSessionIdentity {
        adapter: adapter.to_owned(),
        native_id: native_id?.to_owned(),
    };
    trace_commons_protocol::trace_contribution::validate_source_session_identity(&identity).ok()?;
    Some(identity)
}

#[cfg(test)]
mod native_identity_tests {
    #[test]
    fn malformed_and_missing_native_ids_do_not_qualify() {
        for adapter in ["codex", "claude-code", "opencode", "cline", "gemini-cli"] {
            for id in [None, Some(""), Some("../secret"), Some("id with spaces")] {
                assert!(super::native_session_identity(adapter, id).is_none());
            }
        }
        assert!(super::native_session_identity("trajectory", Some("native_id")).is_none());
    }
}
