import SwiftUI
import TCBridge
import TCDesign
import TCShellCore

/// Gateway Chat UI words, read from the Rust contributor crate across the C ABI
/// (`TCShellCore.ChatCopy`, `tc_chat_copy_json`, `tc_chat_tier_disclosure_line`).
///
/// Zero fallback prose is authored here: when the table fails to decode, every
/// property returns `""` so no stale Swift wording can ever surface.
enum ChatWords {
    static let table: ChatCopy? = ChatCopy.decode(fromJSON: TCCoreCopy.chatCopyJSON())

    // MARK: Window & cross-window navigation

    static var windowTitle: String { table?.windowTitle ?? "" }
    static var returnToChat: String { table?.returnToChat ?? "" }
    static var returnToChatAccessibility: String { table?.returnToChatAccessibility ?? "" }
    static var openMonitor: String { table?.openMonitor ?? "" }
    static var openMonitorAccessibility: String { table?.openMonitorAccessibility ?? "" }

    // MARK: Sidebar

    static var newChat: String { table?.newChat ?? "" }
    static var newChatAccessibility: String { table?.newChatAccessibility ?? "" }
    static var collapseSidebarAccessibility: String { table?.collapseSidebarAccessibility ?? "" }
    static var expandSidebarAccessibility: String { table?.expandSidebarAccessibility ?? "" }
    static var searchPlaceholder: String { table?.searchPlaceholder ?? "" }
    static var searchAccessibility: String { table?.searchAccessibility ?? "" }
    static var noMatchingChats: String { table?.noMatchingChats ?? "" }
    static var noChatsYet: String { table?.noChatsYet ?? "" }
    static var monitorLauncherTitle: String { table?.monitorLauncherTitle ?? "" }
    static var monitorPaused: String { table?.monitorPaused ?? "" }
    static var accountSignIn: String { table?.accountSignIn ?? "" }
    static var accountSettingsAccessibility: String { table?.accountSettingsAccessibility ?? "" }
    static var accountBalanceTitle: String { table?.accountBalanceTitle ?? "" }
    static var unknownValue: String { table?.unknownValue ?? "" }

    /// The account footer's title line: the core's balance title, or the unknown
    /// value when the table has not decoded.
    static var accountFooterTitle: String {
        guard let title = table?.accountBalanceTitle, !title.isEmpty else { return unknownValue }
        return title
    }

    // MARK: Edge rail Chat peek

    static var railChat: String { table?.railChat ?? "" }
    static var railOpenChat: String { table?.railOpenChat ?? "" }

    // MARK: Top bar & temporary mode

    static var temporaryToggle: String { table?.temporaryToggle ?? "" }
    static var temporaryToggleAccessibility: String { table?.temporaryToggleAccessibility ?? "" }
    static var temporaryHint: String { table?.temporaryHint ?? "" }
    static var deploymentVerifiedAt: String { table?.deploymentVerifiedAt ?? "" }
    static var jumpToLatest: String { table?.jumpToLatest ?? "" }

    // MARK: Empty state

    static var emptyHeading: String { table?.emptyHeading ?? "" }
    static var starters: [ChatStarterCopy] { table?.starters ?? [] }

    // MARK: Thread actions & statuses

    static var copy: String { table?.copy ?? "" }
    static var copied: String { table?.copied ?? "" }
    static var copyResponseAccessibility: String { table?.copyResponseAccessibility ?? "" }
    static var regenerate: String { table?.regenerate ?? "" }
    static var regenerateAccessibility: String { table?.regenerateAccessibility ?? "" }
    static var versionPrevious: String { table?.versionPrevious ?? "" }
    static var versionNext: String { table?.versionNext ?? "" }
    static var pin: String { table?.pin ?? "" }
    static var unpin: String { table?.unpin ?? "" }
    static var rename: String { table?.rename ?? "" }
    static var delete: String { table?.delete ?? "" }
    static var statusStreaming: String { table?.statusStreaming ?? "" }
    static var statusCancelled: String { table?.statusCancelled ?? "" }
    static var statusFailed: String { table?.statusFailed ?? "" }

    // MARK: Attestation receipt drawer

    static var receiptTitle: String { table?.receiptTitle ?? "" }
    static var receiptCloseAccessibility: String { table?.receiptCloseAccessibility ?? "" }
    static var receiptNoProviderTee: String { table?.receiptNoProviderTee ?? "" }
    static var receiptVerifiedSummary: String { table?.receiptVerifiedSummary ?? "" }
    static var receiptGatewayOnlySummary: String { table?.receiptGatewayOnlySummary ?? "" }
    static var receiptPendingSummary: String { table?.receiptPendingSummary ?? "" }
    static var receiptUnverifiedSummary: String { table?.receiptUnverifiedSummary ?? "" }
    static var receiptFailedSummary: String { table?.receiptFailedSummary ?? "" }
    static var receiptSectionResponse: String { table?.receiptSectionResponse ?? "" }
    static var receiptSectionHardware: String { table?.receiptSectionHardware ?? "" }
    static var receiptTechnicalDetails: String { table?.receiptTechnicalDetails ?? "" }
    static var receiptFieldScope: String { table?.receiptFieldScope ?? "" }
    static var receiptScopeModelTee: String { table?.receiptScopeModelTee ?? "" }
    static var receiptScopeGateway: String { table?.receiptScopeGateway ?? "" }
    static var receiptFieldCompletionId: String { table?.receiptFieldCompletionId ?? "" }
    static var receiptFieldSigningAlgo: String { table?.receiptFieldSigningAlgo ?? "" }
    static var receiptFieldSigningAddress: String { table?.receiptFieldSigningAddress ?? "" }
    static var receiptCopySigningAddressAccessibility: String { table?.receiptCopySigningAddressAccessibility ?? "" }
    static var receiptFieldVerifiedAt: String { table?.receiptFieldVerifiedAt ?? "" }
    static var receiptVerifyAgain: String { table?.receiptVerifyAgain ?? "" }
    static var receiptVerifyAgainAccessibility: String { table?.receiptVerifyAgainAccessibility ?? "" }
    static var receiptFieldStatus: String { table?.receiptFieldStatus ?? "" }
    static var receiptFieldModel: String { table?.receiptFieldModel ?? "" }
    static var receiptFieldTier: String { table?.receiptFieldTier ?? "" }
    static var receiptFieldQuoteHash: String { table?.receiptFieldQuoteHash ?? "" }
    static var receiptFieldMrtd: String { table?.receiptFieldMrtd ?? "" }
    static var receiptFieldPromptHash: String { table?.receiptFieldPromptHash ?? "" }
    static var receiptFieldResponseHash: String { table?.receiptFieldResponseHash ?? "" }
    static var receiptFieldUsage: String { table?.receiptFieldUsage ?? "" }
    static var receiptCopyQuoteAccessibility: String { table?.receiptCopyQuoteAccessibility ?? "" }
    static var receiptCopyMrtdAccessibility: String { table?.receiptCopyMrtdAccessibility ?? "" }
    static var receiptCopyPromptHashAccessibility: String { table?.receiptCopyPromptHashAccessibility ?? "" }
    static var receiptCopyResponseHashAccessibility: String { table?.receiptCopyResponseHashAccessibility ?? "" }
    static var receiptOpenLedger: String { table?.receiptOpenLedger ?? "" }
    static var receiptOpenLedgerAccessibility: String { table?.receiptOpenLedgerAccessibility ?? "" }

    // MARK: Composer

    static var composerPlaceholder: String { table?.composerPlaceholder ?? "" }
    static var composerAccessibility: String { table?.composerAccessibility ?? "" }
    static var attach: String { table?.attach ?? "" }
    static var attachAccessibility: String { table?.attachAccessibility ?? "" }
    static var collectTrace: String { table?.collectTrace ?? "" }
    static var collectTraceAccessibility: String { table?.collectTraceAccessibility ?? "" }
    static var collectTraceHint: String { table?.collectTraceHint ?? "" }
    static var collectTraceDisabledTemporaryHint: String { table?.collectTraceDisabledTemporaryHint ?? "" }
    static var send: String { table?.send ?? "" }
    static var sendAccessibility: String { table?.sendAccessibility ?? "" }
    static var stop: String { table?.stop ?? "" }
    static var stopAccessibility: String { table?.stopAccessibility ?? "" }

    // MARK: Delete confirmation

    static var deleteConfirmTitle: String { table?.deleteConfirmTitle ?? "" }
    static var deleteConfirmBody: String { table?.deleteConfirmBody ?? "" }
    static var deleteConfirmTemporaryBody: String { table?.deleteConfirmTemporaryBody ?? "" }
    static var deleteConfirmAction: String { table?.deleteConfirmAction ?? "" }
    static var deleteConfirmCancel: String { table?.deleteConfirmCancel ?? "" }

    // MARK: Chat tools

    static var toolsMenuTitle: String { table?.toolsMenuTitle ?? "" }
    static var toolsMenuAccessibility: String { table?.toolsMenuAccessibility ?? "" }
    static var toolGroupFiles: String { table?.toolGroupFiles ?? "" }
    static var toolGroupWeb: String { table?.toolGroupWeb ?? "" }
    static var toolGroupGithub: String { table?.toolGroupGithub ?? "" }
    static var toolsNeedsFolder: String { table?.toolsNeedsFolder ?? "" }
    static var toolsNeedsBraveKey: String { table?.toolsNeedsBraveKey ?? "" }
    static var toolsNeedsGithubToken: String { table?.toolsNeedsGithubToken ?? "" }
    static var toolsModelUnsupported: String { table?.toolsModelUnsupported ?? "" }
    static var approvalAllow: String { table?.approvalAllow ?? "" }
    static var approvalAllowForChat: String { table?.approvalAllowForChat ?? "" }
    static var approvalDeny: String { table?.approvalDeny ?? "" }
    static var approvalDenyReasonPlaceholder: String { table?.approvalDenyReasonPlaceholder ?? "" }
    static var toolsPrivacyNote: String { table?.toolsPrivacyNote ?? "" }
    static var settingsBraveKeyHelp: String { table?.settingsBraveKeyHelp ?? "" }
    static var settingsGithubTokenHelp: String { table?.settingsGithubTokenHelp ?? "" }
    static var settingsCredentialPlaceholder: String { table?.settingsCredentialPlaceholder ?? "" }
    static var settingsSave: String { table?.settingsSave ?? "" }
    static var settingsAddFolder: String { table?.settingsAddFolder ?? "" }

    // MARK: Parameterized helpers

    static func tierBadge(for tier: String?) -> String {
        table?.tierBadge(for: tier) ?? ""
    }

    /// One-line composer disclosure sourced from Rust (`tc_chat_tier_disclosure_line`
    /// when saved, or `tier_disclosure_temporary` while Temporary is active).
    static func tierDisclosure(for tier: String?, temporary: Bool = false) -> String {
        if temporary { return table?.tierDisclosureTemporary ?? "" }
        if let line = TCCoreCopy.chatTierDisclosureLine(tier), !line.isEmpty {
            return line
        }
        return table?.tierDisclosure(for: tier, temporary: false) ?? ""
    }

    static func groupHeading(for bucket: ChatThreadGrouping.Bucket) -> String {
        table?.groupHeading(for: bucket) ?? ""
    }

    static func waitingBadge(count: Int) -> String {
        table?.waitingBadge(count: count) ?? ""
    }

    static func modelPickerLabel(model: String) -> String {
        table?.modelPickerLabel(model: model) ?? ""
    }

    static func emptySubtitleText(model: String, tier: String, temporary: Bool) -> String {
        table?.emptySubtitleText(model: model, tier: tier, temporary: temporary) ?? ""
    }

    static func versionPositionText(index: Int, count: Int) -> String {
        table?.versionPositionText(index: index, count: count) ?? ""
    }

    static func copyCodeLabel(language: String?) -> String {
        table?.copyCodeLabel(language: language) ?? ""
    }

    static func pinChatLabel(title: String, pinned: Bool) -> String {
        table?.pinChatLabel(title: title, pinned: pinned) ?? ""
    }

    static func renameChatLabel(title: String) -> String {
        table?.renameChatLabel(title: title) ?? ""
    }

    static func deleteChatLabel(title: String) -> String {
        table?.deleteChatLabel(title: title) ?? ""
    }

    static func removeAttachmentLabel(fileName: String) -> String {
        table?.removeAttachmentLabel(fileName: fileName) ?? ""
    }

    static func inspectReceiptLabel(proof: String, model: String) -> String {
        table?.inspectReceiptLabel(proof: proof, model: model) ?? ""
    }

    static func errorMessage(for label: String?) -> String {
        table?.errorMessage(for: label) ?? ""
    }

    static func toolGroupLabel(for group: String) -> String {
        table?.toolGroupLabel(for: group) ?? ""
    }

    static func toolNeedsHint(for needs: String?) -> String? {
        table?.toolNeedsHint(for: needs)
    }

    static func toolLineText(tool: String, outcome: String?) -> String {
        table?.toolLineText(tool: tool, outcome: outcome) ?? ""
    }

    static func approvalTitleText(tool: String, target: String?) -> String {
        table?.approvalTitleText(tool: tool, target: target) ?? ""
    }

    static func signatureScopeLabel(for signatureKind: String?) -> String? {
        table?.signatureScopeLabel(for: signatureKind)
    }

    static func earlierRoundsHeading(count: Int) -> String {
        table?.earlierRoundsHeading(count: count) ?? ""
    }
}

/// Privacy tier and attestation proof tone mapping for Gateway Chat pills and dots.
///
/// Kept separate from `ManagedFolderOptions.tierDot` so existing managed-launch
/// tier tests remain unchanged while Chat distinguishes NEAR AI TEE (green),
/// 3P TEE (blue accent), Incognito / gateway-only (amber), and failed proofs
/// (red outlined).
enum ChatTierTone {
    /// Pill tone for a model tier and optional daemon proof label.
    static func tagTone(tier: String?, proof: DaemonData.ProofLabel? = nil) -> GlassTag.Tone {
        if let proof {
            switch proof {
            case .verified:
                if tier == "external" { return .accent }
                if tier == "near_ai" { return .on }
                return .ask
            case .pending:
                return .neutral
            case .gatewayOnly, .unattested, .unavailable, .unrecorded:
                return .ask
            case .failed, .outside:
                return .failed
            }
        }
        switch tier {
        case "near_ai": return .on
        case "external": return .accent
        case "incognito": return .ask
        default: return .neutral
        }
    }

    /// Dot status for a model privacy tier inside the picker and composer.
    static func dotStatus(tier: String?) -> GlassStatus {
        switch tier {
        case "near_ai": return .on
        case "external": return .kept
        case "incognito": return .ask
        default: return .off
        }
    }

    /// Truthful visible pill text matching §4.1: never upgrades a pending,
    /// gateway-only, unattested, failed, or unknown proof to `Verified TEE`.
    static func pillLabel(tier: String?, proof: DaemonData.ProofLabel) -> String {
        switch proof {
        case .verified:
            if tier == "near_ai" || tier == "external" {
                return InferenceWords.proof(.verified)
            }
            return InferenceWords.proof(.gatewayOnly)
        case .gatewayOnly, .pending, .unattested, .unavailable, .failed, .outside, .unrecorded:
            return InferenceWords.proof(proof)
        }
    }
}
