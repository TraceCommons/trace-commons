import Foundation

/// One entry `approve` did not act on, and why.
///
/// Mirrors the daemon's `skipped` array entries
/// (`crates/trace-commons-contributor/src/daemon/ipc.rs`, the `approve`
/// handler): `entry_id` plus the wire `reason_label`, never a human string
/// -- `SubmitToast.reasonLabel` is what turns the wire label into words, and
/// it does that once, in one place, for every shell.
public struct ApproveSkip: Decodable, Equatable, Sendable {
    public let entryID: String
    public let reasonLabel: String

    public init(entryID: String, reasonLabel: String) {
        self.entryID = entryID
        self.reasonLabel = reasonLabel
    }

    enum CodingKeys: String, CodingKey {
        case entryID = "entry_id"
        case reasonLabel = "reason_label"
    }
}

/// The full response of one `approve` call: `{"approved", "flagged",
/// "redactions", "skipped", "hold_secs", "hold_until"}`.
///
/// `holdUntil` stays a raw wire string rather than a `Date`: it is not
/// rendered anywhere today (`AppModel.Undo` deliberately counts up from a
/// real instant instead of down to a deadline this process cannot observe --
/// see the comment on that type), and decoding it here would tie this
/// module, which links no FFI and carries none of the app's date-decoding
/// plumbing, to a decoder it does not own. A caller that later needs it
/// parses the string itself.
public struct ApproveResponse: Decodable, Equatable, Sendable {
    public let approved: UInt64
    public let flagged: UInt64
    public let redactions: [String: UInt32]
    public let skipped: [ApproveSkip]
    public let holdSecs: UInt64
    public let holdUntil: String?
    /// How many pending entries a GROUP selector left out because they
    /// cannot be contributed.
    ///
    /// **Absent, never zero, when no filter ran** -- an invited contributor,
    /// or a single `entry_id`. Zero would read as "nothing was left out",
    /// which is a claim about a filter that did not run. Excluded entries do
    /// not appear in `skipped`: they were never selected, and `skipped` is
    /// the account of what the call was asked to act on.
    public let excludedIneligible: UInt64?
    /// How many pending entries a GROUP selector left out because they are
    /// held for a person's review (`queue::REASONS_NEEDING_A_PERSON`).
    /// Present on every group call, absent on a single-entry call, where the
    /// filter does not run. Not part of `skipped` or `excludedIneligible`.
    public let excludedHeld: UInt64?
    /// Whether any trace this call approved goes to the privacy witness.
    /// Absent from an older daemon, which reads as false: nothing is said.
    public let witnessReview: Bool?
    /// The entries this call approved: what an Undo of it takes back. Nil
    /// from an older core.
    public let approvedIDs: [String]?
    /// Echo this timestamp unchanged. Even a subsecond rounding change
    /// would identify a different approval of the same queue entries.
    public let approvedAt: String?

    public init(
        approved: UInt64,
        flagged: UInt64,
        redactions: [String: UInt32],
        skipped: [ApproveSkip],
        holdSecs: UInt64,
        holdUntil: String?,
        excludedIneligible: UInt64? = nil,
        excludedHeld: UInt64? = nil,
        witnessReview: Bool? = nil,
        approvedIDs: [String]? = nil,
        approvedAt: String? = nil
    ) {
        self.approved = approved
        self.flagged = flagged
        self.redactions = redactions
        self.skipped = skipped
        self.holdSecs = holdSecs
        self.holdUntil = holdUntil
        self.excludedIneligible = excludedIneligible
        self.excludedHeld = excludedHeld
        self.witnessReview = witnessReview
        self.approvedIDs = approvedIDs
        self.approvedAt = approvedAt
    }

    enum CodingKeys: String, CodingKey {
        case approved
        case flagged
        case redactions
        case skipped
        case holdSecs = "hold_secs"
        case holdUntil = "hold_until"
        case excludedIneligible = "excluded_ineligible"
        case excludedHeld = "excluded_held"
        case witnessReview = "witness_review"
        case approvedIDs = "approved_ids"
        case approvedAt = "approved_at"
    }

    /// Whether this response is the correction-credential refusal.
    ///
    /// Distinguished from every other skip because it is the only one the
    /// contributor caused and the only one they can fix, and because the
    /// advice that goes with it -- rotate the credential, it has already
    /// been typed -- is not advice any other refusal carries. A caller that
    /// sees this shows `CorrectionCopy.credentialHeadline` and its body
    /// instead of the ordinary toast.
    public var wasRefusedForACorrectionCredential: Bool {
        skipped.contains { $0.reasonLabel == CorrectionCopy.credentialRefusalLabel }
    }

    /// The sum of the `redactions` map -- what `SubmitToast` names, never a
    /// category.
    public var totalRedactions: UInt64 {
        redactions.values.reduce(0) { $0 + UInt64($1) }
    }

    /// The toast this response renders as, in one call: sums `redactions`,
    /// passes `skipped`'s wire reason labels through in response order. See
    /// `SubmitToast.render`.
    public var toast: SubmitToast {
        SubmitToast.render(
            approved: approved,
            redactions: totalRedactions,
            flagged: flagged,
            skipped: skipped.map(\.reasonLabel),
            includesScrubResult: witnessReview != true || !redactions.isEmpty
        )
    }

    /// Group exclusions are separate from skipped entries: those traces were
    /// never selected, and must not disappear from the result explanation.
    public func toast(undoCopy: MonitorUndoCopy?) -> SubmitToast {
        // A group can exclude every entry before previewing any of them.
        // Its empty redactions map then says no scrub ran, not that a scrub
        // ran and matched nothing. Keep ordinary processed outcomes intact.
        let excludedOnly = ((excludedHeld ?? 0) > 0 || (excludedIneligible ?? 0) > 0)
            && approved == 0 && flagged == 0 && redactions.isEmpty && skipped.isEmpty
        let base = excludedOnly
            ? SubmitToast(line: SubmitToast.approvedClause(approved), offerUndo: false) : toast
        guard let held = excludedHeld, held > 0, let undoCopy else { return base }
        let template = held == 1 ? undoCopy.heldForReviewOne : undoCopy.heldForReview
        let detail = template.replacingOccurrences(of: "{count}", with: String(held))
        return SubmitToast(line: base.line + " " + detail, offerUndo: base.offerUndo)
    }

    /// Which of `attempted` this response actually approved.
    ///
    /// The daemon's own `approved_ids` when it sends them. An older one
    /// reports a count, not a list -- so there the entries it approved are
    /// `attempted` minus `skipped`'s ids, computed against the ids the
    /// caller sent (or, for a project call, the ids it read off its own
    /// pending list at the moment of the click). A daemon-side race between
    /// that snapshot and the call landing can make this set slightly wrong
    /// in either direction; the consequence is bounded by `cancel` itself,
    /// which the caller uses this list to drive -- it refuses anything not
    /// presently `Approved` rather than acting on a bad guess.
    public func approvedEntryIDs(attempted: [String]) -> [String] {
        if let approvedIDs { return approvedIDs }
        let skippedIDs = Set(skipped.map(\.entryID))
        return attempted.filter { !skippedIDs.contains($0) }
    }
}
