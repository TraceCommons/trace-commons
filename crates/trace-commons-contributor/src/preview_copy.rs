//! Copy for decisions made from the scrubbed contribution preview.

pub const NOTHING_MATCHED: &str = "nothing matched";
pub const REDACTION_CATEGORY_LOCAL_PATH: &str =
    concat!("File paths from ", crate::this_computer!(), ".");
pub const REDACTION_CATEGORY_SECRET: &str =
    "API keys, tokens, private keys, and high-entropy strings found next to credential words.";
pub const REDACTION_CATEGORY_PRIVACY_FILTER: &str =
    "Names, emails, and other personal details found in prose.";
pub const REDACTION_CATEGORY_SENSITIVE_FIELD: &str =
    "Fields whose name marks them sensitive, like password or authorization.";
pub const REDACTION_CATEGORY_TOOL_SENSITIVE_FIELD: &str =
    "Tool-call arguments whose name marks them sensitive.";
pub const REDACTION_CATEGORY_RESIDUAL: &str = "Still in this trace: scrubbing found it but could not take it out. \
     It is usually a credential you typed into a correction, which is kept on purpose, or text in a place \
     scrubbing does not reach.";
pub const REDACTION_CATEGORY_UNKNOWN: &str =
    "Removed by a pattern this version has no description for.";

pub fn redaction_row_counts(occurrences: u32, distinct: u32) -> String {
    if distinct > 0 && distinct < occurrences {
        format!("{occurrences} ({distinct} distinct)")
    } else {
        format!("{occurrences}")
    }
}

/// A detection that survived scrubbing remains in the outgoing envelope.
/// `count` measures detection sites, not the number of secret values.
///
/// Plain words (owner, 2026-10-12): the schema paths in `sites` name
/// fields, not places a person can find, so they are left to Look inside.
/// A scan that could not run at all is said as that, never as a count: the
/// fail-closed survivor at [`crate::envelope::RESIDUAL_SCAN_UNAVAILABLE_SITE`]
/// is not a secret anyone found.
pub fn residual_secret_line(count: u32, sites: &[String]) -> String {
    let unchecked = !sites.is_empty()
        && sites
            .iter()
            .all(|site| site == crate::envelope::RESIDUAL_SCAN_UNAVAILABLE_SITE);
    if unchecked {
        return "This trace could not be checked for leftover secrets, so treat it as holding one."
            .to_string();
    }
    if count == 1 {
        "1 secret is still in this trace".to_string()
    } else {
        format!("{count} secrets are still in this trace")
    }
}

// ---------------------------------------------------------------------------
// Flow 2 states (#1118 K3): the scrub state, "worth a second look", and the
// per-line unsure hints. Worded from the design's review-sheet mock.
//
// Every sentence in this section was approved 2026-10-06.

/// Approved 2026-10-06. The heading over a session with a
/// `second_look` reason.
pub const SECOND_LOOK_HEADING: &str = "Worth a second look";

/// Approved 2026-10-06. A session no preview has scrubbed yet. Not
/// "0 marks": nobody has counted.
pub const NOT_YET_SCRUBBED: &str = "Not yet scrubbed";

/// Approved 2026-10-06. The row's scrub state: `Scrubbed · 7 marks`,
/// `Scrubbed · 1 mark`, or [`NOT_YET_SCRUBBED`] for `None` (the absent
/// `marks` key). `None` is never rendered as zero.
pub fn scrub_state_line(marks: Option<u32>) -> String {
    match marks {
        None => NOT_YET_SCRUBBED.to_string(),
        Some(1) => "Scrubbed \u{00b7} 1 mark".to_string(),
        Some(n) => format!("Scrubbed \u{00b7} {n} marks"),
    }
}

/// Approved 2026-10-06. Why one `second_look` reason waits, or `None`
/// for a label this build does not know.
pub fn second_look_line(reason: &str) -> Option<&'static str> {
    match reason {
        crate::daemon::second_look::REASON_NOTHING_MATCHED => Some(
            "No personal details matched, only file paths or nothing at all; that is why this one waits.",
        ),
        crate::daemon::second_look::REASON_LOOKS_UNSURE => Some(
            "Something here looks like an email, phone number or key that was not matched; that is why this one waits.",
        ),
        crate::daemon::second_look::REASON_TRIMMED_TO_FIT => Some(
            "Trimmed to fit the upload limit, so part of this trace is not in what would be sent. That is why this one waits.",
        ),
        _ => None,
    }
}

/// The line for a `second_look` reason
/// [`second_look_line`] has no sentence for. Only reachable if a reason is
/// added without one, which `every_second_look_reason_has_its_own_line`
/// fails on; it exists so `second_look_lines` stays index-for-index with
/// `second_look` even then, rather than silently dropping a line.
pub const SECOND_LOOK_FALLBACK_LINE: &str = "This one waits for you to look before it goes.";

/// [`second_look_line`], made total: the reason's own sentence, or
/// [`SECOND_LOOK_FALLBACK_LINE`].
#[must_use]
pub fn second_look_line_or_fallback(reason: &str) -> &'static str {
    second_look_line(reason).unwrap_or(SECOND_LOOK_FALLBACK_LINE)
}

/// Approved 2026-10-06. The hint under an unsure span, or `None` for a
/// label this build does not know.
pub fn unsure_hint_line(label: &str) -> Option<&'static str> {
    match label {
        crate::daemon::unsure_spans::LABEL_LOOKS_LIKE_EMAIL => {
            Some("Looks like an email. Not matched. Your call.")
        }
        crate::daemon::unsure_spans::LABEL_LOOKS_LIKE_PHONE => {
            Some("Looks like a phone number. Not matched. Your call.")
        }
        crate::daemon::unsure_spans::LABEL_LOOKS_LIKE_KEY => {
            Some("Looks like a key. Not matched. Your call.")
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The glass monitor's Traces tab (#1173 R6/R7): the session inspector's row
// labels, the review's actions, the Traces badge's text equivalent, and what
// the tab says when the core does not answer. One table, so the monitor
// writes none of its own.

/// What the Traces tab says when the core does
/// not answer. The tree below it is the last one the core reported.
pub const MONITOR_CORE_UNREACHABLE: &str =
    "The watcher isn't answering. This is what it last reported.";

/// What the Traces tab says when a request the
/// core answered failed (a refused write, or a reply this build could not
/// read). The Retry control sits beside it, so it names no action.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P1).
pub const MONITOR_REQUEST_FAILED: &str = "That didn't go through.";

/// What the Traces tab says, where Submit or a preview was asked for, when
/// the trace has to go through the privacy check before it can be sent
/// (`witness-review-required`). Opening the trace is where that check is
/// started. Approved by the owner 2026-11-05 (#1959) until the witness
/// moves to submission (docs/superpowers/specs/2026-11-05-witness-at-submission-design.md).
pub const MONITOR_NEEDS_PRIVACY_CHECK: &str = "Needs a privacy check first. Open it to start one.";

/// What the Traces tab says when the privacy check did not answer in time
/// or could not be reached (`witness_timeout`, `witness_unreachable`,
/// `preview-timed-out`). Nothing was sent. The owner's approved wording
/// (2026-11-05), the same line the witness-at-submission spec uses.
pub const MONITOR_PRIVACY_CHECK_NO_ANSWER: &str = "Privacy check timed out. Try again later.";

/// The only feedback a person gets about the privacy witness's work (owner,
/// 2026-11-05): said once per run of the app, on the first trace the person
/// submits themselves that goes to the witness (`approve`'s
/// `witness_review`). Never for a background or Automatic-folder
/// submission, and never again in the same run. No queue position, no
/// per-trace progress, no completion message. Shown in the submit's undo
/// card, the existing status surface after a Submit.
pub const REDACTION_BEGUN: &str = "Data redaction has begun.";

/// The Traces tab's line for one preview or Submit failure label, or
/// `None` for a label with no line of its own (the caller says
/// [`MONITOR_REQUEST_FAILED`]).
///
/// The one mapping: the macOS shell reads the same fields through
/// `MonitorTracesCopy.failureLine(forLabel:)`, which must agree with this
/// (`the_failure_lines_follow_their_labels`).
#[must_use]
pub fn monitor_failure_line(label: &str) -> Option<&'static str> {
    match label {
        crate::daemon::preview::REASON_WITNESS_REVIEW_REQUIRED => Some(MONITOR_NEEDS_PRIVACY_CHECK),
        crate::daemon::preview::REASON_PREVIEW_TIMED_OUT
        | "witness_timeout"
        | "witness_unreachable"
        | "witness_classifier_unavailable"
        | "witness_redaction_failed" => Some(MONITOR_PRIVACY_CHECK_NO_ANSWER),
        _ => None,
    }
}

/// Every fixed word of the monitor's Traces tab. The row labels are single
/// words; `keep` and `undo_keep` are Customize's (K5) so the two surfaces
/// cannot drift.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorTracesCopy {
    /// A session's pill, which opens its review.
    pub review: &'static str,
    /// The inspector's rows.
    pub tool: &'static str,
    pub folder: &'static str,
    pub started: &'static str,
    pub length: &'static str,
    pub prompts: &'static str,
    pub size: &'static str,
    pub sends: &'static str,
    pub marks: &'static str,
    pub unsure: &'static str,
    /// The inspector's rows for whether the session may be contributed and
    /// what the privacy witness attested; their values are the core's own
    /// state and reason lines.
    pub eligibility: &'static str,
    pub attestation: &'static str,
    /// A row's hold flag in words, so the amber flag is never colour only.
    pub held: &'static str,
    /// The marker a debug build shows over sample data.
    pub sample: &'static str,
    /// The inspector's rows for the full preview's residual-risk label and
    /// the personal-information categories it saw (categories only).
    pub residual_risk: &'static str,
    pub personal_information: &'static str,
    /// Added to the Traces badge's text equivalent when a waiting session
    /// is worth a second look (nothing matched, or trimmed to fit).
    pub second_look_waiting: &'static str,
    /// The review's actions.
    pub contribute: &'static str,
    pub keep: &'static str,
    pub dismiss: &'static str,
    /// Taking back a Contribute while it is still held.
    pub undo_contribute: &'static str,
    /// Taking back a Keep.
    pub undo_keep: &'static str,
    /// The core did not answer; see [`MONITOR_CORE_UNREACHABLE`].
    pub core_unreachable: &'static str,
    /// A request failed; see [`MONITOR_REQUEST_FAILED`].
    pub request_failed: &'static str,
    /// See [`MONITOR_NEEDS_PRIVACY_CHECK`]. DRAFT.
    pub needs_privacy_check: &'static str,
    /// See [`MONITOR_PRIVACY_CHECK_NO_ANSWER`]. DRAFT.
    pub privacy_check_no_answer: &'static str,
    /// Ron's plain Dismiss (#1146): the undo bar's, the Dismiss-session
    /// confirmation's and the review card's. Apart from [`Self::dismiss`],
    /// native's "Not this one", which this does not replace.
    pub dismiss_action: &'static str,
    /// Acknowledges every notice above the tabs that has its own
    /// acknowledgement, in one press: one arming rewording per armed folder
    /// otherwise means one "Got it" per folder.
    pub dismiss_all: &'static str,
    /// The arming offer's eyebrow, over the core's arming copy.
    pub optional_automation: &'static str,
    /// The Traces tree's rows and the Dismiss-session confirmation.
    pub tree: MonitorTreeCopy,
    /// Counts the tree, the inspectors and the summary share.
    pub counts: MonitorCountsCopy,
    /// The tool, folder and session inspectors' headings, and Submit-all-as.
    pub inspector: MonitorInspectorCopy,
    /// The summary inspector shown when nothing is selected.
    pub summary_panel: MonitorSummaryCopy,
    /// The session review card (Ron's `WaitingReview`).
    pub session_review: MonitorSessionReviewCopy,
    /// Look inside, read-only (Ron's `PreviewInspector`), with the native
    /// review actions and the witness consent line.
    pub look_inside: MonitorLookInsideCopy,
    /// The undo bar after an approve (Ron's `UndoBar`).
    pub undo: MonitorUndoCopy,
}

// ---------------------------------------------------------------------------
// Ron's #1146 inspector (#1241). His strings verbatim from
// `origin/claude/tc-monitor-frontend-refactor-8ecf22`
// (`tauri-desktop/frontend/src/features/waiting/`), with these departures:
//
// - Each number is a `{name}` hole from [`MONITOR_PLACEHOLDERS`]; the shell
//   fills it and adds nothing else. Where Ron pluralised with a helper, the
//   singular is its own line.
// - A word a table already holds keeps its key: Contribute, Undo, Size,
//   Tool, Folder, Residual risk here; Watching, On, Off, Folders, Waiting,
//   Summary on [`MonitorScreensCopy`].
// - No credit, community or withdrawal words, and none of Ron's routing
//   state labels: those stay on the core tables native already reads
//   (`history_copy`, `routing_copy`). Since the owner's 2026-10-06 ruling
//   (#1146's wording wins), Home's and History's #1146 lines -- his
//   "credit pending" accessory, the filters, the empty states -- are
//   [`MonitorShellCopy`], and the words that carry his Home and History
//   structure (headings, project groups, community and credit record) are
//   [`MonitorHomeHistoryCopy`].
// - No "Share automatically": the folder rule is Ask / Automatic /
//   Never, from `project_copy::FOLDER_MODE_LABELS`.

/// Every placeholder the monitor tables use, each written `{name}`:
/// Ron's, and History's and Inference's (`shown`, `hours`) before them.
/// `uploads` and `megabytes` are the daily limit's two remainders, and
/// `section` is the part of the app an edge rail peek links into. `path` is
/// the command-line tool's link path.
pub const MONITOR_PLACEHOLDERS: &[&str] = &[
    "count", "total", "min", "max", "tool", "label", "seconds", "when", "size", "start", "end",
    "shown", "hours", "amount", "days", "section", "path",
];

/// The Traces tree (`traces-tree.tsx`).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorTreeCopy {
    /// The tree's accessible name.
    pub tree_label: &'static str,
    /// The heading above the tree, beside its order control (owner,
    /// 2026-10-11). DRAFT, NEEDS APPROVAL.
    pub tree_title: &'static str,
    /// While the queue is first read.
    pub reading_queue: &'static str,
    /// The Traces search (owner, 2026-10-12): the icon button's name, the
    /// field's prompt, its clear button's name, and the line shown when
    /// nothing matches. DRAFT, NEEDS APPROVAL.
    pub search: &'static str,
    pub search_prompt: &'static str,
    pub search_clear: &'static str,
    pub search_none: &'static str,
    /// The History icon button beside the order control, which opens
    /// History on the Traces tab (owner, 2026-10-12). DRAFT, NEEDS APPROVAL.
    pub open_history: &'static str,
    /// A folder's Submit pill with nothing eligible, with `{count}`
    /// eligible, and while it sends.
    pub submit: &'static str,
    pub submit_count: &'static str,
    pub submitting: &'static str,
    /// The folder Submit pill's tip.
    pub submit_tip: &'static str,
    /// A trace's Submit pill's tip: it sends that one trace (owner,
    /// 2026-10-22: a trace's pill is Submit, in place of Review).
    pub submit_trace_tip: &'static str,
    /// Beside the core's withheld line under a folder.
    pub eligible_count: &'static str,
    /// A session's pill while its review is open, and the pill's tip.
    pub reviewing: &'static str,
    pub review_tip: &'static str,
    /// An ignored folder's sub line.
    pub ignored_folder: &'static str,
    /// The folder row menu's Ignore item. Approved 2026-10-08 (button rule).
    pub ignore_folder: &'static str,
    /// The folder row menu's accessible name, now that it holds the
    /// contribution rule as well as Ignore. Approved by the owner
    /// 2026-10-19.
    pub folder_menu: &'static str,
    /// The folder and tool switches' accessible names.
    pub watch_folder: &'static str,
    pub watch_tool: &'static str,
    /// The Automatic switch on each folder row, its accessible name with
    /// `{label}`; the tab's switch for every folder, its accessible name
    /// (owner, 2026-10-30: auto on and off on the Traces tab, beside
    /// Submit). DRAFT, NEEDS APPROVAL.
    pub automatic_folder: &'static str,
    pub automatic_all: &'static str,
    /// The line under the tab switch, with `{count}` and `{total}`: the
    /// owner's approved Proposal A mockup, verbatim (2026-10-31).
    pub automatic_count: &'static str,
    /// The titles over the tree's columns while the Automatic switches
    /// show: the folders, their Submit, and their Automatic switch (owner,
    /// 2026-10-30, Proposal A). DRAFT, NEEDS APPROVAL.
    pub column_folders: &'static str,
    /// `column_folders` on every computer but a Mac. Approved by the owner
    /// 2026-11-18.
    pub column_folders_computer: &'static str,
    pub column_submit: &'static str,
    pub column_automatic: &'static str,
    /// The session row menu's one item, and its confirmation.
    pub dismiss_session: &'static str,
    pub dismiss_session_title: &'static str,
    /// `{when}` is the session's start, `{size}` its size.
    pub dismiss_session_body: &'static str,
    pub dismiss_session_keep: &'static str,
    pub dismissing: &'static str,
    pub dismiss_session_failed: &'static str,
    /// A session row's sub line after its size (Ron's `SessionRow`): a
    /// session whose subagent transcripts were dropped to fit, and one with
    /// nothing else to say.
    pub session_trimmed: &'static str,
    pub session_waiting: &'static str,
    /// The mark on a folder's tile (#1146 `ToolTile`), and on a History
    /// row's tile when its folder has no name to take a letter from.
    pub folder_mark: &'static str,
    /// Under the bucket of sessions whose folder could not be resolved (#1146
    /// `projects-panel.tsx`), in the tree, the folder inspector and Settings.
    /// Approved 2026-10-07: #1146's line, with
    /// "You'll always be asked" restored from the approved note it replaced.
    pub unresolved_bucket_note: &'static str,
}

/// Counted lines the tree, the inspectors and the summary share.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorCountsCopy {
    pub sessions_waiting_one: &'static str,
    pub sessions_waiting: &'static str,
    pub waiting_count: &'static str,
    pub contributed_count: &'static str,
    pub project_count_one: &'static str,
    pub project_count: &'static str,
}

/// The tool, folder and session inspectors (`waiting-page.tsx`) and
/// Submit-all-as (`submit-all-as-control.tsx`).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorInspectorCopy {
    pub decisions: &'static str,
    /// A tool whose watching the core has not been told.
    pub not_set: &'static str,
    pub sessions_folder: &'static str,
    pub project: &'static str,
    /// The folder inspector's first section, the folder's path and size
    /// (owner, 2026-10-19).
    pub project_details: &'static str,
    /// The folder and session headers' sub lines; `{tool}` is the tool.
    pub project_of: &'static str,
    pub session_of: &'static str,
    pub path: &'static str,
    pub contribution_rule: &'static str,
    pub no_rule: &'static str,
    /// Submit-all-as's sentence, over the core's `outcome` words.
    pub apply_outcome_one: &'static str,
    pub apply_outcome: &'static str,
    pub cancel: &'static str,
    /// The folder inspector's Decisions card (`waiting-project-folder.tsx`):
    /// what is waiting there, one and then counted, and Submit all with the
    /// eligible count.
    pub waiting_sessions_one: &'static str,
    pub waiting_sessions: &'static str,
    /// `{count}`: the eligible sessions. Approved 2026-10-08 (button rule).
    pub submit_all_eligible: &'static str,
}

/// The summary inspector (`waiting-page.tsx`'s `SummaryInspector` and
/// `queue-outcome-disclosure.tsx`).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorSummaryCopy {
    pub tools_watched: &'static str,
    pub waiting_for_you: &'static str,
    pub worth_a_second_look: &'static str,
    pub statistics: &'static str,
    pub top_projects: &'static str,
    pub top_tools: &'static str,
    pub no_longer_waiting: &'static str,
    /// What the no-longer-waiting counts cover.
    pub no_longer_waiting_scope: &'static str,
}

/// The session review card (`waiting-review.tsx`). The verdict and
/// correction words are the core's `outcome` table.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorSessionReviewCopy {
    pub eyebrow: &'static str,
    pub heading: &'static str,
    pub enrolled: &'static str,
    pub not_enrolled: &'static str,
    pub no_opening_prompt: &'static str,
    /// `{size}`: the redacted payload's size.
    pub redacted_payload: &'static str,
    pub events: &'static str,
    pub building_preview: &'static str,
    pub cannot_show_title: &'static str,
    pub cannot_show_body: &'static str,
    pub preparing_redactions: &'static str,
    pub redactions_unavailable: &'static str,
    pub removed: &'static str,
    pub nothing_removed: &'static str,
    pub still_present: &'static str,
    pub residual_unavailable: &'static str,
    pub residual_loading: &'static str,
    pub consent_scopes: &'static str,
    pub eligibility_failed: &'static str,
    pub eligibility_checking: &'static str,
    pub outcome_unavailable: &'static str,
    pub outcome_loading: &'static str,
    pub look_inside: &'static str,
    /// The collapsed section under the review holding the trace's facts.
    pub trace_details: &'static str,
    /// Contribute's label when it cannot be pressed. Approved 2026-10-08 (button rule).
    pub enroll_to_approve: &'static str,
    pub not_eligible: &'static str,
    pub checking_eligibility: &'static str,
}

/// Look inside (`preview-inspector.tsx`, `native-review-actions.tsx`, and
/// the witness consent line of `witness-review-overlay.tsx`).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorLookInsideCopy {
    pub eyebrow: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub would_send: &'static str,
    pub on_disk: &'static str,
    pub load_transcript: &'static str,
    pub loading_transcript: &'static str,
    pub search_original: &'static str,
    pub turn_index: &'static str,
    pub transcript_caption: &'static str,
    /// The button that loads the next part. Approved 2026-10-08 (button rule).
    pub load_more: &'static str,
    /// The caption beside [`Self::load_more`]; `{size}`: what is left to
    /// load. Approved 2026-10-08 (button rule).
    pub load_more_remaining: &'static str,
    /// Approved 2026-10-08 (button rule).
    pub add_turn_separators: &'static str,
    pub search_caption: &'static str,
    pub search_label: &'static str,
    pub search_placeholder: &'static str,
    pub check_count: &'static str,
    pub original_match_one: &'static str,
    pub original_matches: &'static str,
    /// The Search tab's answer for one match that scrubbing removed.
    /// DRAFT, NEEDS APPROVAL.
    pub search_one_removed: &'static str,
    /// The same for one match still in what would be sent. DRAFT, NEEDS APPROVAL.
    pub search_one_remains: &'static str,
    pub turns_need_full_read: &'static str,
    /// Approved 2026-10-08 (button rule).
    pub load_turn_index: &'static str,
    pub turn_index_eyebrow: &'static str,
    /// A turn that names no tool.
    pub turn_event: &'static str,
    /// `{start}` and `{end}`: the turn's byte range.
    pub turn_bytes: &'static str,
    pub close: &'static str,
    pub native_review: &'static str,
    pub native_review_caption: &'static str,
    pub prepare_admission: &'static str,
    /// Approved 2026-10-08 (button rule).
    pub request_witness_review: &'static str,
    /// The witness consent checkbox's line and accessible name.
    pub witness_confirm_line: &'static str,
    pub witness_confirm_label: &'static str,
    pub witness_reviewing: &'static str,
}

/// The undo bar (`undo-bar.tsx`). Undo itself is
/// [`MonitorTracesCopy::undo_contribute`].
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorUndoCopy {
    pub approval_saved: &'static str,
    /// `{label}`: what was approved.
    pub approved: &'static str,
    pub unavailable: &'static str,
    pub within: &'static str,
    pub may_have_started: &'static str,
    pub held_for_review_one: &'static str,
    pub held_for_review: &'static str,
    pub undoing: &'static str,
    /// The core did not answer an Undo, so nothing is known about it.
    pub unconfirmed: &'static str,
    /// See [`REDACTION_BEGUN`].
    pub redaction_begun: &'static str,
}

const UNDO_UNCONFIRMED: &str = "Undo could not be checked.";

/// What an Undo says about confirmed delivery. An uncertain result takes
/// precedence over partial counts, even when some uploads are confirmed.
#[must_use]
pub fn undo_outcome_line(canceled: usize, sent: usize, unconfirmed: usize) -> Option<String> {
    if unconfirmed != 0 {
        return Some(UNDO_UNCONFIRMED.to_string());
    }
    match (canceled, sent) {
        (_, 0) => None,
        (0, _) => Some("Too late to undo. Already sent.".to_string()),
        _ => Some(format!(
            "{canceled} of {} undone. {sent} already sent.",
            canceled + sent
        )),
    }
}

/// The queue's safeguards panel (`queue-status-panel.tsx`): the labels
/// `HealthCopy` and `routing_copy` do not already hold.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorSafeguardsCopy {
    pub eyebrow: &'static str,
    pub heading: &'static str,
    pub inference_routing: &'static str,
    pub daemon_owned: &'static str,
    pub rows_unavailable_one: &'static str,
    pub rows_unavailable: &'static str,
    /// `witness_capacity` was reported but could not be read: never "none
    /// waiting".
    pub capacity_unreadable: &'static str,
    /// The inference routing cell's short state label (#1146
    /// `routingLabel`), by `routing.state`; anything else is `routing_unknown`.
    pub routing_not_declared: &'static str,
    /// Declared, and nothing recorded yet. Names the destination, never
    /// the mechanism (`routing_copy`'s sweep). Approved 2026-10-07.
    pub routing_awaiting_rows: &'static str,
    /// Declared, and records are arriving. Approved 2026-10-07.
    pub routing_rows_seen: &'static str,
    /// Declared, and the file needed to read the record cannot be read.
    /// Approved 2026-10-07.
    pub routing_token_unreadable: &'static str,
    pub routing_unknown: &'static str,
}

/// History's refresh and account sign-in controls: the controls Ron's
/// #1146 `history-refresh-control.tsx` and `account-sign-in-control.tsx`
/// draw, in his words (owner ruling, 2026-10-06: #1146's wording wins).
/// The two outcome lines and the three sign-in results #1146 has no
/// sentence for (it shows the raw error) stay native, and name no
/// machinery.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorHistoryActionsCopy {
    /// Asks the daemon to check the server sooner (`refresh_history`).
    /// Approved 2026-10-08 (button rule).
    pub request_refresh: &'static str,
    pub requesting: &'static str,
    pub refresh_requested: &'static str,
    pub refresh_failed: &'static str,
    /// The account session has not been read yet.
    pub checking_account: &'static str,
    /// In Withdraw's place on a row while no account session is active.
    /// Approved 2026-10-08 (button rule).
    pub sign_in_to_withdraw: &'static str,
    pub waiting_for_sign_in: &'static str,
    pub complete_sign_in: &'static str,
    /// Sign-in returned, and the re-read session is not active.
    pub sign_in_inactive: &'static str,
    /// Sign-in returned, and the session could not be re-read.
    pub sign_in_unverified: &'static str,
    pub sign_in_failed: &'static str,
}

/// The one table of the monitor's Traces words. See [`MonitorTracesCopy`].
#[must_use]
pub fn monitor_traces_copy() -> MonitorTracesCopy {
    let customize = crate::project_copy::customize_copy();
    MonitorTracesCopy {
        review: "Review",
        tool: "Tool",
        folder: "Folder",
        started: "Started",
        length: "Length",
        prompts: "Prompts",
        size: "Size",
        sends: "Sends",
        marks: "Marks",
        unsure: "Unsure",
        eligibility: "Eligibility",
        attestation: "Attestation",
        held: "Held",
        sample: "Sample",
        residual_risk: "Residual risk",
        personal_information: "Personal information",
        second_look_waiting: "some worth a second look",
        // "Submit", the word the Traces tree's pills say (owner,
        // 2026-10-22: every Contribute button reads Submit).
        contribute: "Submit",
        keep: customize.keep,
        dismiss: "Not this one",
        undo_contribute: "Undo",
        undo_keep: customize.undo_keep,
        core_unreachable: MONITOR_CORE_UNREACHABLE,
        request_failed: MONITOR_REQUEST_FAILED,
        needs_privacy_check: MONITOR_NEEDS_PRIVACY_CHECK,
        privacy_check_no_answer: MONITOR_PRIVACY_CHECK_NO_ANSWER,
        dismiss_action: "Dismiss",
        dismiss_all: "Dismiss all",
        optional_automation: "OPTIONAL AUTOMATION",
        tree: MonitorTreeCopy {
            tree_label: "Tools, folders and traces",
            tree_title: "Watched folders",
            reading_queue: "Reading local queue\u{2026}",
            search: "Search",
            search_prompt: "Search traces",
            search_clear: "Clear search",
            search_none: "No traces match your search.",
            open_history: "History",
            submit: "Submit",
            submit_count: "Submit \u{00b7} {count}",
            submitting: "Submitting\u{2026}",
            submit_tip: "Submits this folder's eligible traces.",
            submit_trace_tip: "Sends this trace now.",
            eligible_count: "{count} eligible",
            reviewing: "Reviewing",
            review_tip: "Opens what would be sent. Nothing leaves until you contribute.",
            ignored_folder: "ignored \u{00b7} never queued",
            ignore_folder: "Ignore folder",
            folder_menu: "Folder options",
            watch_folder: "Watch this folder",
            watch_tool: "Watch {tool}",
            // DRAFT, NEEDS APPROVAL (2026-10-30).
            automatic_folder: "Auto for {label}",
            automatic_all: "Auto for every folder",
            automatic_count: "Every folder sends on its own, except folders set to Ask or Never. \
                {count} of {total} folders on Auto.",
            column_folders: "Folders on this Mac",
            // Approved by the owner 2026-11-18.
            column_folders_computer: "Folders on this computer",
            column_submit: "Submit",
            column_automatic: "Auto",
            dismiss_session: "Dismiss trace",
            dismiss_session_title: "Dismiss this trace?",
            dismiss_session_body: "{when} \u{00b7} {size}. Dismissing removes it from the traces \
                waiting for you, without sending it.",
            dismiss_session_keep: "Keep it",
            dismissing: "Dismissing\u{2026}",
            dismiss_session_failed: "Couldn't dismiss trace.",
            session_trimmed: "trimmed to fit",
            session_waiting: "waiting",
            folder_mark: "dir",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P128).
            unresolved_bucket_note: "You'll always be asked about these traces.",
        },
        counts: MonitorCountsCopy {
            sessions_waiting_one: "1 trace waiting",
            sessions_waiting: "{count} traces waiting",
            waiting_count: "{count} waiting",
            contributed_count: "{count} contributed",
            project_count_one: "1 project",
            project_count: "{count} projects",
        },
        inspector: MonitorInspectorCopy {
            decisions: "Decisions",
            not_set: "Not set",
            sessions_folder: "Traces folder",
            project: "Project",
            project_details: "Project details",
            project_of: "Project \u{00b7} {tool}",
            session_of: "Trace \u{00b7} {tool}",
            path: "Path",
            contribution_rule: "Contribution rule",
            no_rule: "This folder has no rule of its own yet.",
            apply_outcome_one: "Apply one outcome to 1 eligible trace.",
            apply_outcome: "Apply one outcome to {count} eligible traces.",
            cancel: "Cancel",
            waiting_sessions_one: "1 waiting trace",
            waiting_sessions: "{count} waiting traces",
            submit_all_eligible: "Submit {count}",
        },
        summary_panel: MonitorSummaryCopy {
            tools_watched: "{count} of {total} tools watched",
            waiting_for_you: "{count} waiting for you",
            worth_a_second_look: "{count} worth a second look",
            statistics: "Statistics",
            top_projects: "Top projects",
            top_tools: "Top tools",
            no_longer_waiting: "Traces no longer waiting ({count})",
            no_longer_waiting_scope: "This covers traces that reached the queue. \
                Traces never queued are not counted here.",
        },
        session_review: MonitorSessionReviewCopy {
            eyebrow: "LOCAL PREVIEW",
            heading: concat!("What would leave ", crate::this_computer!()),
            enrolled: "Enrolled",
            not_enrolled: "Not enrolled",
            no_opening_prompt: "No opening prompt",
            redacted_payload: "{size} redacted payload",
            events: "{count} events",
            building_preview: "Building local privacy preview\u{2026}",
            cannot_show_title: "This one can't be shown.",
            cannot_show_body: "The trace file changed while it was being read. Nothing has been \
                sent, and nothing will be until it can be shown to you.",
            preparing_redactions: "Preparing redaction summary\u{2026}",
            redactions_unavailable: "Redaction summary unavailable. Contribution is disabled.",
            removed: "Removed",
            nothing_removed: "Nothing matched for removal.",
            still_present: "Not removed",
            residual_unavailable: "Residual secret warning unavailable. Contribution is disabled.",
            residual_loading: "Loading residual secret warning\u{2026}",
            consent_scopes: "Consent scopes",
            eligibility_failed: "Contribution eligibility could not be checked. Approval is disabled.",
            eligibility_checking: "Checking contribution eligibility\u{2026}",
            outcome_unavailable: "Outcome and correction disclosure unavailable. \
                Contribution is disabled.",
            outcome_loading: "Loading outcome and correction disclosure\u{2026}",
            look_inside: "Look inside",
            trace_details: "Trace details",
            enroll_to_approve: "Enroll",
            not_eligible: "Not eligible",
            checking_eligibility: "Checking eligibility\u{2026}",
        },
        look_inside: MonitorLookInsideCopy {
            eyebrow: "LOOK INSIDE",
            title: "Exactly what would be sent",
            description: "This is the redacted envelope. It stays local while you read it. \
                Original-trace search returns only a count; it never returns raw text.",
            would_send: "{size} would send",
            on_disk: "{size} on disk",
            load_transcript: "Load redacted transcript",
            loading_transcript: "Loading bounded transcript\u{2026}",
            search_original: "Search original",
            turn_index: "Turn index",
            transcript_caption: "These are the exact redacted bytes an approval covers. \
                Markers show where local scrubbing fired.",
            load_more: "Load more",
            load_more_remaining: "{size} remaining",
            add_turn_separators: "Show turns",
            search_caption: "Search checks the original trace locally and returns a count \
                only. It never renders original text.",
            search_label: "Search original trace",
            search_placeholder: "Client, hostname, token label\u{2026}",
            check_count: "Check count",
            original_match_one: "1 original match",
            original_matches: "{count} original matches",
            search_one_removed: "1 match \u{2014} it was removed",
            search_one_remains: "1 match \u{2014} it would still be sent",
            turns_need_full_read: "Read transcript fully before loading turn index.",
            load_turn_index: "Load turns",
            turn_index_eyebrow: "TURN INDEX",
            turn_event: "event",
            turn_bytes: "bytes {start}\u{2013}{end}",
            close: "Close",
            native_review: "NATIVE REVIEW",
            // DRAFT, NEEDS APPROVAL (2026-11-04).
            native_review_caption: "Optional checks stay local until you explicitly confirm.",
            prepare_admission: "Prepare admission",
            request_witness_review: "Request review",
            witness_confirm_line: "I understand and want to send this trace for review.",
            witness_confirm_label: "Confirm sending unredacted trace to witness",
            witness_reviewing: "Reviewing\u{2026}",
        },
        undo: MonitorUndoCopy {
            approval_saved: "APPROVAL SAVED",
            approved: "{label} approved",
            unavailable: "Undo unavailable",
            within: "Undo within {seconds}s before upload starts.",
            may_have_started: "Upload may already have started.",
            held_for_review_one: "1 trace needs individual review.",
            held_for_review: "{count} traces need individual review.",
            undoing: "Undoing\u{2026}",
            unconfirmed: UNDO_UNCONFIRMED,
            redaction_begun: REDACTION_BEGUN,
        },
    }
}

/// The Traces badge's text equivalent, for assistive tech: the badge is a
/// bare number, or a dash when the count is unknown.
///
/// `None` (the daemon did not report `decisions_owed`) is "unavailable",
/// never zero. Zero is the empty string: no badge, nothing to say.
#[must_use]
pub fn decisions_owed_text(decisions_owed: Option<u64>) -> String {
    match decisions_owed {
        None => "Decisions owed unavailable".to_string(),
        Some(0) => String::new(),
        Some(1) => "1 decision owed".to_string(),
        Some(n) => format!("{n} decisions owed"),
    }
}

// ---------------------------------------------------------------------------
// The glass monitor's other screens (#1173 R8-R13): the map, the Inference
// tab, Home and History, Missions, and the menu-bar popover. One table, as
// for the Traces tab, so no shell writes these words.

/// Every fixed word of the monitor's screens after Traces. Single words and
/// short labels; the screens' sentences come from their own copy tables.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorScreensCopy {
    /// The map's hub: this computer.
    pub computer: &'static str,
    /// The map's library node.
    pub commons: &'static str,
    /// A count of sessions waiting.
    pub waiting: &'static str,
    /// A count of folders.
    pub folders: &'static str,
    /// A tool that is watched.
    pub watched: &'static str,
    /// Off: a tool, or Private AI.
    pub off: &'static str,
    /// On: watching, or Private AI.
    pub on: &'static str,
    /// A count of tools connected to Private AI.
    pub connected: &'static str,
    /// The map's zoom out.
    pub reduce: &'static str,
    /// The map's zoom in.
    pub enlarge: &'static str,
    /// Model calls.
    pub calls: &'static str,
    /// The per-model summary.
    pub models: &'static str,
    /// What calls were priced at (never billed).
    pub priced: &'static str,
    /// A value the core did not report.
    pub unknown: &'static str,
    /// IronWire's proof label `verified`: the only one that is proof.
    pub proof_verified: &'static str,
    /// `gateway_only`.
    pub proof_gateway_only: &'static str,
    /// `unattested`.
    pub proof_unattested: &'static str,
    /// `pending`.
    pub proof_pending: &'static str,
    /// `unavailable`.
    pub proof_unavailable: &'static str,
    /// `failed`, kept apart from the rest.
    pub proof_failed: &'static str,
    /// `outside`.
    pub proof_outside: &'static str,
    /// `unrecorded`, and any label a later daemon grows.
    pub proof_unrecorded: &'static str,
    /// Home's History.
    pub history: &'static str,
    /// A count of contributions accepted.
    pub contributed: &'static str,
    /// Watching N tools; the Watching pill.
    pub watching: &'static str,
    /// Watching is paused.
    pub paused: &'static str,
    /// The inspector's summary on Home.
    pub summary: &'static str,
    /// This week.
    pub week: &'static str,
    /// This month.
    pub month: &'static str,
    /// All time.
    pub total: &'static str,
    /// Held for privacy review: never rejected.
    pub held: &'static str,
    /// Taken back.
    pub withdrawn: &'static str,
    /// Credit.
    pub credit: &'static str,
    /// Credit settled.
    pub credit_final: &'static str,
    /// Credit not yet settled; shown only with its condition.
    pub pending: &'static str,
    /// Community standing.
    pub community: &'static str,
    /// Rank in the community.
    pub rank: &'static str,
    /// The standing's window.
    pub window: &'static str,
    /// A contribution the person approved.
    pub approved: &'static str,
    /// How a contribution was approved was not recorded; never said as approved.
    pub unrecorded: &'static str,
    /// Home's Missions.
    pub missions: &'static str,
    /// The menu-bar mode pill.
    pub contribution_mode: &'static str,
    /// Folders whose modes differ.
    pub mixed: &'static str,
    /// The graph's contributed series.
    pub shared: &'static str,
    /// The graph's kept series.
    pub kept: &'static str,
    /// The menu-bar popover's recent rows.
    pub recent_activity: &'static str,
    /// Sessions worth a second look.
    pub flagged: &'static str,
    /// Raises the app's main window from the menu bar.
    pub open_app: &'static str,
    /// The menu-bar popover's manual update check, the standard macOS label
    /// with the ellipsis of a command that opens a window. Approved by the
    /// owner on 2026-10-29.
    pub check_for_updates: &'static str,
    /// The app menu's About item, which opens the app's own About window
    /// with a Copy button for the version (owner, 2026-11-09). The macOS
    /// convention, "About" and the app's name. DRAFT, NEEDS APPROVAL.
    pub about_app: &'static str,
    /// Opens the folders' rules.
    pub manage_rules: &'static str,
    /// Opens Settings.
    pub settings: &'static str,
    /// The Settings modal's title (Ron's #1146 `SettingsModal`), over the
    /// Monitor.
    pub settings_title: &'static str,
    /// The Settings modal's subtitle.
    pub settings_subtitle: &'static str,
    /// The name of the Settings modal's section list.
    pub settings_sections: &'static str,
    /// Closes a modal.
    pub close: &'static str,
    /// The Monitor toolbar's View menu (Ron's native shell after #1146's
    /// `monitor-toolbar.tsx`).
    pub view: &'static str,
    /// The toolbar's toggle for the Traces graph.
    pub graph: &'static str,
    /// The View menu item that draws folders set to ignore.
    pub show_ignored_folders: &'static str,
    /// The Traces graph's button that focuses the map on one tool.
    pub focus: &'static str,
    /// The Traces graph's step to the previous period.
    pub previous: &'static str,
    /// The Traces graph's step to the next period.
    pub next: &'static str,
    /// Home's pending-credit count (shown only beside the commons'
    /// statement of what it waits on, D6).
    pub credit_pending: &'static str,
    /// Home's tile of credit already decided (History's Final), beside
    /// [`Self::credit_pending_title`] (product owner, 2026-10-29: Home shows
    /// both received and pending credit). "Credit earned" approved by the
    /// product owner, 2026-10-29.
    pub credit_received: &'static str,
    /// Home's tile of credit still pending, under D6. DRAFT, needs approval.
    pub credit_pending_title: &'static str,
    /// Home's status-card link to the Traces tab.
    pub open_traces: &'static str,
    /// Quits the app. Approved 2026-10-08 (button rule).
    pub quit: &'static str,
    /// The core did not answer; see [`MONITOR_CORE_UNREACHABLE`].
    pub core_unreachable: &'static str,
    /// A request failed; see [`MONITOR_REQUEST_FAILED`].
    pub request_failed: &'static str,
    /// Held for privacy review, in full: the inspector's label for the
    /// held count. Never rejected.
    pub held_for_review: &'static str,
    /// What held for privacy review means, beside the held count: the
    /// shipping History's sentence, moved here.
    pub held_explanation: &'static str,
    /// Beside every credit figure, pending included: credit is a record,
    /// not currency. The shipping credit view's sentence, moved here.
    pub credit_not_currency: &'static str,
    /// History reads a page of rows; when the page
    /// is full, how many of the total it shows. `{shown}` and `{total}`
    /// are replaced with numbers.
    pub history_shown_of: &'static str,
    /// As `history_shown_of`, when the total is
    /// not known. `{shown}` is replaced with a number.
    pub history_shown: &'static str,
    /// Home's watching row when the core says
    /// the contributor is not signed in: nothing is contributed.
    pub signed_out: &'static str,
    /// The button beside `signed_out` that opens sign-in. It was first
    /// run's "Continue", which does not name the click (copy-guide rule 2).
    pub sign_in: &'static str,
    /// Settings' line when the core does not answer: Settings shows
    /// nothing the core last reported, so it stops at the first sentence of
    /// [`MONITOR_CORE_UNREACHABLE`] (copy-guide rule 7). DRAFT, NEEDS
    /// APPROVAL (2026-11-04).
    pub settings_core_unreachable: &'static str,
    /// A mission's credit range: projected credit,
    /// labelled as such (owner ruling, 2026-10-02). Never `pending`, which
    /// is submitted credit still being scored: a contribution mission is
    /// apart from the reward ledger (#1174).
    pub projected: &'static str,
    /// Beside projected mission credit: what it is,
    /// and that it is not yet earned.
    pub projected_note: &'static str,
    /// A mission's projected credit range, `{min}` and `{max}`, in the one
    /// unit the data contract names for missions, `points`. A shell shows a
    /// dash for any other unit, never the wire label.
    pub mission_credit_points: &'static str,
    /// The same, when the range is a single figure: `{min}`.
    pub mission_credit_points_one: &'static str,
    /// Approved 2026-10-06. The window the Inference tab's counts
    /// cover, from `window_hours` on `inference_calls` and
    /// `tool_destinations`. `{hours}` is replaced with a number.
    pub window_last_hours: &'static str,
    /// History's word for a contribution whose
    /// status is `submitted`: sent, and not yet scored. The shipping
    /// History's sentence, moved here; never "Submitted", which reads as
    /// done.
    pub history_submitted: &'static str,
    /// The queue's safeguards panel (Ron's #1146 `QueueStatusPanel`).
    pub safeguards: MonitorSafeguardsCopy,
    /// History's refresh and account sign-in controls (#1146).
    pub history_actions: MonitorHistoryActionsCopy,
    /// Ron's #1146 shell, Home and History words (owner ruling,
    /// 2026-10-06): the toolbar toggles, the graph's focus tips, Home's
    /// status lines and History's filters and empty states.
    pub shell: MonitorShellCopy,
    /// Ron's #1146 Home and History structure (the glass parity pass,
    /// 2026-10-07): Home's Missions card, History's headings, project
    /// groups, rows, community panel and credit record.
    pub home_history: MonitorHomeHistoryCopy,
    /// The Traces graph footer's zoom, range and bar words (Ron's #1146
    /// `TracesGraph`).
    pub traces_graph: MonitorTracesGraphCopy,
    /// The flow map's node cards and names (Ron's #1146 `FlowMap`).
    pub flow_map: MonitorFlowMapCopy,
    /// The Settings modal's section list and section rules (#1146
    /// `features/settings/sections.ts`).
    pub settings_nav: MonitorSettingsNavCopy,
    /// The edge rail (Claude Design "Run 1 OS-level Explorations", 1b):
    /// its switch in Settings, its icons' names and its peeks.
    pub edge_rail: MonitorEdgeRailCopy,
    /// The command-line tool's row in Settings and its app-menu item
    /// (owner, 2026-10-29: install the bundled CLI onto the PATH).
    pub cli_tool: MonitorCliToolCopy,
}

/// The command-line tool's words: a row in Settings' system integrations
/// card and an item in the app menu, which put the bundled CLI on the PATH
/// as a symlink (`cli_tool`). `{path}` is the link path, such as
/// `/usr/local/bin/near-ai`. DRAFT, NEEDS APPROVAL: every line.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorCliToolCopy {
    /// The row's title.
    pub title: &'static str,
    /// The row's status, by state: nothing there; our link; our link to an
    /// app that moved; and something this app did not create, which it
    /// refuses to replace.
    pub not_installed: &'static str,
    pub installed: &'static str,
    pub stale: &'static str,
    pub foreign: &'static str,
    /// The row's buttons, and each one's accessible name.
    pub install: &'static str,
    pub uninstall: &'static str,
    pub update_link: &'static str,
    pub install_label: &'static str,
    pub uninstall_label: &'static str,
    pub update_link_label: &'static str,
    /// The app menu's item, by state. Each opens the password prompt.
    pub menu_install: &'static str,
    pub menu_uninstall: &'static str,
    pub menu_update_link: &'static str,
    /// When the change did not happen for a reason other than a cancelled
    /// password prompt, which says nothing.
    pub failed: &'static str,
}

/// The edge rail's words: the optional rail on the right edge of the
/// screen, from the "Run 1 OS-level Explorations" design (1b, "The edge
/// rail, and the menu bar"). Its Tools, Private AI and Compute icons take
/// their names from [`MonitorSettingsNavCopy`], so a section is called the
/// same thing on the rail as in Settings. A singular is its own line;
/// numbers are `{count}` holes and a section's name is `{section}`.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorEdgeRailCopy {
    /// The switch in Settings' system integrations card, and what it does.
    pub setting_toggle: &'static str,
    pub setting_caption: &'static str,
    /// The rail's accessible name, and the closed rail's handle's.
    pub rail_label: &'static str,
    pub handle_label: &'static str,
    /// The mark at the foot of the rail. The rail's icons are named by the
    /// app's tabs (owner, 2026-10-11: one icon per tab, Home, Private AI
    /// and Traces).
    pub open_app: &'static str,
    /// Each peek's link into the app, and its accessible name.
    pub open_section: &'static str,
    pub open_section_label: &'static str,
    /// The Traces peek: what is on this Mac and what was contributed.
    pub on_this_mac: &'static str,
    pub on_this_mac_line_one: &'static str,
    pub on_this_mac_line: &'static str,
    pub in_the_library: &'static str,
    pub in_the_library_line_one: &'static str,
    pub in_the_library_line: &'static str,
    /// Under every peek: the rail reads, and sends nothing.
    pub nothing_sent: &'static str,
}

/// Ron's #1146 words for the Traces graph footer (`traces-graph.tsx`,
/// `traces-model.ts`): the zoom and jump controls, the range pill and each
/// bar's text equivalent. Where Ron pluralised, the singular is its own
/// line.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorTracesGraphCopy {
    pub zoom_out: &'static str,
    pub zoom_in: &'static str,
    pub jump_to_now: &'static str,
    /// The glyphs drawn on the zoom out, zoom in and jump-to-now pills (#1146
    /// `traces-graph.tsx`); each pill's name is the word above.
    pub zoom_out_glyph: &'static str,
    pub zoom_in_glyph: &'static str,
    pub jump_to_now_glyph: &'static str,
    /// The range pill at now: `{hours}` or `{days}` is the window's span.
    pub last_hours: &'static str,
    pub last_days: &'static str,
    /// The range pill `{count}` whole windows back.
    pub hours_back_one: &'static str,
    pub hours_back: &'static str,
    pub days_back_one: &'static str,
    pub days_back: &'static str,
    /// A bar's text equivalent: `{label}` is its day, `{count}` shared and
    /// `{total}` kept.
    pub bar: &'static str,
}

/// Ron's #1146 words for the flow map (`flow-map.tsx`): its accessible
/// names, the node cards' sentences and the hint under a peeked card.
/// Counted nouns are their own lines, singular apart, and fill `{label}`.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorFlowMapCopy {
    /// The map's accessible name, and its zoom controls'.
    pub map_label: &'static str,
    pub zoom_label: &'static str,
    pub sessions_one: &'static str,
    pub sessions: &'static str,
    pub traces_one: &'static str,
    pub traces: &'static str,
    pub folders_one: &'static str,
    pub folders: &'static str,
    pub tools_one: &'static str,
    pub tools: &'static str,
    /// This computer's card: `{label}` is the sessions waiting, `{count}`
    /// those contributed. Approved 2026-10-07, in the owner's words after
    /// the #1273 review: watched sessions are queued unscrubbed until
    /// preview, and the tools record them, so neither this card nor
    /// [`Self::tool_watched`] says "recorded" or "scrubbed".
    pub hub: &'static str,
    /// The library's card: `{label}` is the traces contributed. Approved
    /// 2026-10-07 (owner wording after the #1273 review): folders set to
    /// Never do not wait, so it names Ask rather than "every other".
    pub library: &'static str,
    /// A tool's card title: `{label}` is its folders.
    pub tool_title: &'static str,
    /// A watched tool, then what waits for it. Approved 2026-10-07.
    pub tool_watched: &'static str,
    pub tool_waiting: &'static str,
    pub tool_nothing_waiting: &'static str,
    /// A tool that is off, and one the core has no declaration for. Approved
    /// 2026-10-07.
    pub tool_off: &'static str,
    pub tool_unset: &'static str,
    /// A folder's card: its rule, `{label}` the rule's name, and its
    /// counts, `{label}` the sessions waiting.
    pub folder_rule: &'static str,
    pub folder_rule_unset: &'static str,
    pub folder_counts: &'static str,
    /// The Private AI destination's card and the line under its node:
    /// `{label}` is the tools connected.
    pub connected: &'static str,
    pub connected_line: &'static str,
    /// The Traces legend's last item: a tool that is not watched, drawn
    /// dashed. "Not watched", without "Tool" (owner, 2026-10-12). DRAFT,
    /// NEEDS APPROVAL.
    pub legend_not_watched: &'static str,
    /// The "+N" pill under the folders draws the next few of them (owner,
    /// 2026-10-15). Its visible text is the count alone; these are its
    /// accessible names, `{count}` the folders the click draws. DRAFT,
    /// NEEDS APPROVAL.
    pub reveal_folders_one: &'static str,
    pub reveal_folders: &'static str,
    /// Once every folder is drawn, the pill folds them back: its visible
    /// text, then its accessible name. DRAFT, NEEDS APPROVAL.
    pub fold_folders: &'static str,
    pub fold_folders_label: &'static str,
    /// The tool group between the folders and this computer (owner,
    /// 2026-10-16): its heading, and a coin's line under its name,
    /// `{count}` the traces waiting from that tool. DRAFT, NEEDS APPROVAL.
    pub tools_heading: &'static str,
    pub coin_waiting: &'static str,
    /// The legend's item for the lock on each coin: a tool's memory files
    /// are never collected. DRAFT, NEEDS APPROVAL.
    pub legend_memory: &'static str,
    /// `legend_memory` on every computer but a Mac. Approved by the owner
    /// 2026-11-17.
    pub legend_memory_computer: &'static str,
    /// The trace's card, at the foot of the Traces map and at the top of
    /// the Traces tab, while a trace is contributed or kept and after one
    /// is dismissed (owner, 2026-10-19): what is happening to it, the
    /// heading over the trace, what happens to the tool's memory, and a
    /// note, `{tool}` the tool's name. The dismissal's tag and note are
    /// the owner's (2026-10-19); the rest are DRAFT, NEEDS APPROVAL.
    pub transfer_contributing: &'static str,
    pub transfer_keeping: &'static str,
    pub transfer_dismissed: &'static str,
    pub transfer_trace: &'static str,
    pub memory_stays: &'static str,
    /// `memory_stays` on every computer but a Mac. Approved by the owner
    /// 2026-11-17.
    pub memory_stays_computer: &'static str,
    pub transfer_contribute_note: &'static str,
    /// The contribute note on a batch card for traces from several tools:
    /// it names no one tool (owner, 2026-10-20).
    pub transfer_contribute_note_mixed: &'static str,
    pub transfer_keep_note: &'static str,
    /// `transfer_keep_note` on every computer but a Mac. Approved by the
    /// owner 2026-11-17.
    pub transfer_keep_note_computer: &'static str,
    pub transfer_dismiss_note: &'static str,
    /// A batch card's count, when one submit sends several traces at once
    /// (owner, 2026-10-19: one card for the batch, not a stack of them).
    /// DRAFT, NEEDS APPROVAL.
    pub transfer_traces: &'static str,
    /// The tools' own memory files, which stay on this Mac: named on that
    /// card for the tools whose files are known. DRAFT, NEEDS APPROVAL.
    pub memory_claude_code: &'static str,
    pub memory_codex: &'static str,
    pub memory_opencode: &'static str,
    pub memory_gemini_cli: &'static str,
    pub memory_cline: &'static str,
    /// Under this computer while a contribution's traces are being
    /// gathered for the trip to the library, `{count}` of `{total}`; and
    /// after traces are kept. DRAFT, NEEDS APPROVAL.
    pub collected: &'static str,
    pub kept_here_one: &'static str,
    pub kept_here: &'static str,
    /// `kept_here_one` and `kept_here` on every computer but a Mac.
    /// Approved by the owner 2026-11-17.
    pub kept_here_one_computer: &'static str,
    pub kept_here_computer: &'static str,
    /// The Traces map's style switch in Settings, General (owner,
    /// 2026-10-19): on, a contribution flies by rocket from a launch pad
    /// to a space station; off, this Mac is a laptop and the library an
    /// orb the traces rise to. Its card's title, the switch, and what it
    /// does, in the owner's words (2026-10-19).
    pub style_title: &'static str,
    pub style_toggle: &'static str,
    ///
    /// The caption's first sentence was "GUI change only.", which is
    /// jargon. DRAFT, NEEDS APPROVAL (2026-11-04).
    pub style_caption: &'static str,
    /// The Private AI destination's label: the credential the tools'
    /// calls are answered with.
    pub credential: &'static str,
    /// Under the destination when the core lists no tool.
    pub none_found: &'static str,
}

/// Ron's #1146 Settings section names (`features/settings/sections.ts`), in
/// his order: the modal's section list, and the rule that opens each
/// section in its body. Plain labels. A shell that draws a section #1146
/// folds into another (notifications and updates, under startup) draws it
/// under that section's name.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorSettingsNavCopy {
    /// Ron's #1146 name for the section macOS now calls Account. GTK,
    /// Windows and Tauri still read it.
    pub connection: &'static str,
    /// macOS's name for that section since the Settings IA review: who you
    /// are, the NEAR AI login, devices, and signing out. Owner-approved
    /// 2026-11-04 (D1).
    pub account: &'static str,
    /// macOS's section for NEAR AI credit payouts. Owner-approved 2026-11-04
    /// (D2).
    pub payouts: &'static str,
    /// macOS's General: the appearance, the edge rail, the Traces map's
    /// style and Home's promotions (`SettingsWords.general`).
    pub general: &'static str,
    pub startup: &'static str,
    pub watching: &'static str,
    /// Approved 2026-10-08 (button rule).
    pub uses: &'static str,
    pub profile: &'static str,
    pub folders: &'static str,
    pub tools: &'static str,
    pub private_ai: &'static str,
    pub witness: &'static str,
    pub projects: &'static str,
    /// The section list's name; the section's own heading stays
    /// `changes_heading`. Approved 2026-10-08 (button rule).
    pub log: &'static str,
    pub compute: &'static str,
    /// macOS's list row for the sharing group (projects, data uses, the
    /// public profile and the change log), one row since the owner asked to
    /// shrink Settings (2026-12-21).
    pub sharing: &'static str,
    /// macOS's list row for the advanced group (the redaction witness and
    /// Compute). Owner request 2026-12-21.
    pub advanced: &'static str,
}

/// Ron's #1146 words for the monitor's toolbar, the Traces graph's focus
/// button, Home and History (`monitor-toolbar.tsx`, `monitor-shell.tsx`,
/// `home-view.tsx`, `history-filter.tsx`, `history-page.tsx`,
/// `history-row.tsx`). Where Ron pluralised with a helper, the singular is
/// its own line.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorShellCopy {
    /// The toolbar's graph, flow map and inspector toggles, by state: each
    /// names what pressing it does.
    pub show_graph: &'static str,
    pub hide_graph: &'static str,
    pub show_map: &'static str,
    pub hide_map: &'static str,
    pub show_inspector: &'static str,
    pub hide_inspector: &'static str,
    /// The graph's focus button: nothing selected, focused, and `{tool}`
    /// the selected session's tool.
    pub focus_needs_selection: &'static str,
    pub focus_whole_map: &'static str,
    pub focus_tool: &'static str,
    /// The breadcrumb's icon-only back button's name.
    pub back_to_home: &'static str,
    /// Home's status card: watching N tools.
    pub watching_tools_one: &'static str,
    pub watching_tools: &'static str,
    /// Home's status card's second line.
    pub waiting_for_you_one: &'static str,
    pub waiting_for_you: &'static str,
    /// Joined to the line above with a middle dot.
    pub worth_a_second_look: &'static str,
    pub nothing_waiting: &'static str,
    /// Home's History card, before anything was contributed.
    pub nothing_contributed: &'static str,
    /// Home's History card accessory: `{amount}` is the pending credit.
    pub credit_pending_amount: &'static str,
    /// History's filters, in Ron's order. `submitted` is History's status
    /// word for it (`history_copy::WAITING_TO_BE_SCORED`).
    pub filter_all: &'static str,
    pub filter_accepted: &'static str,
    pub filter_submitted: &'static str,
    pub filter_quarantined: &'static str,
    pub filter_withdrawn: &'static str,
    /// History's list, empty, and empty under a filter.
    pub history_empty: &'static str,
    pub history_filter_empty: &'static str,
    /// A History row's way into its details.
    pub open: &'static str,
    /// The menu's pause and resume (#1146 `tray.rs`), and the pause
    /// lengths. "Until morning" is native's own: #1146 has no
    /// counterpart. The three lengths: Approved 2026-10-08 (button rule).
    pub pause_watcher: &'static str,
    pub resume_watcher: &'static str,
    pub pause_hour: &'static str,
    pub pause_morning: &'static str,
    pub pause_until_resumed: &'static str,
    /// Settings: the login switch, the projects list before discovery, and
    /// the change log's heading (#1146 `platform-panel.tsx`,
    /// `projects-panel.tsx`, `sections.ts`).
    pub start_at_login: &'static str,
    pub projects_empty: &'static str,
    pub changes_heading: &'static str,
    /// The monitor's tabs, the tab strip's accessible name, and the map's
    /// view selector's accessible name: words macOS held in Swift until
    /// 2026-10-06.
    pub tab_home: &'static str,
    pub tab_inference: &'static str,
    pub tab_traces: &'static str,
    pub tabs_label: &'static str,
    pub map_views_label: &'static str,
    /// Settings cards' two-level heads (#1146 `settings-page.tsx`,
    /// `consent-settings-panel.tsx`, `platform-panel.tsx`): an eyebrow over
    /// an h2, and the re-read link at the right. A shell uppercases the
    /// eyebrows.
    pub settings_refresh: &'static str,
    /// Each Settings card's re-read button's accessible name and tooltip,
    /// naming what it re-reads, so the repeated "Refresh" buttons are told
    /// apart (copy-guide rule 5). DRAFT, NEEDS APPROVAL (2026-11-04).
    pub settings_refresh_desktop: &'static str,
    pub settings_refresh_uses: &'static str,
    /// Startup's updates card's eyebrow. It was spelled in the macOS shell
    /// (copy-guide rule 8). General's words stay the shell's: General never
    /// waits on the core (owner decision D20, 2026-11-04).
    pub updates_eyebrow: &'static str,
    pub consent_eyebrow: &'static str,
    pub desktop_eyebrow: &'static str,
    pub desktop_title: &'static str,
    /// The Watching section's watcher card (#1146 `settings-page.tsx`):
    /// its eyebrow and title, the chip for each state, and what pausing
    /// does. The buttons are `pause_watcher` and `resume_watcher`.
    ///
    /// The eyebrow was "Daemon", an internal word. DRAFT, NEEDS APPROVAL
    /// (2026-11-04).
    pub watcher_eyebrow: &'static str,
    pub watcher_title: &'static str,
    pub watcher_watching: &'static str,
    pub watcher_paused: &'static str,
    /// Approved 2026-10-07: says what a pause
    /// does and does not do to queued sessions and consent.
    pub watcher_caption: &'static str,
    /// The Connection card's chip (#1146 `connection-panel.tsx`): enrolled,
    /// or queued here only.
    pub connection_ready: &'static str,
    pub connection_local_only: &'static str,
    /// The expander a popover notice folds its explanations behind (owner,
    /// 2026-10-19: a notice's info strings collapse into a toggle).
    /// Approved 2026-10-19.
    pub notice_details: &'static str,
}

/// Ron's #1146 Home and History words that carry their structure
/// (`home-view.tsx`, `history-page.tsx`, `history-row.tsx`,
/// `community-panel.tsx`, `credit-record-panel.tsx`), verbatim. Numbers are
/// `{name}` holes and a singular is its own line. Pending credit is never
/// said bare: a shell shows it only beside the commons' statement of what it
/// waits on (D6), so there is no per-row pending line here.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MonitorHomeHistoryCopy {
    /// Home's Missions card: the accessory tag, the empty line, and each
    /// draft's source count.
    pub drafts_tag: &'static str,
    pub no_mission_drafts: &'static str,
    pub sources_one: &'static str,
    pub sources: &'static str,
    /// Home's way into the commons mission catalogue, which #1146 has no
    /// place for (its Missions card is the drafts).
    pub mission_catalogue: &'static str,
    /// History's page description, under the breadcrumb, and the History
    /// card's subtitle on Home.
    pub history_description: &'static str,
    /// The subtitles under Home's Missions, Insights and mission catalogue
    /// card titles (owner, 2026-10-11: Home's cards are headed as the
    /// Private AI cards are). DRAFT, NEEDS APPROVAL.
    pub missions_subtitle: &'static str,
    pub insights_subtitle: &'static str,
    pub catalogue_subtitle: &'static str,
    /// Home's Uncontributed tile (owner, 2026-10-12): its label, the size
    /// of what waits on this Mac, and the estimated credit it could earn.
    /// DRAFT, NEEDS APPROVAL.
    pub uncontributed: &'static str,
    pub uncontributed_size: &'static str,
    pub uncontributed_estimate: &'static str,
    /// Home's section titles over its groups of cards, and the Private AI
    /// section's line while NEAR AI is signed out, beside the managed
    /// copy's "Sign in" (owner, 2026-10-20, in the owner's words).
    pub section_private_ai: &'static str,
    pub section_traces: &'static str,
    pub section_account: &'static str,
    pub private_ai_sign_in: &'static str,
    /// Beside the Account heading while its figures wait on a sign-in,
    /// before the managed copy's "Sign in" as a link; the Account cards
    /// themselves say nothing about signing in (owner, 2026-11-02, in the
    /// owner's words: "No data - Sign in").
    pub account_no_data: &'static str,
    /// Home's Traces hero, which leads Home (owner, 2026-10-28: the macOS
    /// MVP is "contribute traces, earn credit", so it is the first card,
    /// over Private AI): its title and the way into Traces. No line under
    /// the title: the steps say it (product owner, 2026-11-02: reduce the
    /// copy). The title is DRAFT, NEEDS APPROVAL; "Start earning" was
    /// approved 2026-10-28.
    pub traces_hero_title: &'static str,
    pub traces_hero_action: &'static str,
    /// The hero's three steps, left to right, each a title over one line
    /// (owner, 2026-10-29, from the owner's mock-up): contribute, earn,
    /// spend on Private AI. Each line says what happens in its step, in a
    /// sentence or two (Ron, 2026-11-09: the earlier "Traces from tools",
    /// "For each trace" and "With your credit" were too short). The three
    /// lines were approved by Ron on 2026-11-09, the earn line reworded the
    /// same day to say "final" rather than "pending", which no Home word
    /// says bare (D6); the titles are DRAFT, NEEDS APPROVAL (2026-11-02
    /// rewrite).
    pub traces_hero_step_contribute: &'static str,
    pub traces_hero_step_contribute_detail: &'static str,
    pub traces_hero_step_earn: &'static str,
    pub traces_hero_step_earn_detail: &'static str,
    pub traces_hero_step_use: &'static str,
    pub traces_hero_step_use_detail: &'static str,
    /// Under the Traces hero while Train coding models is off (product
    /// owner, 2026-11-05): `NO_CREDIT_REMINDER` from `consent_copy`, and
    /// its one click to Settings.
    pub no_credit_body: &'static str,
    pub no_credit_open_settings: &'static str,
    /// Home's summary line, over everything else on Home (owner request
    /// 2026-12-21: "12 traces shared, credits pending"). `{count}` is the
    /// traces shared, all time; the pending forms while credit waits to
    /// settle. They say "still being scored", the table's own words for it,
    /// because a bare "pending" is ruled out here (D6). Approved by the
    /// owner 2026-12-21.
    pub summary_shared: &'static str,
    pub summary_shared_one: &'static str,
    pub summary_shared_pending: &'static str,
    pub summary_shared_pending_one: &'static str,
    /// Home's Credit earned tile: the account's whole total under this
    /// Mac's figure, `{amount}` the commons' lifetime points (product
    /// owner, 2026-10-29: show the account-wide total, and leave the change
    /// since yesterday out). DRAFT, NEEDS APPROVAL.
    pub credit_account_total: &'static str,
    /// Home's Insights promotion: today's routed tokens, and its line while
    /// no figures are read. DRAFT, NEEDS APPROVAL.
    pub insights_today: &'static str,
    pub insights_teaser: &'static str,
    /// Home's NEAR AI campaign card, under the stat tiles. PLACEHOLDER copy
    /// until a campaign source exists (owner, 2026-10-12). DRAFT, NEEDS
    /// APPROVAL.
    pub campaign_eyebrow: &'static str,
    pub campaign_title: &'static str,
    pub campaign_body: &'static str,
    pub campaign_action: &'static str,
    /// The hero promotions' calls to action on Missions and Insights
    /// (owner, 2026-10-12). DRAFT, NEEDS APPROVAL.
    pub missions_action: &'static str,
    pub insights_action: &'static str,
    /// Settings' switch for Home's promotion card (owner, 2026-10-27):
    /// off, the campaign card never shows. Its card heading, the switch
    /// and the line under it. DRAFT, NEEDS APPROVAL.
    pub promotions_title: &'static str,
    pub promotions_toggle: &'static str,
    pub promotions_caption: &'static str,
    /// Settings' switch for the Dock and menu-bar icon credit-arrival
    /// animation (on by default; off disables both icon animations).
    pub credit_icon_animation_title: &'static str,
    pub credit_icon_animation_toggle: &'static str,
    pub credit_icon_animation_caption: &'static str,
    /// The Linux app's words for the same switch, naming the taskbar and
    /// tray where the Mac names the Dock and menu bar. The Linux card shows
    /// these in place of the Mac's toggle and caption. The Linux app reads
    /// them from this struct; they stay out of the JSON the Mac decodes,
    /// which carries exactly the fields that shell reads.
    #[serde(skip_serializing)]
    pub credit_icon_animation_toggle_linux: &'static str,
    #[serde(skip_serializing)]
    pub credit_icon_animation_caption_linux: &'static str,
    /// The contribution list card's eyebrow and heading.
    pub submissions: &'static str,
    pub contribution_history: &'static str,
    /// While History is first read.
    pub reading_history: &'static str,
    /// The filter's accessible name.
    pub filter_label: &'static str,
    /// A project group's eyebrow and its record count.
    pub project: &'static str,
    pub records_one: &'static str,
    pub records: &'static str,
    /// A row's status line; `{label}` is History's status word.
    pub status_line: &'static str,
    /// A row's settled credit; `{amount}` is the figure.
    pub row_credit: &'static str,
    /// A decided row that earned no credit, in place of `row_credit`;
    /// `{label}` is the reason's words (`history_copy::CREDIT_OUTCOME_LABELS`).
    /// DRAFT, NEEDS APPROVAL.
    pub row_no_credit: &'static str,
    /// The privacy review card's heading, by count.
    pub held_count_one: &'static str,
    pub held_count: &'static str,
    /// The community panel: its heading and its cells. `{label}` is the
    /// commons' window label.
    pub public_standing: &'static str,
    pub novelty_credit: &'static str,
    pub accepted_in_window: &'static str,
    pub accept_rate: &'static str,
    pub analytics_withheld: &'static str,
    /// The credit record card: eyebrow, heading, the pending figure's
    /// label, and the chip before the first sync.
    pub credit_record: &'static str,
    pub about_credit: &'static str,
    /// Approved 2026-10-07, without #1146's "Today credit is a record"
    /// sentence (owner ruling). What credit is.
    pub about_credit_body: &'static str,
    pub still_being_scored: &'static str,
    pub not_synced: &'static str,
}

/// The one table of the monitor screens' words. See [`MonitorScreensCopy`].
#[must_use]
pub fn monitor_screens_copy() -> MonitorScreensCopy {
    MonitorScreensCopy {
        computer: crate::this_computer_start!(),
        commons: "Library \u{00b7} commons",
        waiting: "Waiting",
        folders: "Folders",
        watched: "Watched",
        off: "Off",
        on: "On",
        connected: "Connected",
        reduce: "Zoom map out",
        enlarge: "Zoom map in",
        calls: "Calls",
        models: "Models",
        priced: "Priced",
        unknown: "Unknown",
        proof_verified: "Verified",
        proof_gateway_only: "Gateway only",
        proof_unattested: "No proof",
        proof_pending: "Pending",
        proof_unavailable: "Unavailable",
        proof_failed: "Check failed",
        proof_outside: "External",
        proof_unrecorded: "Not recorded",
        history: "History",
        contributed: "Contributed",
        watching: "Watching",
        paused: "Paused",
        summary: "Summary",
        week: "Week",
        month: "Month",
        total: "Total",
        held: "Held",
        withdrawn: "Withdrawn",
        credit: "Credit",
        credit_final: "Final",
        pending: "Pending",
        community: "Community",
        rank: "Rank",
        window: "Window",
        approved: "Approved",
        unrecorded: "Unrecorded",
        missions: "Missions",
        contribution_mode: "Contribution mode",
        mixed: "Mixed",
        shared: "shared",
        kept: "kept",
        recent_activity: "Recent activity",
        flagged: SECOND_LOOK_HEADING,
        open_app: concat!("Open ", crate::app_name!()),
        check_for_updates: "Check for Updates\u{2026}",
        about_app: concat!("About ", crate::app_name!()),
        manage_rules: "Manage rules…",
        // #1146 tray word (`tray.rs`), with the ellipsis of a command that
        // opens a window; the modal it opens is titled bare "Settings".
        settings: "Settings\u{2026}",
        settings_title: "Settings",
        settings_subtitle: concat!(
            "What ",
            crate::this_computer!(),
            " watches, and what your traces are allowed to do."
        ),
        settings_sections: "Settings sections",
        close: "Close",
        view: "View options",
        graph: "Graph",
        show_ignored_folders: "Show ignored folders",
        focus: "Focus",
        previous: "Previous period",
        next: "Next period",
        credit_pending: "Credit",
        credit_received: "Credit earned",
        credit_pending_title: "Credit pending",
        open_traces: "Open Traces",
        quit: "Quit",
        core_unreachable: MONITOR_CORE_UNREACHABLE,
        request_failed: MONITOR_REQUEST_FAILED,
        held_for_review: crate::history_copy::HELD_FOR_PRIVACY_REVIEW,
        held_explanation: crate::history_copy::HELD_ROW_BODY,
        credit_not_currency: "A credit is a signed record that a contribution was accepted. It is not currency.",
        history_shown_of: "Showing the newest {shown} of {total}",
        history_shown: "Showing the newest {shown}",
        signed_out: "Not signed in",
        sign_in: "Sign in",
        settings_core_unreachable: "The watcher isn't answering.",
        projected: "Projected",
        projected_note: "Projected credit is an estimate for a contribution that matches a mission. \
            It is not earned until a contribution is accepted and scored.",
        mission_credit_points: "{min}–{max} points",
        mission_credit_points_one: "{min} points",
        window_last_hours: "Last {hours} hours",
        history_submitted: crate::history_copy::WAITING_TO_BE_SCORED,
        safeguards: MonitorSafeguardsCopy {
            eyebrow: "RUNTIME",
            heading: "Contribution safeguards",
            inference_routing: "Inference routing",
            // DRAFT, NEEDS APPROVAL (2026-11-04).
            daemon_owned: "set by the app",
            rows_unavailable_one: "1 row unavailable",
            rows_unavailable: "{count} rows unavailable",
            capacity_unreadable: "Some approved traces may be waiting and have not been sent, \
                but this build could not read how many or why.",
            routing_not_declared: "Not declared",
            routing_awaiting_rows: "Waiting for Private AI records",
            routing_rows_seen: "Receiving Private AI records",
            routing_token_unreadable: "Private AI records unreadable",
            routing_unknown: "Unknown",
        },
        history_actions: MonitorHistoryActionsCopy {
            request_refresh: "Refresh",
            requesting: "Requesting\u{2026}",
            refresh_requested: "Asked for the latest results. Changes show here when they arrive.",
            refresh_failed: "Could not ask for updates. Nothing changed; try again.",
            checking_account: "Checking account session\u{2026}",
            sign_in_to_withdraw: "Sign in",
            waiting_for_sign_in: "Waiting for sign-in\u{2026}",
            complete_sign_in: "Complete sign-in in your browser. This may take up to five minutes.",
            // #1146's sentences (`use-history-withdrawal.ts`); none names
            // machinery, so the ban below holds them as it held native's.
            sign_in_inactive: "Sign-in finished, but the account session is not active. \
                Withdrawal remains unavailable.",
            sign_in_unverified: "Sign-in finished, but account status could not be verified. \
                Retry sign-in before withdrawing.",
            sign_in_failed: "Sign-in did not finish. Withdrawal was not completed; try signing in again.",
        },
        shell: MonitorShellCopy {
            show_graph: "Show the graph",
            hide_graph: "Hide the graph",
            show_map: "Show the flow map",
            hide_map: "Hide the flow map",
            show_inspector: "Show the inspector",
            hide_inspector: "Hide the inspector",
            focus_needs_selection: "Select a tool, project or trace first",
            focus_whole_map: "Back to the whole map",
            back_to_home: "Back to Home",
            focus_tool: "Show {tool} in the map",
            watching_tools_one: "Watching 1 tool",
            watching_tools: "Watching {count} tools",
            waiting_for_you_one: "1 trace waiting for you",
            waiting_for_you: "{count} traces waiting for you",
            worth_a_second_look: "{count} worth a second look",
            nothing_waiting: "Nothing waiting for you",
            nothing_contributed: concat!(
                "Nothing contributed from ",
                crate::this_computer!(),
                " yet."
            ),
            credit_pending_amount: "{amount} credit pending",
            filter_all: "All",
            filter_accepted: "In commons",
            filter_submitted: crate::history_copy::WAITING_TO_BE_SCORED,
            filter_quarantined: "Privacy review",
            filter_withdrawn: "Withdrawn",
            history_empty: concat!(
                "No submissions recorded on ",
                crate::this_computer!(),
                " yet."
            ),
            history_filter_empty: "No submissions match this filter.",
            open: "Open",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P82).
            pause_watcher: "Pause",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P83).
            resume_watcher: "Resume",
            pause_hour: "1 hour",
            pause_morning: "Until morning",
            pause_until_resumed: "Until resumed",
            start_at_login: concat!("Start ", crate::app_name!(), " at login"),
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P124).
            projects_empty: "No projects yet.",
            changes_heading: "Change log",
            tab_home: "Home",
            tab_inference: "Private AI",
            tab_traces: "Traces",
            tabs_label: "Monitor",
            map_views_label: "Map view",
            settings_refresh: "Refresh",
            // DRAFT, NEEDS APPROVAL (2026-11-04).
            settings_refresh_desktop: "Refresh system integrations",
            settings_refresh_uses: "Refresh data uses",
            updates_eyebrow: "Updates",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P140).
            consent_eyebrow: "",
            desktop_eyebrow: "Desktop",
            desktop_title: "System integrations",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P79).
            watcher_eyebrow: "",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P85).
            watcher_title: "Watcher",
            watcher_watching: "Watching",
            watcher_paused: "Paused",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P78).
            watcher_caption: "Pausing stops contribution. Queued traces and consent are unchanged.",
            connection_ready: "Ready",
            connection_local_only: "Local only",
            notice_details: "Details",
        },
        traces_graph: MonitorTracesGraphCopy {
            zoom_out: "Zoom out",
            zoom_in: "Zoom in",
            jump_to_now: "Jump to now",
            zoom_out_glyph: "\u{2212}",
            zoom_in_glyph: "+",
            jump_to_now_glyph: "\u{203a}|",
            last_hours: "Last {hours} hours",
            last_days: "Last {days} days",
            hours_back_one: "{hours} hours, 1 window back",
            hours_back: "{hours} hours, {count} windows back",
            days_back_one: "{days} days, 1 window back",
            days_back: "{days} days, {count} windows back",
            bar: "{label}: {count} shared, {total} kept",
        },
        flow_map: MonitorFlowMapCopy {
            map_label: "Flow map",
            zoom_label: "Map zoom",
            sessions_one: "1 trace",
            sessions: "{count} traces",
            traces_one: "1 trace",
            traces: "{count} traces",
            folders_one: "1 folder",
            folders: "{count} folders",
            tools_one: "1 tool",
            tools: "{count} tools",
            hub: "Traces are collected here. {label} waiting for you; {count} contributed.",
            library: concat!(
                "{label} contributed from ",
                crate::this_computer!(),
                ". Folders set to contribute \
                automatically send scrubbed traces here; folders set to Ask wait for you."
            ),
            tool_title: "{tool} \u{00b7} {label}",
            tool_watched: concat!(
                "Watched: new traces are collected on ",
                crate::this_computer!(),
                "."
            ),
            tool_waiting: "{count} waiting for you.",
            tool_nothing_waiting: "Nothing waiting.",
            tool_off: "Not watched: nothing new is read from this tool.",
            tool_unset: "No traces folder set for this tool yet.",
            folder_rule: "Rule: {label}.",
            folder_rule_unset: "Rule: not set.",
            folder_counts: "{label} waiting, {count} contributed.",
            connected: "{label} connected.",
            connected_line: "{label} connected",
            legend_not_watched: "Not watched",
            reveal_folders_one: "Show 1 more folder",
            reveal_folders: "Show {count} more folders",
            fold_folders: "Show fewer",
            fold_folders_label: "Show fewer folders",
            tools_heading: "Tools",
            coin_waiting: "{count} waiting",
            legend_memory: "Memory stays on this Mac",
            legend_memory_computer: "Memory stays on this computer",
            transfer_contributing: "Contributing",
            transfer_keeping: "Keeping",
            transfer_dismissed: "Dismissed",
            transfer_trace: "Trace",
            memory_stays: "Memory files stay on this Mac.",
            memory_stays_computer: "Memory files stay on this computer.",
            transfer_contribute_note: "What {tool} read from its memory is part of the trace, \
                and is scrubbed with it before it leaves.",
            transfer_contribute_note_mixed: "Each tool's memory is scrubbed before it's sent.",
            transfer_keep_note: "The trace stays on this Mac with its memory. Nothing is sent.",
            transfer_keep_note_computer: "The trace stays on this computer with its memory. Nothing is sent.",
            transfer_dismiss_note: "Removed from the traces waiting for you. Nothing was sent.",
            transfer_traces: "{count} traces",
            memory_claude_code: "CLAUDE.md, memory/",
            memory_codex: "AGENTS.md",
            memory_opencode: "AGENTS.md",
            memory_gemini_cli: "GEMINI.md",
            memory_cline: ".clinerules",
            collected: "Collected {count} of {total}",
            kept_here_one: "Kept on this Mac",
            kept_here: "{count} kept on this Mac",
            kept_here_one_computer: "Kept on this computer",
            kept_here_computer: "{count} kept on this computer",
            style_title: "Traces map",
            style_toggle: "Rocket mode",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P231).
            style_caption: "Changes only how the map looks.",
            credential: "NEAR AI credential",
            none_found: "No configured tools found.",
        },
        home_history: MonitorHomeHistoryCopy {
            drafts_tag: "Drafts",
            no_mission_drafts: concat!("No mission drafts on ", crate::this_computer!(), "."),
            sources_one: "1 source",
            sources: "{count} sources",
            mission_catalogue: "Mission catalogue",
            history_description: "What you have contributed, and what is still being reviewed.",
            missions_subtitle: "Proposed runs waiting for your review.",
            insights_subtitle: concat!(
                "Patterns in how you use your agents, read on ",
                crate::this_computer!(),
                "."
            ),
            catalogue_subtitle: "What the commons is asking for.",
            uncontributed: "Not contributed",
            uncontributed_size: "{size}",
            uncontributed_estimate: "Could earn {min}\u{2013}{max}",
            section_private_ai: "Private AI",
            section_traces: "Traces",
            section_account: "Account",
            account_no_data: "No data",
            private_ai_sign_in: "Sign in to NEAR AI to get started.",
            traces_hero_title: "Your traces earn Private AI credit",
            traces_hero_action: "Start earning",
            traces_hero_step_contribute: "Contribute",
            traces_hero_step_contribute_detail: "Share traces from your coding tools. Keys, emails and file paths are removed before they're sent.",
            traces_hero_step_earn: "Earn credit",
            traces_hero_step_earn_detail: "Each accepted trace earns credit. It becomes final once it settles.",
            traces_hero_step_use: "Use Private AI",
            traces_hero_step_use_detail: "Spend your credit on Claude Code, Codex or OpenCode sessions through Private AI.",
            no_credit_body: crate::consent_copy::NO_CREDIT_REMINDER,
            no_credit_open_settings: "Open Settings",
            summary_shared: "{count} traces shared",
            summary_shared_one: "1 trace shared",
            summary_shared_pending: "{count} traces shared, credit still being scored",
            summary_shared_pending_one: "1 trace shared, credit still being scored",
            credit_account_total: "{amount} across your account",
            insights_today: "{total} tokens today",
            insights_teaser: "See where your agents spend their tokens.",
            campaign_eyebrow: "New on NEAR AI",
            campaign_title: "A new model just launched",
            campaign_body: "Placeholder campaign copy: try the newest model in Private AI.",
            campaign_action: "Try it",
            missions_action: "Review drafts",
            insights_action: "See insights",
            promotions_title: "Home",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P234).
            promotions_toggle: "Show promotions",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P232).
            promotions_caption: "News from NEAR AI, such as a new model.",
            credit_icon_animation_title: "Credit arrivals",
            credit_icon_animation_toggle: "Animate Dock and menu bar icons",
            credit_icon_animation_caption: "Burst gold coins on the Dock and menu bar icons when credits arrive.",
            credit_icon_animation_toggle_linux: CREDIT_ICON_ANIMATION_TOGGLE_TASKBAR,
            credit_icon_animation_caption_linux: CREDIT_ICON_ANIMATION_CAPTION_TASKBAR,
            submissions: "Submissions",
            contribution_history: "Contribution history",
            reading_history: "Reading local history\u{2026}",
            filter_label: "Filter history",
            project: "Project",
            records_one: "1 record",
            records: "{count} records",
            status_line: "Status: {label}",
            row_credit: "credit {amount}",
            row_no_credit: "no credit: {label}",
            held_count_one: "1 held for privacy review",
            held_count: "{count} held for privacy review",
            public_standing: "Public standing",
            novelty_credit: "Novelty credit",
            accepted_in_window: "Accepted \u{00b7} {label}",
            accept_rate: "Accept rate",
            analytics_withheld: "Aggregate analytics withheld by policy.",
            credit_record: "Credit record",
            about_credit: "About credit.",
            about_credit_body: "Contributions earn credit points, scored on novelty and information \
                richness.",
            still_being_scored: "Still being scored",
            not_synced: "Not synced yet",
        },
        settings_nav: MonitorSettingsNavCopy {
            connection: "Connection",
            account: "Account",
            payouts: "Payouts",
            general: "General",
            startup: "Startup & notifications",
            watching: "Watching",
            uses: "Data uses",
            profile: "Public profile",
            folders: "Watched folders",
            tools: "Tools",
            private_ai: "Private AI",
            witness: "Redaction witness",
            projects: "Projects",
            log: "Change log",
            compute: "Compute",
            sharing: "Sharing",
            advanced: "Advanced",
        },
        edge_rail: MonitorEdgeRailCopy {
            setting_toggle: "Show the edge rail",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P233).
            setting_caption: "Point at the screen's right edge to glance at Home, Private AI and traces.",
            rail_label: "Edge rail",
            handle_label: "Open the edge rail",
            open_app: concat!("Open ", crate::app_name!()),
            open_section: "Open {section}",
            open_section_label: concat!("Open {section} in ", crate::app_name!()),
            on_this_mac: "On this Mac",
            on_this_mac_line_one: "1 session waiting here. Nothing leaves until you send it.",
            on_this_mac_line: "{count} sessions waiting here. Nothing leaves until you send it.",
            in_the_library: "In the library",
            in_the_library_line_one: concat!(
                "1 contribution sent from ",
                crate::this_computer!(),
                "."
            ),
            in_the_library_line: concat!(
                "{count} contributions sent from ",
                crate::this_computer!(),
                "."
            ),
            nothing_sent: "Nothing is sent from the rail.",
        },
        cli_tool: MonitorCliToolCopy {
            title: "Command-line tool",
            not_installed: "Not installed",
            installed: "Installed: {path}",
            stale: "Link out of date: {path}",
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P250).
            foreign: "Another file is already at {path}.",
            install: "Install",
            uninstall: "Uninstall",
            update_link: "Update link",
            install_label: "Install command-line tool",
            uninstall_label: "Uninstall command-line tool",
            update_link_label: "Update command-line tool link",
            menu_install: "Install Command-Line Tool\u{2026}",
            menu_uninstall: "Uninstall Command-Line Tool\u{2026}",
            menu_update_link: "Update Command-Line Tool Link\u{2026}",
            failed: "Couldn't change {path}.",
        },
    }
}

/// The credit-arrival switch's words for a taskbar and tray, shared by the
/// Linux keys (`credit_icon_animation_toggle_linux`) and the Windows table
/// (owner-approved 2026-11-19, "Same as Linux"), so the two cannot drift.
const CREDIT_ICON_ANIMATION_TOGGLE_TASKBAR: &str = "Animate taskbar and tray icons";
const CREDIT_ICON_ANIMATION_CAPTION_TASKBAR: &str =
    "Burst gold coins on the tray icon and flag the taskbar when credits arrive.";

/// The Windows app's words where it cannot say what the Mac says: Settings'
/// credit-arrival switch names the taskbar and tray, where the Mac names the
/// Dock and menu bar; and the Look inside window's title, a window there and
/// a sheet on the Mac. A table of its own, so the Mac's monitor export keeps
/// exactly the fields that shell decodes, as the Linux words do
/// (`credit_icon_animation_toggle_linux`).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct WindowsWordsCopy {
    pub credit_icon_animation_toggle: &'static str,
    pub credit_icon_animation_caption: &'static str,
    /// The Look inside window's title word, kept apart from the review's
    /// Look inside button (docs/ui-copy-guide.md rule 4). Windows shows it
    /// followed by the app's name in its switchers.
    pub preview_window_title: &'static str,
    /// Insights' breakdown note, where the shared key says "this Mac"
    /// (owner-approved 2026-11-21).
    pub insights_credit_scope: &'static str,
}

/// The Windows app's own words (`WindowsWordsCopy`).
pub fn windows_words_copy() -> WindowsWordsCopy {
    WindowsWordsCopy {
        credit_icon_animation_toggle: CREDIT_ICON_ANIMATION_TOGGLE_TASKBAR,
        credit_icon_animation_caption: CREDIT_ICON_ANIMATION_CAPTION_TASKBAR,
        preview_window_title: "Look inside",
        insights_credit_scope: "This week, from this computer",
    }
}

/// The default Private AI promotion, shared by the native app and the
/// separately published campaign feed. It is compiled into the contributor
/// so a failed network read never makes the promotion disappear.
pub fn private_ai_campaign_json() -> &'static str {
    include_str!("private_ai_campaign.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every string leaf of a copy table, by its path.
    fn leaves(value: &serde_json::Value, path: &str, out: &mut Vec<(String, String)>) {
        match value {
            serde_json::Value::String(word) => out.push((path.to_owned(), word.clone())),
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    leaves(value, &format!("{path}/{key}"), out);
                }
            }
            other => panic!("{path} is neither a word nor a table: {other}"),
        }
    }

    fn words_of<T: serde::Serialize>(copy: &T) -> Vec<(String, String)> {
        let mut out = Vec::new();
        leaves(&serde_json::to_value(copy).unwrap(), "", &mut out);
        out
    }

    /// The Windows switch says what the Linux keys say (owner, 2026-11-19:
    /// "Same as Linux").
    #[test]
    fn windows_words_are_the_linux_words() {
        let linux = monitor_screens_copy().home_history;
        let windows = windows_words_copy();
        assert_eq!(
            windows.credit_icon_animation_toggle,
            linux.credit_icon_animation_toggle_linux
        );
        assert_eq!(
            windows.credit_icon_animation_caption,
            linux.credit_icon_animation_caption_linux
        );
        assert_eq!(
            windows.credit_icon_animation_toggle,
            "Animate taskbar and tray icons"
        );
    }

    /// The Look inside window's title word is a key of its own, not the
    /// review's Look inside button (docs/ui-copy-guide.md rule 4), with
    /// the word the window was always titled; Windows appends the app's
    /// name to it.
    #[test]
    fn the_preview_window_title_is_its_own_key() {
        assert_eq!(windows_words_copy().preview_window_title, "Look inside");
    }

    /// Insights' breakdown note says PC on Windows, in the owner's words of
    /// 2026-11-21. The shared key keeps the Mac's line.
    #[test]
    fn the_windows_breakdown_note_names_this_pc() {
        assert_eq!(
            windows_words_copy().insights_credit_scope,
            "This week, from this computer"
        );
    }

    /// The Settings card eyebrows the owner cut 2026-11-04 (Settings copy
    /// pass 2, P140, P79): each is empty, and the only words allowed
    /// to be.
    const OWNER_CUT_KEYS: [&str; 2] = ["/shell/consent_eyebrow", "/shell/watcher_eyebrow"];

    /// Whether `key` (a path from [`words_of`] over the whole screens
    /// table) is one of [`OWNER_CUT_KEYS`]; asserts that it is empty if so.
    fn owner_cut(key: &str, word: &str) -> bool {
        let cut = OWNER_CUT_KEYS.contains(&key);
        if cut {
            // Owner dropped this eyebrow 2026-11-04 (Settings copy pass 2).
            assert!(word.is_empty(), "{key} was cut but says {word:?}");
        }
        cut
    }

    #[test]
    fn the_owner_cut_eyebrows_are_empty() {
        let shell = monitor_screens_copy().shell;
        assert_eq!(shell.consent_eyebrow, "");
        assert_eq!(shell.watcher_eyebrow, "");
    }

    #[test]
    fn the_monitor_screens_copy_is_whole_and_shares_the_traces_lines() {
        let copy = monitor_screens_copy();
        for (key, word) in words_of(&copy) {
            if owner_cut(&key, &word) {
                continue;
            }
            assert!(!word.is_empty(), "{key} is empty");
        }
        let traces = monitor_traces_copy();
        assert_eq!(copy.core_unreachable, traces.core_unreachable);
        assert_eq!(copy.request_failed, traces.request_failed);
        // Not recorded is never said as approved.
        assert_ne!(copy.unrecorded, copy.approved);
        // History's cap lines carry their numbers' places.
        assert!(
            copy.history_shown_of.contains("{shown}") && copy.history_shown_of.contains("{total}")
        );
        assert!(copy.history_shown.contains("{shown}") && !copy.history_shown.contains("{total}"));
        // The Inference tab's window carries its number's place.
        assert!(copy.window_last_hours.contains("{hours}"));
        // A mission's range keeps both holes, and the single figure only
        // its own: a renamed or dropped hole would show the raw template.
        assert!(
            copy.mission_credit_points.contains("{min}")
                && copy.mission_credit_points.contains("{max}")
        );
        assert!(
            copy.mission_credit_points_one.contains("{min}")
                && !copy.mission_credit_points_one.contains("{max}")
        );
        // A submission is said as waiting, never as done.
        assert_ne!(copy.history_submitted, "Submitted");
        // One held-for-review explanation (owner ruling, 2026-10-02): the
        // monitor and History read the same sentence.
        assert_eq!(copy.held_explanation, crate::history_copy::HELD_ROW_BODY);
        // Projected mission credit is never said as pending.
        assert_ne!(copy.projected, copy.pending);
        assert!(copy.projected_note.contains("not earned"));
        // Held is said in full, and never as rejected.
        assert!(copy.held_explanation.contains("not been rejected"));
        // Ron's #1146 settings modal (#1241 Task 10): its title is not the
        // menu item that opens it, and its subtitle is a sentence.
        assert_eq!(copy.settings_title, "Settings");
        assert_ne!(copy.settings_title, copy.settings);
        assert!(copy.settings_subtitle.ends_with('.'));
        assert!(!copy.settings_sections.is_empty() && !copy.close.is_empty());
        // Ron's native shell words: the toolbar, the Traces graph and Home.
        for word in [
            copy.view,
            copy.graph,
            copy.show_ignored_folders,
            copy.focus,
            copy.previous,
            copy.next,
            copy.credit_pending,
            copy.open_traces,
        ] {
            assert!(!word.is_empty() && !word.ends_with('.'), "{word}");
        }
    }

    #[test]
    fn the_failure_lines_follow_their_labels() {
        let copy = monitor_traces_copy();
        assert_eq!(
            monitor_failure_line(crate::daemon::preview::REASON_WITNESS_REVIEW_REQUIRED),
            Some(copy.needs_privacy_check)
        );
        for label in [
            crate::daemon::preview::REASON_PREVIEW_TIMED_OUT,
            "witness_timeout",
            "witness_unreachable",
            "witness_classifier_unavailable",
            "witness_redaction_failed",
        ] {
            assert_eq!(
                monitor_failure_line(label),
                Some(copy.privacy_check_no_answer)
            );
        }
        for label in [
            "preview-failed",
            "not-pending",
            "",
            "witness_quote_unverified",
        ] {
            assert_eq!(monitor_failure_line(label), None, "{label}");
        }
        // The copy rules: short, and none of the words a person is never
        // shown. (The commons' own name is checked across every source by
        // `tests/no_commons_name_in_copy.rs`.)
        for line in [copy.needs_privacy_check, copy.privacy_check_no_answer] {
            assert!(line.chars().count() <= 60, "{line}");
            for banned in ["daemon", "passkey", "witness"] {
                assert!(!line.contains(banned), "{line} says {banned}");
            }
        }
    }

    #[test]
    fn the_monitor_traces_copy_is_whole_and_shares_customize_words() {
        let copy = monitor_traces_copy();
        for (key, word) in words_of(&copy) {
            assert!(!word.is_empty(), "{key} is empty");
        }
        let customize = crate::project_copy::customize_copy();
        assert_eq!(copy.keep, customize.keep);
        assert_eq!(copy.undo_keep, customize.undo_keep);
        assert_eq!(copy.core_unreachable, MONITOR_CORE_UNREACHABLE);
    }

    /// Ron's #1146 inspector words (#1241): every one is there, and none of
    /// them offers "Share automatically" -- the folder rule is Ask /
    /// Automatic / Never (`project_copy::contribution_mode_copy`).
    #[test]
    fn rons_inspector_words_are_whole_and_never_say_share_automatically() {
        let mut words = words_of(&monitor_traces_copy());
        words.extend(words_of(&monitor_screens_copy()));
        for (key, word) in &words {
            assert!(
                owner_cut(key, word) || !word.trim().is_empty(),
                "{key} is empty"
            );
            assert!(!word.contains("Share automatically"), "{key}: {word}");
        }
        for table in [
            "/tree/",
            "/counts/",
            "/inspector/",
            "/summary_panel/",
            "/session_review/",
            "/look_inside/",
            "/undo/",
            "/safeguards/",
            "/history_actions/",
            "/shell/",
            "/traces_graph/",
            "/flow_map/",
            "/home_history/",
        ] {
            assert!(
                words.iter().any(|(key, _)| key.starts_with(table)),
                "{table} is missing"
            );
        }
    }

    /// Owner, 2026-10-30: the folder Submit tip read awkwardly ("Sends
    /// every eligible waiting trace here."). The core's withheld line
    /// follows it whenever some traces are held back.
    #[test]
    fn the_folder_submit_tip_names_the_folder() {
        let tree = monitor_traces_copy().tree;
        assert!(tree.submit_tip.contains("folder"), "{}", tree.submit_tip);
        assert_ne!(tree.submit_tip, tree.submit_trace_tip);
    }

    /// Ron's lines verbatim, with his numbers as `{name}` holes.
    #[test]
    fn rons_counted_lines_hold_their_numbers() {
        let traces = monitor_traces_copy();
        assert_eq!(traces.tree.submit_count, "Submit \u{00b7} {count}");
        // `waiting-project-folder.tsx`'s Decisions card.
        assert_eq!(traces.inspector.submit_all_eligible, "Submit {count}");
        assert_eq!(traces.inspector.waiting_sessions, "{count} waiting traces");
        assert_eq!(traces.inspector.waiting_sessions_one, "1 waiting trace");
        assert_eq!(traces.optional_automation, "OPTIONAL AUTOMATION");
        assert_eq!(
            traces.inspector.apply_outcome,
            "Apply one outcome to {count} eligible traces."
        );
        assert_eq!(
            traces.inspector.no_rule,
            "This folder has no rule of its own yet."
        );
        assert_eq!(
            traces.undo.within,
            "Undo within {seconds}s before upload starts."
        );
        assert_eq!(traces.undo.approved, "{label} approved");
        assert_eq!(
            traces.look_inside.witness_confirm_line,
            "I understand and want to send this trace for review."
        );
        assert!(traces.summary_panel.no_longer_waiting.contains("{count}"));
        assert_eq!(
            traces.summary_panel.no_longer_waiting_scope,
            "This covers traces that reached the queue. Traces never queued are not counted here."
        );
        // A singular is its own line, never a plural with a 1 in it.
        assert!(!traces.counts.sessions_waiting_one.contains('{'));
        assert!(!traces.counts.project_count_one.contains('{'));
    }

    /// History's refresh and sign-in controls are Ron's #1146 words (owner
    /// ruling, 2026-10-06). The lines #1146 has no sentence for -- the
    /// refresh outcome and the sign-in results, where it shows raw error
    /// text -- stay native and name no machinery.
    #[test]
    fn history_actions_speak_in_rons_words() {
        let copy = monitor_screens_copy().history_actions;
        assert_eq!(words_of(&copy).len(), 11, "every history action is read");
        assert_eq!(copy.request_refresh, "Refresh");
        assert_eq!(copy.requesting, "Requesting\u{2026}");
        assert_eq!(copy.checking_account, "Checking account session\u{2026}");
        assert_eq!(copy.sign_in_to_withdraw, "Sign in");
        assert_eq!(copy.waiting_for_sign_in, "Waiting for sign-in\u{2026}");
        assert_eq!(
            copy.complete_sign_in,
            "Complete sign-in in your browser. This may take up to five minutes."
        );
        for (key, word) in [
            ("refresh_requested", copy.refresh_requested),
            ("refresh_failed", copy.refresh_failed),
            ("sign_in_inactive", copy.sign_in_inactive),
            ("sign_in_unverified", copy.sign_in_unverified),
            ("sign_in_failed", copy.sign_in_failed),
        ] {
            assert!(!word.is_empty(), "{key} is empty");
            let lower = word.to_lowercase();
            for machinery in ["daemon", "core", "server", "asynchronous"] {
                assert!(!lower.contains(machinery), "{key} says {machinery}: {word}");
            }
        }
    }

    /// Ron's #1146 shell words, verbatim, with his numbers as holes and a
    /// singular of its own wherever he pluralised.
    #[test]
    fn the_shell_words_are_rons() {
        let screens = monitor_screens_copy();
        let shell = &screens.shell;
        for (key, word) in words_of(shell) {
            if owner_cut(&format!("/shell{key}"), &word) {
                continue;
            }
            assert!(!word.is_empty(), "{key} is empty");
        }
        assert_eq!(screens.view, "View options");
        assert_eq!(screens.previous, "Previous period");
        assert_eq!(screens.next, "Next period");
        assert_eq!(screens.computer, crate::this_computer_start!());
        assert_eq!(shell.show_map, "Show the flow map");
        assert!(shell.focus_tool.contains("{tool}"));
        assert!(shell.watching_tools.contains("{count}"));
        assert!(!shell.watching_tools_one.contains('{'));
        assert!(!shell.waiting_for_you_one.contains('{'));
        assert!(shell.credit_pending_amount.contains("{amount}"));
        // The submitted filter is History's own status word.
        assert_eq!(
            shell.filter_submitted,
            crate::history_copy::WAITING_TO_BE_SCORED
        );
        // Withdrawn is a filter word, never "by you": it also gathers
        // withdrawals this machine did not make.
        assert!(!shell.filter_withdrawn.contains("by you"));
    }

    /// Ron's #1146 Home and History structure words, verbatim, with a
    /// singular of its own wherever he pluralised, and no bare pending
    /// credit (D6).
    #[test]
    fn the_home_and_history_words_are_rons() {
        let copy = monitor_screens_copy().home_history;
        for (key, word) in words_of(&copy) {
            assert!(!word.is_empty(), "{key} is empty");
            assert!(
                !word.to_lowercase().contains("pending"),
                "{key} says pending credit bare: {word}"
            );
        }
        assert_eq!(copy.drafts_tag, "Drafts");
        assert_eq!(copy.contribution_history, "Contribution history");
        assert_eq!(copy.status_line, "Status: {label}");
        assert_eq!(copy.row_credit, "credit {amount}");
        assert!(copy.row_no_credit.contains("{label}"));
        assert!(copy.sources.contains("{count}") && !copy.sources_one.contains('{'));
        assert!(copy.records.contains("{count}") && !copy.records_one.contains('{'));
        assert!(copy.held_count.contains("{count}") && !copy.held_count_one.contains('{'));
        assert!(copy.accepted_in_window.contains("{label}"));
        // The card dropped #1146's "Today credit is a record" sentence (owner
        // ruling, 2026-10-07); `credit_not_currency` still sits beside every
        // credit figure.
        assert!(!copy.about_credit_body.contains("currency"));
        assert!(copy.about_credit_body.contains("credit points"));
    }

    /// The Settings modal's section names are #1146's twelve, verbatim and
    /// in his order, each short enough for the list's 180pt column, and the
    /// change log's matches the heading the shell already reads.
    #[test]
    fn the_settings_section_names_are_rons() {
        let screens = monitor_screens_copy();
        let nav = &screens.settings_nav;
        let names: Vec<String> = words_of(nav).into_iter().map(|(_, word)| word).collect();
        // #1146's twelve, plus macOS's Account and Payouts (2026-11-04)
        // and its General, and its Sharing and Advanced group rows
        // (2026-12-21).
        assert_eq!(names.len(), 17, "#1146's twelve and five more: {names:?}");
        assert_eq!(nav.sharing, "Sharing");
        assert_eq!(nav.advanced, "Advanced");
        assert_eq!(nav.general, "General");
        assert_eq!(nav.connection, "Connection");
        assert_eq!(nav.account, "Account");
        assert_eq!(nav.payouts, "Payouts");
        assert_eq!(nav.startup, "Startup & notifications");
        assert_eq!(nav.uses, "Data uses");
        assert_eq!(nav.profile, "Public profile");
        assert_eq!(nav.private_ai, "Private AI");
        assert_eq!(nav.compute, "Compute");
        assert_eq!(nav.log, "Change log");
        // The section's own heading matches its name (owner ruling, 2026-10-08).
        assert_eq!(screens.shell.changes_heading, nav.log);
        for name in &names {
            assert!(!name.ends_with('.') && name.chars().count() <= 24, "{name}");
        }
    }

    /// The monitor tables do not name the mechanism, as the routing
    /// surface does not (`routing_copy`'s forbidden-word sweep): the
    /// safeguards grid's routing labels once said "proxy" while the
    /// routing card declined it.
    #[test]
    fn the_monitor_tables_never_say_proxy() {
        let mut words = words_of(&monitor_traces_copy());
        words.extend(words_of(&monitor_screens_copy()));
        for (key, word) in &words {
            assert!(
                !word.to_lowercase().contains("proxy"),
                "{key} says proxy: {word}"
            );
        }
    }

    /// The command-line tool's status lines name the link path, and its
    /// buttons, accessible names and menu items each have their own key.
    #[test]
    fn the_cli_tool_words_name_the_path_and_keep_separate_keys() {
        let words = monitor_screens_copy().cli_tool;
        for line in [words.installed, words.stale, words.foreign, words.failed] {
            assert!(line.contains("{path}"), "{line}");
        }
        assert!(!words.not_installed.contains('{'));
        for (button, label) in [
            (words.install, words.install_label),
            (words.uninstall, words.uninstall_label),
            (words.update_link, words.update_link_label),
        ] {
            assert_ne!(button, label);
            // The accessible name starts with the visible action's verb.
            let verb = button.split(' ').next().unwrap();
            assert!(label.starts_with(verb), "{label}");
        }
        for item in [
            words.menu_install,
            words.menu_uninstall,
            words.menu_update_link,
        ] {
            assert!(
                item.ends_with('\u{2026}'),
                "a menu item that asks more ends with an ellipsis"
            );
        }
    }

    /// Every `{...}` in the monitor tables is one [`MONITOR_PLACEHOLDERS`]
    /// lists, and every one listed is used, so a shell knows each hole it
    /// fills.
    #[test]
    fn every_monitor_placeholder_is_a_documented_one() {
        let mut words = words_of(&monitor_traces_copy());
        words.extend(words_of(&monitor_screens_copy()));
        let mut unknown = Vec::new();
        for (key, word) in &words {
            let mut rest = word.as_str();
            while let Some(open) = rest.find('{') {
                rest = &rest[open + 1..];
                let Some(close) = rest.find('}') else { break };
                let name = &rest[..close];
                if !MONITOR_PLACEHOLDERS.contains(&name) {
                    unknown.push(format!("{key}: {{{name}}}"));
                }
            }
        }
        assert!(unknown.is_empty(), "undocumented placeholders: {unknown:?}");
        for name in MONITOR_PLACEHOLDERS {
            assert!(
                words
                    .iter()
                    .any(|(_, word)| word.contains(&format!("{{{name}}}"))),
                "{{{name}}} is documented but no string carries it"
            );
        }
    }

    /// The Traces tree's folder column title names the Mac; every other
    /// computer has its own words, approved by the owner 2026-11-18. The
    /// Mac's own title is unchanged, and the export carries both.
    #[test]
    fn the_folder_column_has_a_computer_variant() {
        let tree = monitor_traces_copy().tree;
        assert_eq!(tree.column_folders, "Folders on this Mac");
        assert_eq!(tree.column_folders_computer, "Folders on this computer");
        assert!(!tree.column_folders_computer.contains("Mac"));
        let json = serde_json::to_value(monitor_traces_copy()).expect("the words serialize");
        assert_eq!(
            json["tree"]["column_folders_computer"],
            "Folders on this computer"
        );
    }

    /// The map's words that name the Mac have a variant for every other
    /// computer, in the owner's approved words (2026-11-17), and the Mac's
    /// own are unchanged.
    #[test]
    fn the_maps_mac_words_have_a_computer_variant() {
        let map = monitor_screens_copy().flow_map;
        assert_eq!(map.legend_memory, "Memory stays on this Mac");
        assert_eq!(map.memory_stays, "Memory files stay on this Mac.");
        assert_eq!(
            map.transfer_keep_note,
            "The trace stays on this Mac with its memory. Nothing is sent."
        );
        assert_eq!(map.kept_here_one, "Kept on this Mac");
        assert_eq!(map.kept_here, "{count} kept on this Mac");

        assert_eq!(map.legend_memory_computer, "Memory stays on this computer");
        assert_eq!(
            map.memory_stays_computer,
            "Memory files stay on this computer."
        );
        assert_eq!(
            map.transfer_keep_note_computer,
            "The trace stays on this computer with its memory. Nothing is sent."
        );
        assert_eq!(map.kept_here_one_computer, "Kept on this computer");
        assert_eq!(map.kept_here_computer, "{count} kept on this computer");
        for line in [
            map.legend_memory_computer,
            map.memory_stays_computer,
            map.transfer_keep_note_computer,
            map.kept_here_one_computer,
            map.kept_here_computer,
        ] {
            assert!(!line.contains("Mac"), "{line}");
        }
    }

    /// Ron's #1146 graph footer and flow map words, verbatim, with his
    /// numbers as holes and a singular of its own wherever he pluralised.
    #[test]
    fn the_graph_and_map_words_are_rons() {
        let screens = monitor_screens_copy();
        let graph = &screens.traces_graph;
        assert_eq!(graph.zoom_out, "Zoom out");
        assert_eq!(graph.jump_to_now, "Jump to now");
        assert_eq!(graph.zoom_out_glyph, "\u{2212}");
        assert_eq!(graph.zoom_in_glyph, "+");
        assert_eq!(graph.jump_to_now_glyph, "\u{203a}|");
        assert_eq!(graph.last_days, "Last {days} days");
        assert!(!graph.days_back_one.contains("{count}"));
        assert!(graph.days_back.contains("{count}") && graph.days_back.contains("{days}"));
        assert!(!graph.hours_back_one.contains("{count}"));
        assert!(graph.hours_back.contains("{count}") && graph.hours_back.contains("{hours}"));
        assert_eq!(graph.bar, "{label}: {count} shared, {total} kept");
        let map = &screens.flow_map;
        for (key, word) in words_of(map) {
            assert!(!word.trim().is_empty(), "{key} is empty");
        }
        for one in [
            map.sessions_one,
            map.traces_one,
            map.folders_one,
            map.tools_one,
        ] {
            assert!(!one.contains('{'), "{one}");
        }
        assert!(map.hub.contains("{label}") && map.hub.contains("{count}"));
        assert!(map.library.starts_with("{label} contributed"));
        // The folder pill's names say how many it draws; its singular is
        // its own line.
        assert!(map.reveal_folders.contains("{count}"));
        assert!(!map.reveal_folders_one.contains('{'));
        assert!(!map.fold_folders.contains('{') && !map.fold_folders_label.contains('{'));
        // The tool group and its transfer card: counts and the tool are
        // holes, the singular is its own line, and a memory line names no
        // hole at all.
        assert!(map.coin_waiting.contains("{count}"));
        assert!(map.transfer_contribute_note.contains("{tool}"));
        // A batch from several tools names none of them.
        assert!(
            !map.transfer_contribute_note_mixed.is_empty()
                && !map.transfer_contribute_note_mixed.contains('{')
        );
        assert!(!map.transfer_dismissed.is_empty() && !map.transfer_dismiss_note.contains('{'));
        assert!(map.collected.contains("{count}") && map.collected.contains("{total}"));
        assert!(map.kept_here.contains("{count}") && !map.kept_here_one.contains('{'));
        for line in [map.style_title, map.style_toggle, map.style_caption] {
            assert!(!line.is_empty() && !line.contains('{'), "{line}");
        }
        for memory in [
            map.memory_claude_code,
            map.memory_codex,
            map.memory_opencode,
            map.memory_gemini_cli,
            map.memory_cline,
        ] {
            assert!(!memory.contains('{'), "{memory}");
        }
        // Ron's exact words (2026-10-07, after the #1273 review).
        assert_eq!(
            map.hub,
            "Traces are collected here. {label} waiting for you; {count} contributed."
        );
        assert_eq!(
            map.tool_watched,
            concat!(
                "Watched: new traces are collected on ",
                crate::this_computer!(),
                "."
            )
        );
        assert_eq!(
            map.library,
            concat!(
                "{label} contributed from ",
                crate::this_computer!(),
                ". Folders set to contribute automatically \
             send scrubbed traces here; folders set to Ask wait for you."
            )
        );
        // Watched sessions are queued unscrubbed until preview, and the
        // tools record them: the hub and a watched tool claim neither.
        for line in [map.hub, map.tool_watched] {
            assert!(
                !line.contains("scrubbed") && !line.contains("recorded"),
                "{line}"
            );
        }
        // Folders set to Never do not wait; the library names the mode
        // that does, by its own label.
        assert!(!map.library.contains("every other"));
        assert!(
            map.library
                .contains(crate::project_copy::CONTRIBUTION_MODE_ASK_LABEL),
            "{}",
            map.library
        );
        assert!(map.tool_title.contains("{tool}"));
        // The rule's names are the core's folder mode names, filled in.
        assert!(map.folder_rule.contains("{label}"));
        assert!(!map.folder_rule_unset.contains('{'));
    }

    #[test]
    fn an_unknown_decision_count_is_never_zero() {
        assert_eq!(decisions_owed_text(None), "Decisions owed unavailable");
        assert_eq!(decisions_owed_text(Some(0)), "");
        assert_eq!(decisions_owed_text(Some(1)), "1 decision owed");
        assert_eq!(decisions_owed_text(Some(120)), "120 decisions owed");
        assert_ne!(decisions_owed_text(None), decisions_owed_text(Some(0)));
    }

    #[test]
    fn every_flow2_label_has_words_and_unscrubbed_is_not_zero() {
        for reason in crate::daemon::second_look::SECOND_LOOK_REASONS {
            assert!(second_look_line(reason).is_some(), "{reason}");
        }
        for label in crate::daemon::unsure_spans::UNSURE_LABELS {
            assert!(unsure_hint_line(label).is_some(), "{label}");
        }
        assert_eq!(scrub_state_line(Some(7)), "Scrubbed \u{00b7} 7 marks");
        assert_eq!(scrub_state_line(Some(1)), "Scrubbed \u{00b7} 1 mark");
        assert_eq!(scrub_state_line(None), NOT_YET_SCRUBBED);
        assert_ne!(scrub_state_line(None), scrub_state_line(Some(0)));
    }

    /// The owner's words, exactly, in the shared table every shell reads,
    /// and none of the names a contributor-facing line may not carry.
    #[test]
    fn the_redaction_begun_line_is_the_owners_and_names_nothing_internal() {
        assert_eq!(REDACTION_BEGUN, "Data redaction has begun.");
        assert_eq!(monitor_traces_copy().undo.redaction_begun, REDACTION_BEGUN);
        let lowered = REDACTION_BEGUN.to_ascii_lowercase();
        // The commons' own name is guarded crate-wide by
        // `tests/no_commons_name_in_copy.rs`.
        for banned in ["daemon", "passkey", "witness"] {
            assert!(!lowered.contains(banned), "{banned}");
        }
    }
}
