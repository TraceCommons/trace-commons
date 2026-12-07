import Foundation
import TCShellCore

// Typed shapes for `trace_commons.daemon.v1_1`, as specified in
// docs/contributor-daemon-ipc-v1_1.md. The contract keeps `project_key` and
// raw paths off the wire on purpose. The one relaxation is
// `QueueEntry.projectPath` / `.sessionPath`: `~`-abbreviated display paths
// the daemon emits through `ipc::display_path` so a queue row can say which
// folder it is. They are for the screen only -- never logged, never in a
// notification, never in a history record.

// MARK: - Queue

enum QueueState: String, Codable {
    case pending, approved, uploading, uploaded, refused, failed, expired, superseded

    /// Every state except `uploaded`/`uploading` means nothing left this
    /// machine, and the queue view says so in words rather than in a colour.
    var nothingWasSent: Bool {
        switch self {
        case .uploaded, .uploading: return false
        default: return true
        }
    }
}

struct QueueEntry: Decodable, Identifiable, Hashable {
    let entryID: String
    let sessionHash: String
    /// Which ADAPTER produced this. Not always the tool the contributor
    /// used -- see `declaredSource`.
    let source: String
    /// What the transcript declares itself to be, when the daemon knew it.
    ///
    /// An imported Antigravity conversation is stored as a trajectory file,
    /// so `source` says `trajectory`: the storage format, and not the word
    /// the contributor typed to collect it. Optional because every native
    /// adapter declares nothing, and because a daemon predating the field
    /// sends none.
    let declaredSource: String?
    /// The opaque id `set_project_mode` and `approve`'s `project_id` filter
    /// both accept. Never a path, and never `projectLabel` -- the daemon
    /// refuses a label there (`project-key-unrecognized`), and a label is
    /// not guaranteed unique across two projects in the first place.
    let projectID: String
    let projectLabel: String
    /// The project's folder, `~`-abbreviated, for display only.
    ///
    /// The daemon relaxed its path rule in exactly one place to send this
    /// (see `ipc::display_path`), because `projectLabel` can keep two
    /// projects distinct but can never make them identifiable, and the
    /// queue's folder rows are where that difference is decided. Never
    /// logged, never in a notification, never in a history record.
    ///
    /// Empty against a daemon predating the field. A folder row with no
    /// path renders its label alone rather than an empty line.
    let projectPath: String
    /// Where this session actually ran, when that is not the project root.
    ///
    /// `nil` both when the daemon predates the field and when the session
    /// ran at the root -- the daemon sends null in the second case rather
    /// than repeating `projectPath`, so a row renders this line only when
    /// it says something.
    let sessionPath: String?
    /// The transcript's size and when the daemon found it. Every entry the
    /// legacy queue decodes carries both (the decoder requires them); nil
    /// only on a session carried over from the data contract
    /// (`QueueEntryBridge.previewEntry`) whose daemon did not report it,
    /// which is never drawn as zero bytes or as found at the epoch.
    let sizeBytes: Int?
    let discoveredAt: Date?
    let state: QueueState
    let reasonLabel: String?
    let attempts: Int
    /// How many delegated subagent transcripts this entry's session covers,
    /// and how many were left out because the conversation exceeded the
    /// source's raw byte budget.
    ///
    /// Optional because a daemon predating the fields sends neither, and a
    /// missing count is not a count of zero -- but both read as "nothing to
    /// say" through `subagentLine`, which is the only correct rendering of
    /// silence here. See `TCShellCore.SubagentCopy` for the words.
    let subagentCount: Int?
    let subagentsDropped: Int?
    /// Whether this session can actually be contributed, as the daemon
    /// answered it: `eligible`, `ineligible_permanent`,
    /// `ineligible_configuration`, `unknown`, or a label a later daemon
    /// grew.
    ///
    /// **`nil` MEANS THE DAEMON SENT NO FIELD, AND THAT IS NOT `unknown`.**
    /// An invited contributor has no eligibility question -- everything in
    /// their queue is contributable -- and a daemon predating this contract
    /// asks none either. Both render as the row always did. `unknown` is a
    /// real state that arrives on the wire, for a session this build never
    /// evaluated or one whose submission failed transiently, and it gets its
    /// own sentence. `Decodable` keeps the two apart for free: a missing key
    /// decodes to `nil`, a present `"unknown"` to the string.
    let eligibility: String?
    /// Which of the thirteen reason labels stands behind that state, or
    /// `nil`. Absent on every `eligible` row -- there is nothing to explain
    /// -- and on a state a daemon sent without one.
    let eligibilityReason: String?
    /// Whether this session carries a checkable copy of the model call that
    /// produced it, as the daemon answered it: `attested`,
    /// `unattested_permanent`, `unattested_configuration`, `unknown`, or a
    /// label a later daemon grew.
    ///
    /// **THE DAEMON SENDS THIS ON EVERY ENTRY, INCLUDING AN INVITED
    /// CONTRIBUTOR'S**, which is the opposite of `eligibility`'s rule.
    /// Eligibility is a permission question and is absent when nobody is
    /// asking; the mark is a fact about the trace and is owed to everyone.
    /// `nil` here therefore means only one thing -- a daemon predating the
    /// field -- and it still reaches a sentence, the unknown one, through
    /// `attestationMark`.
    let attestation: String?
    /// Which of the thirteen reason labels stands behind that mark, or
    /// `nil`.
    ///
    /// The thirteen are `eligibilityReason`'s thirteen and their SENTENCES
    /// are different; the two must never be rendered through each other's
    /// accessor. Absent on every `attested` row, present on both unattested
    /// marks, and present on `unknown` only when a send was retracted for a
    /// receipt the service could not supply.
    let attestationReason: String?
    /// Whether a witness certificate is held for the bytes this row was
    /// pinned to. True after either witness route.
    ///
    /// Optional on the wire and read through `holdsCertificate` below, for
    /// the reason every new daemon field is optional here: this app ships
    /// separately from the daemon and routinely runs against an older one.
    /// A non-optional property would throw on a daemon that sends no such
    /// key, and one row's missing field would fail the WHOLE list.
    ///
    /// Not `attestation` above. That says whether the session carries a copy
    /// of its last model call; this says whether a certificate
    /// is held over the reviewed bytes. A session can have either without
    /// the other.
    let holdsCertificateRaw: Bool?

    var id: String { entryID }

    /// Whether this row belongs in the certificate-held list.
    ///
    /// Absent reads as no, never as yes: a row from a daemon that predates
    /// the field has established nothing, and putting it in a list that
    /// claims a certificate is held would assert something nobody checked.
    var holdsCertificate: Bool { holdsCertificateRaw == true }

    /// The eligibility question this row carries, or none at all.
    ///
    /// Built ONLY from a present `eligibility`, so an absent field can never
    /// reach a sentence. Everything the shell draws about it goes through
    /// `EligibilitySurface` from here; nothing in this file reads the state
    /// string.
    var contributionEligibility: ContributionEligibility? {
        guard let eligibility else { return nil }
        return ContributionEligibility(state: eligibility, reason: eligibilityReason)
    }

    /// The proof mark this row carries. Always one.
    ///
    /// Built from the fields whether or not they arrived: an entry from a
    /// daemon predating them carries the empty label, and the shared table
    /// answers that with the unknown sentence rather than with silence.
    /// Nothing in this file reads the mark string.
    var attestationMark: AttestationMark {
        AttestationMark(
            mark: attestation ?? "",
            reason: (attestationReason?.isEmpty ?? true) ? nil : attestationReason)
    }

    /// The card's extent line, or `nil` when there is nothing to report.
    /// The contract makes surfacing a non-zero `subagents_dropped`
    /// mandatory: a conversation trimmed to fit must say so rather than
    /// presenting as complete.
    var subagentLine: String? {
        SubagentCopy.line(count: subagentCount ?? 0, dropped: subagentsDropped ?? 0)
    }

    /// Whether this card is standing for a deliberately trimmed
    /// conversation. Drives tone only; the sentence says the rest.
    var wasTrimmed: Bool { (subagentsDropped ?? 0) > 0 }

    enum CodingKeys: String, CodingKey {
        case entryID = "entry_id"
        case sessionHash = "session_hash"
        case source
        case declaredSource = "declared_source"
        case projectID = "project_id"
        case projectLabel = "project_label"
        case projectPath = "project_path"
        case sessionPath = "session_path"
        case sizeBytes = "size_bytes"
        case discoveredAt = "discovered_at"
        case state
        case reasonLabel = "reason_label"
        case attempts
        case subagentCount = "subagent_count"
        case subagentsDropped = "subagents_dropped"
        case eligibility
        case eligibilityReason = "eligibility_reason"
        case attestation
        case attestationReason = "attestation_reason"
        case holdsCertificateRaw = "holds_certificate"
    }

    /// "Claude Code" / "Antigravity", never the raw source token.
    ///
    /// Prefers what the transcript declares over the adapter that stores
    /// it: an imported Antigravity conversation is a trajectory FILE, and
    /// calling it "Letta trajectory" names the format rather than the tool
    /// the contributor used.
    ///
    /// The `default` arm deliberately falls back to `source`, not to the
    /// coalesced value: an unrecognised declaration is untrusted text out
    /// of a file, and title-casing it onto the screen is a different
    /// decision from mapping a slug this build knows.
    var agentName: String {
        switch declaredSource ?? source {
        case "claude-code", "claude_code": return "Claude Code"
        case "codex": return "Codex"
        case "gemini-cli", "gemini_cli": return "Gemini CLI"
        case "cline": return "Cline"
        case "opencode": return "OpenCode"
        case "hermes": return "Hermes"
        case "antigravity": return "Antigravity"
        case "trajectory", "letta_trajectory": return "Letta trajectory"
        default:
            return source
                .replacingOccurrences(of: "_", with: " ")
                .replacingOccurrences(of: "-", with: " ")
                .capitalized
        }
    }
}

private struct PendingList: Decodable {
    let pending: [QueueEntry]
}

// MARK: - Status

struct DaemonHealth: Decodable, Equatable {
    let lastErrorLabel: String?
    let since: Date?

    enum CodingKeys: String, CodingKey {
        case lastErrorLabel = "last_error_label"
        case since
    }
}

struct DaemonStatus: Decodable, Equatable {
    let schemaVersion: String
    let loggedIn: Bool
    let tenantID: String?
    /// CLI setup completion for this daemon's current enrollment. An older
    /// daemon omits it; the existing tenant-keyed GUI marker still applies.
    let setupComplete: Bool?
    /// Stable enrollment fingerprint for completing setup after settings writes.
    let setupScope: String?
    var accountScope: String?
    var consentScopes: [String]
    let paused: Bool
    /// An in-effect Terms of Service version is owed: the daemon uploads
    /// nothing until it is accepted. Separate from `paused`; Resume does not
    /// clear it. A daemon that predates the key holds nothing.
    let termsHold: Bool
    let queueDepth: Int
    /// The daemon's K6 count, never inferred from a pending list or queue
    /// depth. Older daemons omit it, which means unavailable, not zero.
    let decisionsOwed: Int?
    let nextDigestAt: Date?
    let health: DaemonHealth
    /// What the daemon is seeing from the declared local proxy, in three
    /// states. Not part of `health`: none of the three is a fault.
    let routing: RoutingStatus
    /// Grants the daemon voided that no shell has shown yet (R6). A daemon
    /// that predates the field has voided nothing it can report.
    let grantVoids: [GrantVoidWire]
    /// Approved sessions held because the privacy witness is busy. A daemon
    /// that predates the field holds nothing on it.
    let witnessCapacity: WitnessCapacity
    /// Armed folders whose arming wording no longer claims a model scrubs
    /// them, not yet shown by any shell (K5). A daemon that predates the
    /// field has reworded nothing it can report.
    let armingRewordings: [ArmingRewordingWire]
    /// What the automatic-contribution gate held at the last full pass. A
    /// daemon that predates the field holds nothing.
    let gateHeld: GateHeld
    /// The notice after a legacy invite identity moved to a NEAR AI account.
    /// A daemon that predates the field has nothing to show.
    let legacyInviteMigration: LegacyMigrationWire
    /// Whether this app's account needs attention (#1836 F1). A daemon that
    /// predates the keys has nothing to show.
    let accountAttention: AccountAttentionWire
    /// Changing the NEAR AI login the account uses (F10, spec 2.4): whether
    /// it is offered, whether a wallet-origin account's payouts need a NEAR
    /// AI login, and whether a refused login is held aside for it. A daemon
    /// that predates the keys offers nothing.
    let loginChange: AccountLoginChangeStatus
    /// The login the account last accepted, by tag (`near`, `github`,
    /// `google`), for "Connected with {provider}" (Settings IA D6). Nil when
    /// the daemon does not know it, or predates the key.
    let accountLogin: String?
    /// Whether this enrolled account's own session is held
    /// (`account_signed_in`): false after Sign out, which keeps the
    /// enrollment. Nil when the daemon does not say (an account that never
    /// signs in, or an older daemon), never a guess.
    let accountSignedIn: Bool?

    enum CodingKeys: String, CodingKey {
        case schemaVersion = "schema_version"
        case loggedIn = "logged_in"
        case tenantID = "tenant_id"
        case setupComplete = "setup_complete"
        case setupScope = "setup_scope"
        case accountScope = "account_scope"
        case consentScopes = "consent_scopes"
        case paused
        case termsHold = "terms_hold"
        case queueDepth = "queue_depth"
        case decisionsOwed = "decisions_owed"
        case nextDigestAt = "next_digest_at"
        case health
        case routing
        case grantVoids = "grant_voids"
        case witnessCapacity = "witness_capacity"
        case armingRewordings = "arming_rewordings"
        case gateHeld = "automatic_contribution_held"
        case legacyInviteMigration = "legacy_invite_migration"
        case accountState = "account_state"
        case accountStateReason = "account_state_reason"
        case nearAILoginUnconfirmed = "near_ai_login_unconfirmed"
        case loginChangeAvailable = "login_change_available"
        case payoutsNeedLogin = "payouts_need_login"
        case loginChangeHeld = "login_change_held"
        case loginMismatch = "login_mismatch"
        case accountLogin = "account_login"
        case accountSignedIn = "account_signed_in"
    }

    init(
        schemaVersion: String,
        loggedIn: Bool,
        tenantID: String?,
        setupComplete: Bool? = nil,
        setupScope: String? = nil,
        accountScope: String? = nil,
        consentScopes: [String],
        paused: Bool,
        termsHold: Bool = false,
        queueDepth: Int,
        decisionsOwed: Int? = nil,
        nextDigestAt: Date?,
        health: DaemonHealth,
        routing: RoutingStatus = .notDeclared,
        grantVoids: [GrantVoidWire] = [],
        witnessCapacity: WitnessCapacity = .none,
        armingRewordings: [ArmingRewordingWire] = [],
        gateHeld: GateHeld = .none,
        legacyInviteMigration: LegacyMigrationWire = .none,
        accountAttention: AccountAttentionWire = .none,
        loginChange: AccountLoginChangeStatus = .none,
        accountLogin: String? = nil,
        accountSignedIn: Bool? = nil
    ) {
        self.schemaVersion = schemaVersion
        self.loggedIn = loggedIn
        self.tenantID = tenantID
        self.setupComplete = setupComplete
        self.setupScope = setupScope
        self.accountScope = accountScope
        self.consentScopes = consentScopes
        self.paused = paused
        self.termsHold = termsHold
        self.queueDepth = queueDepth
        self.decisionsOwed = decisionsOwed
        self.nextDigestAt = nextDigestAt
        self.health = health
        self.routing = routing
        self.grantVoids = grantVoids
        self.witnessCapacity = witnessCapacity
        self.armingRewordings = armingRewordings
        self.gateHeld = gateHeld
        self.legacyInviteMigration = legacyInviteMigration
        self.accountAttention = accountAttention
        self.loginChange = loginChange
        self.accountLogin = accountLogin
        self.accountSignedIn = accountSignedIn
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        schemaVersion = try c.decodeIfPresent(String.self, forKey: .schemaVersion) ?? ""
        loggedIn = try c.decodeIfPresent(Bool.self, forKey: .loggedIn) ?? false
        tenantID = try c.decodeIfPresent(String.self, forKey: .tenantID)
        setupComplete = try c.decodeIfPresent(Bool.self, forKey: .setupComplete)
        setupScope = try c.decodeIfPresent(String.self, forKey: .setupScope)
        accountScope = try c.decodeIfPresent(String.self, forKey: .accountScope)
        consentScopes = try c.decodeIfPresent([String].self, forKey: .consentScopes) ?? []
        paused = try c.decodeIfPresent(Bool.self, forKey: .paused) ?? false
        termsHold = (try? c.decodeIfPresent(Bool.self, forKey: .termsHold)).flatMap { $0 } ?? false
        queueDepth = try c.decodeIfPresent(Int.self, forKey: .queueDepth) ?? 0
        decisionsOwed = try c.decodeIfPresent(Int.self, forKey: .decisionsOwed)
        nextDigestAt = try c.decodeIfPresent(Date.self, forKey: .nextDigestAt)
        health = try c.decodeIfPresent(DaemonHealth.self, forKey: .health)
            ?? DaemonHealth(lastErrorLabel: nil, since: nil)
        // A daemon that predates this field has declared no proxy, which is
        // exactly what the fallback says.
        routing = try c.decodeIfPresent(RoutingStatus.self, forKey: .routing) ?? .notDeclared
        grantVoids = try c.decodeIfPresent([GrantVoidWire].self, forKey: .grantVoids) ?? []
        witnessCapacity =
            try c.decodeIfPresent(WitnessCapacity.self, forKey: .witnessCapacity) ?? .none
        armingRewordings =
            try c.decodeIfPresent([ArmingRewordingWire].self, forKey: .armingRewordings) ?? []
        gateHeld = try c.decodeIfPresent(GateHeld.self, forKey: .gateHeld) ?? .none
        legacyInviteMigration =
            (try? c.decodeIfPresent(LegacyMigrationWire.self, forKey: .legacyInviteMigration))
            .flatMap { $0 } ?? .none
        // Each key alone, and a wrong type reads as absent: an older daemon,
        // or one this build cannot read, has nothing to show.
        accountAttention = AccountAttentionWire(
            state: (try? c.decodeIfPresent(String.self, forKey: .accountState)).flatMap { $0 },
            reason: (try? c.decodeIfPresent(String.self, forKey: .accountStateReason)).flatMap { $0 },
            nearAILoginUnconfirmed:
                (try? c.decodeIfPresent(Bool.self, forKey: .nearAILoginUnconfirmed)).flatMap { $0 } ?? false)
        // Each key alone; a wrong type reads as false.
        func flag(_ key: CodingKeys) -> Bool {
            (try? c.decodeIfPresent(Bool.self, forKey: key)).flatMap { $0 } ?? false
        }
        loginChange = AccountLoginChangeStatus(
            available: flag(.loginChangeAvailable), payoutsNeedLogin: flag(.payoutsNeedLogin),
            held: flag(.loginChangeHeld), mismatch: flag(.loginMismatch))
        accountLogin = (try? c.decodeIfPresent(String.self, forKey: .accountLogin)).flatMap { $0 }
        accountSignedIn = (try? c.decodeIfPresent(Bool.self, forKey: .accountSignedIn)).flatMap { $0 }
    }

    /// This status as the daemon reports it straight after `unenroll`: not
    /// logged in, no tenant, no setup completion, no account scope (the
    /// config and record are gone, so the account-scoped state resets as it
    /// does for a real logged-out status), no legacy migration and nothing
    /// about the account. Everything else is kept. For a model whose status read after
    /// a confirmed unenroll failed, so `requiresOnboarding` still follows
    /// the unenroll.
    func unenrolled() -> DaemonStatus {
        DaemonStatus(
            schemaVersion: schemaVersion, loggedIn: false, tenantID: nil, setupComplete: nil,
            accountScope: nil, consentScopes: consentScopes, paused: paused,
            termsHold: termsHold, queueDepth: queueDepth, decisionsOwed: decisionsOwed, nextDigestAt: nextDigestAt,
            health: health, routing: routing, grantVoids: grantVoids,
            witnessCapacity: witnessCapacity, armingRewordings: armingRewordings, gateHeld: gateHeld,
            legacyInviteMigration: .none, accountAttention: .none)
    }

    static let unknown = DaemonStatus(
        schemaVersion: "",
        loggedIn: false,
        tenantID: nil,
        consentScopes: [],
        paused: false,
        queueDepth: 0,
        nextDigestAt: nil,
        health: DaemonHealth(lastErrorLabel: nil, since: nil)
    )
}

/// `status`'s `routing` sub-object: what the daemon is seeing from the
/// declared proxy, and when it last got an answer.
///
/// `lastRefreshAt` is a per-process stamp on the running daemon. It is
/// never an install date and never a connected-since: it starts empty again
/// every time that process comes back up, which is why the surface only
/// shows it on a state that has actually had an answer.
struct RoutingStatus: Decodable, Equatable {
    let derived: Bool
    let state: String
    let lastRefreshAt: Date?

    enum CodingKeys: String, CodingKey {
        case state
        case derived
        case lastRefreshAt = "last_refresh_at"
    }

    init(state: String, lastRefreshAt: Date?, derived: Bool = false) {
        self.derived = derived
        self.state = state
        self.lastRefreshAt = lastRefreshAt
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        derived = try c.decodeIfPresent(Bool.self, forKey: .derived) ?? false
        state = try c.decodeIfPresent(String.self, forKey: .state) ?? RoutingStatus.notDeclaredState
        lastRefreshAt = try c.decodeIfPresent(Date.self, forKey: .lastRefreshAt)
    }

    /// The daemon's own spelling, from `daemon::ipc`'s
    /// `ROUTING_NOT_DECLARED`. Taken from `RoutingSurface` rather than
    /// respelled here: the surface maps this state to a line, and two
    /// spellings of it would be two readings of silence.
    static let notDeclaredState = RoutingSurface.State.notDeclared
    static let notDeclared = RoutingStatus(state: notDeclaredState, lastRefreshAt: nil)
}

// MARK: - Preview

/// The socket `preview` result: summary only, never the trace body.
struct PreviewSummary: Decodable, Equatable, Sendable {
    var tokenDistributionSummary: String? = nil
    let wouldSendBytes: Int
    let rawSessionBytes: Int
    let eventCount: Int
    let openingPrompt: String
    let redactions: [String: Int]
    /// Distinct values removed per label, beside `redactions`' occurrence
    /// counts. `185 local path` is occurrences; `(12 distinct)` is how much
    /// of the session's surface was really touched, which is the figure a
    /// person estimating risk is reaching for.
    ///
    /// Empty against a daemon predating the field; `RedactionLabels` renders
    /// occurrences alone in that case.
    let redactionsDistinct: [String: Int]
    let piiLabelsPresent: [String]
    let consentScopes: [String]
    let residualRisk: String
    var envelopeDigest: String? = nil
    /// Whether the preview pinned a real identity.
    ///
    /// False when the preview was built from the placeholder identity a
    /// device that has not enrolled carries, and false against a daemon
    /// predating the field. A hard gate on approving rather than a cosmetic
    /// flag: nothing was pinned, so there is no envelope for an approval to
    /// bind to. `PreviewSheet` keeps `Contribute` off and says why, which is
    /// what the Windows and Linux shells already do.
    var enrolled: Bool = false

    enum CodingKeys: String, CodingKey {
        case tokenDistributionSummary = "token_distribution_summary"
        case wouldSendBytes = "would_send_bytes"
        case rawSessionBytes = "raw_session_bytes"
        case eventCount = "event_count"
        case openingPrompt = "opening_prompt"
        case redactions
        case redactionsDistinct = "redactions_distinct"
        case piiLabelsPresent = "pii_labels_present"
        case consentScopes = "consent_scopes"
        case residualRisk = "residual_risk"
        case envelopeDigest = "envelope_digest"
        case enrolled
    }

    /// "12 secrets, 4 tokens, 31 paths" -- category labels and counts only;
    /// the contract guarantees neither map ever carries matched text.
    var redactionReceipt: String {
        // Delegated rather than a second copy of the wording: `redactions`
        // also carries `residual_secret_at:*`, which counts a secret that was
        // FOUND AND LEFT IN, and one place decides how that is worded. See
        // `RedactionLabels`.
        "scrubbed: " + RedactionLabels.line(
            occurrences: redactions,
            distinct: redactionsDistinct
        ).replacingOccurrences(of: "  ·  ", with: ", ")
    }
}

/// The wire shape `preview_request`'s immediate response and the
/// `preview_ready` event both carry, specialized to this app's own
/// `PreviewSummary` -- see `PreviewRequestResult`'s doc in `TCShellCore` for
/// why the generic lives there instead of a second copy of this decoder.
typealias PreviewRequestResult = TCShellCore.PreviewRequestResult<PreviewSummary>

/// A session refused by the daemon's preview scheduler's admission control,
/// before anything was parsed. `rawSessionBytes` is a `stat`; there is no
/// would-send figure, on purpose -- see the design spec's "Admission
/// control by size". A card renders exactly these two numbers and nothing
/// derived from them.
struct PreviewTooLarge: Equatable {
    let rawSessionBytes: Int
    let limitBytes: Int
}

// MARK: - Audit

/// One row of the daemon's local change log (`list_audit`).
///
/// Every field here is a fixed label by contract -- `action` and `detail`
/// are "never free text, a path, or a token", and `project_label` is the
/// daemon-derived display name, never a `project_key` or a path. That is
/// what makes this shape safe to render at all, and it is why nothing in
/// this app may enrich a row with anything more identifying.
///
/// The contract is equally explicit that this log is a VISIBILITY feature
/// for the contributor, not a security control: nothing in this app may
/// gate, permit or refuse anything on the strength of what is in here.
struct AuditEntry: Decodable, Equatable {
    let at: Date
    let action: String
    let projectLabel: String?
    /// Carried because the contract carries it, and deliberately not
    /// rendered: the Linux shell shows the action and the project only, and
    /// inventing a second line of copy for a label neither shell has ever
    /// displayed would put this app's audit surface out of step with it.
    let detail: String?

    enum CodingKeys: String, CodingKey {
        case at
        case action
        case projectLabel = "project_label"
        case detail
    }
}

// MARK: - History

struct HistoryRecord: Decodable, Identifiable, Equatable {
    let submissionID: String
    let submittedAt: Date
    /// The opaque project handle, so History can group by folder the way
    /// the queue does. Grouping on `projectLabel` instead would merge two
    /// different repositories that share a basename.
    ///
    /// Empty on records cached before the daemon carried it, and on records
    /// submitted before project keys were normalized -- those cannot be
    /// resolved to a folder and group under their label alone. Nothing
    /// retained the key they were minted from, so this is not backfillable.
    let projectID: String
    let projectLabel: String
    let source: String
    let status: String
    let consentScopes: [String]
    let creditPointsPending: Double
    let creditPointsFinal: Double?
    let explanations: [String]
    let lastRefreshedAt: Date?
    /// The submission belongs to an account this Mac was enrolled under
    /// before the current one. The current account cannot withdraw it, so
    /// Withdraw is never offered on it. `false` when the daemon omits it.
    var previousAccount: Bool = false

    var id: String { submissionID }

    enum CodingKeys: String, CodingKey {
        case submissionID = "submission_id"
        case submittedAt = "submitted_at"
        case projectID = "project_id"
        case projectLabel = "project_label"
        case source
        case status
        case consentScopes = "consent_scopes"
        case creditPointsPending = "credit_points_pending"
        case creditPointsFinal = "credit_points_final"
        case explanations
        case lastRefreshedAt = "last_refreshed_at"
        case previousAccount = "previous_account"
    }
}

// MARK: - Withdrawal

/// Which of the three withdrawal tiers the server applied.
///
/// The wire names are the SERVER's, pinned in
/// `crates/trace-commons-ingest/src/bin/trace-commons-ingest.rs`
/// (`TRACE_WITHDRAWAL_REACH_*`) and mirrored by `DistributionReach` in
/// `crates/trace-commons-contributor/src/withdraw.rs`. The two sides were
/// once written in parallel and did NOT agree -- the Rust client expected
/// `in_commons`/`distributed` while the server sends
/// `commons_not_distributed`/`commons_distributed` -- so the exact strings
/// below matter more than they look. `docs/contributor-daemon-ipc-v1_1.md`
/// still documents the old, wrong pair; the Rust is authoritative.
///
/// Deliberately decoded leniently (see `WithdrawalOutcome`): an unrecognized
/// label must leave this `nil` so the UI says it cannot tell which tier
/// applied, rather than throwing away a withdrawal that really happened.
enum WithdrawalReach: String, Decodable {
    /// Never entered the commons. Nothing was distributed.
    case notDistributed = "not_distributed"
    /// In the commons, never published in an export or benchmark.
    case commonsNotDistributed = "commons_not_distributed"
    /// In the commons AND already published. Copies cannot be recalled.
    case commonsDistributed = "commons_distributed"
}

/// The `withdraw` result: `withdrawn: true` plus the tier that applied.
struct WithdrawalOutcome: Decodable, Equatable {
    let tokenDeletionNote: String?
    let withdrawn: Bool
    /// `nil` when the daemon sent a label this build does not know. The
    /// withdrawal still happened; what cannot be stated is how far the trace
    /// had travelled, and the UI says so rather than guessing the gentler
    /// answer.
    let distributionReach: WithdrawalReach?

    enum CodingKeys: String, CodingKey {
        case withdrawn
        case distributionReach = "distribution_reach"
        case tokenDeletionNote = "token_deletion_note"
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        tokenDeletionNote = try container.decodeIfPresent(String.self, forKey: .tokenDeletionNote)
        withdrawn = try container.decodeIfPresent(Bool.self, forKey: .withdrawn) ?? true
        let label = try container.decodeIfPresent(String.self, forKey: .distributionReach)
        distributionReach = label.flatMap(WithdrawalReach.init(rawValue:))
    }
}

struct HistoryCounts: Decodable, Equatable {
    let submitted: Int
    let accepted: Int
    let quarantined: Int
    let other: Int
}

struct HistoryRollup: Decodable, Equatable {
    let week: HistoryCounts
    let month: HistoryCounts
    let allTime: HistoryCounts
    let creditPending: Double
    let creditFinal: Double
    let quarantined: Int
    let lastRefreshedAt: Date?

    enum CodingKeys: String, CodingKey {
        case week, month
        case allTime = "all_time"
        case creditPending = "credit_pending"
        case creditFinal = "credit_final"
        case quarantined
        case lastRefreshedAt = "last_refreshed_at"
    }
}

// MARK: - Consent, projects, settings

struct ConsentScope: Decodable, Identifiable, Equatable {
    let name: String
    /// The scope's short bold label, from the core's consent table
    /// (`daemon::enroll::consent_options`). Required: a list carrying a
    /// scope without one does not decode, so nothing is offered under words
    /// this shell made up (owner ruling, 2026-10-06).
    let title: String
    let description: String
    let alwaysOn: Bool
    let grantsDataUse: Bool

    var id: String { name }

    enum CodingKeys: String, CodingKey {
        case name, title, description
        case alwaysOn = "always_on"
        case grantsDataUse = "grants_data_use"
    }
}

// `ProjectMode` and `ProjectRow` live in TCShellCore, re-exported here by the
// file-level `import TCShellCore`. They moved because both had wire bugs no
// test could reach from an executable target: `ask` was spelled `"ask"` while
// the daemon sends `"notify_only"`, and `addedAt` was non-optional while a
// project the contributor has not decided about carries null. Either one
// fails the whole array, so `list_projects` never decoded and the projects
// screen rendered its empty state on every machine.

/// `get_settings`: the credential and both session roots are reported as
/// configured-or-not booleans, never as values. This type has nowhere to put
/// the values even if the daemon sent them.
struct DaemonSettingsView: Decodable, Equatable {
    let quiescenceSecs: Int
    let digestIntervalSecs: Int
    let localNotifications: Bool
    let queueTtlDays: Int
    let maxQueueEntries: Int
    let claudeRootConfigured: Bool
    let codexRootConfigured: Bool
    /// What the contributor said about each agent's sessions: `watch`,
    /// `off`, or `unset`. Optional because a daemon that predates them
    /// answers neither, and the surface that reads them treats silence as
    /// `unset` -- a tool in use -- rather than as "not used".
    let claudeSourceMode: String?
    let codexSourceMode: String?
    let geminiSourceMode: String?
    let clineSourceMode: String?
    var opencodeSourceMode: String? = nil
    var antigravitySourceMode: String? = nil
    /// The declared folder of exported traces: `watch`, `off`, or `unset`,
    /// never its path. Watched folders draws its own row from it.
    var trajectorySourceMode: String? = nil
    /// The local-proxy declaration this daemon is holding, or nil for none.
    /// Nil means off, with no fallback: connecting to a loopback port
    /// because nobody said otherwise would probe a service the contributor
    /// never mentioned.
    let ironwire: IronWireDeclarationView?
    /// Older daemons omit this independent, default-off consent.
    var admissionEvidenceRequired: Bool? = nil
    /// Whether to offer the admission-preparation control at all.
    ///
    /// Not a preference: the daemon answers true for a contributor who
    /// signed up through NEAR and false for one who came in on an invite,
    /// so the control can only refuse an invited contributor. It is also
    /// null when the daemon could not read its config, and absent from a
    /// daemon that predates the key -- neither of which is a yes.
    var admissionEvidenceOffered: Bool { admissionEvidenceRequired == true }
    var tokenDistributionsContribution: Bool? = nil
    var tokenStorage: TokenStorageView? = nil
    var ironwireAttestedBodies: Bool? = nil
    var inferenceEvidenceEnabled: Bool { ironwireAttestedBodies == true }
    /// Whether this daemon was asked to answer model calls itself. What was
    /// ASKED FOR; what happened is `privateInferenceState` beside it, and
    /// the two differ exactly when the listener refused to start.
    var privateInference: Bool? = nil
    var privateInferenceOn: Bool { privateInference == true }
    /// Whether the contributor has already been asked about that switch.
    /// Absent on a daemon that predates the key, which reads as unanswered
    /// -- and is what makes the offer appear once after an upgrade.
    var privateInferenceOfferSeen: Bool? = nil
    var privateInferenceAnswered: Bool { privateInferenceOfferSeen == true }
    /// What the listener is actually doing.
    var privateInferenceState: PrivateInferenceStateView? = nil
    /// Whether Insights may read the proxy ledger's token counters
    /// (`insights_ledger_feed`). On by default; Settings' Private AI
    /// section is the one place that turns it off. Absent from a daemon
    /// that predates the key, which draws no switch rather than an "off"
    /// nobody set.
    var insightsLedgerFeed: Bool? = nil
    /// The stored favorite model ids (`managed_favorite_models`), for
    /// Settings' favorites list while NEAR AI's catalogue cannot be read.
    /// Absent from an older daemon.
    var managedFavoriteModels: [String]? = nil
    /// Whether the daemon counts tokens in the watched folders for
    /// Insights (`insights_counter_pass`; on by default, product owner,
    /// 2026-10-29). Absent from an older daemon: no switch, never an "off".
    var insightsCounterPass: Bool? = nil
    /// The weekly summary card's switch (`insights_recap_card_enabled`, on
    /// by default); "Hide" on the card turns it off. Absent from an older
    /// daemon: no switch, never an "off".
    var insightsRecapCardEnabled: Bool? = nil
    /// Whether the app shows missions at all (`missions_enabled`, owner
    /// decision 2026-10-16: hidden for now, off by default, flipped only
    /// through `set_settings`). Absent from an older daemon, which reads as
    /// off: only an exact `true` shows them.
    var missionsEnabled: Bool? = nil
    var missionsShown: Bool { missionsEnabled == true }

    /// The four source modes as the routing surface takes them. Absent
    /// means `unset`, which watches the conventional location and is
    /// therefore a tool in use -- never "not used".
    var routingSourceModes: RoutingSourceModes {
        RoutingSourceModes(
            claude: claudeSourceMode ?? "unset",
            codex: codexSourceMode ?? "unset",
            gemini: geminiSourceMode ?? "unset",
            cline: clineSourceMode ?? "unset"
        )
    }

    enum CodingKeys: String, CodingKey {
        case quiescenceSecs = "quiescence_secs"
        case digestIntervalSecs = "digest_interval_secs"
        case localNotifications = "local_notifications"
        case queueTtlDays = "queue_ttl_days"
        case maxQueueEntries = "max_queue_entries"
        case claudeRootConfigured = "claude_root_configured"
        case codexRootConfigured = "codex_root_configured"
        case claudeSourceMode = "claude_source_mode"
        case codexSourceMode = "codex_source_mode"
        case geminiSourceMode = "gemini_source_mode"
        case clineSourceMode = "cline_source_mode"
        case opencodeSourceMode = "opencode_source_mode"
        case antigravitySourceMode = "antigravity_source_mode"
        case trajectorySourceMode = "trajectory_source_mode"
        case ironwire
        case admissionEvidenceRequired = "admission_evidence_required"
        case tokenDistributionsContribution = "token_distributions_contribution"
        case tokenStorage = "token_storage"
        case ironwireAttestedBodies = "ironwire_attested_bodies"
        case privateInference = "private_inference"
        case privateInferenceOfferSeen = "private_inference_offer_seen"
        case privateInferenceState = "private_inference_state"
        case insightsLedgerFeed = "insights_ledger_feed"
        case managedFavoriteModels = "managed_favorite_models"
        case missionsEnabled = "missions_enabled"
        case insightsCounterPass = "insights_counter_pass"
        case insightsRecapCardEnabled = "insights_recap_card_enabled"
    }
}

/// `private_inference_state` as `get_settings`, `set_settings` and `status`
/// all report it.
///
/// The label is carried as the daemon's own string and handed to the shared
/// table, never parsed into a Swift enum: a state a later daemon grows would
/// otherwise have to be spelled here before it could be shown, and the shared
/// table already answers an unknown label with the sentence that claims
/// nothing.
struct PrivateInferenceStateView: Decodable, Equatable {
    let state: String
    let port: UInt16?

    var surfaceState: PrivateInferenceState {
        PrivateInferenceState(label: state, port: port)
    }
}

/// The `ironwire` declaration as `get_settings` reports it back.
///
/// Serialized by the daemon tagged on `mode`, so `off` can never be
/// mistaken for a port. `token_dir` is a directory the contributor named --
/// never the credential inside it, which is read at call time and never
/// enters the settings file.
struct IronWireDeclarationView: Decodable, Equatable {
    let mode: String
    let port: UInt16?
    let tokenDir: String?

    enum CodingKeys: String, CodingKey {
        case mode
        case port
        case tokenDir = "token_dir"
    }
}

/// `enroll`'s success shape. `tenant_id`/`device_key_id` are the same
/// already-public identifiers `whoami` prints -- never key material, never a
/// URL. See "### `enroll`" in the contract for what is deliberately absent
/// on failure.
struct EnrollResult: Decodable, Equatable {
    let enrolled: Bool
    let tenantID: String?
    let deviceKeyID: String?
    let consentScopes: [String]?

    enum CodingKeys: String, CodingKey {
        case enrolled
        case tenantID = "tenant_id"
        case deviceKeyID = "device_key_id"
        case consentScopes = "consent_scopes"
    }
}

// MARK: - Events

enum DaemonEvent: Equatable {
    case featureFlagsChanged
    case snapshot(pending: [QueueEntry], status: DaemonStatus)
    case queueChanged
    case statusChanged
    /// `contributed` and `creditPending` describe what went out unasked
    /// since the last digest. They are zero on a daemon that predates them,
    /// which degrades this to the waiting-only digest that shipped before
    /// rather than to a wrong number.
    case digestDue(
        pending: Int,
        contributed: Int,
        contributedProjects: [String],
        creditPending: Double,
        text: String
    )
    /// One standalone re-engagement notification, in the daemon's words.
    /// Delivered only because this app subscribes declaring it accepts it.
    case reengageDue(DaemonData.ReengageDue)
    case resyncRequired
    /// The ABI's synthetic frame for a delivery gap. Treated exactly like
    /// `resync_required`: refetch rather than reason about what was missed.
    case lagged(skipped: Int)
    /// A previously `queued`/`running` scheduled preview finished. Never
    /// published for a `preview_request` that was itself answered from
    /// cache -- see the contract's note that a cache hit "no event
    /// follows".
    case previewReady(PreviewRequestResult)
    /// `witness_review_ready`: a review started in the background finished.
    /// `failure` is `nil` when it was pinned, else the refusal or busy
    /// answer with the daemon's own `view`, as a synchronous call throws it.
    case witnessReviewReady(entryID: String, failure: DaemonClient.Failure?)
    /// `near_ai_balance_changed`: NEAR AI credit arrived; read the balance
    /// again.
    case nearAiBalanceChanged
    case unknown(String)
}

// MARK: - Decoding

enum DaemonDecoding {
    /// chrono serializes `DateTime<Utc>` as RFC 3339 with fractional
    /// seconds; `.iso8601` alone rejects those, so both spellings are tried.
    static func decoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .custom { decoder in
            let text = try decoder.singleValueContainer().decode(String.self)
            if let d = DaemonTimestamp.parse(text) { return d }
            throw DecodingError.dataCorrupted(
                .init(codingPath: decoder.codingPath, debugDescription: "unparseable timestamp")
            )
        }
        return decoder
    }

    static func pendingEntries(from data: Data) throws -> [QueueEntry] {
        try decoder().decode(PendingList.self, from: data).pending
    }
}

/// The decoder is an extension rather than a member so that `QueueEntry`
/// keeps its memberwise initializer, which the debug capture screens build
/// fixtures with.
///
/// Written out rather than synthesized because `projectPath` is
/// non-optional and must still tolerate absence: this app ships separately
/// from the daemon and routinely runs against an older one, where a required
/// key would fail the whole queue rather than one field.
extension QueueEntry {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            entryID: try c.decode(String.self, forKey: .entryID),
            sessionHash: try c.decode(String.self, forKey: .sessionHash),
            source: try c.decode(String.self, forKey: .source),
            declaredSource: try c.decodeIfPresent(String.self, forKey: .declaredSource),
            projectID: try c.decode(String.self, forKey: .projectID),
            projectLabel: try c.decode(String.self, forKey: .projectLabel),
            projectPath: try c.decodeIfPresent(String.self, forKey: .projectPath) ?? "",
            sessionPath: try c.decodeIfPresent(String.self, forKey: .sessionPath),
            sizeBytes: try c.decode(Int.self, forKey: .sizeBytes),
            discoveredAt: try c.decode(Date.self, forKey: .discoveredAt),
            state: try c.decode(QueueState.self, forKey: .state),
            reasonLabel: try c.decodeIfPresent(String.self, forKey: .reasonLabel),
            attempts: try c.decode(Int.self, forKey: .attempts),
            subagentCount: try c.decodeIfPresent(Int.self, forKey: .subagentCount),
            subagentsDropped: try c.decodeIfPresent(Int.self, forKey: .subagentsDropped),
            // `decodeIfPresent` IS THE CONTRACT HERE, not a tolerance for an
            // older daemon. A missing key must stay `nil` and must never
            // become `"unknown"`: `unknown` is a state the daemon really
            // sends, and an absent field is a contributor who has no
            // eligibility question at all.
            eligibility: try c.decodeIfPresent(String.self, forKey: .eligibility),
            eligibilityReason: try c.decodeIfPresent(String.self, forKey: .eligibilityReason),
            // Optional at the decoder for ONE reason only -- a daemon
            // predating the field -- and not for the reason `eligibility` is.
            // Every daemon that knows the field sends it on every entry, and
            // an absent value here still draws a sentence: see
            // `attestationMark`.
            attestation: try c.decodeIfPresent(String.self, forKey: .attestation),
            attestationReason: try c.decodeIfPresent(String.self, forKey: .attestationReason),
            // Optional for the same one reason: a daemon predating the
            // field. Absent stays nil and reads as "no certificate" at
            // `holdsCertificate`, never as an error and never as held.
            holdsCertificateRaw: try c.decodeIfPresent(Bool.self, forKey: .holdsCertificateRaw)
        )
    }
}

/// How a join attempt ended.
///
/// The refusal carries the daemon's **control name**, not a sentence: the
/// words are `TCNearAiEnroll`'s, from the shared table, and a model that
/// carried prose would be a second place those ten sentences live.
enum NearAiEnrollOutcome: Sendable, Equatable {
    case joined(NearAiEnrollment)
    case refused(String)
}

/// What `near_ai_account_enroll` answers when it succeeds.
///
/// The account is whatever the commons resolved the daemon's NEAR AI token
/// to -- this shell never sends one and never asserts one. `enrolled` is
/// decoded rather than assumed from the absence of an error: a success
/// response that did not say so is not one this shell should celebrate.
struct NearAiEnrollment: Decodable, Sendable, Equatable {
    let enrolled: Bool
    let tenantID: String
    let accountID: String
    let deviceKeyID: String
    /// `applied` or `not_applied`, only when a referral code was sent. Not
    /// shown at sign-up: Settings > Referrals says whether one is applied.
    var referral: String? = nil

    enum CodingKeys: String, CodingKey {
        case enrolled
        case tenantID = "tenant_id"
        case accountID = "account_id"
        case deviceKeyID = "device_key_id"
        case referral
    }

    init(enrolled: Bool, tenantID: String, accountID: String, deviceKeyID: String, referral: String? = nil) {
        self.enrolled = enrolled
        self.tenantID = tenantID
        self.accountID = accountID
        self.deviceKeyID = deviceKeyID
        self.referral = referral
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        enrolled = try c.decode(Bool.self, forKey: .enrolled)
        tenantID = try c.decode(String.self, forKey: .tenantID)
        accountID = try c.decode(String.self, forKey: .accountID)
        deviceKeyID = try c.decode(String.self, forKey: .deviceKeyID)
        // Never fails the enrolment it rides on.
        referral = try? c.decodeIfPresent(String.self, forKey: .referral)
    }
}

/// An extension rather than a member so that `PreviewSummary` keeps its
/// memberwise initializer, which the debug capture screens build fixtures
/// with. Written out so `redactionsDistinct` can be absent without failing
/// the whole preview: a daemon predating the field sends no such key.
extension PreviewSummary {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            tokenDistributionSummary: try c.decodeIfPresent(String.self, forKey: .tokenDistributionSummary),
            wouldSendBytes: try c.decode(Int.self, forKey: .wouldSendBytes),
            rawSessionBytes: try c.decode(Int.self, forKey: .rawSessionBytes),
            eventCount: try c.decode(Int.self, forKey: .eventCount),
            openingPrompt: try c.decode(String.self, forKey: .openingPrompt),
            redactions: try c.decode([String: Int].self, forKey: .redactions),
            redactionsDistinct:
                try c.decodeIfPresent([String: Int].self, forKey: .redactionsDistinct) ?? [:],
            piiLabelsPresent: try c.decode([String].self, forKey: .piiLabelsPresent),
            consentScopes: try c.decode([String].self, forKey: .consentScopes),
            residualRisk: try c.decode(String.self, forKey: .residualRisk),
            envelopeDigest: try c.decodeIfPresent(String.self, forKey: .envelopeDigest),
            enrolled: try c.decodeIfPresent(Bool.self, forKey: .enrolled) ?? false
        )
    }
}

/// An extension rather than a member so that `HistoryRecord` keeps its
/// memberwise initializer, which the debug capture screens and the
/// quarantine tests build fixtures with. Written out so `projectID` can be
/// absent -- records cached before the daemon carried it are still real
/// submissions, and failing them would empty the History screen rather than
/// degrade one row.
extension HistoryRecord {
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.init(
            submissionID: try c.decode(String.self, forKey: .submissionID),
            submittedAt: try c.decode(Date.self, forKey: .submittedAt),
            projectID: try c.decodeIfPresent(String.self, forKey: .projectID) ?? "",
            projectLabel: try c.decode(String.self, forKey: .projectLabel),
            source: try c.decode(String.self, forKey: .source),
            status: try c.decode(String.self, forKey: .status),
            consentScopes: try c.decode([String].self, forKey: .consentScopes),
            creditPointsPending: try c.decode(Double.self, forKey: .creditPointsPending),
            creditPointsFinal: try c.decodeIfPresent(Double.self, forKey: .creditPointsFinal),
            explanations: try c.decode([String].self, forKey: .explanations),
            lastRefreshedAt: try c.decodeIfPresent(Date.self, forKey: .lastRefreshedAt),
            previousAccount: try c.decodeIfPresent(Bool.self, forKey: .previousAccount) ?? false
        )
    }
}

struct TokenStorageView: Decodable, Equatable {
    let captureEnabled: Bool?
    let captureLabel: String?
    let captureConfirmation: String?
    /// Turning capture on asks first: the question's title and its confirm
    /// button, apart from the switch's own button (rule 4).
    let captureConfirmTitle: String?
    let captureConfirmLabel: String?
    let captureNotice: String?
    let stateLine: String
    let scopeNote: String
    let cleanupLabel: String
    /// Clean up's hover tip. Optional so an older daemon still decodes.
    /// Approved by the owner 2026-11-04 (Settings copy pass 2, P279).
    let cleanupTooltip: String?
    let discardLabel: String
    /// The discard confirmation's title: the full name the short button drops.
    let discardTitle: String?
    let discardConfirmation: String
    let cancelLabel: String
    let confirmLabel: String
    let failureLine: String
    enum CodingKeys: String, CodingKey {
        case captureEnabled = "capture_enabled", captureLabel = "capture_label", captureConfirmation = "capture_confirmation", captureNotice = "capture_notice"
        case captureConfirmTitle = "capture_confirm_title", captureConfirmLabel = "capture_confirm_label"
        case stateLine = "state_line", scopeNote = "scope_note", cleanupLabel = "cleanup_label"
        case cleanupTooltip = "cleanup_tooltip"
        case discardLabel = "discard_label", discardTitle = "discard_title", discardConfirmation = "discard_confirmation"
        case cancelLabel = "cancel_label", confirmLabel = "confirm_label", failureLine = "failure_line"
    }
}

struct HermesPackStatus: Decodable, Equatable, Sendable {
    let pluginInstalled: Bool
    let skillInstalled: Bool
    let soulPresent: Bool
    enum CodingKeys: String, CodingKey {
        case pluginInstalled = "plugin_installed"
        case skillInstalled = "skill_installed"
        case soulPresent = "soul_present"
    }
}

struct HermesDaemonStatus: Decodable, Equatable, Sendable {
    let binaryFound: Bool
    let hermesHome: String?
    let hermesHomeExists: Bool
    let configPath: String?
    let configExists: Bool
    let wired: Bool
    let profiles: [String]
    let pack: HermesPackStatus
    enum CodingKeys: String, CodingKey {
        case binaryFound = "binary_found"
        case hermesHome = "hermes_home"
        case hermesHomeExists = "hermes_home_exists"
        case configPath = "config_path"
        case configExists = "config_exists"
        case wired, profiles, pack
    }
}

struct HermesPluginInstallReport: Decodable, Equatable, Sendable {
    let targetDir: String
    let pluginPath: String
    let skillPath: String
    let soulPath: String?
    let soulWritten: Bool
    let soulSkippedExisting: Bool
    enum CodingKeys: String, CodingKey {
        case targetDir = "target_dir"
        case pluginPath = "plugin_path"
        case skillPath = "skill_path"
        case soulPath = "soul_path"
        case soulWritten = "soul_written"
        case soulSkippedExisting = "soul_skipped_existing"
    }
}
