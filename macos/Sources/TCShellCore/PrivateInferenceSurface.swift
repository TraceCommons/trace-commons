import Foundation

/// Every fixed sentence on the private-inference offer and settings card.
///
/// A pure `Decodable` view of `tc_private_inference_copy`'s payload. No
/// property has a default: a payload missing a field is refused whole rather
/// than rendered with a blank where a sentence should be, and on this surface
/// the blank could be the sentence about what turning the switch on exposes.
public struct PrivateInferenceCopy: Decodable, Equatable, Sendable {
    /// The switcher label for the top-level destination, from the Rust.
    public let destination: String
    /// The line under the destination's title, from the Rust.
    public let subtitle: String
    /// Said after `subtitle` only while NEAR AI answers calls (`running`).
    public let subtitleCredit: String
    public let offerTitle: String
    public let offerWhat: String
    public let offerExposure: String
    /// `offerExposure` in one line, shown on the offer card with its first
    /// paragraph while the rest waits behind `offerLearnMore`.
    public let offerExposureShort: String
    /// The offer notice's own lines (owner, 2026-11-02): its opening line,
    /// the shared-machine fact the short exposure line leaves out, and the
    /// local log, the last two behind its Details.
    public let offerWhatShort: String
    public let offerExposureShared: String
    public let offerLogged: String
    /// The offer card's link to the rest of its paragraphs.
    public let offerLearnMore: String
    public let offerNoRepoint: String
    public let offerAccept: String
    public let offerDecline: String
    public let offerAskedOnce: String
    public let settingsTitle: String
    public let settingsToggle: String
    public let settingsAppliesAtOnce: String
    public let stateUnreported: String
    public let stateUnknown: String
    public let stateStopping: String
    public let stateOff: String
    public let stateRunning: String
    public let stateRunningNoBackends: String
    public let stateRunningAnsweredElsewhere: String
    public let stateRunningDestinationUnknown: String
    public let stateRunningElsewhere: String
    public let statePortInUse: String
    public let stateStartFailed: String
    public let stateCrashed: String
    public let writeUnconfirmed: String
    public let settingsMoved: String
    public let trayTurnOff: String
    public let trayOpenToTurnOn: String
    /// The heading over the list of tools found on this computer.
    public let harnessesTitle: String
    /// The line under that heading, qualifying what the list is. Cut by the
    /// owner 2026-11-04 (Settings copy pass 2, P177): arrives "", drawn as
    /// no line.
    public let harnessesWhat: String
    /// The tooltip on the tools heading.
    /// Approved by the owner 2026-11-04 (Settings copy pass 2, P177).
    public let harnessesPrecedenceTooltip: String
    /// What the amount `HarnessSurface.spendSentence` names does and does
    /// not cover. Drawn beside that sentence and only when it is drawn.
    public let harnessesSpendScope: String
    public let harnessNotConnected: String
    public let harnessConnectedNothingSeen: String
    /// The only per-harness state that means a call was answered.
    public let harnessAnswering: String
    public let harnessConnect: String
    /// Connects every tool that can still be connected, after one preview
    /// of every change (owner request 2026-12-21).
    public let harnessConnectAll: String
    /// The heading over that one preview.
    public let harnessPreviewAllTitle: String
    public let harnessDisconnect: String
    public let harnessPreviewTitle: String
    public let harnessPreviewConfirm: String
    public let harnessPreviewCancel: String
    /// A slot already in use, reported and never offered.
    public let harnessSlotTaken: String
    public let harnessNeedsRestart: String
    public let harnessesNoneFound: String
    /// A file that could not be read, refused rather than rewritten.
    public let harnessUnreadableConfig: String
    /// A tool this app could not find on this computer.
    ///
    /// Rendered INSTEAD of `harnessNotConnected` and never beside it: that
    /// sentence says a tool's own settings still send its calls wherever they
    /// went before, which is a claim about the settings of something that is
    /// not on this computer.
    public let harnessNotInstalled: String
    public let harnessPlanNothingToChange: String
    public let harnessPlanEntryUnusable: String
    public let harnessPlanNoConfigPath: String

    /// The heading over the sign-in card.
    /// Enrolling this device with the NEAR AI login a contributor already
    /// has, instead of a NEAR wallet. Both paths are offered; neither is
    /// removed. The ten refusals are the daemon's own control names and each
    /// says its own thing -- the three that refuse before anything is spent
    /// especially, since a contributor told the wrong one debugs the wrong
    /// thing.
    public let nearAiEnrollTitle: String
    public let nearAiEnrollWhat: String
    public let nearAiEnrollAction: String
    public let nearAiEnrollNeedsLogin: String
    public let nearAiEnrollWorking: String
    public let nearAiEnrollDone: String
    public let accountContributionRefresh: String?
    public let accountContributionChecking: String?
    public let accountContributionUnavailable: String?
    public let accountContributionPendingCredit: String?
    public let accountContributionHeading: String?
    public let accountContributionRefreshAction: String?
    public let accountContributionInviteCode: String?
    public let accountContributionRedeemAction: String?
    public let nearAiEnrollAlreadyEnrolled: String
    public let nearAiEnrollNoSession: String
    public let nearAiEnrollEndpointRefused: String
    public let nearAiEnrollTokenUnavailable: String
    public let nearAiEnrollStartFailed: String
    public let nearAiEnrollCommonsUnreachable: String
    public let nearAiEnrollCommonsUnsupported: String
    public let nearAiEnrollInvalid: String
    public let nearAiEnrollVerificationFailed: String
    public let nearAiEnrollUnavailable: String
    public let credentialTitle: String
    /// What holding a key of one's own changes about this destination.
    public let credentialWhat: String
    public let credentialProviderLabel: String
    public let credentialProviderGithub: String
    public let credentialProviderGoogle: String
    public let credentialProviderNear: String
    public let credentialWalletNotice: String
    /// The three consequences of pressing Obtain: a browser opens, the
    /// contributor signs in with a company that is not this app, and a key
    /// is minted and kept here.
    ///
    /// Drawn WHEREVER Obtain is offered, and never separated from it. The
    /// button is the only control on this shell that opens a browser and
    /// mints something at a third party, and a contributor who pressed it
    /// having read only its label was not told what they agreed to.
    public let credentialCost: String
    public let credentialObtain: String
    /// The tooltip on the Sign in button.
    /// Approved by the owner 2026-11-04 (Settings copy pass 2, P3).
    public let signInTooltip: String
    public let credentialCancel: String
    public let credentialForget: String
    /// What forgetting does: the key leaves this computer and is revoked at
    /// NEAR AI. Drawn WHEREVER Forget is offered.
    public let credentialForgetExplains: String
    /// Drawn only after a forget that answered `removed: true, revoked:
    /// false`: the revoke at NEAR AI did not happen, and the contributor can
    /// delete the key there. See `CredentialSurface.forgetLeftKeyAtService`.
    public let credentialForgetNotRevoked: String
    /// After an unenroll that could not clear the NEAR AI sign-in
    /// (`near_ai_cleared: false`): it is still on this Mac, and Forget in
    /// Private AI removes it.
    public let nearAiStillSignedIn: String
    /// The button behind `migration_available`, and the sentence drawn beside
    /// it: moving copies the sign-in out of the login keychain, and macOS may
    /// ask for the login password once to allow that.
    public let credentialMigrate: String
    public let credentialMigrateExplains: String
    public let credentialAbsent: String
    public let credentialObtaining: String
    public let credentialFailed: String
    public let credentialCancelled: String
    public let credentialPresent: String
    /// A state label this build has never heard of.
    ///
    /// Its own sentence, and it must never degrade to `credentialAbsent`:
    /// that is a claim about what this machine holds, and a contributor who
    /// already has a key would read it as an invitation to mint a second one
    /// in their own account that nothing here would ever mention again.
    public let credentialUnknown: String
    /// A daemon that does not answer the question at all. Distinct from
    /// `credentialUnknown` for the same reason and by the same rule.
    public let credentialUnreported: String
    /// Why a connect control is not on offer. Drawn from
    /// `tc_harness_credential_notice` and never from this shell's own
    /// reading of a `destination_credentialed` field.
    public let harnessNeedsCredential: String

    /// The four `eligibility` states a queue entry can carry.
    ///
    /// Never picked by a `switch` here: the sentence for a state comes back
    /// from `tc_contribution_eligibility_line`, and these are carried so a
    /// test can pin what that table answered against the set this build was
    /// compiled with. `eligibilityUnknown` is the one an unfamiliar state
    /// reaches, and it must never degrade into an ineligibility.
    public let eligibilityEligible: String
    public let eligibilityIneligiblePermanent: String
    public let eligibilityIneligibleConfiguration: String
    public let eligibilityUnknown: String
    /// The thirteen `eligibility_reason` labels, in the order the Rust
    /// declares them. An `eligible` row carries no reason at all, and an
    /// unfamiliar one renders nothing rather than borrowing one of these.
    public let eligibilityReasonNoCall: String
    public let eligibilityReasonCaptureOff: String
    public let eligibilityReasonDigestAbsent: String
    public let eligibilityReasonUpstreamIdAbsent: String
    public let eligibilityReasonDigestMismatch: String
    public let eligibilityReasonReferenceMalformed: String
    public let eligibilityReasonBodiesUnreadable: String
    public let eligibilityReasonBodyNotUtf8: String
    public let eligibilityReasonBodyTooLarge: String
    public let eligibilityReasonEvidenceCaptureOff: String
    public let eligibilityReasonMarkerAbsent: String
    public let eligibilityReasonRequestMalformed: String
    public let eligibilityReasonReceiptUnavailable: String
    public let eligibilityReasonReceiptNotIssued: String

    /// The four `attestation` marks a queue entry can carry, and the thirteen
    /// `attestation_reason` sentences.
    ///
    /// Separate sentences from the `eligibility*` fields above over the SAME
    /// thirteen reason labels. Five of the eligibility sentences say the
    /// session cannot be sent, which is true for an evidence-admitted
    /// contributor and false for an invited one, whose session sends
    /// perfectly well and merely arrives without a copy of its call. Do not
    /// render one where the other belongs.
    /// The certificate-held list, in both readings.
    ///
    /// The list is driven by the queue entry's `holds_certificate`, true
    /// after either witness route. Which sentence a row gets follows the
    /// contributor's invite status -- the same status this shell already
    /// reads for the eligibility surface -- and NEVER the attestation mark
    /// below, which answers whether the session carries a copy of its model
    /// call. Holds-a-certificate and was-attested are different facts.
    public let certificateRowCandidate: String
    public let certificateRowAttested: String
    public let certificateListCandidate: String
    public let certificateListAttested: String
    public let certificateListEmpty: String
    public let attestationAttested: String
    public let attestationUnattestedPermanent: String
    public let attestationUnattestedConfiguration: String
    public let attestationUnknown: String
    public let attestationReasonNoCall: String
    public let attestationReasonCaptureOff: String
    public let attestationReasonDigestAbsent: String
    public let attestationReasonUpstreamIdAbsent: String
    public let attestationReasonDigestMismatch: String
    public let attestationReasonReferenceMalformed: String
    public let attestationReasonBodiesUnreadable: String
    public let attestationReasonBodyNotUtf8: String
    public let attestationReasonBodyTooLarge: String
    public let attestationReasonEvidenceCaptureOff: String
    public let attestationReasonMarkerAbsent: String
    public let attestationReasonRequestMalformed: String
    public let attestationReasonReceiptUnavailable: String
    public let attestationReasonReceiptNotIssued: String

    /// The balance row: its heading, what it is a fact about, and the seven
    /// sentences a state can reach.
    ///
    /// Never picked by a `switch` here: the sentence for a state comes back
    /// from `tc_near_ai_balance_state_line`, and these are carried so a test
    /// can pin what that table answered against the set this build was
    /// compiled with. Nothing on this row judges an amount -- a shell that
    /// painted a low balance as a warning would be inventing a claim the
    /// Rust does not make.
    public let balanceTitle: String
    public let fundingTitle: String
    public let fundingWhat: String
    public let fundingManage: String
    /// The NEAR AI balance card's button to billing.
    public let balanceAddFunds: String
    public let fundingRefresh: String
    public let fundingUnavailable: String
    public let balanceWhat: String
    public let balanceNoSession: String
    public let balanceSessionExpired: String
    public let balanceNoOrganization: String
    public let balanceUnavailable: String
    public let balanceUnknown: String
    public let balanceUnreported: String
    /// The sentence a `null` remaining figure gets INSTEAD of `$0.00`. An
    /// unreported figure is not a spent-out account.
    public let balanceNoRemaining: String
    /// The Private AI page's panel chrome, stat tiles and runtime words, and
    /// the Inference inspector's labels (#1146). `inspectorToolsConnected`
    /// is a template over `{connected}` and `{total}`.
    public let panelRefresh: String
    public let panelToolsEyebrow: String
    public let panelConnectionEyebrow: String
    public let panelBalanceEyebrow: String
    public let panelBalanceRefresh: String
    /// The card at the foot of the Private AI tab that opens the Private AI
    /// section of Settings.
    public let panelSettingsTitle: String
    public let panelSettingsBody: String
    public let panelSettingsOpen: String
    public let panelSettingsOpenAccessibility: String
    /// Each panel's refresh icon's accessible name, which says what it
    /// re-reads.
    public let panelToolsRefreshAccessibility: String
    public let panelConnectionRefreshAccessibility: String
    public let panelBalanceRefreshAccessibility: String
    public let statInferenceAccess: String
    public let statRuntime: String
    public let runtimeOn: String
    public let runtimeOff: String
    public let runtimeStopping: String
    public let runtimeElsewhere: String
    public let runtimeNotRunning: String
    public let runtimeUnknown: String
    public let inspectorToolsConnected: String
    public let inspectorConnected: String
    public let inspectorNotConnected: String
    public let inspectorStatus: String
    public let inspectorCredential: String
    public let inspectorConnectedTools: String
    public let inspectorNone: String
    public let harnessCaptionConnected: String
    public let harnessCaptionNotConnected: String

    /// `CaseIterable` so a test on the far side can compare the exported
    /// field set against the declared one in BOTH directions -- a field the
    /// Rust grows and this struct drops would sail past a test that only
    /// checked the fields it already knows about.
    public enum CodingKeys: String, CodingKey, CaseIterable {
        case destination
        case subtitle
        case subtitleCredit = "subtitle_credit"
        case offerTitle = "offer_title"
        case offerWhat = "offer_what"
        case offerExposure = "offer_exposure"
        case offerExposureShort = "offer_exposure_short"
        case offerWhatShort = "offer_what_short"
        case offerExposureShared = "offer_exposure_shared"
        case offerLogged = "offer_logged"
        case offerLearnMore = "offer_learn_more"
        case offerNoRepoint = "offer_no_repoint"
        case offerAccept = "offer_accept"
        case offerDecline = "offer_decline"
        case offerAskedOnce = "offer_asked_once"
        case settingsTitle = "settings_title"
        case settingsToggle = "settings_toggle"
        case settingsAppliesAtOnce = "settings_applies_at_once"
        case stateUnreported = "state_unreported"
        case stateUnknown = "state_unknown"
        case stateStopping = "state_stopping"
        case stateOff = "state_off"
        case stateRunning = "state_running"
        case stateRunningNoBackends = "state_running_no_backends"
        case stateRunningAnsweredElsewhere = "state_running_answered_elsewhere"
        case stateRunningDestinationUnknown = "state_running_destination_unknown"
        case stateRunningElsewhere = "state_running_elsewhere"
        case statePortInUse = "state_port_in_use"
        case stateStartFailed = "state_start_failed"
        case stateCrashed = "state_crashed"
        case writeUnconfirmed = "write_unconfirmed"
        case settingsMoved = "settings_moved"
        case trayTurnOff = "tray_turn_off"
        case trayOpenToTurnOn = "tray_open_to_turn_on"
        case harnessesTitle = "harnesses_title"
        case harnessesWhat = "harnesses_what"
        case harnessesPrecedenceTooltip = "harnesses_precedence_tooltip"
        case harnessesSpendScope = "harnesses_spend_scope"
        case harnessNotConnected = "harness_not_connected"
        case harnessConnectedNothingSeen = "harness_connected_nothing_seen"
        case harnessAnswering = "harness_answering"
        case harnessConnect = "harness_connect"
        case harnessConnectAll = "harness_connect_all"
        case harnessPreviewAllTitle = "harness_preview_all_title"
        case harnessDisconnect = "harness_disconnect"
        case harnessPreviewTitle = "harness_preview_title"
        case harnessPreviewConfirm = "harness_preview_confirm"
        case harnessPreviewCancel = "harness_preview_cancel"
        case harnessSlotTaken = "harness_slot_taken"
        case harnessNeedsRestart = "harness_needs_restart"
        case harnessesNoneFound = "harnesses_none_found"
        case harnessUnreadableConfig = "harness_unreadable_config"
        case harnessNotInstalled = "harness_not_installed"
        case harnessPlanNothingToChange = "harness_plan_nothing_to_change"
        case harnessPlanEntryUnusable = "harness_plan_entry_unusable"
        case harnessPlanNoConfigPath = "harness_plan_no_config_path"
        case nearAiEnrollTitle = "near_ai_enroll_title"
        case nearAiEnrollWhat = "near_ai_enroll_what"
        case nearAiEnrollAction = "near_ai_enroll_action"
        case nearAiEnrollNeedsLogin = "near_ai_enroll_needs_login"
        case nearAiEnrollWorking = "near_ai_enroll_working"
        case nearAiEnrollDone = "near_ai_enroll_done"
        case accountContributionRefresh = "account_contribution_refresh"
        case accountContributionChecking = "account_contribution_checking"
        case accountContributionUnavailable = "account_contribution_unavailable"
        case accountContributionPendingCredit = "account_contribution_pending_credit"
        case accountContributionHeading = "account_contribution_heading"
        case accountContributionRefreshAction = "account_contribution_refresh_action"
        case accountContributionInviteCode = "account_contribution_invite_code"
        case accountContributionRedeemAction = "account_contribution_redeem_action"
        case nearAiEnrollAlreadyEnrolled = "near_ai_enroll_already_enrolled"
        case nearAiEnrollNoSession = "near_ai_enroll_no_session"
        case nearAiEnrollEndpointRefused = "near_ai_enroll_endpoint_refused"
        case nearAiEnrollTokenUnavailable = "near_ai_enroll_token_unavailable"
        case nearAiEnrollStartFailed = "near_ai_enroll_start_failed"
        case nearAiEnrollCommonsUnreachable = "near_ai_enroll_commons_unreachable"
        case nearAiEnrollCommonsUnsupported = "near_ai_enroll_commons_unsupported"
        case nearAiEnrollInvalid = "near_ai_enroll_invalid"
        case nearAiEnrollVerificationFailed = "near_ai_enroll_verification_failed"
        case nearAiEnrollUnavailable = "near_ai_enroll_unavailable"
        case credentialTitle = "credential_title"
        case credentialWhat = "credential_what"
        case credentialProviderLabel = "credential_provider_label"
        case credentialProviderGithub = "credential_provider_github"
        case credentialProviderGoogle = "credential_provider_google"
        case credentialProviderNear = "credential_provider_near"
        case credentialWalletNotice = "credential_wallet_notice"
        case credentialCost = "credential_cost"
        case credentialObtain = "credential_obtain"
        case signInTooltip = "sign_in_tooltip"
        case credentialCancel = "credential_cancel"
        case credentialForget = "credential_forget"
        case credentialForgetExplains = "credential_forget_explains"
        case credentialForgetNotRevoked = "credential_forget_not_revoked"
        case nearAiStillSignedIn = "near_ai_still_signed_in"
        case credentialMigrate = "credential_migrate"
        case credentialMigrateExplains = "credential_migrate_explains"
        case credentialAbsent = "credential_absent"
        case credentialObtaining = "credential_obtaining"
        case credentialFailed = "credential_failed"
        case credentialCancelled = "credential_cancelled"
        case credentialPresent = "credential_present"
        case credentialUnknown = "credential_unknown"
        case credentialUnreported = "credential_unreported"
        case harnessNeedsCredential = "harness_needs_credential"
        case eligibilityEligible = "eligibility_eligible"
        case eligibilityIneligiblePermanent = "eligibility_ineligible_permanent"
        case eligibilityIneligibleConfiguration = "eligibility_ineligible_configuration"
        case eligibilityUnknown = "eligibility_unknown"
        case eligibilityReasonNoCall = "eligibility_reason_no_call"
        case eligibilityReasonCaptureOff = "eligibility_reason_capture_off"
        case eligibilityReasonDigestAbsent = "eligibility_reason_digest_absent"
        case eligibilityReasonUpstreamIdAbsent = "eligibility_reason_upstream_id_absent"
        case eligibilityReasonDigestMismatch = "eligibility_reason_digest_mismatch"
        case eligibilityReasonReferenceMalformed = "eligibility_reason_reference_malformed"
        case eligibilityReasonBodiesUnreadable = "eligibility_reason_bodies_unreadable"
        case eligibilityReasonBodyNotUtf8 = "eligibility_reason_body_not_utf8"
        case eligibilityReasonBodyTooLarge = "eligibility_reason_body_too_large"
        case eligibilityReasonEvidenceCaptureOff = "eligibility_reason_evidence_capture_off"
        case eligibilityReasonMarkerAbsent = "eligibility_reason_marker_absent"
        case eligibilityReasonRequestMalformed = "eligibility_reason_request_malformed"
        case eligibilityReasonReceiptUnavailable = "eligibility_reason_receipt_unavailable"
        case certificateRowCandidate = "certificate_row_candidate"
        case certificateRowAttested = "certificate_row_attested"
        case certificateListCandidate = "certificate_list_candidate"
        case certificateListAttested = "certificate_list_attested"
        case certificateListEmpty = "certificate_list_empty"
        case eligibilityReasonReceiptNotIssued = "eligibility_reason_receipt_not_issued"
        case attestationAttested = "attestation_attested"
        case attestationUnattestedPermanent = "attestation_unattested_permanent"
        case attestationUnattestedConfiguration = "attestation_unattested_configuration"
        case attestationUnknown = "attestation_unknown"
        case attestationReasonNoCall = "attestation_reason_no_call"
        case attestationReasonCaptureOff = "attestation_reason_capture_off"
        case attestationReasonDigestAbsent = "attestation_reason_digest_absent"
        case attestationReasonUpstreamIdAbsent = "attestation_reason_upstream_id_absent"
        case attestationReasonDigestMismatch = "attestation_reason_digest_mismatch"
        case attestationReasonReferenceMalformed = "attestation_reason_reference_malformed"
        case attestationReasonBodiesUnreadable = "attestation_reason_bodies_unreadable"
        case attestationReasonBodyNotUtf8 = "attestation_reason_body_not_utf8"
        case attestationReasonBodyTooLarge = "attestation_reason_body_too_large"
        case attestationReasonEvidenceCaptureOff = "attestation_reason_evidence_capture_off"
        case attestationReasonMarkerAbsent = "attestation_reason_marker_absent"
        case attestationReasonRequestMalformed = "attestation_reason_request_malformed"
        case attestationReasonReceiptUnavailable = "attestation_reason_receipt_unavailable"
        case attestationReasonReceiptNotIssued = "attestation_reason_receipt_not_issued"
        case balanceTitle = "balance_title"
        case fundingTitle = "funding_title"
        case fundingWhat = "funding_what"
        case fundingManage = "funding_manage"
        case balanceAddFunds = "balance_add_funds"
        case fundingRefresh = "funding_refresh"
        case fundingUnavailable = "funding_unavailable"
        case balanceWhat = "balance_what"
        case balanceNoSession = "balance_no_session"
        case balanceSessionExpired = "balance_session_expired"
        case balanceNoOrganization = "balance_no_organization"
        case balanceUnavailable = "balance_unavailable"
        case balanceUnknown = "balance_unknown"
        case balanceUnreported = "balance_unreported"
        case balanceNoRemaining = "balance_no_remaining"
        case panelRefresh = "panel_refresh"
        case panelToolsEyebrow = "panel_tools_eyebrow"
        case panelConnectionEyebrow = "panel_connection_eyebrow"
        case panelBalanceEyebrow = "panel_balance_eyebrow"
        case panelBalanceRefresh = "panel_balance_refresh"
        case panelSettingsTitle = "panel_settings_title"
        case panelSettingsBody = "panel_settings_body"
        case panelSettingsOpen = "panel_settings_open"
        case panelSettingsOpenAccessibility = "panel_settings_open_accessibility"
        case panelToolsRefreshAccessibility = "panel_tools_refresh_accessibility"
        case panelConnectionRefreshAccessibility = "panel_connection_refresh_accessibility"
        case panelBalanceRefreshAccessibility = "panel_balance_refresh_accessibility"
        case statInferenceAccess = "stat_inference_access"
        case statRuntime = "stat_runtime"
        case runtimeOn = "runtime_on"
        case runtimeOff = "runtime_off"
        case runtimeStopping = "runtime_stopping"
        case runtimeElsewhere = "runtime_elsewhere"
        case runtimeNotRunning = "runtime_not_running"
        case runtimeUnknown = "runtime_unknown"
        case inspectorToolsConnected = "inspector_tools_connected"
        case inspectorConnected = "inspector_connected"
        case inspectorNotConnected = "inspector_not_connected"
        case inspectorStatus = "inspector_status"
        case inspectorCredential = "inspector_credential"
        case inspectorConnectedTools = "inspector_connected_tools"
        case inspectorNone = "inspector_none"
        case harnessCaptionConnected = "harness_caption_connected"
        case harnessCaptionNotConnected = "harness_caption_not_connected"
    }

    /// All or nothing, for the reason on the type.
    public static func decode(fromJSON json: String) -> PrivateInferenceCopy? {
        guard let data = json.data(using: .utf8) else { return nil }
        return try? JSONDecoder().decode(PrivateInferenceCopy.self, from: data)
    }
}

/// How firmly a state reads.
///
/// Five values, and the ABI numbering they decode from is deliberately
/// disjoint from the routing surface's and the witness surface's. Do not
/// share a mapper with either: `RoutingTone.fromABI` would answer `.neutral`
/// for every value here, turning a refusal into "nothing to say".
public enum PrivateInferenceTone: Equatable, Sendable {
    case neutral
    case held
    case clear
    case attention
    case refused

    /// The arms are spelled out rather than derived from declaration order,
    /// and anything unknown is `.neutral`.
    ///
    /// Neutral is the safe direction on this surface because the dangerous
    /// value is `.clear`: a state a later daemon grows must not be drawn as
    /// a thing that is running.
    public static func fromABI(_ value: Int32) -> PrivateInferenceTone {
        switch value {
        case 21: return .held
        case 22: return .clear
        case 23: return .attention
        case 24: return .refused
        default: return .neutral
        }
    }

    /// Whether an indicator may paint this tone as working.
    ///
    /// `Clear` alone. A tab badge and a tray glyph both invite a green dot,
    /// and painting `refused` or `held` as "on" is the fail-open this
    /// surface exists to prevent. Shells must ask this, never the settings
    /// boolean: the switch says what was asked for, this says what is true.
    public var readsAsWorking: Bool { self == .clear }
}

/// `private_inference_state` as the daemon reports it.
///
/// The label is carried as the daemon's own string, never parsed into a
/// Swift enum: a state a later daemon grows would then have to be spelled
/// here before it could be shown, and the shared table already answers an
/// unknown label safely.
public struct PrivateInferenceState: Equatable, Sendable {
    public let label: String
    public let port: UInt16?

    public init(label: String, port: UInt16?) {
        self.label = label
        self.port = port
    }

    /// From `get_settings`/`status`'s `private_inference_state` object.
    ///
    /// A daemon that has never heard of the field sends nothing, and that
    /// reads as the empty label -- which the shared table answers as unreported,
    /// separately from an unfamiliar nonempty state. Never `nil`: a settings screen with no state at all
    /// would show the switch and nothing beneath it, which is the shape that
    /// says "on" over a listener that refused to start.
    public static func parse(_ object: [String: Any]?) -> PrivateInferenceState {
        let label = object?["state"] as? String ?? ""
        let port = (object?["port"] as? NSNumber).map { UInt16(truncatingIfNeeded: $0.intValue) }
        return PrivateInferenceState(label: label, port: port)
    }
}

/// The five calls this surface makes into the Rust, injected so
/// `TCShellCore` can be tested without linking the dylib.
///
/// Production wiring is `TCPrivateInference`; see `AppModel`.
public struct PrivateInferenceCalls: Sendable {
    public let stateLine: @Sendable (String) -> String?
    public let stateTone: @Sendable (String) -> Int32
    public let servingLine: @Sendable (UInt16?) -> String?
    public let shouldOffer: @Sendable (Bool, Bool) -> Bool
    public let quitNeedsNotice: @Sendable (Bool, String) -> Bool
    /// The menu-bar popover's one word for a state, and the tone of its dot.
    /// A caller that does not wire them gets no word, which reads as unknown.
    public let menuWord: @Sendable (String) -> String?
    public let menuTone: @Sendable (String) -> Int32

    public init(
        stateLine: @escaping @Sendable (String) -> String?,
        stateTone: @escaping @Sendable (String) -> Int32,
        servingLine: @escaping @Sendable (UInt16?) -> String?,
        shouldOffer: @escaping @Sendable (Bool, Bool) -> Bool,
        quitNeedsNotice: @escaping @Sendable (Bool, String) -> Bool,
        menuWord: @escaping @Sendable (String) -> String? = { _ in nil },
        menuTone: @escaping @Sendable (String) -> Int32 = { _ in 0 }
    ) {
        self.stateLine = stateLine
        self.stateTone = stateTone
        self.servingLine = servingLine
        self.shouldOffer = shouldOffer
        self.quitNeedsNotice = quitNeedsNotice
        self.menuWord = menuWord
        self.menuTone = menuTone
    }
}

/// What this shell renders about answering model calls on this computer.
///
/// Holds no words. Every sentence comes from `PrivateInferenceCopy` or from
/// `calls`, and every fallback lands on a payload field rather than on a
/// literal.
public enum PrivateInferenceSurface {
    /// The `set_settings` key for the switch.
    public static let settingsKey = "private_inference"
    /// The `set_settings` key recording that the question was put.
    public static let offerSeenKey = "private_inference_offer_seen"

    /// The sentence under the switch. Falls back to the payload's unavailable
    /// sentence when the Rust caught a panic -- the sentence that claims
    /// nothing, never the one that says it is running.
    public static func stateLine(
        _ state: PrivateInferenceState,
        copy: PrivateInferenceCopy,
        calls: PrivateInferenceCalls
    ) -> String {
        calls.stateLine(state.label) ?? copy.stateUnknown
    }

    /// The tone that sentence is painted in.
    public static func tone(
        _ state: PrivateInferenceState,
        calls: PrivateInferenceCalls
    ) -> PrivateInferenceTone {
        PrivateInferenceTone.fromABI(calls.stateTone(state.label))
    }

    /// The menu-bar popover's one word for the state, and its dot's tone,
    /// both from the core. Nil word when the Rust caught a panic: the caller
    /// draws no word rather than a guess.
    public static func menuState(
        _ state: PrivateInferenceState,
        calls: PrivateInferenceCalls
    ) -> (word: String, tone: PrivateInferenceTone)? {
        guard let word = calls.menuWord(state.label), !word.isEmpty else { return nil }
        return (word, PrivateInferenceTone.fromABI(calls.menuTone(state.label)))
    }

    /// The reported local port, or nothing at all. An empty string is drawn as
    /// no line rather than as a blank one.
    public static func servingLine(
        _ state: PrivateInferenceState,
        calls: PrivateInferenceCalls
    ) -> String? {
        guard let line = calls.servingLine(state.port), !line.isEmpty else { return nil }
        return line
    }

    /// Whether to put the offer in front of the contributor. Asked of the
    /// shared table, never decided here.
    public static func shouldOffer(
        answered: Bool,
        on: Bool,
        calls: PrivateInferenceCalls
    ) -> Bool {
        calls.shouldOffer(answered, on)
    }

    /// The `set_settings` body for one answer to the offer.
    ///
    /// Declining writes the marker ALONE. It must never write the switch,
    /// not even as `false`: the switch is already false, and writing it
    /// would make a refusal indistinguishable from a change on every
    /// surface that watches settings.
    ///
    /// Accepting writes both in one call, so an accept cannot record the
    /// answer and fail to start, or start and fail to record.
    public static func offerParams(accepted: Bool) -> [String: Any] {
        var params: [String: Any] = [offerSeenKey: true]
        if accepted { params[settingsKey] = true }
        return params
    }

    /// The `set_settings` body for the switch on the settings card.
    ///
    /// Carries the marker too: a contributor who found the switch on their
    /// own has answered the question, and should not be asked it on the next
    /// launch.
    public static func settingsParams(on: Bool) -> [String: Any] {
        [settingsKey: on, offerSeenKey: true]
    }

    /// Whether quitting stops Private AI, so the quit asks first. False when
    /// it is off: a contributor who never turned it on is not asked. False
    /// too in an app `attached` to a daemon another NEAR AI app runs: it
    /// cannot stop that daemon, so quitting it stops nothing, and only the
    /// app running the daemon asks.
    public static func quitStops(
        on: Bool, attached: Bool, state: PrivateInferenceState, calls: PrivateInferenceCalls
    ) -> Bool {
        !attached && calls.quitNeedsNotice(on, state.label)
    }
}
