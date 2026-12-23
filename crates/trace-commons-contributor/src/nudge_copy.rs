//! Every word of the re-engagement nudges, in one place.
//!
//! The nudge design (revision 3.1, section 6) gives the daemon the job of
//! building every title, body and action label a re-engagement surface
//! shows -- the Traces and History cards, the menu-bar panel row, the news
//! mark's accessibility and tooltip clauses, the idle-session and verdict
//! notifications, the opt-in offers and the Settings rows. Shells render
//! these and never compose a sentence of their own.
//!
//! **A string here is DRAFT, NEEDS APPROVAL unless its own doc line says
//! the owner approved it** (several have been, with the date). The table
//! reaches shells two ways: composed into sentences
//! by [`crate::nudge_render`] (on `status.nudge.text`, `mark_text`,
//! `reengage_due` and `digest_due`), and as the whole table through the C
//! ABI's `tc_nudge_copy_json`. The pins in the shells' copy-surface tests
//! arrive with the approved text.
//!
//! Every string says "trace", never "session" (Ron's #1303 design
//! review; the rest of the app's copy is renamed separately).
//!
//! Placeholders are `{name}`, filled by the daemon:
//!
//! - `{n}`, `{a}`, `{h}`, `{c}`, `{k}`: counts.
//! - `{days}`: the idle threshold (owner decision 26), filled by
//!   [`days_phrase`] as "1 day" or "{x} days" -- never a session's own
//!   growing age, and never a bare number before a hard-coded "days".
//! - `{x}` in a credit string: credit to one decimal, half away from zero.
//! - `{date}`: a calendar date.
//! - `{tool}`: one tool's display name, or [`TOOL_LIST_TWO`] /
//!   [`TOOL_LIST_MANY`] filled. No folder labels and no paths, ever.
//! - `{hours}`: the digest interval in hours.
//! - `{m}`: how many matched missions a batch fits (nudge value addendum).
//! - `{low}`, `{high}`: a local credit estimate's band ends, to one decimal
//!   (multiples of 0.5). Every string carrying them says "estimate".
//! - `{known}`: how many of a batch have a local credit estimate.
//!
//! The spec gives plural forms only ("{a} sessions accepted"). Each string
//! whose count can be one has a `_ONE` sibling, listed in [`PLURAL_FORMS`],
//! and [`pick`] chooses between them; a string whose wording is the same
//! for every count is listed in the tests' count-neutral set instead. A
//! test fails when a counted string is in neither. The singular forms need
//! the same approval as the rest.
//!
//! The words a nudge must never use are pinned by this module's tests:
//! nothing that calls pending credit money ("earned", "paid", "settled",
//! "worth", "$"; the digest's contribution line, in `daemon::notify`, says
//! "earned" of credit the server has decided, owner 2026-11-01, and never
//! of pending credit), no "private inference", no pressure ("unlock", "reward",
//! "missing out", "last chance", "streak", "in a row", "don't miss",
//! "hurry"), nothing about expiry ("expire", "dropped", "days left"), and no
//! exclamation marks. A folder mode is named only by its
//! [`crate::project_copy::ContributionModeCopy`] label.

use crate::project_copy::folder_mode_ask_label;

// ---------------------------------------------------------------------
// The unpurposed backlog (U1): Traces and History card, panel row.
// ---------------------------------------------------------------------

/// The U1 card's title. Owner decision 9 chose between Ron's first draft
/// ("{n} unpurposed traces are waiting") and a plain alternative; Ron's
/// #1303 design review (2026-10-09, adopted by the owner) replaced both
/// with this, so neither candidate is kept. DRAFT, NEEDS APPROVAL.
pub const NUDGE_BACKLOG_TITLE: &str = "{n} traces to review";
/// [`NUDGE_BACKLOG_TITLE`] for one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_BACKLOG_TITLE_ONE: &str = "1 trace to review";
/// DRAFT, NEEDS APPROVAL. The mode is named by its one spelling.
pub const NUDGE_BACKLOG_BODY: &str = concat!(
    "They are in folders set to ",
    folder_mode_ask_label!(),
    concat!(
        " and have been through the preview. Nothing is sent until you decide on each one, \
     and keeping one on ",
        crate::this_computer!(),
        " is just as good an answer."
    )
);
/// [`NUDGE_BACKLOG_BODY`] for one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_BACKLOG_BODY_ONE: &str = concat!(
    "It is in a folder set to ",
    folder_mode_ask_label!(),
    concat!(
        " and has been through the preview. Nothing is sent until you decide, \
     and keeping it on ",
        crate::this_computer!(),
        " is just as good an answer."
    )
);
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_BACKLOG_REVIEW: &str = "Review";
/// Every card's dismissal. DRAFT, NEEDS APPROVAL.
pub const NUDGE_NOT_NOW: &str = "Not now";
/// The panel row for U1. Carries no number: the badge already does.
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_BACKLOG: &str = "Previewed traces are waiting for a decision";
/// [`NUDGE_PANEL_BACKLOG`] when one is waiting. DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_BACKLOG_ONE: &str = "A previewed trace is waiting for a decision";

// ---------------------------------------------------------------------
// Idle sessions (U4): the primary phase-1 trigger.
// ---------------------------------------------------------------------

/// The panel row for U4. No number. DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_IDLE: &str = "Some traces have been idle for {days} or more";
/// [`NUDGE_PANEL_IDLE`] when one is idle. DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_IDLE_ONE: &str = "A trace has been idle for {days} or more";
/// The Traces card's title. DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_TITLE: &str = "{n} traces from {tool} have been idle for {days} or more";
/// [`NUDGE_IDLE_TITLE`] for one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_TITLE_ONE: &str = "1 trace from {tool} has been idle for {days} or more";
/// [`NUDGE_IDLE_TITLE`] when the batch's words can name no tool: some
/// source in it has no display name. DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_TITLE_NO_TOOL: &str = "{n} traces have been idle for {days} or more";
/// [`NUDGE_IDLE_TITLE_NO_TOOL`] for one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_TITLE_NO_TOOL_ONE: &str = "1 trace has been idle for {days} or more";
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_BODY: &str = concat!(
    "They look finished. Nothing is sent until you decide on each one, \
     and keeping one on ",
    crate::this_computer!(),
    " is just as good an answer."
);
/// [`NUDGE_IDLE_BODY`] for one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_BODY_ONE: &str = concat!(
    "It looks finished. Nothing is sent until you decide, \
     and keeping it on ",
    crate::this_computer!(),
    " is just as good an answer."
);
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_IDLE_REVIEW: &str = "Review";
/// The owner's draft of the N1 notification body, ruled by decision 28.
pub const NOTIFY_IDLE_BODY_OWNER_DRAFT: &str =
    "{n} traces from {tool} have been idle for {days}. Contribute them?";
/// [`NOTIFY_IDLE_BODY_OWNER_DRAFT`] for one.
pub const NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE: &str =
    "1 trace from {tool} has been idle for {days}. Contribute it?";
/// The alternative to [`NOTIFY_IDLE_BODY_OWNER_DRAFT`]: a notification may
/// only open Review, so it names what Review offers -- send or keep --
/// instead of asking a question its one action cannot answer.
/// DRAFT, NEEDS APPROVAL.
pub const NOTIFY_IDLE_BODY_ALTERNATIVE: &str =
    "{n} traces from {tool} have been idle for {days} or more. Review them to send or keep.";
/// [`NOTIFY_IDLE_BODY_ALTERNATIVE`] for one. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_IDLE_BODY_ALTERNATIVE_ONE: &str =
    "1 trace from {tool} has been idle for {days} or more. Review it to send or keep.";
/// The N1 notification body: the alternative. Owner decision 28 first
/// picked the owner's draft; Ron's #1303 design review (2026-10-09,
/// adopted by the owner) reversed that, because the notification's one
/// action opens Review. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_IDLE_BODY: &str = NOTIFY_IDLE_BODY_ALTERNATIVE;
/// [`NOTIFY_IDLE_BODY`] for one.
pub const NOTIFY_IDLE_BODY_ONE: &str = NOTIFY_IDLE_BODY_ALTERNATIVE_ONE;
/// [`NOTIFY_IDLE_BODY`] without its tool, as [`NUDGE_IDLE_TITLE_NO_TOOL`].
/// A test holds it to the pick with " from {tool}" removed. DRAFT, NEEDS
/// APPROVAL.
pub const NOTIFY_IDLE_BODY_NO_TOOL: &str =
    "{n} traces have been idle for {days} or more. Review them to send or keep.";
/// [`NOTIFY_IDLE_BODY_NO_TOOL`] for one. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_IDLE_BODY_NO_TOOL_ONE: &str =
    "1 trace has been idle for {days} or more. Review it to send or keep.";
/// DRAFT, NEEDS APPROVAL.
pub const NOTIFY_ACTION_REVIEW_IDLE: &str = "Review";
/// Folded into a due digest after its first sentence, never a separate
/// notification while the digest is on. DRAFT, NEEDS APPROVAL.
pub const DIGEST_IDLE_SENTENCE: &str =
    "{n} of them, from {tool}, have been idle for {days} or more.";
/// [`DIGEST_IDLE_SENTENCE`] for one. DRAFT, NEEDS APPROVAL.
pub const DIGEST_IDLE_SENTENCE_ONE: &str =
    "1 of them, from {tool}, has been idle for {days} or more.";
/// [`DIGEST_IDLE_SENTENCE`] without its tool, as
/// [`NUDGE_IDLE_TITLE_NO_TOOL`]. DRAFT, NEEDS APPROVAL.
pub const DIGEST_IDLE_SENTENCE_NO_TOOL: &str = "{n} of them have been idle for {days} or more.";
/// [`DIGEST_IDLE_SENTENCE_NO_TOOL`] for one. DRAFT, NEEDS APPROVAL.
pub const DIGEST_IDLE_SENTENCE_NO_TOOL_ONE: &str = "1 of them has been idle for {days} or more.";
/// Appended to the badge's accessibility sentence. DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_IDLE: &str = "{n} of them have been idle for {days} or more.";
/// [`MARK_A11Y_IDLE`] for one. DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_IDLE_ONE: &str = "1 of them has been idle for {days} or more.";
/// The Windows tooltip clause. DRAFT, NEEDS APPROVAL.
pub const MARK_TOOLTIP_IDLE: &str = "{n} idle for {days} or more.";
/// `{tool}` when a batch spans exactly two tools. DRAFT, NEEDS APPROVAL.
pub const TOOL_LIST_TWO: &str = "{a} and {b}";
/// `{tool}` when a batch spans three or more. DRAFT, NEEDS APPROVAL.
pub const TOOL_LIST_MANY: &str = "{k} tools";

// ---------------------------------------------------------------------
// Verdicts landed (U2).
// ---------------------------------------------------------------------

/// The History card's title. A zero clause is dropped. DRAFT, NEEDS
/// APPROVAL.
pub const NUDGE_VERDICTS_TITLE: &str = "Since {date}: {a} accepted, {h} held for privacy review";
/// Omitted when the credit is zero. "final", never "paid" or "settled"
/// (the digest's contribution line says "earned" of decided credit, owner
/// 2026-11-01; a digest that folds this clause in leaves that sentence out,
/// so the two never share a body); owner decision 12 asks whether "final" itself reads as
/// settled. DRAFT, NEEDS APPROVAL.
pub const NUDGE_VERDICTS_FINAL_CLAUSE: &str = "{x} credit is now final.";
/// The History card's title when the only news is credit becoming final:
/// with no accepted and no held, [`NUDGE_VERDICTS_TITLE`] would be empty
/// after its date. DRAFT, NEEDS APPROVAL.
pub const NUDGE_VERDICTS_TITLE_FINAL_ONLY: &str = "Since {date}: {x} credit is now final";
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_VERDICTS_SEE: &str = "See history";
/// The panel row for U2, when some were accepted and some held. DRAFT,
/// NEEDS APPROVAL.
pub const NUDGE_PANEL_VERDICTS: &str = "{a} accepted, {h} held since {date}";
/// [`NUDGE_PANEL_VERDICTS`] when none was held: a zero clause is dropped.
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_VERDICTS_ACCEPTED_ONLY: &str = "{a} accepted since {date}";
/// [`NUDGE_PANEL_VERDICTS`] when none was accepted. DRAFT, NEEDS APPROVAL.
pub const NUDGE_PANEL_VERDICTS_HELD_ONLY: &str = "{h} held since {date}";
/// The panel row when the only news is credit becoming final. DRAFT, NEEDS
/// APPROVAL.
pub const NUDGE_PANEL_VERDICTS_FINAL_ONLY: &str = "{x} credit is now final";
/// The N2 notification body and the digest fold's verdict sentence, when
/// some were accepted and some held, followed by
/// [`NUDGE_VERDICTS_FINAL_CLAUSE`] when the credit is non-zero. A zero
/// count is never said: accepted-only news takes
/// [`NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY`], held-only news
/// [`NOTIFY_VERDICTS_BODY_HELD_ONLY`]. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY: &str = "{a} traces accepted and {h} held for privacy review.";
/// [`NOTIFY_VERDICTS_BODY`] when one was accepted. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY_ONE: &str = "1 trace accepted and {h} held for privacy review.";
/// [`NOTIFY_VERDICTS_BODY`] when none was held. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY: &str = "{a} traces accepted.";
/// [`NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY`] for one. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY_ONE: &str = "1 trace accepted.";
/// [`NOTIFY_VERDICTS_BODY`] when none was accepted. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY_HELD_ONLY: &str = "{h} traces held for privacy review.";
/// [`NOTIFY_VERDICTS_BODY_HELD_ONLY`] for one. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_VERDICTS_BODY_HELD_ONLY_ONE: &str = "1 trace held for privacy review.";
/// The verdict sentence folded into a due digest: [`NOTIFY_VERDICTS_BODY`]
/// and [`NUDGE_VERDICTS_FINAL_CLAUSE`]. Changes approved K9 digest copy
/// (owner decision 6). DRAFT, NEEDS APPROVAL.
pub const DIGEST_VERDICT_SENTENCE: &str =
    "{a} traces accepted and {h} held for privacy review. {x} credit is now final.";
/// [`DIGEST_VERDICT_SENTENCE`] when one was accepted. DRAFT, NEEDS
/// APPROVAL.
pub const DIGEST_VERDICT_SENTENCE_ONE: &str =
    "1 trace accepted and {h} held for privacy review. {x} credit is now final.";

// ---------------------------------------------------------------------
// The news mark.
// ---------------------------------------------------------------------

/// When some were accepted and some held. DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_VERDICTS: &str = "New: {a} accepted and {h} held for privacy review.";
/// [`MARK_A11Y_VERDICTS`] when none was held. DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_VERDICTS_ACCEPTED_ONLY: &str = "New: {a} accepted.";
/// [`MARK_A11Y_VERDICTS`] when none was accepted. DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_VERDICTS_HELD_ONLY: &str = "New: {h} held for privacy review.";
/// [`MARK_A11Y_VERDICTS`] when the only news is credit becoming final.
/// DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_VERDICTS_FINAL_ONLY: &str = "New: {x} credit is now final.";
/// Held with the weekly recap (owner decision 1). DRAFT, NEEDS APPROVAL.
pub const MARK_A11Y_RECAP: &str = "New: last week's summary.";
/// The Windows tooltip clause. DRAFT, NEEDS APPROVAL.
pub const MARK_TOOLTIP_VERDICTS: &str = "Verdicts are in.";

// ---------------------------------------------------------------------
// Notifications and the digest.
// ---------------------------------------------------------------------

/// Every re-engagement notification's title. DRAFT, NEEDS APPROVAL.
pub const NOTIFY_TITLE: &str = crate::app_name!();
/// The digest's title, moved from `Notifier.swift`. DRAFT, NEEDS APPROVAL.
pub const DIGEST_TITLE: &str = crate::app_name!();
/// Held with the weekly recap (owner decision 1). DRAFT, NEEDS APPROVAL.
pub const NOTIFY_RECAP_BODY: &str = "Last week: {c} contributed, {h} held for privacy review.";
/// Held with the weekly recap (owner decision 1). DRAFT, NEEDS APPROVAL.
pub const DIGEST_RECAP_SENTENCE: &str = "Last week: {c} contributed, {h} held for privacy review.";
/// DRAFT, NEEDS APPROVAL.
pub const NOTIFY_ACTION_SEE_HISTORY: &str = "See history";
/// DRAFT, NEEDS APPROVAL.
pub const NOTIFY_ACTION_REVIEW: &str = "Review";
/// Held with the weekly recap (owner decision 1). DRAFT, NEEDS APPROVAL.
pub const NOTIFY_ACTION_OPEN_RECAP: &str = "Open recap";
/// DRAFT, NEEDS APPROVAL.
pub const NOTIFY_ACTION_NOT_NOW: &str = "Not now";
/// Moved from `Notifier.swift`, word for word. DRAFT, NEEDS APPROVAL.
pub const DIGEST_PENDING_REASSURANCE: &str = "Nothing is sent until you review them.";
/// Moved from `Notifier.swift`. DRAFT, NEEDS APPROVAL.
pub const DIGEST_ACTION_REVIEW: &str = "Review";
/// Moved from `Notifier.swift`. DRAFT, NEEDS APPROVAL.
pub const DIGEST_ACTION_NOT_NOW: &str = "Not now";

// ---------------------------------------------------------------------
// Offers.
// ---------------------------------------------------------------------

/// The button beside `NOTIFICATION_PURPOSE` on the first U2 card.
/// DRAFT, NEEDS APPROVAL.
pub const OFFER_NOTIFY_VERDICTS: &str = "Tell me when traces are judged";
/// The one-time offer to existing installs (owner decision 3). "At most
/// twice a week" restates the N2 per-kind cap of owner decision 4 and
/// changes with it. Approved by the owner 2026-11-19.
pub const OFFER_NOTIFY_VERDICTS_EXISTING: &str = "Traces you send are now judged in the background. \
     Want a notification when that happens? At most twice a week.";
/// The one-time offer to existing installs on the Traces card (owner
/// decision 7). "At most once a week" restates the N1 repeat interval of
/// owner decisions 4 and 26 at the default queue TTL and changes with it.
/// Ron's wording, 2026-10-09 (#1303 design review, item 12).
pub const OFFER_NOTIFY_IDLE_EXISTING: &str =
    "We can tell you when traces sit idle for a few days. At most once a week.";
/// Accepts an offer. Ron's wording, 2026-10-09 (#1303 design review,
/// item 11): "Enable", as the arming offer and the witness confirmation
/// say. The key keeps its name, which the shells read.
pub const OFFER_TURN_ON: &str = "Enable";
/// Declines an offer. Ron's wording, 2026-10-09.
pub const OFFER_NO_THANKS: &str = "No thanks";

// ---------------------------------------------------------------------
// Settings.
// ---------------------------------------------------------------------

/// Approved by the owner 2026-11-04 (Settings copy pass 2, P241).
pub const SETTING_SUGGESTIONS: &str = "Show suggestions";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P239).
pub const SETTING_SUGGESTIONS_HELP: &str = "The counts behind them aren't sent.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P240).
pub const SETTING_MARK: &str = "Mark the menu bar icon when something is new";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P245).
pub const SETTING_MARK_HELP: &str = "The number shows instead while traces wait for you.";
/// Approved by the owner 2026-11-19.
pub const SETTING_NOTIFY_MASTER: &str = concat!("Notifications from ", crate::app_name!());
/// [`SETTING_NOTIFY_MASTER`]'s help text: the minimum gap of owner
/// decision 4, which [`SETTING_NOTIFY_BUDGET_HELP`] no longer states.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P237).
pub const SETTING_NOTIFY_MASTER_TOOLTIP: &str = "They never arrive close together.";
/// Approved by the owner 2026-11-19.
pub const SETTING_DIGEST: &str = "Waiting and contributed traces";
/// Under the Interval schedule, with the `{hours}` placeholder. It
/// replaced the Settings line `SettingsWords.at_most_one_notification`,
/// which the owner cut. Approved by the owner 2026-11-04 (Settings copy pass 2, P251).
pub const SETTING_DIGEST_HELP_INTERVAL: &str =
    "At most one every {hours} hours, only when traces are waiting.";
/// [`SETTING_DIGEST_HELP_INTERVAL`] at one hour, the shortest interval the
/// daemon allows. Approved by the owner 2026-11-04 (Settings copy pass 2, P252).
pub const SETTING_DIGEST_HELP_INTERVAL_ONE: &str =
    "At most one an hour, only when traces are waiting.";
/// Under the Evening schedule. Approved by the owner 2026-11-04 (Settings copy pass 2, P253).
pub const SETTING_DIGEST_HELP_EVENING: &str =
    "At most one each evening, only when traces are waiting.";
/// Approved by the owner 2026-11-19.
pub const SETTING_NOTIFY_VERDICTS: &str = "When traces you sent are judged";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P247), with "a
/// few days" kept: idle strings state the threshold (owner rule, tested by
/// `owner_picks_select_a_candidate_and_idle_strings_name_the_threshold`).
pub const SETTING_NOTIFY_IDLE: &str = "When traces sit idle for a few days";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P242).
pub const SETTING_NOTIFY_IDLE_HELP: &str =
    "Added to the regular notification, not sent on its own.";
/// Held with the weekly recap (owner decision 1). DRAFT, NEEDS APPROVAL.
pub const SETTING_NOTIFY_RECAP: &str = "A summary of last week";
/// Restates the global caps of owner decision 4 (one a day, three a week)
/// and the quiet hours of owner decision 5 (21:00-09:00), and changes with
/// them; the minimum gap is [`SETTING_NOTIFY_MASTER_TOOLTIP`]'s.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P237).
pub const SETTING_NOTIFY_BUDGET_HELP: &str =
    "Other notifications: at most one a day and three a week, none from 9 pm to 9 am.";
/// DRAFT, NEEDS APPROVAL.
pub const ABOUT_SUGGESTIONS: &str = concat!(
    "These counts are kept on ",
    crate::this_computer!(),
    " only, and are removed when you sign out."
);

// ---------------------------------------------------------------------
// Mission fit and the suggested order (nudge value addendum, revision 1).
// ---------------------------------------------------------------------

/// Appended to the U4/U1 card body and the digest's idle sentence, only
/// when `mission_fit` is above zero; never "0 of them". DRAFT, NEEDS
/// APPROVAL.
pub const NUDGE_MISSION_FIT_CLAUSE: &str = "{m} of them fit a mission.";
/// [`NUDGE_MISSION_FIT_CLAUSE`] for exactly one. DRAFT, NEEDS APPROVAL.
pub const NUDGE_MISSION_FIT_CLAUSE_ONE: &str = "1 of them fits a mission.";
/// The Traces sort control, `list_pending {order: "suggested"}`. DRAFT,
/// NEEDS APPROVAL.
pub const LIST_ORDER_SUGGESTED: &str = "Suggested first";
/// The Traces sort control, queue order. DRAFT, NEEDS APPROVAL.
pub const LIST_ORDER_QUEUE: &str = "Oldest first";
/// The Traces sort control, the folders in the order the person dragged
/// them into (owner, 2026-11-02). DRAFT, NEEDS APPROVAL.
pub const LIST_ORDER_ARRANGED: &str = "Your order";
/// A folder row's actions that move it one place in that order, for
/// VoiceOver and anyone not dragging. DRAFT, NEEDS APPROVAL.
pub const LIST_ORDER_MOVE_UP: &str = "Move up";
pub const LIST_ORDER_MOVE_DOWN: &str = "Move down";
/// The Traces sort control's own accessible name, so it is not read with
/// the tree's. DRAFT, NEEDS APPROVAL.
pub const LIST_ORDER_LABEL: &str = "Order of waiting traces";
/// A row tag, only when the entry's `mission_fit` is above zero. DRAFT,
/// NEEDS APPROVAL.
pub const ENTRY_MISSION_FIT: &str = "Fits a mission";
/// The Traces list while the idle card's Review has narrowed it to the
/// idle sessions (`list_pending {filter: "idle_sessions"}`). DRAFT, NEEDS
/// APPROVAL.
pub const LIST_FILTER_IDLE: &str = "Showing idle traces only";
/// Leaves that filter for every waiting session. DRAFT, NEEDS APPROVAL.
pub const LIST_FILTER_CLEAR: &str = "Show all";

// ---------------------------------------------------------------------
// The local credit estimate (nudge value addendum, revision 2).
// ---------------------------------------------------------------------

/// Appended to the U4/U1 card body when `credit_estimate.known` equals the
/// count. Absent with no `credit_estimate`; never "about 0". DRAFT, NEEDS
/// APPROVAL.
pub const NUDGE_ESTIMATE_CLAUSE: &str = "Estimated credit before scoring: about {low} to {high}.";
/// [`NUDGE_ESTIMATE_CLAUSE`] when only some of the batch have an estimate.
/// DRAFT, NEEDS APPROVAL.
pub const NUDGE_ESTIMATE_CLAUSE_PARTIAL: &str =
    "Estimated credit for {known} of them, before scoring: about {low} to {high}.";
/// A row's detail line.
pub const ENTRY_ESTIMATE_BAND: &str = "Estimate: about {low} to {high} of inference";
/// [`ENTRY_ESTIMATE_BAND`] when the rounded low end is $0.
pub const ENTRY_ESTIMATE_BAND_UP_TO: &str = "Estimate: up to {high} of inference";
/// A row tag, multi-tier tables only. DRAFT, NEEDS APPROVAL.
pub const ENTRY_ESTIMATE_TIER_HIGHER: &str = "Higher estimate";
/// A row tag, multi-tier tables only. DRAFT, NEEDS APPROVAL.
pub const ENTRY_ESTIMATE_TIER_MIDDLE: &str = "Typical estimate";
/// A row tag, multi-tier tables only. DRAFT, NEEDS APPROVAL.
pub const ENTRY_ESTIMATE_TIER_LOWER: &str = "Lower estimate";
/// The estimate's info popover. DRAFT, NEEDS APPROVAL.
pub const ESTIMATE_EXPLAINER: &str = concat!(
    "Made on ",
    crate::this_computer!(),
    " from the trace's size and makeup. \
     Nothing about the trace is sent to make it. The credit a trace gets is set when \
     the commons scores it, and can differ, including 0 when the server reads it as a repeat."
);

// ---------------------------------------------------------------------
// The settlement estimate (machine-wide, in dollars of inference). In
// these strings `{low}` and `{high}` are dollar figures from
// `nudge_render::usd_text`, never credit.
// ---------------------------------------------------------------------

/// The menu-bar line over every trace on this Mac.
pub const ESTIMATE_TOTAL_LINE: &str = concat!(
    "About {low} to {high} of inference in traces on ",
    crate::this_computer!()
);
/// [`ESTIMATE_TOTAL_LINE`] when the rounded low end is $0.
pub const ESTIMATE_TOTAL_LINE_UP_TO: &str = concat!(
    "Up to {high} of inference in traces on ",
    crate::this_computer!(),
    ", as an estimate"
);
/// Home's Not contributed card: the same estimate as a call to share
/// (owner, 2026-10-20: "You could make $x.xx amount if shared..."). Still a
/// band, never one figure. DRAFT, NEEDS APPROVAL.
pub const ESTIMATE_SHARE_LINE: &str =
    "You could make about {low} to {high} of inference if you share these";
/// [`ESTIMATE_SHARE_LINE`] when the rounded low end is $0. DRAFT, NEEDS
/// APPROVAL.
pub const ESTIMATE_SHARE_LINE_UP_TO: &str =
    "You could make up to {high} of inference if you share these, as an estimate";
/// The line's small label.
pub const ESTIMATE_TOTAL_LABEL: &str = "Estimate";
/// The line's action.
pub const ESTIMATE_TOTAL_ACTION: &str = "Review traces";
/// The settlement notification's title.
pub const NOTIFY_SETTLEMENT_TITLE: &str =
    concat!("Estimate for traces on ", crate::this_computer!());
/// The settlement notification's body.
pub const NOTIFY_SETTLEMENT_BODY: &str = concat!(
    "About {low} to {high} of inference, estimated on ",
    crate::this_computer!(),
    "."
);
/// [`NOTIFY_SETTLEMENT_BODY`] when the rounded low end is $0.
pub const NOTIFY_SETTLEMENT_BODY_UP_TO: &str = concat!(
    "Up to {high} of inference, estimated on ",
    crate::this_computer!(),
    "."
);
/// The body when the published pricing changed.
pub const NOTIFY_SETTLEMENT_BODY_PRICING: &str = concat!(
    "Pricing changed. Traces on ",
    crate::this_computer!(),
    " are now estimated at about {low} to {high} of inference."
);
/// [`NOTIFY_SETTLEMENT_BODY_PRICING`] when the rounded low end is $0.
pub const NOTIFY_SETTLEMENT_BODY_PRICING_UP_TO: &str = concat!(
    "Pricing changed. Traces on ",
    crate::this_computer!(),
    " are now estimated at up to {high} of inference."
);
/// The settlement notification's primary action.
pub const NOTIFY_SETTLEMENT_ACTION_REVIEW: &str = "Review traces";
/// The settlement notification's dismissal; it sends nothing.
pub const NOTIFY_SETTLEMENT_ACTION_NOT_NOW: &str = "Not now";
/// The mark's accessibility sentence while an estimate is news.
pub const MARK_A11Y_SETTLEMENT: &str = concat!(
    "An estimate for traces on ",
    crate::this_computer!(),
    " is ready."
);
/// The Windows tooltip clause for the same.
pub const MARK_TOOLTIP_SETTLEMENT: &str = "Estimate ready";
/// The estimate's info popover, in plain words (owner, 2026-10-19: the
/// first wording read as too technical). DRAFT, NEEDS APPROVAL.
pub const SETTLEMENT_ESTIMATE_EXPLAINER: &str = concat!(
    "This is a guess worked out on ",
    crate::this_computer!(),
    " from how big your traces are and what's in them. Nothing was sent to make it, and the price comes from the published rates. The real amount is set once a trace is scored, and a guess for one trace is rougher than the total."
);
// ---------------------------------------------------------------------
// NEAR AI credit received. `{amount}` is a dollar figure from
// `private_inference_copy::format_amount`. DRAFT, awaiting owner review
// (the notification itself was asked for on 2026-10-23; its words were not
// yet approved).
// ---------------------------------------------------------------------

/// The notification's title. DRAFT.
pub const NOTIFY_NEAR_AI_CREDIT_TITLE: &str = "NEAR AI credit received";
/// The notification's body. DRAFT.
pub const NOTIFY_NEAR_AI_CREDIT_BODY: &str = "{amount} of NEAR AI credit arrived in your account.";
/// The notification's action: opens Private AI, where the balance is. DRAFT.
pub const NOTIFY_NEAR_AI_CREDIT_ACTION_VIEW: &str = "View balance";
/// The notification's dismissal; it sends nothing. DRAFT.
pub const NOTIFY_NEAR_AI_CREDIT_ACTION_NOT_NOW: &str = "Not now";
/// The Settings switch for it. DRAFT.
pub const SETTING_NOTIFY_NEAR_AI_CREDIT: &str = "When NEAR AI credit arrives";

/// The Settings switch. Approved by the owner 2026-11-04 (Settings copy pass 2, P248).
pub const SETTING_SETTLEMENT_ESTIMATE: &str = "Estimate what traces are worth";
/// The Settings switch's help. Approved by the owner 2026-11-04 (Settings copy pass 2, P238).
pub const SETTING_SETTLEMENT_ESTIMATE_HELP: &str = "Nothing is sent to make the estimate.";

/// Each counted string's key and its `_ONE` sibling's. The count the pair
/// turns on is the string's first count placeholder (`{n}`, `{a}`, `{m}`,
/// `{hours}`, or `{h}` in a held-only string), or for a panel row with no number, the count behind the
/// row.
pub const PLURAL_FORMS: &[(&str, &str)] = &[
    ("NUDGE_BACKLOG_TITLE", "NUDGE_BACKLOG_TITLE_ONE"),
    ("NUDGE_BACKLOG_BODY", "NUDGE_BACKLOG_BODY_ONE"),
    ("NUDGE_PANEL_BACKLOG", "NUDGE_PANEL_BACKLOG_ONE"),
    ("NUDGE_PANEL_IDLE", "NUDGE_PANEL_IDLE_ONE"),
    ("NUDGE_IDLE_TITLE", "NUDGE_IDLE_TITLE_ONE"),
    ("NUDGE_IDLE_TITLE_NO_TOOL", "NUDGE_IDLE_TITLE_NO_TOOL_ONE"),
    ("NUDGE_IDLE_BODY", "NUDGE_IDLE_BODY_ONE"),
    ("NOTIFY_IDLE_BODY", "NOTIFY_IDLE_BODY_ONE"),
    ("NOTIFY_IDLE_BODY_NO_TOOL", "NOTIFY_IDLE_BODY_NO_TOOL_ONE"),
    (
        "NOTIFY_IDLE_BODY_OWNER_DRAFT",
        "NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE",
    ),
    (
        "NOTIFY_IDLE_BODY_ALTERNATIVE",
        "NOTIFY_IDLE_BODY_ALTERNATIVE_ONE",
    ),
    ("DIGEST_IDLE_SENTENCE", "DIGEST_IDLE_SENTENCE_ONE"),
    (
        "DIGEST_IDLE_SENTENCE_NO_TOOL",
        "DIGEST_IDLE_SENTENCE_NO_TOOL_ONE",
    ),
    ("MARK_A11Y_IDLE", "MARK_A11Y_IDLE_ONE"),
    ("NOTIFY_VERDICTS_BODY", "NOTIFY_VERDICTS_BODY_ONE"),
    (
        "NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY",
        "NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY_ONE",
    ),
    (
        "NOTIFY_VERDICTS_BODY_HELD_ONLY",
        "NOTIFY_VERDICTS_BODY_HELD_ONLY_ONE",
    ),
    ("DIGEST_VERDICT_SENTENCE", "DIGEST_VERDICT_SENTENCE_ONE"),
    ("NUDGE_MISSION_FIT_CLAUSE", "NUDGE_MISSION_FIT_CLAUSE_ONE"),
    (
        "SETTING_DIGEST_HELP_INTERVAL",
        "SETTING_DIGEST_HELP_INTERVAL_ONE",
    ),
];

/// `one` when `count` is exactly 1, else `many`. Zero takes the plural:
/// "0 traces".
#[must_use]
pub fn pick(count: u64, many: &'static str, one: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

/// `{days}`: "1 day" or "{days} days".
#[must_use]
pub fn days_phrase(days: u32) -> String {
    if days == 1 {
        "1 day".to_string()
    } else {
        format!("{days} days")
    }
}

/// Every nudge string, as `(key, text)`, including both candidates of each
/// owner pick still open so the word rules hold whichever is chosen. The later C ABI
/// export is built from this table.
pub const NUDGE_COPY: &[(&str, &str)] = &[
    ("NUDGE_BACKLOG_TITLE", NUDGE_BACKLOG_TITLE),
    ("NUDGE_BACKLOG_TITLE_ONE", NUDGE_BACKLOG_TITLE_ONE),
    ("NUDGE_BACKLOG_BODY", NUDGE_BACKLOG_BODY),
    ("NUDGE_BACKLOG_BODY_ONE", NUDGE_BACKLOG_BODY_ONE),
    ("NUDGE_BACKLOG_REVIEW", NUDGE_BACKLOG_REVIEW),
    ("NUDGE_NOT_NOW", NUDGE_NOT_NOW),
    ("NUDGE_PANEL_BACKLOG", NUDGE_PANEL_BACKLOG),
    ("NUDGE_PANEL_BACKLOG_ONE", NUDGE_PANEL_BACKLOG_ONE),
    ("NUDGE_PANEL_IDLE", NUDGE_PANEL_IDLE),
    ("NUDGE_PANEL_IDLE_ONE", NUDGE_PANEL_IDLE_ONE),
    ("NUDGE_IDLE_TITLE", NUDGE_IDLE_TITLE),
    ("NUDGE_IDLE_TITLE_ONE", NUDGE_IDLE_TITLE_ONE),
    ("NUDGE_IDLE_TITLE_NO_TOOL", NUDGE_IDLE_TITLE_NO_TOOL),
    ("NUDGE_IDLE_TITLE_NO_TOOL_ONE", NUDGE_IDLE_TITLE_NO_TOOL_ONE),
    ("NUDGE_IDLE_BODY", NUDGE_IDLE_BODY),
    ("NUDGE_IDLE_BODY_ONE", NUDGE_IDLE_BODY_ONE),
    ("NUDGE_IDLE_REVIEW", NUDGE_IDLE_REVIEW),
    ("NOTIFY_IDLE_BODY", NOTIFY_IDLE_BODY),
    ("NOTIFY_IDLE_BODY_ONE", NOTIFY_IDLE_BODY_ONE),
    ("NOTIFY_IDLE_BODY_NO_TOOL", NOTIFY_IDLE_BODY_NO_TOOL),
    ("NOTIFY_IDLE_BODY_NO_TOOL_ONE", NOTIFY_IDLE_BODY_NO_TOOL_ONE),
    ("NOTIFY_IDLE_BODY_OWNER_DRAFT", NOTIFY_IDLE_BODY_OWNER_DRAFT),
    (
        "NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE",
        NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE,
    ),
    ("NOTIFY_IDLE_BODY_ALTERNATIVE", NOTIFY_IDLE_BODY_ALTERNATIVE),
    (
        "NOTIFY_IDLE_BODY_ALTERNATIVE_ONE",
        NOTIFY_IDLE_BODY_ALTERNATIVE_ONE,
    ),
    ("NOTIFY_ACTION_REVIEW_IDLE", NOTIFY_ACTION_REVIEW_IDLE),
    ("DIGEST_IDLE_SENTENCE", DIGEST_IDLE_SENTENCE),
    ("DIGEST_IDLE_SENTENCE_ONE", DIGEST_IDLE_SENTENCE_ONE),
    ("DIGEST_IDLE_SENTENCE_NO_TOOL", DIGEST_IDLE_SENTENCE_NO_TOOL),
    (
        "DIGEST_IDLE_SENTENCE_NO_TOOL_ONE",
        DIGEST_IDLE_SENTENCE_NO_TOOL_ONE,
    ),
    ("MARK_A11Y_IDLE", MARK_A11Y_IDLE),
    ("MARK_A11Y_IDLE_ONE", MARK_A11Y_IDLE_ONE),
    ("MARK_TOOLTIP_IDLE", MARK_TOOLTIP_IDLE),
    ("TOOL_LIST_TWO", TOOL_LIST_TWO),
    ("TOOL_LIST_MANY", TOOL_LIST_MANY),
    ("NUDGE_VERDICTS_TITLE", NUDGE_VERDICTS_TITLE),
    ("NUDGE_VERDICTS_FINAL_CLAUSE", NUDGE_VERDICTS_FINAL_CLAUSE),
    (
        "NUDGE_VERDICTS_TITLE_FINAL_ONLY",
        NUDGE_VERDICTS_TITLE_FINAL_ONLY,
    ),
    ("NUDGE_VERDICTS_SEE", NUDGE_VERDICTS_SEE),
    ("NUDGE_PANEL_VERDICTS", NUDGE_PANEL_VERDICTS),
    (
        "NUDGE_PANEL_VERDICTS_ACCEPTED_ONLY",
        NUDGE_PANEL_VERDICTS_ACCEPTED_ONLY,
    ),
    (
        "NUDGE_PANEL_VERDICTS_HELD_ONLY",
        NUDGE_PANEL_VERDICTS_HELD_ONLY,
    ),
    (
        "NUDGE_PANEL_VERDICTS_FINAL_ONLY",
        NUDGE_PANEL_VERDICTS_FINAL_ONLY,
    ),
    ("NOTIFY_VERDICTS_BODY", NOTIFY_VERDICTS_BODY),
    ("NOTIFY_VERDICTS_BODY_ONE", NOTIFY_VERDICTS_BODY_ONE),
    (
        "NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY",
        NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY,
    ),
    (
        "NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY_ONE",
        NOTIFY_VERDICTS_BODY_ACCEPTED_ONLY_ONE,
    ),
    (
        "NOTIFY_VERDICTS_BODY_HELD_ONLY",
        NOTIFY_VERDICTS_BODY_HELD_ONLY,
    ),
    (
        "NOTIFY_VERDICTS_BODY_HELD_ONLY_ONE",
        NOTIFY_VERDICTS_BODY_HELD_ONLY_ONE,
    ),
    ("DIGEST_VERDICT_SENTENCE", DIGEST_VERDICT_SENTENCE),
    ("DIGEST_VERDICT_SENTENCE_ONE", DIGEST_VERDICT_SENTENCE_ONE),
    ("MARK_A11Y_VERDICTS", MARK_A11Y_VERDICTS),
    (
        "MARK_A11Y_VERDICTS_ACCEPTED_ONLY",
        MARK_A11Y_VERDICTS_ACCEPTED_ONLY,
    ),
    ("MARK_A11Y_VERDICTS_HELD_ONLY", MARK_A11Y_VERDICTS_HELD_ONLY),
    (
        "MARK_A11Y_VERDICTS_FINAL_ONLY",
        MARK_A11Y_VERDICTS_FINAL_ONLY,
    ),
    ("MARK_A11Y_RECAP", MARK_A11Y_RECAP),
    ("MARK_TOOLTIP_VERDICTS", MARK_TOOLTIP_VERDICTS),
    ("NOTIFY_TITLE", NOTIFY_TITLE),
    ("DIGEST_TITLE", DIGEST_TITLE),
    ("NOTIFY_RECAP_BODY", NOTIFY_RECAP_BODY),
    ("DIGEST_RECAP_SENTENCE", DIGEST_RECAP_SENTENCE),
    ("NOTIFY_ACTION_SEE_HISTORY", NOTIFY_ACTION_SEE_HISTORY),
    ("NOTIFY_ACTION_REVIEW", NOTIFY_ACTION_REVIEW),
    ("NOTIFY_ACTION_OPEN_RECAP", NOTIFY_ACTION_OPEN_RECAP),
    ("NOTIFY_ACTION_NOT_NOW", NOTIFY_ACTION_NOT_NOW),
    ("DIGEST_PENDING_REASSURANCE", DIGEST_PENDING_REASSURANCE),
    ("DIGEST_ACTION_REVIEW", DIGEST_ACTION_REVIEW),
    ("DIGEST_ACTION_NOT_NOW", DIGEST_ACTION_NOT_NOW),
    ("OFFER_NOTIFY_VERDICTS", OFFER_NOTIFY_VERDICTS),
    (
        "OFFER_NOTIFY_VERDICTS_EXISTING",
        OFFER_NOTIFY_VERDICTS_EXISTING,
    ),
    ("OFFER_NOTIFY_IDLE_EXISTING", OFFER_NOTIFY_IDLE_EXISTING),
    ("OFFER_TURN_ON", OFFER_TURN_ON),
    ("OFFER_NO_THANKS", OFFER_NO_THANKS),
    ("SETTING_SUGGESTIONS", SETTING_SUGGESTIONS),
    ("SETTING_SUGGESTIONS_HELP", SETTING_SUGGESTIONS_HELP),
    ("SETTING_MARK", SETTING_MARK),
    ("SETTING_MARK_HELP", SETTING_MARK_HELP),
    ("SETTING_NOTIFY_MASTER", SETTING_NOTIFY_MASTER),
    (
        "SETTING_NOTIFY_MASTER_TOOLTIP",
        SETTING_NOTIFY_MASTER_TOOLTIP,
    ),
    ("SETTING_DIGEST", SETTING_DIGEST),
    ("SETTING_DIGEST_HELP_INTERVAL", SETTING_DIGEST_HELP_INTERVAL),
    (
        "SETTING_DIGEST_HELP_INTERVAL_ONE",
        SETTING_DIGEST_HELP_INTERVAL_ONE,
    ),
    ("SETTING_DIGEST_HELP_EVENING", SETTING_DIGEST_HELP_EVENING),
    ("SETTING_NOTIFY_VERDICTS", SETTING_NOTIFY_VERDICTS),
    ("SETTING_NOTIFY_IDLE", SETTING_NOTIFY_IDLE),
    ("SETTING_NOTIFY_IDLE_HELP", SETTING_NOTIFY_IDLE_HELP),
    ("SETTING_NOTIFY_RECAP", SETTING_NOTIFY_RECAP),
    ("SETTING_NOTIFY_BUDGET_HELP", SETTING_NOTIFY_BUDGET_HELP),
    ("ABOUT_SUGGESTIONS", ABOUT_SUGGESTIONS),
    ("NUDGE_MISSION_FIT_CLAUSE", NUDGE_MISSION_FIT_CLAUSE),
    ("NUDGE_MISSION_FIT_CLAUSE_ONE", NUDGE_MISSION_FIT_CLAUSE_ONE),
    ("LIST_ORDER_SUGGESTED", LIST_ORDER_SUGGESTED),
    ("LIST_ORDER_QUEUE", LIST_ORDER_QUEUE),
    ("LIST_ORDER_ARRANGED", LIST_ORDER_ARRANGED),
    ("LIST_ORDER_MOVE_UP", LIST_ORDER_MOVE_UP),
    ("LIST_ORDER_MOVE_DOWN", LIST_ORDER_MOVE_DOWN),
    ("LIST_ORDER_LABEL", LIST_ORDER_LABEL),
    ("ENTRY_MISSION_FIT", ENTRY_MISSION_FIT),
    ("LIST_FILTER_IDLE", LIST_FILTER_IDLE),
    ("LIST_FILTER_CLEAR", LIST_FILTER_CLEAR),
    ("NUDGE_ESTIMATE_CLAUSE", NUDGE_ESTIMATE_CLAUSE),
    (
        "NUDGE_ESTIMATE_CLAUSE_PARTIAL",
        NUDGE_ESTIMATE_CLAUSE_PARTIAL,
    ),
    ("ENTRY_ESTIMATE_BAND", ENTRY_ESTIMATE_BAND),
    ("ENTRY_ESTIMATE_TIER_HIGHER", ENTRY_ESTIMATE_TIER_HIGHER),
    ("ENTRY_ESTIMATE_TIER_MIDDLE", ENTRY_ESTIMATE_TIER_MIDDLE),
    ("ENTRY_ESTIMATE_TIER_LOWER", ENTRY_ESTIMATE_TIER_LOWER),
    ("ESTIMATE_EXPLAINER", ESTIMATE_EXPLAINER),
    ("ENTRY_ESTIMATE_BAND_UP_TO", ENTRY_ESTIMATE_BAND_UP_TO),
    ("ESTIMATE_TOTAL_LINE", ESTIMATE_TOTAL_LINE),
    ("ESTIMATE_TOTAL_LINE_UP_TO", ESTIMATE_TOTAL_LINE_UP_TO),
    ("ESTIMATE_SHARE_LINE", ESTIMATE_SHARE_LINE),
    ("ESTIMATE_SHARE_LINE_UP_TO", ESTIMATE_SHARE_LINE_UP_TO),
    ("ESTIMATE_TOTAL_LABEL", ESTIMATE_TOTAL_LABEL),
    ("ESTIMATE_TOTAL_ACTION", ESTIMATE_TOTAL_ACTION),
    ("NOTIFY_SETTLEMENT_TITLE", NOTIFY_SETTLEMENT_TITLE),
    ("NOTIFY_SETTLEMENT_BODY", NOTIFY_SETTLEMENT_BODY),
    ("NOTIFY_SETTLEMENT_BODY_UP_TO", NOTIFY_SETTLEMENT_BODY_UP_TO),
    (
        "NOTIFY_SETTLEMENT_BODY_PRICING",
        NOTIFY_SETTLEMENT_BODY_PRICING,
    ),
    (
        "NOTIFY_SETTLEMENT_BODY_PRICING_UP_TO",
        NOTIFY_SETTLEMENT_BODY_PRICING_UP_TO,
    ),
    (
        "NOTIFY_SETTLEMENT_ACTION_REVIEW",
        NOTIFY_SETTLEMENT_ACTION_REVIEW,
    ),
    (
        "NOTIFY_SETTLEMENT_ACTION_NOT_NOW",
        NOTIFY_SETTLEMENT_ACTION_NOT_NOW,
    ),
    ("MARK_A11Y_SETTLEMENT", MARK_A11Y_SETTLEMENT),
    ("MARK_TOOLTIP_SETTLEMENT", MARK_TOOLTIP_SETTLEMENT),
    (
        "SETTLEMENT_ESTIMATE_EXPLAINER",
        SETTLEMENT_ESTIMATE_EXPLAINER,
    ),
    ("SETTING_SETTLEMENT_ESTIMATE", SETTING_SETTLEMENT_ESTIMATE),
    ("NOTIFY_NEAR_AI_CREDIT_TITLE", NOTIFY_NEAR_AI_CREDIT_TITLE),
    ("NOTIFY_NEAR_AI_CREDIT_BODY", NOTIFY_NEAR_AI_CREDIT_BODY),
    (
        "NOTIFY_NEAR_AI_CREDIT_ACTION_VIEW",
        NOTIFY_NEAR_AI_CREDIT_ACTION_VIEW,
    ),
    (
        "NOTIFY_NEAR_AI_CREDIT_ACTION_NOT_NOW",
        NOTIFY_NEAR_AI_CREDIT_ACTION_NOT_NOW,
    ),
    (
        "SETTING_NOTIFY_NEAR_AI_CREDIT",
        SETTING_NOTIFY_NEAR_AI_CREDIT,
    ),
    (
        "SETTING_SETTLEMENT_ESTIMATE_HELP",
        SETTING_SETTLEMENT_ESTIMATE_HELP,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_copy::{
        CONTRIBUTION_MODE_ASK_LABEL, CONTRIBUTION_MODE_AUTO_LABEL, CONTRIBUTION_MODE_NEVER_LABEL,
        contribution_mode_copy,
    };

    /// Every key spec section 6 names, the combined rows split into one key
    /// each. The offer buttons the spec gives as words only are
    /// `OFFER_TURN_ON` and `OFFER_NO_THANKS`.
    const SPEC_KEYS: &[&str] = &[
        "NUDGE_BACKLOG_TITLE",
        "NUDGE_BACKLOG_BODY",
        "NUDGE_BACKLOG_REVIEW",
        "NUDGE_NOT_NOW",
        "NUDGE_PANEL_BACKLOG",
        "NUDGE_PANEL_IDLE",
        "NUDGE_VERDICTS_TITLE",
        "NUDGE_VERDICTS_FINAL_CLAUSE",
        "NUDGE_VERDICTS_SEE",
        "NUDGE_PANEL_VERDICTS",
        "MARK_A11Y_VERDICTS",
        "MARK_A11Y_RECAP",
        "MARK_TOOLTIP_VERDICTS",
        "NOTIFY_TITLE",
        "NOTIFY_VERDICTS_BODY",
        "NOTIFY_IDLE_BODY",
        "NOTIFY_ACTION_REVIEW_IDLE",
        "NUDGE_IDLE_TITLE",
        "NUDGE_IDLE_BODY",
        "NUDGE_IDLE_REVIEW",
        "DIGEST_IDLE_SENTENCE",
        "MARK_A11Y_IDLE",
        "MARK_TOOLTIP_IDLE",
        "TOOL_LIST_TWO",
        "TOOL_LIST_MANY",
        "NOTIFY_RECAP_BODY",
        "NOTIFY_ACTION_SEE_HISTORY",
        "NOTIFY_ACTION_REVIEW",
        "NOTIFY_ACTION_OPEN_RECAP",
        "NOTIFY_ACTION_NOT_NOW",
        "OFFER_NOTIFY_VERDICTS",
        "OFFER_NOTIFY_VERDICTS_EXISTING",
        "OFFER_NOTIFY_IDLE_EXISTING",
        "OFFER_TURN_ON",
        "OFFER_NO_THANKS",
        "DIGEST_PENDING_REASSURANCE",
        "DIGEST_VERDICT_SENTENCE",
        "DIGEST_RECAP_SENTENCE",
        "DIGEST_TITLE",
        "DIGEST_ACTION_REVIEW",
        "DIGEST_ACTION_NOT_NOW",
        "SETTING_SUGGESTIONS",
        "SETTING_SUGGESTIONS_HELP",
        "SETTING_MARK",
        "SETTING_MARK_HELP",
        "SETTING_NOTIFY_MASTER",
        "SETTING_DIGEST",
        "SETTING_DIGEST_HELP_INTERVAL",
        "SETTING_DIGEST_HELP_EVENING",
        "SETTING_NOTIFY_VERDICTS",
        "SETTING_NOTIFY_IDLE",
        "SETTING_NOTIFY_IDLE_HELP",
        "SETTING_NOTIFY_RECAP",
        "SETTING_NOTIFY_BUDGET_HELP",
        "ABOUT_SUGGESTIONS",
    ];

    /// The longest a notification body may be: Windows clamps a tray
    /// balloon's text at 255 characters (`TrayIcon.cs`), and a body that
    /// is cut there loses a figure.
    const NOTIFICATION_BODY_MAX_CHARS: usize = 255;

    /// The widest count a body can carry: every count is at most a `u64`.
    const MAX_COUNT: &str = "18446744073709551615";
    /// The widest credit figure: a `u64` worth of credit to one decimal.
    const MAX_CREDIT: &str = "18446744073709551615.0";
    /// The widest idle threshold. Owner decision 26 keeps it at or below
    /// 7 days at any queue TTL; two digits leave room.
    const MAX_IDLE_DAYS: &str = "99";
    /// A tool display name at the 64-character cap the daemon applies to
    /// every label it puts in notification text (spec section 4.2).
    const MAX_TOOL: &str = "TTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTTT";
    /// A long spelled-out date, wider than any the daemon writes.
    const MAX_DATE: &str = "Wednesday, 30 September 2026";
    /// The widest estimate band end: `ESTIMATE_MAX_DISPLAYED_CREDIT` bounds
    /// a single band, and a summed band over a large batch is wider, so
    /// this leaves room for both (nudge value addendum, 3.3).
    const MAX_ESTIMATE: &str = "999.5";
    /// The widest `{known}` the estimate clause is drawn with.
    const MAX_KNOWN: &str = "9999";

    /// `{tool}` at its widest: two capped names, which is longer than
    /// [`TOOL_LIST_MANY`] with any count.
    fn max_tool() -> String {
        let two = TOOL_LIST_TWO
            .replace("{a}", MAX_TOOL)
            .replace("{b}", MAX_TOOL);
        let many = TOOL_LIST_MANY.replace("{k}", MAX_COUNT);
        if two.chars().count() >= many.chars().count() {
            two
        } else {
            many
        }
    }

    /// `template` with every placeholder at its widest.
    fn fill_max(template: &str, credit_x: bool) -> String {
        let x = if credit_x { MAX_CREDIT } else { MAX_IDLE_DAYS };
        let filled = template
            .replace("{n}", MAX_COUNT)
            .replace("{a}", MAX_COUNT)
            .replace("{h}", MAX_COUNT)
            .replace("{c}", MAX_COUNT)
            .replace("{k}", MAX_COUNT)
            .replace("{hours}", MAX_COUNT)
            .replace("{m}", MAX_COUNT)
            .replace("{low}", MAX_ESTIMATE)
            .replace("{high}", MAX_ESTIMATE)
            .replace("{known}", MAX_KNOWN)
            .replace("{date}", MAX_DATE)
            .replace("{tool}", &max_tool())
            .replace("{days}", &days_phrase(MAX_IDLE_DAYS.parse().unwrap()))
            .replace("{x}", x);
        assert!(
            !filled.contains('{'),
            "unfilled placeholder in {template}: {filled}"
        );
        filled
    }

    /// `template` with both dollar figures at `$99,999`.
    fn fill_usd_max(template: &str) -> String {
        template
            .replace("{low}", "$99,999")
            .replace("{high}", "$99,999")
    }

    #[test]
    fn the_table_holds_every_section_6_key() {
        for key in SPEC_KEYS {
            assert!(
                NUDGE_COPY.iter().any(|(k, _)| k == key),
                "missing key {key}"
            );
        }
    }

    /// The Traces filter a card's Review applies says what it shows and
    /// how to leave it, so a filtered list is never mistaken for the whole
    /// queue and is never a dead end.
    #[test]
    fn the_idle_filter_has_a_label_and_a_way_out() {
        for key in ["LIST_FILTER_IDLE", "LIST_FILTER_CLEAR"] {
            let text = NUDGE_COPY
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, t)| *t)
                .unwrap_or_else(|| panic!("missing key {key}"));
            assert!(!text.contains('{'), "{key} takes no placeholder: {text}");
        }
        assert_ne!(LIST_FILTER_IDLE, LIST_FILTER_CLEAR);
    }

    #[test]
    fn every_key_is_listed_once_with_non_blank_text() {
        let mut seen = std::collections::BTreeSet::new();
        for (key, text) in NUDGE_COPY {
            assert!(seen.insert(*key), "duplicate key {key}");
            assert!(!text.trim().is_empty(), "{key} is blank");
        }
    }

    /// Credit is pending or final, never money: the `notify.rs` ban list.
    /// And nothing that leans on the contributor: no pressure words, no
    /// countdown, nothing about expiry (constraint 20), no exclamation.
    #[test]
    fn no_string_uses_a_banned_word() {
        const BANNED: &[&str] = &[
            "earned",
            "paid",
            "settled",
            "worth",
            "$",
            "private inference",
            "unlock",
            "reward",
            "missing out",
            "last chance",
            "streak",
            "in a row",
            "don't miss",
            "don\u{2019}t miss",
            "hurry",
            "expire",
            "dropped",
            "days left",
            "!",
        ];
        // S1 makes the settlement figures money, and the spec gives the
        // switch's label with "worth".
        const EXEMPT: &[(&str, &str)] = &[("SETTING_SETTLEMENT_ESTIMATE", "worth")];
        for (key, text) in NUDGE_COPY {
            let lower = text.to_lowercase();
            for word in BANNED {
                if EXEMPT.contains(&(*key, *word)) {
                    continue;
                }
                assert!(!lower.contains(word), "{key} says {word:?}: {text}");
            }
        }
    }

    /// A folder mode is named only by its `ContributionModeCopy` label: no
    /// wire value, no lower-case spelling and no older name.
    #[test]
    fn mode_words_come_only_from_contribution_mode_copy() {
        const WRONG_SPELLINGS: &[&str] = &[
            "notify_only",
            "auto_upload",
            "ignore",
            "ask me",
            "automatic",
            "auto-upload",
            "auto upload",
            "notify only",
            "review each",
            "ask first",
        ];
        let labels = [
            CONTRIBUTION_MODE_ASK_LABEL,
            CONTRIBUTION_MODE_AUTO_LABEL,
            CONTRIBUTION_MODE_NEVER_LABEL,
        ];
        for (key, text) in NUDGE_COPY {
            let mut rest = (*text).to_string();
            for label in labels {
                rest = rest.replace(label, "");
            }
            let rest = rest.to_lowercase();
            for word in WRONG_SPELLINGS {
                assert!(!rest.contains(word), "{key} spells a mode {word:?}: {text}");
            }
        }
        let ask = contribution_mode_copy()
            .choices
            .into_iter()
            .find(|choice| choice.mode == "notify_only")
            .expect("the Ask choice")
            .label;
        assert!(NUDGE_BACKLOG_BODY.contains(ask), "{NUDGE_BACKLOG_BODY}");
    }

    /// Every notification body, composed as the daemon sends it, fits the
    /// Windows balloon with every figure at its widest. Each folded digest
    /// sentence fits on its own too, since it is what Windows drops first.
    #[test]
    fn every_notification_body_fits_the_windows_clamp_at_maximal_counts() {
        let bodies = [
            (
                "NOTIFY_VERDICTS_BODY + NUDGE_VERDICTS_FINAL_CLAUSE",
                format!(
                    "{} {}",
                    fill_max(NOTIFY_VERDICTS_BODY, true),
                    fill_max(NUDGE_VERDICTS_FINAL_CLAUSE, true)
                ),
            ),
            (
                "NOTIFY_IDLE_BODY_OWNER_DRAFT",
                fill_max(NOTIFY_IDLE_BODY_OWNER_DRAFT, false),
            ),
            (
                "NOTIFY_IDLE_BODY_ALTERNATIVE",
                fill_max(NOTIFY_IDLE_BODY_ALTERNATIVE, false),
            ),
            (
                "NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE",
                fill_max(NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE, false),
            ),
            (
                "NOTIFY_IDLE_BODY_ALTERNATIVE_ONE",
                fill_max(NOTIFY_IDLE_BODY_ALTERNATIVE_ONE, false),
            ),
            (
                "NOTIFY_VERDICTS_BODY_ONE + NUDGE_VERDICTS_FINAL_CLAUSE",
                format!(
                    "{} {}",
                    fill_max(NOTIFY_VERDICTS_BODY_ONE, true),
                    fill_max(NUDGE_VERDICTS_FINAL_CLAUSE, true)
                ),
            ),
            (
                "DIGEST_IDLE_SENTENCE_ONE",
                fill_max(DIGEST_IDLE_SENTENCE_ONE, false),
            ),
            ("NOTIFY_RECAP_BODY", fill_max(NOTIFY_RECAP_BODY, false)),
            (
                "DIGEST_IDLE_SENTENCE",
                fill_max(DIGEST_IDLE_SENTENCE, false),
            ),
            (
                "DIGEST_VERDICT_SENTENCE",
                fill_max(DIGEST_VERDICT_SENTENCE, true),
            ),
            (
                "DIGEST_RECAP_SENTENCE",
                fill_max(DIGEST_RECAP_SENTENCE, false),
            ),
            // The digest's idle sentence carries the mission clause when
            // sessions fit one (nudge value addendum, 3.3).
            (
                "DIGEST_IDLE_SENTENCE + NUDGE_MISSION_FIT_CLAUSE",
                format!(
                    "{} {}",
                    fill_max(DIGEST_IDLE_SENTENCE, false),
                    fill_max(NUDGE_MISSION_FIT_CLAUSE, false)
                ),
            ),
            // The estimate clauses, each at its widest.
            (
                "NUDGE_ESTIMATE_CLAUSE",
                fill_max(NUDGE_ESTIMATE_CLAUSE, false),
            ),
            (
                "NUDGE_ESTIMATE_CLAUSE_PARTIAL",
                fill_max(NUDGE_ESTIMATE_CLAUSE_PARTIAL, false),
            ),
            ("ENTRY_ESTIMATE_BAND", fill_max(ENTRY_ESTIMATE_BAND, false)),
            // The settlement bodies, each end at a five-figure dollar amount.
            (
                "NOTIFY_SETTLEMENT_BODY",
                fill_usd_max(NOTIFY_SETTLEMENT_BODY),
            ),
            (
                "NOTIFY_SETTLEMENT_BODY_UP_TO",
                fill_usd_max(NOTIFY_SETTLEMENT_BODY_UP_TO),
            ),
            (
                "NOTIFY_SETTLEMENT_BODY_PRICING",
                fill_usd_max(NOTIFY_SETTLEMENT_BODY_PRICING),
            ),
            (
                "NOTIFY_SETTLEMENT_BODY_PRICING_UP_TO",
                fill_usd_max(NOTIFY_SETTLEMENT_BODY_PRICING_UP_TO),
            ),
        ];
        for (key, body) in bodies {
            let len = body.chars().count();
            assert!(
                len < NOTIFICATION_BODY_MAX_CHARS,
                "{key} is {len} characters at its widest: {body}"
            );
        }
    }

    /// One spelling for each shared phrase, so a shell that shows two of
    /// them side by side never shows two wordings.
    #[test]
    fn shared_phrases_have_one_spelling() {
        assert_eq!(NOTIFY_TITLE, crate::app_name!());
        assert_eq!(DIGEST_TITLE, NOTIFY_TITLE);
        assert_eq!(
            DIGEST_VERDICT_SENTENCE,
            format!("{NOTIFY_VERDICTS_BODY} {NUDGE_VERDICTS_FINAL_CLAUSE}")
        );
        assert_eq!(DIGEST_RECAP_SENTENCE, NOTIFY_RECAP_BODY);
        // The finals-only strings say the final clause's words.
        for text in [
            NUDGE_VERDICTS_TITLE_FINAL_ONLY,
            NUDGE_PANEL_VERDICTS_FINAL_ONLY,
            MARK_A11Y_VERDICTS_FINAL_ONLY,
        ] {
            assert!(
                text.contains("{x} credit is now final"),
                "{text} must match {NUDGE_VERDICTS_FINAL_CLAUSE}"
            );
        }
        // Owner dropped the Settings line these replaced 2026-11-04
        // (Settings copy pass 2, P235, P236): the interval help is said once,
        // here, and the old Settings words are empty.
        assert!(SETTING_DIGEST_HELP_INTERVAL.contains("{hours}"));
        assert!(!SETTING_DIGEST_HELP_INTERVAL_ONE.contains('{'));
        assert_eq!(
            crate::shell_words_copy::settings_words().at_most_one_notification,
            ""
        );
        assert_eq!(
            crate::shell_words_copy::settings_words().at_most_one_notification_one,
            ""
        );
        for review in [
            NUDGE_BACKLOG_REVIEW,
            NUDGE_IDLE_REVIEW,
            NOTIFY_ACTION_REVIEW,
            NOTIFY_ACTION_REVIEW_IDLE,
            DIGEST_ACTION_REVIEW,
        ] {
            assert_eq!(review, "Review");
        }
        assert_eq!(NUDGE_NOT_NOW, NOTIFY_ACTION_NOT_NOW);
        assert_eq!(DIGEST_ACTION_NOT_NOW, NOTIFY_ACTION_NOT_NOW);
        assert_eq!(NUDGE_VERDICTS_SEE, NOTIFY_ACTION_SEE_HISTORY);
    }

    /// The owner picks resolve to one of their candidates, and the idle
    /// strings state the threshold, never a session's own age.
    #[test]
    fn owner_picks_select_a_candidate_and_idle_strings_name_the_threshold() {
        assert!(
            [NOTIFY_IDLE_BODY_OWNER_DRAFT, NOTIFY_IDLE_BODY_ALTERNATIVE]
                .contains(&NOTIFY_IDLE_BODY)
        );
        for (key, text) in NUDGE_COPY {
            if text.contains("idle for") && !text.contains("a few days") {
                assert!(
                    text.contains("{days}"),
                    "{key} must name the threshold: {text}"
                );
            }
        }
    }

    /// Each tool-free string is its tool-naming string with the tool
    /// clause removed, word for word, so a rewording of one cannot leave
    /// the other behind.
    #[test]
    fn tool_free_strings_follow_their_tool_naming_strings() {
        let mut seen = 0;
        for (key, text) in NUDGE_COPY {
            let Some(base) = key
                .split_once("_NO_TOOL")
                .map(|(b, rest)| format!("{b}{rest}"))
            else {
                continue;
            };
            let stripped = text_of(&base)
                .replace(", from {tool},", "")
                .replace(" from {tool}", "");
            assert!(!stripped.contains("{tool}"), "{base}");
            assert_eq!(*text, stripped, "{key} drifted from {base}");
            seen += 1;
        }
        assert_eq!(seen, 6);
    }

    /// Strings whose wording is the same for every count: no counted noun
    /// or verb agrees with a placeholder. `{k}` in `TOOL_LIST_MANY` is
    /// always 3 or more, and `{a}` in `TOOL_LIST_TWO` is a tool's name.
    /// "1 of them has been" is singular: the verb carries it.
    const COUNT_NEUTRAL: &[&str] = &[
        "MARK_TOOLTIP_IDLE",
        "TOOL_LIST_MANY",
        "TOOL_LIST_TWO",
        "NUDGE_VERDICTS_TITLE",
        "NUDGE_PANEL_VERDICTS",
        "MARK_A11Y_VERDICTS",
        "MARK_A11Y_VERDICTS_ACCEPTED_ONLY",
        "MARK_A11Y_VERDICTS_HELD_ONLY",
        "NUDGE_PANEL_VERDICTS_ACCEPTED_ONLY",
        "NUDGE_PANEL_VERDICTS_HELD_ONLY",
        "NOTIFY_RECAP_BODY",
        "DIGEST_RECAP_SENTENCE",
        "NUDGE_ESTIMATE_CLAUSE_PARTIAL",
    ];

    fn text_of(key: &str) -> &'static str {
        NUDGE_COPY
            .iter()
            .find(|(k, _)| *k == key)
            .unwrap_or_else(|| panic!("{key} is not in NUDGE_COPY"))
            .1
    }

    /// A counted string has a singular sibling or is listed as count
    /// neutral, so "1 sessions" cannot reach a contributor. A new counted
    /// string fails here until it is given one or the other.
    #[test]
    fn every_counted_string_has_a_singular_or_is_count_neutral() {
        let ones: Vec<&str> = PLURAL_FORMS.iter().map(|(_, one)| *one).collect();
        for (key, text) in NUDGE_COPY {
            if ones.contains(key) {
                continue;
            }
            let counted = [
                "{n}", "{a}", "{h}", "{m}", "{k}", "{c}", "{hours}", "{known}",
            ]
            .iter()
            .any(|p| text.contains(p))
                || text.starts_with("Some ")
                || text.starts_with("Previewed traces");
            if !counted {
                continue;
            }
            let paired = PLURAL_FORMS.iter().any(|(many, _)| many == key);
            assert!(
                paired || COUNT_NEUTRAL.contains(key),
                "{key} is counted but has no singular and is not count neutral: {text}"
            );
            assert!(
                !(paired && COUNT_NEUTRAL.contains(key)),
                "{key} is both paired and count neutral"
            );
        }
    }

    /// A singular sibling exists, keeps every placeholder but the count,
    /// and reads singular.
    #[test]
    fn singular_forms_read_singular() {
        for (many, one) in PLURAL_FORMS {
            let (many_text, one_text) = (text_of(many), text_of(one));
            // A held-only string turns on `{h}`, so its singular drops it.
            let held_counted = !["{n}", "{a}", "{m}", "{hours}"]
                .iter()
                .any(|p| many_text.contains(p))
                && many_text.contains("{h}");
            if held_counted {
                assert!(!one_text.contains("{h}"), "{one}: {one_text}");
            }
            for placeholder in ["{tool}", "{days}", "{h}", "{x}"] {
                if held_counted && placeholder == "{h}" {
                    continue;
                }
                assert_eq!(
                    many_text.contains(placeholder),
                    one_text.contains(placeholder),
                    "{one} must keep {placeholder} as {many} does: {one_text}"
                );
            }
            for counted in ["{n}", "{a}", "{m}"] {
                assert!(!one_text.contains(counted), "{one}: {one_text}");
            }
            // The interval line's "traces are waiting" is not about the
            // count, which is the hour: its singular is the plural line
            // with "every {hours} hours" read as "an hour" (Settings copy
            // pass 2, P251 and P252).
            if *one == "SETTING_DIGEST_HELP_INTERVAL_ONE" {
                assert_eq!(
                    one_text,
                    many_text.replace("every {hours} hours", "an hour")
                );
                continue;
            }
            for plural in ["sessions", "traces", "They ", " have been", " are "] {
                assert!(
                    !one_text.contains(plural),
                    "{one} reads plural ({plural:?}): {one_text}"
                );
            }
        }
        assert_eq!(
            pick(1, NUDGE_IDLE_TITLE, NUDGE_IDLE_TITLE_ONE),
            NUDGE_IDLE_TITLE_ONE
        );
        assert_eq!(
            pick(0, NUDGE_IDLE_TITLE, NUDGE_IDLE_TITLE_ONE),
            NUDGE_IDLE_TITLE
        );
        assert_eq!(
            pick(2, NUDGE_IDLE_TITLE, NUDGE_IDLE_TITLE_ONE),
            NUDGE_IDLE_TITLE
        );
    }

    /// An owner pick and its singular follow the same candidate.
    #[test]
    fn singular_picks_follow_their_plural_picks() {
        fn follows(pick: &str, ones: [(&'static str, &'static str); 2]) -> Option<&'static str> {
            ones.into_iter()
                .find(|(many, _)| *many == pick)
                .map(|(_, one)| one)
        }
        assert_eq!(
            follows(
                NOTIFY_IDLE_BODY,
                [
                    (
                        NOTIFY_IDLE_BODY_OWNER_DRAFT,
                        NOTIFY_IDLE_BODY_OWNER_DRAFT_ONE
                    ),
                    (
                        NOTIFY_IDLE_BODY_ALTERNATIVE,
                        NOTIFY_IDLE_BODY_ALTERNATIVE_ONE
                    ),
                ]
            ),
            Some(NOTIFY_IDLE_BODY_ONE)
        );
        assert_eq!(
            DIGEST_VERDICT_SENTENCE_ONE,
            format!("{NOTIFY_VERDICTS_BODY_ONE} {NUDGE_VERDICTS_FINAL_CLAUSE}")
        );
    }

    /// Decisions 9 and 28 are ruled (Ron, 2026-10-09): the backlog title
    /// is pinned by `the_backlog_title_is_traces_to_review`; the N1 body is
    /// the alternative, with its singular form.
    #[test]
    fn ruled_copy_decisions_are_selected() {
        assert_eq!(NOTIFY_IDLE_BODY, NOTIFY_IDLE_BODY_ALTERNATIVE);
        assert_eq!(NOTIFY_IDLE_BODY_ONE, NOTIFY_IDLE_BODY_ALTERNATIVE_ONE);
    }

    /// The threshold is a phrase, so "1 day" never reads "1 days", and no
    /// string spells a number before a hard-coded "days".
    #[test]
    fn idle_days_are_a_phrase() {
        assert_eq!(days_phrase(1), "1 day");
        assert_eq!(days_phrase(3), "3 days");
        for (key, text) in NUDGE_COPY {
            assert!(
                !text.contains("{x} day") && !text.contains("{x}+ day"),
                "{key} spells days by hand: {text}"
            );
        }
    }

    /// Mission wording is count-based: no mission string carries a credit
    /// placeholder, because the catalogue has no amount and the session
    /// estimate has its own strings (nudge value addendum, 3.2). Scoped to
    /// the mission keys, since the estimate strings carry one by design.
    #[test]
    fn no_mission_string_carries_a_credit_placeholder() {
        let mission: Vec<_> = NUDGE_COPY
            .iter()
            .filter(|(key, _)| key.contains("MISSION"))
            .collect();
        assert_eq!(mission.len(), 3, "{mission:?}");
        for (key, text) in mission {
            for placeholder in ["{x}", "{low}", "{high}"] {
                assert!(!text.contains(placeholder), "{key}: {text}");
            }
        }
    }

    /// Every string with an estimate figure says it is an estimate, so it
    /// can never be read as scored credit (nudge value addendum, 4.7).
    #[test]
    fn every_estimate_figure_is_labelled_an_estimate() {
        let mut figures = 0;
        for (key, text) in NUDGE_COPY {
            if text.contains("{low}") || text.contains("{high}") {
                figures += 1;
                let lower = text.to_lowercase();
                assert!(
                    lower.contains("estimate") || lower.contains("about"),
                    "{key} carries an estimate figure without saying so: {text}"
                );
            }
        }
        assert_eq!(figures, 12);
    }

    /// Ron's #1303 design review, item 8: the backlog title names the
    /// action, and no nudge calls a trace "unpurposed".
    #[test]
    fn the_backlog_title_is_traces_to_review() {
        assert_eq!(NUDGE_BACKLOG_TITLE, "{n} traces to review");
        assert_eq!(NUDGE_BACKLOG_TITLE_ONE, "1 trace to review");
        for (key, text) in NUDGE_COPY {
            assert!(!text.to_lowercase().contains("unpurposed"), "{key}: {text}");
        }
    }

    /// Ron's #1303 design review, item 11: the offer buttons.
    #[test]
    fn the_offer_buttons_are_enable_and_no_thanks() {
        let key = |want: &str| {
            NUDGE_COPY
                .iter()
                .find(|(k, _)| *k == want)
                .map(|(_, text)| *text)
        };
        assert_eq!(key("OFFER_TURN_ON"), Some("Enable"));
        assert_eq!(key("OFFER_NO_THANKS"), Some("No thanks"));
        for (key, text) in NUDGE_COPY {
            assert_ne!(*text, "Turn on", "{key}");
        }
    }

    /// Ron's #1303 design review, item 12: the idle offer's text.
    #[test]
    fn the_idle_offer_says_what_it_will_tell_you() {
        assert_eq!(
            OFFER_NOTIFY_IDLE_EXISTING,
            "We can tell you when traces sit idle for a few days. At most once a week."
        );
    }

    /// Ron's #1303 design review, item 13: a nudge says "trace", never
    /// "session". The rest of the app's copy is renamed separately.
    #[test]
    fn no_nudge_string_says_session() {
        for (key, text) in NUDGE_COPY {
            assert!(
                !text.to_lowercase().contains("session"),
                "{key} says session: {text}"
            );
        }
        assert_eq!(
            NUDGE_IDLE_TITLE
                .replace("{n}", "2")
                .replace("{tool}", "Claude Code")
                .replace("{days}", &days_phrase(3)),
            "2 traces from Claude Code have been idle for 3 days or more"
        );
        assert_eq!(
            NUDGE_IDLE_TITLE_ONE
                .replace("{tool}", "Claude Code")
                .replace("{days}", &days_phrase(1)),
            "1 trace from Claude Code has been idle for 1 day or more"
        );
    }

    /// Ron's #1303 design review, item 10, reversing owner decision 28:
    /// the idle notification names what Review offers.
    #[test]
    fn the_idle_notification_uses_the_alternative() {
        assert_eq!(NOTIFY_IDLE_BODY, NOTIFY_IDLE_BODY_ALTERNATIVE);
        assert!(NOTIFY_IDLE_BODY.ends_with("Review them to send or keep."));
    }

    /// No path, folder label or title placeholder can reach a nudge.
    #[test]
    fn no_string_has_a_path_or_folder_placeholder() {
        for (key, text) in NUDGE_COPY {
            for placeholder in ["{path}", "{project}", "{folder}", "{title}", "{label}"] {
                assert!(!text.contains(placeholder), "{key}: {text}");
            }
        }
    }
}
