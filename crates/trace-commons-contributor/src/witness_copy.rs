//! The witness surface's words and tones, in one place, for all three
//! shells.
//!
//! This module exists for the same reason [`crate::routing_copy`] does, and
//! for one more. The general reason: three shells render this surface, and a
//! word kept in three places is a privacy claim that silently stops matching
//! itself. The specific reason: the Windows shell's interop tests
//! (`NoWordingIsAuthoredInThisShell`,
//! `TheSettingsScreenAsksForTheRowRatherThanWritingIt`) fail on a hand
//! authored string literal, so on that shell there is nowhere else for these
//! words to live.
//!
//! GTK does not go through the C ABI -- it depends on
//! `trace-commons-contributor` directly -- so everything here is ordinary
//! public Rust, and `trace-commons-contributor-ffi` is a thin projection of
//! it. Nothing about this surface may exist only in the FFI crate; that is
//! how the three shells drift apart.
//!
//! # What a certificate says
//!
//! A witness certificate covers redaction mechanics and a residual-risk
//! verdict. **It does not say a trace is clean**, and no sentence in this
//! module may be read as saying so. The same rule governs the receipt count:
//! it is reported as `n of m`, never as the word "attested" and never as a
//! flag.

use serde::Serialize;

use crate::witness::status::{InferenceReceiptCount, WitnessLastResult, WitnessTrustState};

/// The card's heading.
pub const WITNESS_HEADING: &str = "Redaction witness";

/// What the card is for. Approved by the owner 2026-11-04 (Settings copy pass 2, P269).
pub const WITNESS_INTRO: &str =
    "A witness gets your raw traces only after you agree and its pin checks out.";

/// What the certificate proves, stated where a contributor reads it, so no
/// shell has to summarise it and no shell summarises it wrongly.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P293).
pub const WITNESS_CERTIFICATE_MEANS: &str = concat!(
    "A certificate records what was removed and the risk left. ",
    "It is not a statement that a trace is clean."
);

/// How the pin list is written, then why more than one is pinned: an
/// upgrade changes the measurement. Approved by the owner 2026-11-04 (Settings copy pass 2, P277).
pub const WITNESS_MEASUREMENTS_NOTE: &str = concat!(
    "One set per line. Add a new set before a witness upgrade, or the upgraded witness ",
    "is refused."
);

/// Field titles (#1146).
pub const WITNESS_URL_TITLE: &str = "Witness URL";
pub const WITNESS_SIGNING_ADDRESS_TITLE: &str = "Signing address";
pub const WITNESS_MEASUREMENTS_TITLE: &str = "Expected measurements";

/// What each empty field shows (#1146). Examples of a shape, never values.
pub const WITNESS_URL_PLACEHOLDER: &str = "https://witness.example";
pub const WITNESS_SIGNING_ADDRESS_PLACEHOLDER: &str = "0x\u{2026}";
pub const WITNESS_MEASUREMENTS_PLACEHOLDER: &str =
    "mrtd=\u{2026}\nmrtd=\u{2026},mrconfigid=\u{2026}";

/// The refusing state's fixed operator label, introduced (#1146).
/// `{label}` is the label, verbatim.
pub const WITNESS_OPERATOR_LABEL: &str = "Operator label: {label}";

/// The fields of [`WitnessCopy`] that are templates, and the holes each
/// carries. Every other field is a finished sentence, and a test holds the
/// table to that, so a hole cannot reach a shell that renders as-is.
pub const WITNESS_COPY_TEMPLATES: &[(&str, &[&str])] = &[
    ("operator_label", &["label"]),
    // Filled by `witness_too_long_line`; never rendered as is.
    ("review.too_long_to_scan", &["needed", "allowed"]),
];

/// Actions (#1146).
pub const WITNESS_CONFIGURE: &str = "Save witness";
/// Approved 2026-10-07: it was "Stop using a
/// witness".
pub const WITNESS_CLEAR: &str = "Return";

/// What clearing actually does. Not "off": the redaction still happens, on
/// this machine, and saying "off" would read as no redaction at all.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P273).
pub const WITNESS_CLEAR_NOTE: &str = concat!(
    "Traces are redacted on ",
    crate::this_computer!(),
    " and sent without a certificate."
);

/// Changes take effect on the next upload, with no restart.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P297).
pub const WITNESS_APPLIES_AT_ONCE: &str = "Applies to the next trace sent.";

/// Consent to carry inference content is independent of observing a proxy's
/// ledger, configuring a witness, and acknowledging the extra privacy scan.
/// Metadata only: never render token bytes or alternative text in status UI.
pub fn token_review_summary(
    kept: usize,
    omitted: u64,
    alternatives: usize,
    omitted_alternatives: u64,
) -> String {
    format!(
        "Token probabilities: {kept} positions and {alternatives} alternatives included; {omitted} positions and {omitted_alternatives} alternatives removed. Restricted research data. Probabilities are not recalculated after filtering."
    )
}

/// Approved 2026-10-07: it was "Token
/// probabilities".
pub const WITNESS_TOKEN_HEADING: &str = "Token distribution contribution";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P270).
pub const WITNESS_TOKEN_DISCLOSURE: &str = "Adds token probabilities and alternatives to traces your witness reviews. Alternatives can hold personal information even when the chosen text doesn't.";
/// The token card's Enable button's tooltip: what the witness does with
/// the alternatives, moved off the disclosure. Approved by the owner 2026-11-04 (Settings copy pass 2, P270).
pub const WITNESS_TOKEN_ENABLE_TOOLTIP: &str =
    "The witness filters alternatives before contribution. They stay restricted research data.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P278).
pub const WITNESS_TOKEN_CAPTURE_NOTE: &str = "Needs request capture, set up separately.";
/// Cut by the owner: empty, and a shell skips empty text. Approved by the owner 2026-11-04 (Settings copy pass 2, P263).
pub const WITNESS_TOKEN_SCOPE_NOTE: &str = "";
/// Approved 2026-10-07: they were "Include
/// token probabilities" and "Stop including token probabilities".
pub const WITNESS_TOKEN_ENABLE: &str = "Enable";
pub const WITNESS_TOKEN_DISABLE: &str = "Disable";
/// The token card's Enable and Disable, named apart from the model-call
/// card's, with the same visible words (copy-guide rule 5). DRAFT, NEEDS
/// APPROVAL (2026-11-04).
pub const WITNESS_TOKEN_ENABLE_ACCESSIBILITY_NAME: &str = "Enable token distribution contribution";
pub const WITNESS_TOKEN_DISABLE_ACCESSIBILITY_NAME: &str =
    "Disable token distribution contribution";
/// "Enable". Approved 2026-10-07 (owner ruling): it was "Allow token
/// review".
pub const WITNESS_TOKEN_CONFIRM: &str = "Enable";
/// Approved 2026-10-07: it was "Not now".
pub const WITNESS_TOKEN_CANCEL: &str = "Cancel";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P282).
pub const WITNESS_TOKEN_ENABLED: &str = "On: included in witness reviews when captured.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P295).
pub const WITNESS_TOKEN_DISABLED: &str = "Off: not included.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P289).
pub const WITNESS_TOKEN_SAVE_FAILED: &str = "Couldn't confirm the change saved. Reload to check.";

/// Approved 2026-10-07: it was "Include
/// captured inference evidence".
pub const WITNESS_INFERENCE_HEADING: &str = "Model-call evidence";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P262).
pub const WITNESS_INFERENCE_DISCLOSURE: &str = concat!(
    "Sends the last model call's exact request and response, which may hold prompts and ",
    "secrets, to the witness before redaction. NEAR AI may learn which call you contribute."
);
/// The model-call card's Enable button's tooltip: the rest of what the
/// disclosure used to say. Approved by the owner 2026-11-04 (Settings copy pass 2, P262).
pub const WITNESS_INFERENCE_ENABLE_TOOLTIP: &str = concat!(
    "The witness removes these bodies from the contribution it returns. They can also hold ",
    "conversation history and tool results."
);
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P264).
pub const WITNESS_INFERENCE_CAPTURE_NOTE: &str = concat!(
    "Needs request capture, set up separately. Turning this off doesn't stop capture or ",
    "delete stored bodies."
);
/// The model-call card's Disable button's tooltip. Approved by the owner 2026-11-04 (Settings copy pass 2, P264).
pub const WITNESS_INFERENCE_DISABLE_TOOLTIP: &str =
    "Stops bodies going into future contributions. Work already in progress may still finish.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P265).
pub const WITNESS_INFERENCE_SCOPE_NOTE: &str =
    "A supported app asks separately before sending a trace for witness review.";
/// The model-call row's tooltip: what this permission does not do.
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P265).
pub const WITNESS_INFERENCE_SCOPE_TOOLTIP: &str = concat!(
    "This doesn't connect an agent to NEAR AI, pay for inference, or prove a receipt was ",
    "checked."
);
/// Approved 2026-10-07: they were "Review
/// permission" and "Stop including inference bodies".
pub const WITNESS_INFERENCE_ENABLE: &str = "Enable";
pub const WITNESS_INFERENCE_DISABLE: &str = "Disable";
/// The model-call card's Enable and Disable, named apart from the token
/// card's (copy-guide rule 5). DRAFT, NEEDS APPROVAL (2026-11-04).
pub const WITNESS_INFERENCE_ENABLE_ACCESSIBILITY_NAME: &str = "Enable model-call evidence";
pub const WITNESS_INFERENCE_DISABLE_ACCESSIBILITY_NAME: &str = "Disable model-call evidence";
/// "Enable". Approved 2026-10-07 (owner ruling): it was "Allow sending
/// captured bodies".
pub const WITNESS_INFERENCE_CONFIRM: &str = "Enable";
/// Approved 2026-10-07: it was "Not now".
pub const WITNESS_INFERENCE_CANCEL: &str = "Cancel";

/// The confirmation over either privacy option's disclosure (#1146
/// `privacy-controls-panel.tsx`); the disclosure itself is unchanged.
/// Approved 2026-10-07.
pub const WITNESS_PRIVACY_CONFIRM_TITLE: &str = "Review privacy change";
/// Cut by the owner: empty, and a shell skips empty text. Approved by the owner 2026-11-04 (Settings copy pass 2, P285).
pub const WITNESS_PRIVACY_CONFIRM_DESCRIPTION: &str = "";
/// The local capture row's and the token-review storage block's names
/// (#1146).
pub const WITNESS_LOCAL_CAPTURE: &str = "Local token capture";
pub const WITNESS_LOCAL_STORAGE: &str = "Local token-review storage";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P290).
pub const WITNESS_INFERENCE_ENABLED: &str = "On: captured bodies may go to the witness.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P299).
pub const WITNESS_INFERENCE_DISABLED: &str = "Off: captured bodies aren't sent.";
/// Approved by the owner 2026-11-04 (Settings copy pass 2, P292).
pub const WITNESS_INFERENCE_SAVE_FAILED: &str =
    "Couldn't confirm the change saved. Reload to check.";

/// How a witness sentence is painted.
///
/// Five values, and the fifth is the reason this is not
/// [`crate::routing_copy::StateTone`]. A configured witness with nothing
/// pinned sends **nothing at all**, and neither of the two tones that could
/// otherwise carry it is honest: `Attention` is the tone of "something here
/// needs fixing before this can work", which reads as a degraded but
/// functioning setup, and `Neutral` reads as off. A refusal is neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WitnessTone {
    /// Says nothing either way. No witness is configured, which is a
    /// supported mode and not a fault.
    Neutral,
    /// Configured, and no answer has arrived yet.
    Held,
    /// Configured, pinned, and working.
    Clear,
    /// Something on this machine needs fixing, but sessions still go out.
    Attention,
    /// Nothing is being sent at all until this is resolved.
    Refused,
}

impl WitnessTone {
    /// The stable integer this tone travels as across the C ABI.
    ///
    /// # Why these are not the routing tone's numbers
    ///
    /// The obvious choice was to reuse `TC_ROUTING_TONE_NEUTRAL`..`ATTENTION`
    /// (0..=3) and give `Refused` the next value. That is the dangerous
    /// choice. The existing consumers of the routing tone spell out their
    /// arms and map anything else to *neutral* -- Windows'
    /// `RoutingSurface.FromAbiTone` does exactly this -- so a witness tone
    /// fed into a routing mapper would render a refusal as "nothing to say".
    /// Silently degrading a refusal to neutral is the precise failure this
    /// whole surface exists to prevent, and picking overlapping numbers
    /// makes it a one-line mistake.
    ///
    /// A disjoint range makes that mistake loud instead: a witness tone
    /// passed to a routing mapper is unrecognised for EVERY value, not just
    /// the new one, so the surface is visibly wrong the first time anyone
    /// looks at it rather than wrong only in the case nobody tested.
    ///
    /// Extending the routing enum was the other option and is rejected for
    /// the same reason in reverse: it would widen the domain of an ABI value
    /// every current consumer already switches on, and every one of them
    /// would keep compiling.
    pub fn abi_code(self) -> i32 {
        match self {
            Self::Neutral => 10,
            Self::Held => 11,
            Self::Clear => 12,
            Self::Attention => 13,
            Self::Refused => 14,
        }
    }
}

/// The sentence for a witness state.
///
/// One sentence per state, because the states are one per condition. In
/// particular [`WitnessTrustState::Absent`] and
/// [`WitnessTrustState::RefusingUnpinned`] get sentences that cannot be
/// mistaken for each other: the first says redaction is happening here, the
/// second says nothing is being sent.
#[must_use]
pub fn witness_state_line(state: WitnessTrustState) -> &'static str {
    match state {
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P280).
        WitnessTrustState::Absent => concat!(
            "Not in use. Traces are redacted on ",
            crate::this_computer!(),
            "."
        ),
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P274).
        WitnessTrustState::Pinned => {
            "In use. The pinned witness redacts each trace and signs a certificate."
        }
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P266).
        WitnessTrustState::RefusingUnpinned => "Nothing is being sent. No measurement is pinned.",
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P268).
        WitnessTrustState::RefusingPinMalformed => {
            "Nothing is being sent. The pinned measurement can't be read."
        }
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P301).
        WitnessTrustState::RefusingInferenceReceiptsMissing => concat!(
            "Nothing is being sent. The witness needs a receipt for each model call, and ",
            "these traces have none."
        ),
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P283).
        WitnessTrustState::NotEnrolled => "Not set up yet. Join a commons first.",
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P271).
        WitnessTrustState::SettingsUnreadable => "Nothing is being sent. Can't read settings.",
    }
}

/// The tone [`witness_state_line`]'s sentence is painted in.
///
/// ONE BRANCH TABLE, NOT TWO. This takes what the sentence takes, so the two
/// stay in step by construction, and no shell may recover the tone by
/// comparing the rendered sentence against anything.
#[must_use]
pub fn witness_state_tone(state: WitnessTrustState) -> WitnessTone {
    match state {
        WitnessTrustState::Absent => WitnessTone::Neutral,
        WitnessTrustState::Pinned => WitnessTone::Clear,
        // Nothing about a witness is being declined here; the device has no
        // account yet. Painting it as a refusal would accuse a setup that has
        // simply not happened.
        WitnessTrustState::NotEnrolled => WitnessTone::Neutral,
        WitnessTrustState::RefusingUnpinned
        | WitnessTrustState::RefusingPinMalformed
        | WitnessTrustState::RefusingInferenceReceiptsMissing
        | WitnessTrustState::SettingsUnreadable => WitnessTone::Refused,
    }
}

/// How many measurement sets are pinned, as a sentence.
///
/// Two shells rendered this as a bare numeral and both declined to write a
/// sentence for it, which is the right instinct and the reason this function
/// exists: a number with no words around it on a privacy surface is a shell
/// authoring wording by omission.
///
/// The zero case says only that nothing is pinned. It does NOT repeat the
/// outage -- [`witness_state_line`] already leads with "Nothing is being
/// sent." for that state, and a card that says it twice reads as two
/// separate faults.
#[must_use]
pub fn witness_pinned_count_line(count: usize) -> String {
    match count {
        0 => "No measurement is pinned.".to_string(),
        1 => "One measurement is pinned.".to_string(),
        n => format!("{n} measurements are pinned."),
    }
}

/// How many of a session's model calls carried a receipt, as a sentence.
///
/// ALWAYS THE PAIR. There is no sentence here that says "attested", and none
/// that reduces the count to a yes or a no: a flag would be false on nearly
/// every real session while reading as an accusation, and true on a session
/// with one model call in it while reading as a guarantee.
#[must_use]
pub fn witness_n_of_m_line(count: InferenceReceiptCount) -> String {
    if count.m == 1 {
        return format!("{} of 1 model call carried a receipt.", count.n);
    }
    format!("{} of {} model calls carried a receipt.", count.n, count.m)
}

/// The sentence for what the last submission did about the witness.
#[must_use]
pub fn witness_last_result_line(result: &WitnessLastResult) -> String {
    match result {
        WitnessLastResult::NotObserved => {
            "Nothing has been sent since this app started.".to_string()
        }
        // Approved by the owner 2026-11-04 (Settings copy pass 2, P300).
        WitnessLastResult::LocalRedaction => concat!(
            "Last sent: redacted on ",
            crate::this_computer!(),
            ", no certificate."
        )
        .to_string(),
        WitnessLastResult::Certified { n_of_m } => {
            // Approved by the owner 2026-11-04 (Settings copy pass 2, P275).
            let mut line = "Last sent: redacted and certified by the witness.".to_string();
            if let Some(count) = n_of_m {
                line.push(' ');
                line.push_str(&witness_n_of_m_line(*count));
            }
            line
        }
        // The label is deliberately absent from the sentence. It is a fixed
        // operator string, not wording, and a contributor reading "nothing
        // was sent" needs to know that before they need to know which check
        // said so. A shell that wants to show it has it separately, from
        // the status surface.
        WitnessLastResult::Refused {
            certificate_obtained,
            ..
        } => {
            if *certificate_obtained {
                // Approved by the owner 2026-11-04 (Settings copy pass 2, P284).
                "Last send refused: the witness's certificate didn't match, so nothing was sent."
                    .to_string()
            } else {
                // Approved by the owner 2026-11-04 (Settings copy pass 2, P296).
                "Last send refused: the witness couldn't be used, so nothing was sent.".to_string()
            }
        }
    }
}

/// The tone [`witness_last_result_line`]'s sentence is painted in.
#[must_use]
pub fn witness_last_result_tone(result: &WitnessLastResult) -> WitnessTone {
    match result {
        WitnessLastResult::NotObserved => WitnessTone::Held,
        // Not `Clear`. Local redaction is the normal arrangement and claims
        // nothing beyond itself; painting it as reassuring would put the
        // same tone on it as on a certified send.
        WitnessLastResult::LocalRedaction => WitnessTone::Neutral,
        WitnessLastResult::Certified { .. } => WitnessTone::Clear,
        WitnessLastResult::Refused { .. } => WitnessTone::Refused,
    }
}

/// Explicit remote review disclosure, shared by every native shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WitnessReviewCopy {
    pub heading: &'static str,
    pub disclosure: &'static str,
    pub action: &'static str,
    /// The confirm button. Approved 2026-10-08 (button rule).
    pub confirm: &'static str,
    pub cancel: &'static str,
    pub working: &'static str,
    /// The sentence for a refusal this build has no words for. Every refusal
    /// the client actually raises is classified by
    /// [`witness_refusal_line`]; this is what an unknown label gets, and it
    /// is honest -- the build does not know what happened.
    pub failed: &'static str,
    /// The reviewer's address is not on this computer's allowed list.
    pub failed_host_not_allowed: &'static str,
    /// No measurement is pinned, or none matched what was reported.
    pub failed_measurement_unpinned: &'static str,
    /// The reviewer could not be reached, or answered something unreadable.
    /// Three causes, one move.
    pub failed_unreachable: &'static str,
    /// The reviewer could not prove it is what it claims -- an unverified or
    /// replayed quote, an unexpected signer, a certificate that does not
    /// cover or does not verify. Five causes and one move, because the
    /// difference between them is not something a contributor can act on.
    pub failed_unproven: &'static str,
    /// The reviewer returned the session still carrying the model text it
    /// was given.
    ///
    /// Kept apart from [`Self::failed_unproven`] even though the move is also
    /// "stop and ask": the data consequence is different, and a sentence on
    /// this surface has to state the data consequence.
    pub failed_bodies_returned: &'static str,
    /// Larger than this client will send. Refused here, before anything was
    /// offered.
    pub failed_too_large: &'static str,
    /// No usable enrollment, so there is nothing to review under.
    pub failed_not_connected: &'static str,
    /// The witness refused the session as too large to review
    /// (`witness_trace_too_large_for_review`). A template, not a sentence:
    /// `{needed}` is the classifier requests the session needs and
    /// `{allowed}` the most one review allows, filled by
    /// [`witness_too_long_line`] from the witness's own counts, needed first.
    ///
    /// Approved by the owner 2026-11-13, exact wording.
    pub too_long_to_scan: &'static str,
    /// The same refusal reached by its label alone, with no counts to fill
    /// [`Self::too_long_to_scan`] with.
    ///
    /// Approved by the owner 2026-11-13, exact wording.
    pub failed_too_long: &'static str,
    /// The witness's classifier could not classify some of this trace's
    /// text (`witness_text_unclassifiable`). Final for this trace.
    ///
    /// Approved by the owner 2026-11-13, exact wording.
    pub failed_unclassifiable: &'static str,
    /// The reviewer declined the receipt behind an evidence-bearing request:
    /// its signer, its model, or the size of the request it covers is outside
    /// what that deployment accepts.
    ///
    /// The common refusal during a rollout, and the reason this whole family
    /// exists: it used to arrive as the same word as a reviewer that was
    /// simply down.
    pub failed_receipt_declined: &'static str,
    /// The reviewer is at capacity and judged nothing (`witness_saturated`).
    ///
    /// Apart from [`Self::failed_unreachable`] because it is not a fault:
    /// the reviewer answered, on purpose, that it is busy.
    pub failed_busy: &'static str,
    /// The label beside the time a busy witness asked to be tried again
    /// after, rendered by the shell in local time. Shown with
    /// [`Self::failed_busy`] when the daemon gave a time; omitted with it.
    pub busy_retry_at: &'static str,
    pub immutable: &'static str,
}

/// Persistent next steps, without inferring acceptance or funding from local setup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FirstContributionCopy {
    pub heading: &'static str,
    pub start: &'static str,
    pub review: &'static str,
    pub follow_up: &'static str,
    pub agent_setup: &'static str,
}

/// Fixed wallet words used by the core state machine and all native adapters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WalletCopy {
    pub heading: &'static str,
    pub disclosure: &'static str,
    pub commons: &'static str,
    pub account: &'static str,
    pub check: &'static str,
    pub start: &'static str,
    pub cancel: &'static str,
    pub available: &'static str,
    pub unavailable: &'static str,
    /// The address was rejected before anything was sent.
    pub address_refused: &'static str,
    /// The address was dialled and did not answer.
    pub unreachable: &'static str,
    pub opening: &'static str,
    pub waiting: &'static str,
    pub failed: &'static str,
    pub cancelled: &'static str,
    pub refused_glyph: &'static str,
    pub refused_tone: &'static str,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AdmissionCopy {
    pub heading: &'static str,
    pub disclosure: &'static str,
    pub prerequisite: &'static str,
    pub backend: &'static str,
    pub confirm: &'static str,
    /// The tick that must be ticked before [`Self::confirm`] can be pressed
    /// (#1146 `admission-preparation-overlay.tsx`). Approved 2026-10-06.
    pub confirm_line: &'static str,
    pub cancel: &'static str,
    pub permission: &'static str,
    pub working: &'static str,
    pub ready: &'static str,
    pub failed: &'static str,
    /// Said instead of [`Self::failed`] when the commons has published no
    /// receipt service and nothing on this machine supplied one.
    ///
    /// Every other admission failure names something the contributor holds --
    /// an agent, a backend, a capture permission -- so "then try again" is
    /// real advice. This one names nothing they hold. Borrowing the generic
    /// sentence sends them round a loop of settings that were never wrong,
    /// and no wording of "check your settings" can end that loop.
    ///
    /// It names the commons rather than this app, because that is where the
    /// value comes from, and it does not ask for a URL: a contributor has no
    /// way to know which one is right, and this app would not take one from
    /// them anyway.
    pub failed_receipt_endpoint: &'static str,
    /// A receipt endpoint is configured that this client will not call.
    pub failed_receipt_endpoint_invalid: &'static str,
    /// The permission that lets captured inference bodies be used has not
    /// been given, or this session was not confirmed.
    pub failed_permission: &'static str,
    /// No enrolled account or device key on this computer.
    pub failed_not_enrolled: &'static str,
    /// The chosen session cannot be read back.
    pub failed_session_unreadable: &'static str,
    /// The session came from an agent this build cannot read.
    pub failed_source_unsupported: &'static str,
    /// IronWire is not running, or cannot capture request bodies.
    pub failed_proxy_missing: &'static str,
    /// IronWire is running but its control token failed a trust check.
    pub failed_proxy_untrusted: &'static str,
    /// The host allowlist refuses one of the addresses this step must call.
    pub failed_hosts_untrusted: &'static str,
    /// The named backend is not one this can prepare against.
    pub failed_backend: &'static str,
    /// The commons or the proxy declined this attempt, and another may work.
    pub failed_try_again: &'static str,
    pub refused_glyph: &'static str,
    pub refused_tone: &'static str,
}

/// Every fixed word on the witness surface, in one value.
///
/// ONE CALL, NOT ONE PER STRING, for the reason [`crate::routing_copy`]
/// gives: a shell handed the words one at a time takes some of them and
/// writes the rest, and a hand-written word here is a privacy claim that
/// stops matching what the other shells print.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WitnessCopy {
    pub heading: &'static str,
    pub intro: &'static str,
    pub certificate_means: &'static str,
    pub measurements_note: &'static str,
    pub url_title: &'static str,
    pub signing_address_title: &'static str,
    pub measurements_title: &'static str,
    pub configure: &'static str,
    pub clear: &'static str,
    pub clear_note: &'static str,
    pub applies_at_once: &'static str,
    pub token_heading: &'static str,
    pub token_disclosure: &'static str,
    pub token_capture_note: &'static str,
    pub token_scope_note: &'static str,
    pub token_enable: &'static str,
    pub token_disable: &'static str,
    pub token_enable_accessibility_name: &'static str,
    pub token_disable_accessibility_name: &'static str,
    /// The token card's Enable button's tooltip. Approved by the owner 2026-11-04 (Settings copy pass 2, P270).
    pub token_enable_tooltip: &'static str,
    pub token_confirm: &'static str,
    pub token_cancel: &'static str,
    pub token_enabled: &'static str,
    pub token_disabled: &'static str,
    pub token_save_failed: &'static str,
    pub inference_heading: &'static str,
    pub inference_disclosure: &'static str,
    pub inference_capture_note: &'static str,
    pub inference_scope_note: &'static str,
    pub inference_enable: &'static str,
    pub inference_disable: &'static str,
    pub inference_enable_accessibility_name: &'static str,
    pub inference_disable_accessibility_name: &'static str,
    /// The model-call card's Enable button's tooltip. Approved by the owner 2026-11-04 (Settings copy pass 2, P262).
    pub inference_enable_tooltip: &'static str,
    /// The model-call card's Disable button's tooltip. Approved by the owner 2026-11-04 (Settings copy pass 2, P264).
    pub inference_disable_tooltip: &'static str,
    /// The model-call row's tooltip. Approved by the owner 2026-11-04 (Settings copy pass 2, P265).
    pub inference_scope_tooltip: &'static str,
    pub inference_confirm: &'static str,
    pub inference_cancel: &'static str,
    pub inference_enabled: &'static str,
    pub inference_disabled: &'static str,
    pub inference_save_failed: &'static str,
    pub url_placeholder: &'static str,
    pub signing_address_placeholder: &'static str,
    pub measurements_placeholder: &'static str,
    /// `{label}`: the refusing state's fixed operator label.
    pub operator_label: &'static str,
    pub privacy_confirm_title: &'static str,
    pub privacy_confirm_description: &'static str,
    pub local_capture: &'static str,
    pub local_storage: &'static str,
    pub review: WitnessReviewCopy,
    pub onboarding: FirstContributionCopy,
    pub wallet: WalletCopy,
    pub admission: AdmissionCopy,
}

/// The one sentence for a wallet-signup refusal, chosen from the `reason` the
/// daemon reported.
///
/// One mapper for all three shells, for the reason this module exists: a shell
/// that picks the sentence itself picks a different one. `reason` is the wire
/// value of `daemon::account_onboarding::SignupRefusal`; anything else --
/// absent, or a class a newer daemon added -- falls back to the general
/// sentence rather than inventing a claim about why.
#[must_use]
pub fn wallet_refusal_line(reason: Option<&str>) -> &'static str {
    let wallet = witness_copy().wallet;
    match reason {
        Some("address_refused") => wallet.address_refused,
        Some("unreachable") => wallet.unreachable,
        _ => wallet.unavailable,
    }
}

/// A start failure is distinct from capability discovery. Native flow views
/// carry this sentence to all three shells without rendering wire labels.
pub fn wallet_start_refusal_line(reason: Option<&str>) -> &'static str {
    match reason {
        Some(crate::daemon::account_onboarding::CEREMONY_MISMATCH) => {
            "This commons and the app disagree about the signup details. No device proof was signed. Contact the commons operator."
        }
        _ => witness_copy().wallet.failed,
    }
}

/// The sentence for one refusal.
///
/// Grouped by **what the person must do differently**, which is the only
/// distinction a sentence earns. Nineteen labels reach here and several are the
/// same situation from the person's side -- a session that is missing, one that
/// will not parse and one whose id is unknown are all "this session cannot be
/// read", and there is nothing a person could do with the difference. Causes
/// with different remedies are kept apart even when they look alike in the
/// code: a proxy that is not running is a thing to start, while a proxy whose
/// control file failed its trust check is a thing to stop and ask about.
///
/// An unrecognised label is the generic sentence, which is honest -- this build
/// does not know what went wrong, so "try again" is all it can say. Every label
/// the daemon actually raises is classified, and
/// `daemon::admission_setup::every_admission_label_is_classified` fails if one
/// is not.
///
/// Shared rather than private to the daemon: the GTK shell reaches a refusal as
/// a bare label string and has no `view` to read, so it maps the same label
/// through the same function. Two mappings would drift.
#[must_use]
pub fn admission_refusal_line(label: Option<&str>) -> &'static str {
    let copy = witness_copy().admission;
    match label {
        Some("admission_receipt_endpoint_required") => copy.failed_receipt_endpoint,
        Some("admission_receipt_endpoint_invalid") => copy.failed_receipt_endpoint_invalid,
        Some("admission_setup_consent_required") => copy.failed_permission,
        Some("admission_setup_unenrolled") | Some("admission_setup_device_missing") => {
            copy.failed_not_enrolled
        }
        Some("admission_setup_session_missing")
        | Some("admission_setup_session_invalid")
        | Some("admission_setup_session_unknown") => copy.failed_session_unreadable,
        Some("admission_setup_source_unsupported") => copy.failed_source_unsupported,
        Some("admission_setup_proxy_missing") | Some("admission_setup_proxy_unsupported") => {
            copy.failed_proxy_missing
        }
        Some("admission_setup_proxy_untrusted") => copy.failed_proxy_untrusted,
        Some("admission_setup_endpoint_untrusted") => copy.failed_hosts_untrusted,
        Some("admission_setup_invalid") => copy.failed_backend,
        Some("admission_setup_claim_expired")
        | Some("admission_setup_state_changed")
        | Some("admission_setup_registration_refused")
        | Some("admission_setup_binding_invalid") => copy.failed_try_again,
        _ => copy.failed,
    }
}

/// The sentence for one witness-review refusal.
///
/// The mirror of [`admission_refusal_line`], and it exists for the same
/// reason: fourteen labels reach here and several are the same situation from
/// the person's side. A quote that did not verify, a quote bound to somebody
/// else's nonce and a certificate signed by the wrong key are all "this
/// reviewer could not prove it is the one you recorded", and there is nothing
/// a person could do with the difference. Causes with different remedies stay
/// apart even where the code makes them look alike -- a reviewer that did not
/// answer is a thing to retry, while one that answered with the session still
/// unredacted is a thing to stop and ask about.
///
/// An unrecognised label is [`WitnessReviewCopy::failed`], which is honest:
/// this build does not know what went wrong.
///
/// Shared rather than private to the daemon, exactly as
/// [`admission_refusal_line`] is: the GTK shell reaches a refusal as a bare
/// label and has no `view` to read, so it maps the same label through the
/// same function. Two mappings would drift.
#[must_use]
pub fn witness_refusal_line(label: Option<&str>) -> &'static str {
    let copy = witness_copy().review;
    match label {
        Some("witness_host_not_allowed") => copy.failed_host_not_allowed,
        Some(crate::witness::WITNESS_EXPECTED_MEASUREMENT_CONTROL) => {
            copy.failed_measurement_unpinned
        }
        Some("witness_attestation_unavailable")
        | Some("witness_collateral_unavailable")
        | Some("witness_response_malformed")
        | Some("witness_timeout")
        | Some("witness_unreachable")
        | Some("witness_classifier_unavailable")
        | Some("witness_redaction_failed") => copy.failed_unreachable,
        Some("witness_quote_unverified")
        | Some("witness_quote_replayed")
        | Some("witness_signer_unexpected")
        | Some("witness_certificate_mismatched")
        | Some("witness_certificate_unverified") => copy.failed_unproven,
        Some("witness_body_not_stripped") => copy.failed_bodies_returned,
        Some("witness_payload_too_large") => copy.failed_too_large,
        Some("witness_claim_unavailable") => copy.failed_not_connected,
        Some("admission_evidence_refused") => copy.failed_receipt_declined,
        Some(trace_commons_protocol::witness_pacing::WITNESS_SATURATED_ERROR) => copy.failed_busy,
        Some(trace_commons_protocol::witness_refusal::WITNESS_TRACE_TOO_LARGE_FOR_REVIEW) => {
            copy.failed_too_long
        }
        Some(trace_commons_protocol::witness_refusal::WITNESS_TEXT_UNCLASSIFIABLE) => {
            copy.failed_unclassifiable
        }
        _ => copy.failed,
    }
}

/// [`WitnessReviewCopy::too_long_to_scan`] with the witness's counts filled
/// in: `windows_needed`, then `windows_allowed`.
#[must_use]
pub fn witness_too_long_line(windows_needed: u64, windows_allowed: u64) -> String {
    witness_copy()
        .review
        .too_long_to_scan
        .replace("{needed}", &windows_needed.to_string())
        .replace("{allowed}", &windows_allowed.to_string())
}

/// The witness surface's fixed words.
#[must_use]
pub fn witness_copy() -> WitnessCopy {
    WitnessCopy {
        heading: WITNESS_HEADING,
        intro: WITNESS_INTRO,
        certificate_means: WITNESS_CERTIFICATE_MEANS,
        measurements_note: WITNESS_MEASUREMENTS_NOTE,
        url_title: WITNESS_URL_TITLE,
        signing_address_title: WITNESS_SIGNING_ADDRESS_TITLE,
        measurements_title: WITNESS_MEASUREMENTS_TITLE,
        configure: WITNESS_CONFIGURE,
        clear: WITNESS_CLEAR,
        clear_note: WITNESS_CLEAR_NOTE,
        applies_at_once: WITNESS_APPLIES_AT_ONCE,
        token_heading: WITNESS_TOKEN_HEADING,
        token_disclosure: WITNESS_TOKEN_DISCLOSURE,
        token_capture_note: WITNESS_TOKEN_CAPTURE_NOTE,
        token_scope_note: WITNESS_TOKEN_SCOPE_NOTE,
        token_enable: WITNESS_TOKEN_ENABLE,
        token_disable: WITNESS_TOKEN_DISABLE,
        token_enable_accessibility_name: WITNESS_TOKEN_ENABLE_ACCESSIBILITY_NAME,
        token_disable_accessibility_name: WITNESS_TOKEN_DISABLE_ACCESSIBILITY_NAME,
        token_enable_tooltip: WITNESS_TOKEN_ENABLE_TOOLTIP,
        token_confirm: WITNESS_TOKEN_CONFIRM,
        token_cancel: WITNESS_TOKEN_CANCEL,
        token_enabled: WITNESS_TOKEN_ENABLED,
        token_disabled: WITNESS_TOKEN_DISABLED,
        token_save_failed: WITNESS_TOKEN_SAVE_FAILED,
        inference_heading: WITNESS_INFERENCE_HEADING,
        inference_disclosure: WITNESS_INFERENCE_DISCLOSURE,
        inference_capture_note: WITNESS_INFERENCE_CAPTURE_NOTE,
        inference_scope_note: WITNESS_INFERENCE_SCOPE_NOTE,
        inference_enable: WITNESS_INFERENCE_ENABLE,
        inference_disable: WITNESS_INFERENCE_DISABLE,
        inference_enable_accessibility_name: WITNESS_INFERENCE_ENABLE_ACCESSIBILITY_NAME,
        inference_disable_accessibility_name: WITNESS_INFERENCE_DISABLE_ACCESSIBILITY_NAME,
        inference_enable_tooltip: WITNESS_INFERENCE_ENABLE_TOOLTIP,
        inference_disable_tooltip: WITNESS_INFERENCE_DISABLE_TOOLTIP,
        inference_scope_tooltip: WITNESS_INFERENCE_SCOPE_TOOLTIP,
        inference_confirm: WITNESS_INFERENCE_CONFIRM,
        inference_cancel: WITNESS_INFERENCE_CANCEL,
        inference_enabled: WITNESS_INFERENCE_ENABLED,
        inference_disabled: WITNESS_INFERENCE_DISABLED,
        inference_save_failed: WITNESS_INFERENCE_SAVE_FAILED,
        url_placeholder: WITNESS_URL_PLACEHOLDER,
        signing_address_placeholder: WITNESS_SIGNING_ADDRESS_PLACEHOLDER,
        measurements_placeholder: WITNESS_MEASUREMENTS_PLACEHOLDER,
        operator_label: WITNESS_OPERATOR_LABEL,
        privacy_confirm_title: WITNESS_PRIVACY_CONFIRM_TITLE,
        privacy_confirm_description: WITNESS_PRIVACY_CONFIRM_DESCRIPTION,
        local_capture: WITNESS_LOCAL_CAPTURE,
        local_storage: WITNESS_LOCAL_STORAGE,
        review: WitnessReviewCopy {
            heading: "Review with your configured witness",
            disclosure: "This sends this trace, including its unredacted conversation and any correction you include, to your configured remote witness before you approve a contribution. It may contain prompts, tool results, personal data, or secrets. Captured inference bodies are included only with the separate saved permission. You can inspect the returned redacted contribution before deciding whether to send it. Cancelling afterwards cannot recall a trace already sent to the witness.",
            action: "Prepare witness review",
            confirm: "Send",
            cancel: "Not now",
            working: concat!(
                "Preparing your witness review. The trace may already have left ",
                crate::this_computer!(),
                "."
            ),
            failed: "The witness review could not be confirmed. The trace may already have reached the witness. No contribution has been approved here. Try again only if you want to send another review request.",
            failed_host_not_allowed: concat!(
                "The review could not go ahead, because the reviewer's address is not on the allowed list for ",
                crate::this_computer!(),
                ". Nothing left ",
                crate::this_computer!(),
                ". Whoever set ",
                crate::this_computer!(),
                " up needs to allow it."
            ),
            failed_measurement_unpinned: concat!(
                "The review could not go ahead, because ",
                crate::this_computer!(),
                " has nothing recorded to check the reviewer against, or what it reported did not match. Nothing was sent. Record the value your commons publishes for its reviewer, then try again."
            ),
            failed_unreachable: "The privacy scan didn't answer. Try again later.",
            failed_unproven: "The review was refused, because the reviewer could not show it is the one you recorded. Nothing was sent onward and nothing has been approved. This is deliberate -- a reviewer that cannot prove itself does not get used. Ask whoever runs your commons before trying again.",
            failed_bodies_returned: "The review was refused, because what came back still held the model text it was given, which a finished review never does. That trace has not been approved and will not be sent. Ask whoever runs your commons about it before reviewing anything else.",
            failed_too_large: concat!(
                "This trace is larger than the review will carry, so nothing was offered and nothing left ",
                crate::this_computer!(),
                ". It cannot be contributed this way."
            ),
            failed_not_connected: concat!(
                "The review could not go ahead, because ",
                crate::this_computer!(),
                " is not connected to a commons yet. Finish joining, then come back to this trace."
            ),
            too_long_to_scan: "Too long to scan (needs {needed}, limit {allowed}).",
            failed_too_long: "Too long to scan.",
            failed_unclassifiable: "Privacy scan failed on this trace.",
            failed_receipt_declined: "The review was refused, because the reviewer would not accept the signature covering this trace's model call -- which one answered, which model, or how small the request was. Nothing has been approved. This is a setting where your commons runs, not here, so ask its operator. You can still contribute existing history without it.",
            failed_busy: "The privacy scan is busy.",
            busy_retry_at: "Try again after",
            immutable: "Witness review uses fixed contribution content. Outcome and correction edits are unavailable here.",
        },
        wallet: WalletCopy {
            heading: "Join with a NEAR account",
            // Approved 2026-11-03 (owner, relayed on #1868): the payouts
            // sentence appended. It was "Check whether your commons accepts
            // new accounts. Connecting proves control of your account and
            // this device; it does not fund inference or enable capture."
            // Shown by GTK, Windows and Tauri; macOS builds this step's view
            // only in tests.
            disclosure: concat!(
                "Check whether your commons accepts new accounts. Connecting proves control of your account and ",
                crate::this_computer!(),
                "; it does not fund inference or enable capture. Payouts need a NEAR AI login, which joining with a NEAR account doesn't set up."
            ),
            commons: "Commons HTTPS address",
            account: "Your NEAR account",
            check: "Check availability",
            start: "Continue in wallet",
            cancel: "Cancel connection",
            available: "This commons supports wallet signup.",
            unavailable: "This commons answered, and does not offer wallet signup. You can still use an invite.",
            address_refused: "That address was refused before anything was sent. A commons address must start with https, carry no user name, password or query, and be permitted by any host list this installation was set up with.",
            unreachable: "That address did not answer. Check the address and your network connection, then try again.",
            opening: "Opening a wallet connection…",
            waiting: "Finish signing in your wallet. Keep this window open.",
            failed: "The wallet connection could not be confirmed. Cancel and try again.",
            cancelled: "Connection cancelled.",
            refused_glyph: "⊘",
            refused_tone: "refused",
        },
        admission: AdmissionCopy {
            heading: "Prepare next NEAR inference",
            disclosure: "For new inference evidence, this adds an account-bound challenge to the next request in this trace. Use your own funded NEAR AI backend, then continue the agent task and return here to review. You can separately choose witness review of eligible existing history, subject to server limits.",
            prerequisite: "This agent must already use the selected provider with request capture enabled. Inference-body evidence also needs your separate permission in Settings.",
            backend: "NEAR AI backend name",
            confirm: "Prepare trace",
            confirm_line: "I understand and want to prepare this trace.",
            cancel: "Cancel",
            permission: "Review inference-body permission",
            working: "Preparing this trace…",
            ready: "Ready. Continue this trace in your agent, then review the updated trace.",
            failed: "This trace could not be prepared. Check your supported agent, backend, and capture settings, then try again.",
            failed_receipt_endpoint: "This trace could not be prepared, and nothing in your settings will fix it. Your commons has not published a receipt service, so there is nowhere to collect the provider's signature for this inference. Ask the operator of your commons to publish one. You can still contribute existing history without it.",
            failed_receipt_endpoint_invalid: concat!(
                "This trace could not be prepared. The receipt service configured for ",
                crate::this_computer!(),
                " is not an address this app will call, so the provider's signature cannot be collected. Whoever set it up needs to correct it. You can still contribute existing history without it."
            ),
            failed_permission: "This trace could not be prepared, because sending captured inference bodies has not been permitted. Open Settings and give that permission, then confirm this trace again. Nothing is sent until you do.",
            failed_not_enrolled: concat!(
                "This trace could not be prepared, because ",
                crate::this_computer!(),
                " is not connected to a commons yet. Finish joining, then come back to this trace."
            ),
            failed_session_unreadable: "This trace could not be prepared, because its file could not be read back. It may have been moved, deleted, or still be in use by the agent. Pick another trace, or close the agent and try again.",
            failed_source_unsupported: "This trace could not be prepared, because it was produced by an agent this app cannot read yet. Use a supported agent for the task you want to contribute. Traces from other agents are left alone.",
            failed_proxy_missing: "This trace could not be prepared, because the local proxy that records model calls is not running or is not capturing them. Start it and turn on body capture, then confirm this trace again.",
            failed_proxy_untrusted: "This trace could not be prepared, because the local proxy's control file did not pass its safety check. Nothing was sent. Restart the proxy so it writes a fresh one, and if it keeps happening, ask for help before retrying.",
            failed_hosts_untrusted: concat!(
                "This trace could not be prepared, because one of the addresses it must call is not on the allowed-hosts list for ",
                crate::this_computer!(),
                ". Whoever set ",
                crate::this_computer!(),
                " up needs to allow it. Nothing left ",
                crate::this_computer!(),
                "."
            ),
            failed_backend: "This trace could not be prepared, because the backend name given for it cannot be used. Choose a backend from the list and confirm again.",
            failed_try_again: "This trace could not be prepared this time. Your commons or the local proxy declined the attempt, which is usually temporary. Confirm the trace again in a moment.",
            refused_glyph: "⊘",
            refused_tone: "refused",
        },
        onboarding: FirstContributionCopy {
            heading: "Your first contribution",
            // Plain-language rewrite (owner, 2026-10-08).
            start: "Share a trace you already have, or finish a new task in a supported agent. Choose its folder in Settings, then come back here to review it.",
            review: "Open a waiting trace and choose Look inside. If you've set up a witness, you're asked before the trace is sent to it for review. Check what comes back before you send it.",
            follow_up: "Follow it in History. Sending, acceptance and credit happen separately. Points are not a spendable NEAR AI balance.",
            agent_setup: "To make new NEAR AI usage to contribute, set up your agent with your own paid provider account and model. Capturing requests and sending captured data each need their own setup. This app doesn't create a provider account for you.",
        },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const EVERY_STATE: [WitnessTrustState; 7] = [
        WitnessTrustState::Absent,
        WitnessTrustState::Pinned,
        WitnessTrustState::RefusingUnpinned,
        WitnessTrustState::RefusingPinMalformed,
        WitnessTrustState::RefusingInferenceReceiptsMissing,
        WitnessTrustState::NotEnrolled,
        WitnessTrustState::SettingsUnreadable,
    ];

    #[test]
    fn every_state_has_its_own_sentence() {
        let mut seen: Vec<&str> = Vec::new();
        for state in EVERY_STATE {
            let line = witness_state_line(state);
            assert!(!line.is_empty());
            assert!(
                !seen.contains(&line),
                "{state:?} reuses another state's sentence"
            );
            seen.push(line);
        }
    }

    #[test]
    fn absent_and_unpinned_do_not_read_alike() {
        let absent = witness_state_line(WitnessTrustState::Absent);
        let unpinned = witness_state_line(WitnessTrustState::RefusingUnpinned);
        assert_ne!(absent, unpinned);
        // The one fact a contributor needs from the refusal is that nothing
        // is going out; the one fact they need from the absent state is that
        // redaction still happens here.
        assert!(
            unpinned.starts_with("Nothing is being sent."),
            "the unpinned sentence must lead with the outage: {unpinned}"
        );
        assert!(
            !absent.contains("Nothing is being sent"),
            "no witness is not an outage: {absent}"
        );
    }

    #[test]
    fn a_refusal_is_painted_as_a_refusal_and_never_as_attention() {
        for state in EVERY_STATE {
            let tone = witness_state_tone(state);
            if state.is_refusing() {
                assert_eq!(
                    tone,
                    WitnessTone::Refused,
                    "{state:?} sends nothing at all; Attention would read as degraded but \
                     working, and Neutral would read as off"
                );
            } else {
                assert_ne!(tone, WitnessTone::Refused, "{state:?} is not a refusal");
            }
        }
        assert_eq!(
            witness_state_tone(WitnessTrustState::Absent),
            WitnessTone::Neutral
        );
        assert_eq!(
            witness_state_tone(WitnessTrustState::Pinned),
            WitnessTone::Clear
        );
    }

    #[test]
    fn the_tone_numbering_shares_nothing_with_the_routing_one() {
        assert_eq!(WitnessTone::Neutral.abi_code(), 10);
        assert_eq!(WitnessTone::Held.abi_code(), 11);
        assert_eq!(WitnessTone::Clear.abi_code(), 12);
        assert_eq!(WitnessTone::Attention.abi_code(), 13);
        assert_eq!(WitnessTone::Refused.abi_code(), 14);

        // The routing tone's own numbers, restated rather than imported,
        // because the point is that the two sets must not meet. A shell
        // that cross-wires the two mappers must be wrong for every value
        // and not just for the refusal, which is the value a routing mapper
        // would quietly turn into "nothing to say".
        let routing = [0, 1, 2, 3];
        for tone in [
            WitnessTone::Neutral,
            WitnessTone::Held,
            WitnessTone::Clear,
            WitnessTone::Attention,
            WitnessTone::Refused,
        ] {
            assert!(
                !routing.contains(&tone.abi_code()),
                "{tone:?} collides with a routing tone value"
            );
        }
    }

    #[test]
    fn no_sentence_says_a_session_is_clean_or_attested() {
        let mut lines: Vec<String> = EVERY_STATE
            .iter()
            .map(|s| witness_state_line(*s).to_string())
            .collect();
        lines.push(WITNESS_INTRO.to_string());
        lines.push(WITNESS_CERTIFICATE_MEANS.to_string());
        lines.push(WITNESS_CLEAR_NOTE.to_string());
        lines.push(witness_n_of_m_line(InferenceReceiptCount { n: 3, m: 7 }));
        for count in [0usize, 1, 2] {
            lines.push(witness_pinned_count_line(count));
        }
        for result in [
            WitnessLastResult::NotObserved,
            WitnessLastResult::LocalRedaction,
            WitnessLastResult::Certified {
                n_of_m: Some(InferenceReceiptCount { n: 3, m: 7 }),
            },
            WitnessLastResult::Refused {
                label: "witness_quote_unverified".into(),
                certificate_obtained: false,
            },
        ] {
            lines.push(witness_last_result_line(&result));
        }

        for line in lines {
            let lowered = line.to_lowercase();
            assert!(
                !lowered.contains("attested") && !lowered.contains("attests"),
                "a surface must report n of m, never the word attested: {line}"
            );
            // "not a statement that a session is clean" is the one place the
            // word may appear, and only in that denial.
            if lowered.contains("clean") {
                assert!(
                    lowered.contains("not a statement that a trace is clean"),
                    "a certificate never says a trace is clean: {line}"
                );
            }
        }
    }

    #[test]
    fn the_pinned_count_is_a_sentence_and_never_a_bare_numeral() {
        assert_eq!(witness_pinned_count_line(0), "No measurement is pinned.");
        assert_eq!(witness_pinned_count_line(1), "One measurement is pinned.");
        assert_eq!(witness_pinned_count_line(2), "2 measurements are pinned.");
        assert_eq!(witness_pinned_count_line(11), "11 measurements are pinned.");
        for count in [0usize, 1, 2, 11] {
            let line = witness_pinned_count_line(count);
            assert!(line.ends_with('.'), "{line} is not a sentence");
            assert!(
                line.split_whitespace().count() > 1,
                "{line} is a bare numeral, which is a shell writing wording by omission"
            );
        }
        // The zero case must not repeat the outage: the state line already
        // leads with it, and a card saying it twice reads as two faults.
        assert!(
            !witness_pinned_count_line(0).contains("Nothing is being sent"),
            "the state line already says this"
        );
    }

    #[test]
    fn the_receipt_count_is_always_a_pair() {
        assert_eq!(
            witness_n_of_m_line(InferenceReceiptCount { n: 3, m: 7 }),
            "3 of 7 model calls carried a receipt."
        );
        assert_eq!(
            witness_n_of_m_line(InferenceReceiptCount { n: 0, m: 1 }),
            "0 of 1 model call carried a receipt."
        );
        assert_eq!(
            witness_n_of_m_line(InferenceReceiptCount { n: 0, m: 0 }),
            "0 of 0 model calls carried a receipt."
        );
    }

    #[test]
    fn a_certified_send_carries_the_count_into_its_sentence() {
        let with = witness_last_result_line(&WitnessLastResult::Certified {
            n_of_m: Some(InferenceReceiptCount { n: 3, m: 7 }),
        });
        let without = witness_last_result_line(&WitnessLastResult::Certified { n_of_m: None });
        assert!(with.contains("3 of 7 model calls carried a receipt."));
        assert!(!without.contains("receipt"));
        assert!(with.starts_with(&without));
    }

    #[test]
    fn local_redaction_and_no_send_yet_are_different_sentences_and_tones() {
        let local = witness_last_result_line(&WitnessLastResult::LocalRedaction);
        let never = witness_last_result_line(&WitnessLastResult::NotObserved);
        assert_ne!(local, never);
        assert_ne!(
            witness_last_result_tone(&WitnessLastResult::LocalRedaction),
            witness_last_result_tone(&WitnessLastResult::NotObserved)
        );
        assert_ne!(
            witness_last_result_tone(&WitnessLastResult::LocalRedaction),
            WitnessTone::Clear,
            "local redaction claims nothing beyond itself and must not wear the same tone \
             as a certified send"
        );
    }

    #[test]
    fn a_refused_send_reads_as_nothing_sent_in_both_shapes() {
        for obtained in [true, false] {
            let line = witness_last_result_line(&WitnessLastResult::Refused {
                label: "witness_certificate_mismatched".into(),
                certificate_obtained: obtained,
            });
            assert!(
                line.contains("nothing was sent"),
                "a refusal must say nothing was sent: {line}"
            );
            assert!(
                !line.contains("witness_certificate_mismatched"),
                "an operator label is not wording: {line}"
            );
            assert_eq!(
                witness_last_result_tone(&WitnessLastResult::Refused {
                    label: "witness_certificate_mismatched".into(),
                    certificate_obtained: obtained,
                }),
                WitnessTone::Refused
            );
        }
        let obtained = witness_last_result_line(&WitnessLastResult::Refused {
            label: "witness_certificate_mismatched".into(),
            certificate_obtained: true,
        });
        let never = witness_last_result_line(&WitnessLastResult::Refused {
            label: "witness_attestation_unavailable".into(),
            certificate_obtained: false,
        });
        assert_ne!(
            obtained, never,
            "a witness that answered with a certificate that does not hold is a different \
             fact from one that never answered"
        );
    }

    /// `AdmissionCopy` is nested, and the pin above counts only the top level,
    /// so until now a sentence could be added here that no test had seen. That
    /// mattered little while the struct held one failure sentence; it is about
    /// to hold eleven, and more are coming, so it gets its own count.
    ///
    /// Two sentences that are identical would also mean two causes a person
    /// must act on differently were given the same words, which is the defect
    /// this struct exists to remove -- so they are required to be distinct.
    #[test]
    fn every_admission_sentence_is_counted_and_distinct() {
        let json = serde_json::to_value(witness_copy().admission).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(
            object.len(),
            24,
            "a field added to AdmissionCopy must be counted here, or a shell is handed \
             a sentence no test has read"
        );

        let mut failures: Vec<&str> = object
            .iter()
            .filter(|(key, _)| key.starts_with("failed"))
            .map(|(_, value)| value.as_str().expect("a sentence"))
            .collect();
        assert_eq!(
            failures.len(),
            12,
            "every refusal sentence is a failed_* field"
        );
        for sentence in &failures {
            assert!(
                !sentence.is_empty(),
                "a shell renders a blank and writes its own"
            );
        }
        failures.sort_unstable();
        let before = failures.len();
        failures.dedup();
        assert_eq!(
            failures.len(),
            before,
            "two refusals share wording, so they are one sentence wearing two names"
        );
    }

    /// The busy sentence sits above "Try again after <time>" where the daemon
    /// gave a time, and stands alone where a shell has none (GTK). So it
    /// names no retry interval of its own -- "in a minute or two" contradicted
    /// the time beneath it -- and ends on a statement that reads whole either
    /// way.
    #[test]
    fn the_busy_sentence_reads_alone_and_above_a_retry_time() {
        let review = witness_copy().review;
        assert!(
            review.failed_busy == "The privacy scan is busy.",
            "{}",
            review.failed_busy
        );
        assert!(!review.failed_busy.contains("minute"));
        assert!(!review.failed_busy.contains(review.busy_retry_at));
        assert_eq!(review.busy_retry_at, "Try again after");
    }

    /// Every refusal this client can raise has a sentence, and no two share
    /// one.
    ///
    /// The counted half is #804's rule applied here: a `failed_*` field added
    /// without being counted is a sentence no test has read. The distinct
    /// half is the one that matters more -- two identical sentences would
    /// mean two causes a person must act on differently were given the same
    /// words, which is the collapse this family exists to undo.
    ///
    /// The label list is `WitnessTrustError::ALL_REFUSAL_LABELS` rather than
    /// literals, so a refusal added to the enum without a sentence here fails
    /// rather than quietly taking the generic one.
    /// The too-large sentence, filled in: the approved wording exactly,
    /// needed first, and nothing of the template left.
    #[test]
    fn the_too_long_sentence_reads_needed_then_limit() {
        assert_eq!(
            witness_too_long_line(1800, 720),
            "Too long to scan (needs 1800, limit 720)."
        );
        assert!(!witness_too_long_line(0, 0).contains('{'));
    }

    #[test]
    fn every_witness_refusal_has_its_own_sentence() {
        let json = serde_json::to_value(witness_copy().review).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(
            object.len(),
            21,
            "a field added to WitnessReviewCopy must be counted here"
        );

        let mut sentences: Vec<&str> = object
            .iter()
            .filter(|(key, _)| key.starts_with("failed_"))
            .map(|(_, value)| value.as_str().expect("a sentence"))
            .collect();
        assert_eq!(
            sentences.len(),
            11,
            "every refusal sentence is a failed_* field"
        );
        for sentence in &sentences {
            assert!(!sentence.is_empty());
            // A run of spaces inside a sentence is invisible to a test that
            // checks only for empties and template markers, and one shipped
            // in this repo -- "carries      signed proof" -- unnoticed.
            //
            // It was authored that way, not produced by the formatter:
            // rustfmt does not rewrite literal contents, and `git log -S`
            // finds the spaces in the commit that added the constant. So this
            // guards a typo nobody would see in review, which is reason
            // enough; it is not a defence against tooling.
            assert!(
                !sentence.contains("  "),
                "a run of spaces inside a sentence: {sentence}"
            );
        }
        sentences.sort_unstable();
        let before = sentences.len();
        sentences.dedup();
        assert_eq!(
            sentences.len(),
            before,
            "two refusals share wording, so they are one sentence wearing two names"
        );

        let generic = witness_copy().review.failed;
        let mut selected: Vec<&str> = Vec::new();
        for label in crate::witness::WitnessTrustError::ALL_REFUSAL_LABELS {
            let line = witness_refusal_line(Some(label));
            // A template is never a sentence a person sees.
            assert!(!line.contains('{'), "{label} renders a template: {line}");
            assert_ne!(
                line, generic,
                "{label} falls through to the sentence for a refusal nobody classified"
            );
            assert!(
                !line.contains(label),
                "{label} is rendered to a contributor as its own internal name"
            );
            selected.push(line);
        }

        // The partition, not the mapping. Grouping several causes onto one
        // sentence is deliberate -- five ways of failing to prove itself are
        // one thing to do about it -- so this cannot require fourteen
        // distinct sentences. What it can require is that the eight written
        // sentences are the eight reached: a label quietly folded into a
        // neighbour's wording drops this to seven, and a sentence no label
        // selects is one nobody will ever read.
        //
        // Deliberately not a table of label to field. That would be this
        // function written twice, and the copy would agree with itself by
        // construction.
        selected.sort_unstable();
        selected.dedup();
        sentences.sort_unstable();
        assert_eq!(
            selected, sentences,
            "the refusal sentences written and the refusal sentences reached are not the \
             same set, so a cause was folded into a neighbour or a sentence is unreachable"
        );
        assert_eq!(witness_refusal_line(None), generic);
        assert_eq!(
            witness_refusal_line(Some("nothing-classifies-this")),
            generic
        );
    }

    /// Every string leaf of `value`, with its dotted path.
    fn template_leaves(value: &serde_json::Value, path: &str, out: &mut Vec<(String, String)>) {
        match value {
            serde_json::Value::String(text) => out.push((path.to_string(), text.clone())),
            serde_json::Value::Array(items) => {
                for (i, item) in items.iter().enumerate() {
                    template_leaves(item, &format!("{path}[{i}]"), out);
                }
            }
            serde_json::Value::Object(fields) => {
                for (key, item) in fields {
                    let next = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    template_leaves(item, &next, out);
                }
            }
            _ => {}
        }
    }

    /// The `{name}` holes in `text`, in order.
    fn holes_in(text: &str) -> Vec<String> {
        let mut holes = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let close = rest[open..].find('}').expect("a hole closes") + open;
            holes.push(rest[open + 1..close].to_string());
            rest = &rest[close + 1..];
        }
        holes
    }

    /// Only the declared templates carry holes, and each carries exactly
    /// its declared ones: a hole anywhere else would reach a shell's
    /// finished-sentence list as a literal `{name}`.
    pub(crate) fn assert_only_declared_templates(
        value: &serde_json::Value,
        declared: &[(&str, &[&str])],
    ) {
        let mut leaves = Vec::new();
        template_leaves(value, "", &mut leaves);
        assert!(!leaves.is_empty(), "the table is not being read");
        for (path, text) in &leaves {
            let holes = holes_in(text);
            match declared.iter().find(|(field, _)| field == path) {
                Some((_, expected)) => {
                    let mut got = holes.clone();
                    got.sort();
                    let mut want: Vec<String> = expected.iter().map(|h| h.to_string()).collect();
                    want.sort();
                    assert_eq!(got, want, "{path} carries the wrong holes: {text:?}");
                }
                None => assert!(
                    holes.is_empty() && !text.contains('}'),
                    "{path} is not a declared template but has a hole: {text:?}"
                ),
            }
        }
        for (field, _) in declared {
            assert!(
                leaves.iter().any(|(path, _)| path == field),
                "the declared template {field} is not in the table"
            );
        }
    }

    #[test]
    fn only_the_declared_templates_carry_holes() {
        let value = serde_json::to_value(witness_copy()).unwrap();
        assert_only_declared_templates(&value, WITNESS_COPY_TEMPLATES);
    }

    #[test]
    fn the_copy_call_carries_every_fixed_word() {
        let copy = witness_copy();
        let json = serde_json::to_value(&copy).unwrap();
        let object = json.as_object().unwrap();
        assert_eq!(
            object.len(),
            53,
            "a field added to WitnessCopy must be counted here, or a shell can be handed \
             a word this test has never seen"
        );
        for (key, value) in object {
            if key == "token_scope_note" || key == "privacy_confirm_description" {
                // Owner dropped the token scope note and the confirmation's description 2026-11-04 (Settings copy pass 2, P263, P285).
                assert_eq!(value.as_str(), Some(""), "{key} was cut by the owner");
                continue;
            }
            assert!(
                value.as_str().is_some_and(|text| !text.is_empty())
                    || value.as_object().is_some_and(|fields| fields
                        .values()
                        .all(|text| text.as_str().is_some_and(|text| !text.is_empty()))),
                "{key} is empty, so a shell renders a blank and writes its own"
            );
        }
    }
}
