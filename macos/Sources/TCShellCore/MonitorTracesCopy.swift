import Foundation

/// The glass monitor's Traces words, decoded from
/// `tc_monitor_traces_copy_json` (`preview_copy::monitor_traces_copy`).
///
/// Every property comes from the payload: the inspector's row labels, the
/// review's actions, and what the tab says when the core does not answer.
/// They were written in Swift (`MonitorWords`); the core now holds them so
/// no shell writes its own.
///
/// Decoding is here rather than in `TCBridge` so it can be tested without
/// linking the dylib; `TCBridgeTests` checks it against the real export.
public struct MonitorTracesCopy: Decodable, Equatable, Sendable {
    public let review: String
    public let tool: String
    public let folder: String
    public let started: String
    public let length: String
    public let prompts: String
    public let size: String
    public let sends: String
    public let marks: String
    public let unsure: String
    public let eligibility: String
    public let attestation: String
    public let held: String
    public let sample: String
    public let residualRisk: String
    public let personalInformation: String
    public let secondLookWaiting: String
    public let contribute: String
    public let keep: String
    public let dismiss: String
    public let undoContribute: String
    public let undoKeep: String
    public let coreUnreachable: String
    public let requestFailed: String
    /// A trace that has to go through the privacy check before it can be
    /// sent (`witness-review-required`). DRAFT.
    public let needsPrivacyCheck: String
    /// The privacy check did not answer in time or could not be reached
    /// (`witness_timeout`, `witness_unreachable`, `preview-timed-out`). DRAFT.
    public let privacyCheckNoAnswer: String
    /// Ron's plain Dismiss (#1146): the undo bar's, the Dismiss-session
    /// confirmation's and the review card's. Not `dismiss` ("Not this one").
    public let dismissAction: String
    /// Acknowledges every acknowledgeable notice above the tabs at once.
    public let dismissAll: String
    /// The arming offer's eyebrow.
    public let optionalAutomation: String
    /// Ron's #1146 inspector words (#1241), by the part that shows them.
    public let tree: MonitorTreeCopy
    public let counts: MonitorCountsCopy
    public let inspector: MonitorInspectorCopy
    public let summaryPanel: MonitorSummaryCopy
    public let sessionReview: MonitorSessionReviewCopy
    public let lookInside: MonitorLookInsideCopy
    public let undo: MonitorUndoCopy

    enum CodingKeys: String, CodingKey {
        case review, tool, folder, started, length, prompts, size, sends, marks, unsure
        case eligibility, attestation, held, sample
        case residualRisk = "residual_risk"
        case personalInformation = "personal_information"
        case secondLookWaiting = "second_look_waiting"
        case contribute, keep, dismiss
        case undoContribute = "undo_contribute"
        case undoKeep = "undo_keep"
        case coreUnreachable = "core_unreachable"
        case requestFailed = "request_failed"
        case needsPrivacyCheck = "needs_privacy_check"
        case privacyCheckNoAnswer = "privacy_check_no_answer"
        case dismissAction = "dismiss_action"
        case dismissAll = "dismiss_all"
        case optionalAutomation = "optional_automation"
        case tree, counts, inspector
        case summaryPanel = "summary_panel"
        case sessionReview = "session_review"
        case lookInside = "look_inside"
        case undo
    }

    /// The payload fields this shell decodes, by wire name.
    public static let consumedFields = [
        "review", "tool", "folder", "started", "length", "prompts", "size", "sends", "marks", "unsure",
        "eligibility", "attestation", "held", "sample", "residual_risk", "personal_information",
        "second_look_waiting", "contribute", "keep", "dismiss", "undo_contribute", "undo_keep", "core_unreachable", "request_failed",
        "needs_privacy_check", "privacy_check_no_answer",
        "dismiss_action", "dismiss_all", "optional_automation", "tree", "counts", "inspector", "summary_panel", "session_review",
        "look_inside", "undo",
    ]

    /// Each nested table's wire fields, by its wire name.
    public static let consumedTables: [String: [String]] = [
        "tree": MonitorTreeCopy.consumedFields,
        "counts": MonitorCountsCopy.consumedFields,
        "inspector": MonitorInspectorCopy.consumedFields,
        "summary_panel": MonitorSummaryCopy.consumedFields,
        "session_review": MonitorSessionReviewCopy.consumedFields,
        "look_inside": MonitorLookInsideCopy.consumedFields,
        "undo": MonitorUndoCopy.consumedFields,
    ]

    /// Decode the payload, or nil if it will not parse or a field is empty.
    public static func decode(fromJSON json: String?) -> MonitorTracesCopy? {
        guard let data = json?.data(using: .utf8),
            let copy = try? JSONDecoder().decode(MonitorTracesCopy.self, from: data)
        else {
            return nil
        }
        let words = [
            copy.review, copy.tool, copy.folder, copy.started, copy.length, copy.prompts, copy.size,
            copy.sends, copy.marks, copy.unsure, copy.eligibility, copy.attestation, copy.held, copy.sample,
            copy.residualRisk, copy.personalInformation, copy.secondLookWaiting,
            copy.contribute, copy.keep, copy.dismiss,
            copy.undoContribute, copy.undoKeep, copy.coreUnreachable, copy.requestFailed,
            copy.needsPrivacyCheck, copy.privacyCheckNoAnswer,
            copy.dismissAction, copy.dismissAll, copy.optionalAutomation,
        ]
        let tables: [Bool] = [
            copy.tree.isWhole, copy.counts.isWhole, copy.inspector.isWhole, copy.summaryPanel.isWhole,
            copy.sessionReview.isWhole, copy.lookInside.isWhole, copy.undo.isWhole,
        ]
        return words.contains(where: \.isEmpty) || tables.contains(false) ? nil : copy
    }

    /// What the tab says for a failed request: the core's line for a core
    /// that does not answer, or for one that refused. Never the error's own
    /// fixed label, which is for logs.
    ///
    /// A failure whose label has a line of its own says that line instead
    /// (`failureLine(for:)`), so a trace waiting on the privacy check, or a
    /// check that did not answer, is not reported as a generic failure.
    public func line(for error: DaemonDataError) -> String {
        if case .unreachable = error { return coreUnreachable }
        return failureLine(for: error) ?? requestFailed
    }

    /// The line for a preview or Submit failure whose label has one, or nil.
    /// Reads the daemon's fixed label: an IPC error's message, or a skipped
    /// approve's reason.
    public func failureLine(for error: DaemonDataError) -> String? {
        switch error {
        case .daemon(_, let message): return failureLine(forLabel: message)
        case .notApproved(let reason): return reason.flatMap(failureLine(forLabel:))
        default: return nil
        }
    }

    /// The same mapping as the core's `preview_copy::monitor_failure_line`.
    public func failureLine(forLabel label: String) -> String? {
        switch label {
        case "witness-review-required": return needsPrivacyCheck
        case "preview-timed-out", "witness_timeout", "witness_unreachable",
             "witness_classifier_unavailable", "witness_redaction_failed": return privacyCheckNoAnswer
        default: return nil
        }
    }
}

/// Ron's #1146 inspector words (#1241), nested in the monitor tables by the
/// part of the inspector that shows them. Decoded from
/// `preview_copy::Monitor*Copy`; every property comes from the payload and
/// none is written here. A `{name}` in a word is a hole the shell fills
/// (`FirstRunCopy.fill`) and adds nothing to.

/// A nested word table: decoded by wire name, and whole only when every
/// word in it is non-empty.
public protocol MonitorWordTable: Decodable, Equatable, Sendable {
    /// The payload fields this shell decodes, by wire name.
    static var consumedFields: [String] { get }
    /// The words the owner cut, by property name: each arrives "" and is
    /// drawn as nothing, so it does not make the table unwhole.
    static var ownerCut: Set<String> { get }
}

extension MonitorWordTable {
    public static var ownerCut: Set<String> { [] }

    /// Every word in the table, so a decode can refuse an empty one.
    var words: [String] { Mirror(reflecting: self).children.compactMap { $0.value as? String } }

    /// Whether every word is there: an empty one is a table this shell
    /// cannot render, never a blank label. An `ownerCut` word may be empty.
    var isWhole: Bool {
        !Mirror(reflecting: self).children.contains { child in
            guard let text = child.value as? String, text.isEmpty else { return false }
            return !Self.ownerCut.contains(child.label ?? "")
        }
    }
}

/// The Traces tree's rows and the Dismiss-session confirmation (`traces-tree.tsx`).
public struct MonitorTreeCopy: MonitorWordTable {
    public let treeLabel: String
    /// The heading above the tree, beside its order control.
    public let treeTitle: String
    public let readingQueue: String
    /// The Traces search: the button's name, the field's prompt, the clear
    /// button's name, and the line when nothing matches.
    public let search: String
    public let searchPrompt: String
    public let searchClear: String
    public let searchNone: String
    /// The History icon button's name, beside the order control.
    public let openHistory: String
    public let submit: String
    public let submitCount: String
    public let submitting: String
    public let submitTip: String
    public let submitTraceTip: String
    public let eligibleCount: String
    public let reviewing: String
    public let reviewTip: String
    public let ignoredFolder: String
    public let ignoreFolder: String
    /// The folder row menu's accessible name: the rule and Ignore.
    public let folderMenu: String
    public let watchFolder: String
    public let watchTool: String
    /// The Automatic switches: a folder row's (`{label}`), the tab's for
    /// every folder, and the line under the tab's.
    public let automaticFolder: String?
    public let automaticAll: String?
    public let automaticCount: String?
    /// The titles over the tree's columns while the Automatic switches show.
    public let columnFolders: String?
    /// `column_folders` in words for every computer but a Mac (owner,
    /// 2026-11-18). The Linux shell draws it; this shell decodes it so the
    /// export and the decoder agree, and draws `columnFolders`.
    public let columnFoldersComputer: String?
    public let columnSubmit: String?
    public let columnAutomatic: String?
    public let dismissSession: String
    public let dismissSessionTitle: String
    public let dismissSessionBody: String
    public let dismissSessionKeep: String
    public let dismissing: String
    public let dismissSessionFailed: String
    /// A session row's sub line after its size: dropped to fit, or waiting.
    public let sessionTrimmed: String
    public let sessionWaiting: String
    /// The mark on a folder's tile (`GlassToolTile`, via `glassFolderMark`).
    public let folderMark: String
    /// Under the bucket of sessions whose folder could not be resolved.
    public let unresolvedBucketNote: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case treeLabel = "tree_label"
        case treeTitle = "tree_title"
        case readingQueue = "reading_queue"
        case search
        case searchPrompt = "search_prompt"
        case searchClear = "search_clear"
        case searchNone = "search_none"
        case openHistory = "open_history"
        case submit
        case submitCount = "submit_count"
        case submitting
        case submitTip = "submit_tip"
        case submitTraceTip = "submit_trace_tip"
        case eligibleCount = "eligible_count"
        case reviewing
        case reviewTip = "review_tip"
        case ignoredFolder = "ignored_folder"
        case ignoreFolder = "ignore_folder"
        case folderMenu = "folder_menu"
        case watchFolder = "watch_folder"
        case watchTool = "watch_tool"
        case automaticFolder = "automatic_folder"
        case automaticAll = "automatic_all"
        case automaticCount = "automatic_count"
        case columnFolders = "column_folders"
        case columnFoldersComputer = "column_folders_computer"
        case columnSubmit = "column_submit"
        case columnAutomatic = "column_automatic"
        case dismissSession = "dismiss_session"
        case dismissSessionTitle = "dismiss_session_title"
        case dismissSessionBody = "dismiss_session_body"
        case dismissSessionKeep = "dismiss_session_keep"
        case dismissing
        case dismissSessionFailed = "dismiss_session_failed"
        case sessionTrimmed = "session_trimmed"
        case sessionWaiting = "session_waiting"
        case folderMark = "folder_mark"
        case unresolvedBucketNote = "unresolved_bucket_note"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// Counted lines the tree, the inspectors and the summary share. A singular is its own line.
public struct MonitorCountsCopy: MonitorWordTable {
    public let sessionsWaitingOne: String
    public let sessionsWaiting: String
    public let waitingCount: String
    public let contributedCount: String
    public let projectCountOne: String
    public let projectCount: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case sessionsWaitingOne = "sessions_waiting_one"
        case sessionsWaiting = "sessions_waiting"
        case waitingCount = "waiting_count"
        case contributedCount = "contributed_count"
        case projectCountOne = "project_count_one"
        case projectCount = "project_count"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// The tool, folder and session inspectors' headings, and Submit-all-as's sentence.
public struct MonitorInspectorCopy: MonitorWordTable {
    public let decisions: String
    public let notSet: String
    public let sessionsFolder: String
    public let project: String
    /// The folder inspector's first section's title (owner, 2026-10-19).
    public let projectDetails: String
    public let projectOf: String
    public let sessionOf: String
    public let path: String
    public let contributionRule: String
    public let noRule: String
    public let applyOutcomeOne: String
    public let applyOutcome: String
    public let cancel: String
    /// The folder inspector's Decisions card: what is waiting there, and
    /// Submit all with its eligible count.
    public let waitingSessionsOne: String
    public let waitingSessions: String
    public let submitAllEligible: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case decisions
        case notSet = "not_set"
        case sessionsFolder = "sessions_folder"
        case project
        case projectDetails = "project_details"
        case projectOf = "project_of"
        case sessionOf = "session_of"
        case path
        case contributionRule = "contribution_rule"
        case noRule = "no_rule"
        case applyOutcomeOne = "apply_outcome_one"
        case applyOutcome = "apply_outcome"
        case cancel
        case waitingSessionsOne = "waiting_sessions_one"
        case waitingSessions = "waiting_sessions"
        case submitAllEligible = "submit_all_eligible"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// The summary inspector shown when nothing is selected.
public struct MonitorSummaryCopy: MonitorWordTable {
    public let toolsWatched: String
    public let waitingForYou: String
    public let worthASecondLook: String
    public let statistics: String
    public let topProjects: String
    public let topTools: String
    public let noLongerWaiting: String
    public let noLongerWaitingScope: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case toolsWatched = "tools_watched"
        case waitingForYou = "waiting_for_you"
        case worthASecondLook = "worth_a_second_look"
        case statistics
        case topProjects = "top_projects"
        case topTools = "top_tools"
        case noLongerWaiting = "no_longer_waiting"
        case noLongerWaitingScope = "no_longer_waiting_scope"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// The session review card (Ron's `WaitingReview`). The verdict and correction words are `ContributorDisclosureCopy.outcome`.
public struct MonitorSessionReviewCopy: MonitorWordTable {
    public let eyebrow: String
    public let heading: String
    public let enrolled: String
    public let notEnrolled: String
    public let noOpeningPrompt: String
    public let redactedPayload: String
    public let events: String
    public let buildingPreview: String
    public let cannotShowTitle: String
    public let cannotShowBody: String
    public let preparingRedactions: String
    public let redactionsUnavailable: String
    public let removed: String
    public let nothingRemoved: String
    public let stillPresent: String
    public let residualUnavailable: String
    public let residualLoading: String
    public let consentScopes: String
    public let eligibilityFailed: String
    public let eligibilityChecking: String
    public let outcomeUnavailable: String
    public let outcomeLoading: String
    public let lookInside: String
    public let traceDetails: String
    public let enrollToApprove: String
    public let notEligible: String
    public let checkingEligibility: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case eyebrow
        case heading
        case enrolled
        case notEnrolled = "not_enrolled"
        case noOpeningPrompt = "no_opening_prompt"
        case redactedPayload = "redacted_payload"
        case events
        case buildingPreview = "building_preview"
        case cannotShowTitle = "cannot_show_title"
        case cannotShowBody = "cannot_show_body"
        case preparingRedactions = "preparing_redactions"
        case redactionsUnavailable = "redactions_unavailable"
        case removed
        case nothingRemoved = "nothing_removed"
        case stillPresent = "still_present"
        case residualUnavailable = "residual_unavailable"
        case residualLoading = "residual_loading"
        case consentScopes = "consent_scopes"
        case eligibilityFailed = "eligibility_failed"
        case eligibilityChecking = "eligibility_checking"
        case outcomeUnavailable = "outcome_unavailable"
        case outcomeLoading = "outcome_loading"
        case lookInside = "look_inside"
        case traceDetails = "trace_details"
        case enrollToApprove = "enroll_to_approve"
        case notEligible = "not_eligible"
        case checkingEligibility = "checking_eligibility"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// Look inside, read-only (Ron's `PreviewInspector`), with the native review actions and the witness consent line.
public struct MonitorLookInsideCopy: MonitorWordTable {
    public let eyebrow: String
    public let title: String
    public let description: String
    public let wouldSend: String
    public let onDisk: String
    public let loadTranscript: String
    public let loadingTranscript: String
    public let searchOriginal: String
    public let turnIndex: String
    public let transcriptCaption: String
    public let loadMore: String
    /// The caption beside Load more; `{size}`: what is left to load.
    public let loadMoreRemaining: String
    public let addTurnSeparators: String
    public let searchCaption: String
    public let searchLabel: String
    public let searchPlaceholder: String
    public let checkCount: String
    public let originalMatchOne: String
    public let originalMatches: String
    /// The Search tab's answers for a single match; absent from an older core.
    public let searchOneRemoved: String?
    public let searchOneRemains: String?
    public let turnsNeedFullRead: String
    public let loadTurnIndex: String
    public let turnIndexEyebrow: String
    public let turnEvent: String
    public let turnBytes: String
    public let close: String
    public let nativeReview: String
    public let nativeReviewCaption: String
    public let prepareAdmission: String
    public let requestWitnessReview: String
    public let witnessConfirmLine: String
    public let witnessConfirmLabel: String
    public let witnessReviewing: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case eyebrow
        case title
        case description
        case wouldSend = "would_send"
        case onDisk = "on_disk"
        case loadTranscript = "load_transcript"
        case loadingTranscript = "loading_transcript"
        case searchOriginal = "search_original"
        case turnIndex = "turn_index"
        case transcriptCaption = "transcript_caption"
        case loadMore = "load_more"
        case loadMoreRemaining = "load_more_remaining"
        case addTurnSeparators = "add_turn_separators"
        case searchCaption = "search_caption"
        case searchLabel = "search_label"
        case searchPlaceholder = "search_placeholder"
        case checkCount = "check_count"
        case originalMatchOne = "original_match_one"
        case originalMatches = "original_matches"
        case searchOneRemoved = "search_one_removed"
        case searchOneRemains = "search_one_remains"
        case turnsNeedFullRead = "turns_need_full_read"
        case loadTurnIndex = "load_turn_index"
        case turnIndexEyebrow = "turn_index_eyebrow"
        case turnEvent = "turn_event"
        case turnBytes = "turn_bytes"
        case close
        case nativeReview = "native_review"
        case nativeReviewCaption = "native_review_caption"
        case prepareAdmission = "prepare_admission"
        case requestWitnessReview = "request_witness_review"
        case witnessConfirmLine = "witness_confirm_line"
        case witnessConfirmLabel = "witness_confirm_label"
        case witnessReviewing = "witness_reviewing"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// The undo bar after an approve (Ron's `UndoBar`). Undo itself is `MonitorTracesCopy.undoContribute`.
public struct MonitorUndoCopy: MonitorWordTable {
    public let approvalSaved: String
    public let approved: String
    public let unavailable: String
    public let within: String
    public let mayHaveStarted: String
    public let heldForReviewOne: String
    public let heldForReview: String
    public let undoing: String
    /// The core did not answer an Undo, so nothing is known about it.
    public let unconfirmed: String
    /// "Data redaction has begun.": said once per app run, under the first
    /// Submit a person makes that goes to the privacy witness. See
    /// `RedactionBegunNotice`.
    public let redactionBegun: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case approvalSaved = "approval_saved"
        case approved
        case unavailable
        case within
        case mayHaveStarted = "may_have_started"
        case heldForReviewOne = "held_for_review_one"
        case heldForReview = "held_for_review"
        case undoing
        case unconfirmed
        case redactionBegun = "redaction_begun"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// The queue's safeguards panel labels that `HealthCopy` and the routing copy do not already hold.
public struct MonitorSafeguardsCopy: MonitorWordTable {
    public let eyebrow: String
    public let heading: String
    public let inferenceRouting: String
    public let daemonOwned: String
    public let rowsUnavailableOne: String
    public let rowsUnavailable: String
    public let capacityUnreadable: String
    public let routingNotDeclared: String
    public let routingAwaitingRows: String
    public let routingRowsSeen: String
    public let routingTokenUnreadable: String
    public let routingUnknown: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case eyebrow
        case heading
        case inferenceRouting = "inference_routing"
        case daemonOwned = "daemon_owned"
        case rowsUnavailableOne = "rows_unavailable_one"
        case rowsUnavailable = "rows_unavailable"
        case capacityUnreadable = "capacity_unreadable"
        case routingNotDeclared = "routing_not_declared"
        case routingAwaitingRows = "routing_awaiting_rows"
        case routingRowsSeen = "routing_rows_seen"
        case routingTokenUnreadable = "routing_token_unreadable"
        case routingUnknown = "routing_unknown"
    }

    /// The routing cell's short label for `routing.state` (#1146
    /// `routingLabel`): a state this build does not know is Unknown.
    public func routingLabel(_ state: String?) -> String {
        switch state {
        case "not_declared": routingNotDeclared
        case "awaiting_rows": routingAwaitingRows
        case "rows_seen": routingRowsSeen
        case "token_unreadable": routingTokenUnreadable
        default: routingUnknown
        }
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// History's refresh and account sign-in controls: the controls Ron's
/// #1146 `history-refresh-control.tsx` and `account-sign-in-control.tsx`
/// draw, in the core's native words rather than his.
public struct MonitorHistoryActionsCopy: MonitorWordTable {
    public let requestRefresh: String
    public let requesting: String
    public let refreshRequested: String
    public let refreshFailed: String
    public let checkingAccount: String
    public let signInToWithdraw: String
    public let waitingForSignIn: String
    public let completeSignIn: String
    public let signInInactive: String
    public let signInUnverified: String
    public let signInFailed: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case requestRefresh = "request_refresh"
        case requesting
        case refreshRequested = "refresh_requested"
        case refreshFailed = "refresh_failed"
        case checkingAccount = "checking_account"
        case signInToWithdraw = "sign_in_to_withdraw"
        case waitingForSignIn = "waiting_for_sign_in"
        case completeSignIn = "complete_sign_in"
        case signInInactive = "sign_in_inactive"
        case signInUnverified = "sign_in_unverified"
        case signInFailed = "sign_in_failed"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }
}

/// Ron's #1146 words for the monitor's toolbar, the Traces graph's focus
/// button, Home and History (`preview_copy::MonitorShellCopy`; owner
/// ruling, 2026-10-06). Numbers are `{name}` holes; a singular is its own
/// line.
public struct MonitorShellCopy: MonitorWordTable {
    public let showGraph: String
    public let hideGraph: String
    public let showMap: String
    public let hideMap: String
    public let showInspector: String
    public let hideInspector: String
    public let focusNeedsSelection: String
    public let focusWholeMap: String
    public let focusTool: String
    public let backToHome: String
    public let watchingToolsOne: String
    public let watchingTools: String
    public let waitingForYouOne: String
    public let waitingForYou: String
    public let worthASecondLook: String
    public let nothingWaiting: String
    public let nothingContributed: String
    public let creditPendingAmount: String
    public let filterAll: String
    public let filterAccepted: String
    public let filterSubmitted: String
    public let filterQuarantined: String
    public let filterWithdrawn: String
    public let historyEmpty: String
    public let historyFilterEmpty: String
    public let open: String
    public let pauseWatcher: String
    public let resumeWatcher: String
    public let pauseHour: String
    public let pauseMorning: String
    public let pauseUntilResumed: String
    public let startAtLogin: String
    public let projectsEmpty: String
    public let changesHeading: String
    public let tabHome: String
    public let tabInference: String
    public let tabTraces: String
    public let tabsLabel: String
    public let mapViewsLabel: String
    public let settingsRefresh: String
    /// Each Settings card's re-read button's accessible name and tooltip.
    public let settingsRefreshDesktop: String
    public let settingsRefreshUses: String
    /// Startup's updates card.
    public let updatesEyebrow: String
    public let consentEyebrow: String
    public let desktopEyebrow: String
    public let desktopTitle: String
    public let watcherEyebrow: String
    public let watcherTitle: String
    public let watcherWatching: String
    public let watcherPaused: String
    /// Approved 2026-10-07.
    public let watcherCaption: String
    public let connectionReady: String
    public let connectionLocalOnly: String
    /// The expander a popover notice folds its explanations behind (owner,
    /// 2026-10-19). Approved 2026-10-19.
    public let noticeDetails: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case showGraph = "show_graph"
        case hideGraph = "hide_graph"
        case showMap = "show_map"
        case hideMap = "hide_map"
        case showInspector = "show_inspector"
        case hideInspector = "hide_inspector"
        case focusNeedsSelection = "focus_needs_selection"
        case focusWholeMap = "focus_whole_map"
        case focusTool = "focus_tool"
        case backToHome = "back_to_home"
        case watchingToolsOne = "watching_tools_one"
        case watchingTools = "watching_tools"
        case waitingForYouOne = "waiting_for_you_one"
        case waitingForYou = "waiting_for_you"
        case worthASecondLook = "worth_a_second_look"
        case nothingWaiting = "nothing_waiting"
        case nothingContributed = "nothing_contributed"
        case creditPendingAmount = "credit_pending_amount"
        case filterAll = "filter_all"
        case filterAccepted = "filter_accepted"
        case filterSubmitted = "filter_submitted"
        case filterQuarantined = "filter_quarantined"
        case filterWithdrawn = "filter_withdrawn"
        case historyEmpty = "history_empty"
        case historyFilterEmpty = "history_filter_empty"
        case open
        case pauseWatcher = "pause_watcher"
        case resumeWatcher = "resume_watcher"
        case pauseHour = "pause_hour"
        case pauseMorning = "pause_morning"
        case pauseUntilResumed = "pause_until_resumed"
        case startAtLogin = "start_at_login"
        case projectsEmpty = "projects_empty"
        case changesHeading = "changes_heading"
        case tabHome = "tab_home"
        case tabInference = "tab_inference"
        case tabTraces = "tab_traces"
        case tabsLabel = "tabs_label"
        case mapViewsLabel = "map_views_label"
        case settingsRefresh = "settings_refresh"
        case settingsRefreshDesktop = "settings_refresh_desktop"
        case settingsRefreshUses = "settings_refresh_uses"
        case updatesEyebrow = "updates_eyebrow"
        case consentEyebrow = "consent_eyebrow"
        case desktopEyebrow = "desktop_eyebrow"
        case desktopTitle = "desktop_title"
        case watcherEyebrow = "watcher_eyebrow"
        case watcherTitle = "watcher_title"
        case watcherWatching = "watcher_watching"
        case watcherPaused = "watcher_paused"
        case watcherCaption = "watcher_caption"
        case connectionReady = "connection_ready"
        case connectionLocalOnly = "connection_local_only"
        case noticeDetails = "notice_details"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }

    /// Settings' consent and watcher eyebrows, cut by the owner
    /// 2026-11-04 (Settings copy pass 2, P140, P79): each arrives "".
    public static var ownerCut: Set<String> { ["consentEyebrow", "watcherEyebrow"] }

    /// Watching N tools: the singular is its own line.
    public func watching(tools: Int) -> String {
        tools == 1 ? watchingToolsOne : watchingTools.replacingOccurrences(of: "{count}", with: String(tools))
    }

    /// Home's second status line: sessions waiting, or nothing waiting.
    public func waiting(_ waiting: Int) -> String {
        guard waiting > 0 else { return nothingWaiting }
        return waiting == 1
            ? waitingForYouOne : waitingForYou.replacingOccurrences(of: "{count}", with: String(waiting))
    }

    /// The focus button's tip: select first, back to the whole map, or
    /// show the selected tool.
    public func focusTip(tool: String?, focused: Bool) -> String {
        guard let tool else { return focusNeedsSelection }
        return focused ? focusWholeMap : focusTool.replacingOccurrences(of: "{tool}", with: tool)
    }
}

/// Ron's #1146 Home and History structure words
/// (`preview_copy::MonitorHomeHistoryCopy`): Home's Missions card,
/// History's headings, project groups, rows, community panel and credit
/// record. A singular is its own line; numbers are `{name}` holes.
public struct MonitorHomeHistoryCopy: MonitorWordTable {
    public let draftsTag: String
    public let noMissionDrafts: String
    public let sourcesOne: String
    public let sources: String
    public let missionCatalogue: String
    public let historyDescription: String
    /// Home's Missions, Insights and mission catalogue card subtitles.
    public let missionsSubtitle: String
    public let insightsSubtitle: String
    public let catalogueSubtitle: String
    /// Home's Uncontributed tile, Credit tile delta, Insights promotion and
    /// NEAR AI campaign card (owner, 2026-10-12).
    public let uncontributed: String
    public let uncontributedSize: String
    public let uncontributedEstimate: String
    /// Home's section titles, and the Private AI section's line while
    /// NEAR AI is signed out (owner, 2026-10-20).
    public let sectionPrivateAI: String
    public let sectionTraces: String
    public let sectionAccount: String
    public let privateAISignIn: String
    /// Beside the Account heading while its figures wait on a sign-in
    /// (owner, 2026-11-02).
    public let accountNoData: String
    /// Home's Traces hero: its title and way into Traces (owner,
    /// 2026-10-28; no line under the title since 2026-11-02).
    public let tracesHeroTitle: String
    public let tracesHeroAction: String
    /// The hero's three steps, each a title over one line (owner,
    /// 2026-10-29).
    public let tracesHeroStepContribute: String
    public let tracesHeroStepContributeDetail: String
    public let tracesHeroStepEarn: String
    public let tracesHeroStepEarnDetail: String
    public let tracesHeroStepUse: String
    public let tracesHeroStepUseDetail: String
    /// Under the hero while Train coding models is off (owner, 2026-11-05).
    public let noCreditBody: String
    public let noCreditOpenSettings: String
    /// Home's summary line (owner request 2026-12-21), `{count}` the traces
    /// shared; the pending forms while credit waits to settle. Approved by
    /// the owner 2026-12-21.
    public let summaryShared: String
    public let summarySharedOne: String
    public let summarySharedPending: String
    public let summarySharedPendingOne: String
    /// Home's Credit earned tile: the account's whole total, `{amount}`
    /// (product owner, 2026-10-29).
    public let creditAccountTotal: String
    public let insightsToday: String
    public let insightsTeaser: String
    public let campaignEyebrow: String
    public let campaignTitle: String
    public let campaignBody: String
    public let campaignAction: String
    public let missionsAction: String
    public let insightsAction: String
    public let promotionsTitle: String
    public let promotionsToggle: String
    public let promotionsCaption: String
    public let creditIconAnimationTitle: String
    public let creditIconAnimationToggle: String
    public let creditIconAnimationCaption: String
    public let submissions: String
    public let contributionHistory: String
    public let readingHistory: String
    public let filterLabel: String
    public let project: String
    public let recordsOne: String
    public let records: String
    public let statusLine: String
    public let rowCredit: String
    /// A decided row that earned no credit, around the reason's words.
    public let rowNoCredit: String
    public let heldCountOne: String
    public let heldCount: String
    public let publicStanding: String
    public let noveltyCredit: String
    public let acceptedInWindow: String
    public let acceptRate: String
    public let analyticsWithheld: String
    public let creditRecord: String
    public let aboutCredit: String
    public let aboutCreditBody: String
    public let stillBeingScored: String
    public let notSynced: String

    enum CodingKeys: String, CodingKey, CaseIterable {
        case draftsTag = "drafts_tag"
        case noMissionDrafts = "no_mission_drafts"
        case sourcesOne = "sources_one"
        case sources
        case missionCatalogue = "mission_catalogue"
        case historyDescription = "history_description"
        case missionsSubtitle = "missions_subtitle"
        case insightsSubtitle = "insights_subtitle"
        case catalogueSubtitle = "catalogue_subtitle"
        case uncontributed
        case uncontributedSize = "uncontributed_size"
        case uncontributedEstimate = "uncontributed_estimate"
        case sectionPrivateAI = "section_private_ai"
        case sectionTraces = "section_traces"
        case sectionAccount = "section_account"
        case privateAISignIn = "private_ai_sign_in"
        case accountNoData = "account_no_data"
        case tracesHeroTitle = "traces_hero_title"
        case tracesHeroAction = "traces_hero_action"
        case tracesHeroStepContribute = "traces_hero_step_contribute"
        case tracesHeroStepContributeDetail = "traces_hero_step_contribute_detail"
        case tracesHeroStepEarn = "traces_hero_step_earn"
        case tracesHeroStepEarnDetail = "traces_hero_step_earn_detail"
        case tracesHeroStepUse = "traces_hero_step_use"
        case tracesHeroStepUseDetail = "traces_hero_step_use_detail"
        case noCreditBody = "no_credit_body"
        case noCreditOpenSettings = "no_credit_open_settings"
        case summaryShared = "summary_shared"
        case summarySharedOne = "summary_shared_one"
        case summarySharedPending = "summary_shared_pending"
        case summarySharedPendingOne = "summary_shared_pending_one"
        case creditAccountTotal = "credit_account_total"
        case insightsToday = "insights_today"
        case insightsTeaser = "insights_teaser"
        case campaignEyebrow = "campaign_eyebrow"
        case campaignTitle = "campaign_title"
        case campaignBody = "campaign_body"
        case campaignAction = "campaign_action"
        case missionsAction = "missions_action"
        case insightsAction = "insights_action"
        case promotionsTitle = "promotions_title"
        case promotionsToggle = "promotions_toggle"
        case promotionsCaption = "promotions_caption"
        case creditIconAnimationTitle = "credit_icon_animation_title"
        case creditIconAnimationToggle = "credit_icon_animation_toggle"
        case creditIconAnimationCaption = "credit_icon_animation_caption"
        case submissions
        case contributionHistory = "contribution_history"
        case readingHistory = "reading_history"
        case filterLabel = "filter_label"
        case project
        case recordsOne = "records_one"
        case records
        case statusLine = "status_line"
        case rowCredit = "row_credit"
        case rowNoCredit = "row_no_credit"
        case heldCountOne = "held_count_one"
        case heldCount = "held_count"
        case publicStanding = "public_standing"
        case noveltyCredit = "novelty_credit"
        case acceptedInWindow = "accepted_in_window"
        case acceptRate = "accept_rate"
        case analyticsWithheld = "analytics_withheld"
        case creditRecord = "credit_record"
        case aboutCredit = "about_credit"
        case aboutCreditBody = "about_credit_body"
        case stillBeingScored = "still_being_scored"
        case notSynced = "not_synced"
    }

    public static var consumedFields: [String] { CodingKeys.allCases.map(\.rawValue) }

    /// A draft's declared sources: the singular is its own line.
    public func sources(_ count: Int) -> String {
        count == 1 ? sourcesOne : sources.replacingOccurrences(of: "{count}", with: String(count))
    }

    /// A project group's record count.
    public func records(_ count: Int) -> String {
        count == 1 ? recordsOne : records.replacingOccurrences(of: "{count}", with: String(count))
    }

    /// The privacy review card's heading.
    public func held(_ count: Int) -> String {
        count == 1 ? heldCountOne : heldCount.replacingOccurrences(of: "{count}", with: String(count))
    }

    /// A row's status line, around History's status word.
    public func status(_ label: String) -> String {
        statusLine.replacingOccurrences(of: "{label}", with: label)
    }

    /// A row's settled credit, around its figure.
    public func credit(_ amount: String) -> String {
        rowCredit.replacingOccurrences(of: "{amount}", with: amount)
    }

    /// A decided row's no-credit line, around the reason's words.
    public func noCredit(_ reason: String) -> String {
        rowNoCredit.replacingOccurrences(of: "{label}", with: reason)
    }

    /// Home's summary line: the traces shared and, while credit waits to
    /// settle, that it is pending. Nil before the count is known; zero
    /// shared says nothing, as there is nothing to sum up.
    public func summary(shared: Int?, pending: Bool) -> String? {
        guard let shared, shared > 0 else { return nil }
        if shared == 1 { return pending ? summarySharedPendingOne : summarySharedOne }
        let template = pending ? summarySharedPending : summaryShared
        return template.replacingOccurrences(of: "{count}", with: shared.formatted())
    }

    /// The community panel's accepted cell, around the commons' window.
    public func accepted(window: String) -> String {
        acceptedInWindow.replacingOccurrences(of: "{label}", with: window)
    }
}
