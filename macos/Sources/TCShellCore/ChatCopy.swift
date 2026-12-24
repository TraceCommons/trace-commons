import Foundation

/// Starter card copy shown on the Chat empty state, decoded from
/// `tc_chat_copy_json` (`chat_copy::ChatStarterCopy`).
public struct ChatStarterCopy: Decodable, Equatable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let subtitle: String
    public let prompt: String

    public init(
        id: String,
        title: String,
        subtitle: String,
        prompt: String
    ) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.prompt = prompt
    }

    enum CodingKeys: String, CodingKey {
        case id
        case title
        case subtitle
        case prompt
    }

    /// The wire fields this shell decodes on each starter entry.
    public static let consumedFields: [String] = [
        "id",
        "title",
        "subtitle",
        "prompt",
    ]

    public var isWhole: Bool {
        !id.isEmpty && !title.isEmpty && !subtitle.isEmpty && !prompt.isEmpty
    }
}

/// Gateway Chat UI copy table decoded from `tc_chat_copy_json`
/// (`chat_copy::chat_copy`).
///
/// Zero fallback prose is authored here: a malformed payload or any empty
/// required field fails closed to `nil`.
public struct ChatCopy: Decodable, Equatable, Sendable {
    // MARK: Window & cross-window navigation

    public let windowTitle: String
    public let returnToChat: String
    public let returnToChatAccessibility: String
    public let openMonitor: String
    public let openMonitorAccessibility: String

    // MARK: Sidebar

    public let newChat: String
    public let newChatAccessibility: String
    public let collapseSidebarAccessibility: String
    public let expandSidebarAccessibility: String
    public let searchPlaceholder: String
    public let searchAccessibility: String
    public let groupPinned: String
    public let groupToday: String
    public let groupYesterday: String
    public let groupPrevious7Days: String
    public let groupOlder: String
    public let noMatchingChats: String
    public let noChatsYet: String
    public let monitorLauncherTitle: String
    public let monitorWaitingOne: String
    public let monitorWaitingMany: String
    public let monitorPaused: String
    public let accountSignIn: String
    public let accountSettingsAccessibility: String
    public let accountBalanceTitle: String
    public let unknownValue: String

    // MARK: macOS edge rail: Chat peek

    public let railChat: String
    public let railOpenChat: String

    // MARK: Top bar, model picker & privacy tier pills

    public let modelPickerAccessibility: String
    public let tierBadgeNearAi: String
    public let tierBadgeExternal: String
    public let tierBadgeIncognito: String
    public let tierBadgeUnknown: String
    public let temporaryToggle: String
    public let temporaryToggleAccessibility: String
    public let temporaryHint: String
    public let deploymentVerifiedAt: String?

    // MARK: Empty state & starters

    public let emptyHeading: String
    public let emptySubtitle: String
    public let emptySubtitleTemporary: String
    public let starters: [ChatStarterCopy]

    // MARK: Thread actions & Rule 5 accessible names

    public let copy: String
    public let jumpToLatest: String?
    public let copied: String
    public let copyResponseAccessibility: String
    public let copyCodeAccessibility: String
    public let copyCodePlainAccessibility: String
    public let regenerate: String
    public let regenerateAccessibility: String
    public let versionPrevious: String
    public let versionNext: String
    public let versionPosition: String
    public let pin: String
    public let unpin: String
    public let pinChatAccessibility: String
    public let unpinChatAccessibility: String
    public let rename: String
    public let renameChatAccessibility: String
    public let delete: String
    public let deleteChatAccessibility: String
    public let removeAttachmentAccessibility: String
    public let inspectReceiptAccessibility: String
    public let statusStreaming: String
    public let statusCancelled: String
    public let statusFailed: String

    // MARK: Attestation receipt drawer

    public let receiptTitle: String
    public let receiptCloseAccessibility: String
    public let receiptNoProviderTee: String
    public let receiptVerifiedSummary: String
    public let receiptGatewayOnlySummary: String
    public let receiptPendingSummary: String
    public let receiptUnverifiedSummary: String
    public let receiptFailedSummary: String
    public let receiptSectionResponse: String
    public let receiptSectionHardware: String
    public let receiptTechnicalDetails: String
    public let receiptFieldScope: String
    public let receiptScopeModelTee: String
    public let receiptScopeGateway: String
    public let receiptFieldCompletionId: String
    public let receiptFieldSigningAlgo: String
    public let receiptFieldSigningAddress: String
    public let receiptCopySigningAddressAccessibility: String
    public let receiptFieldVerifiedAt: String
    public let receiptEarlierRounds: String
    public let receiptVerifyAgain: String
    public let receiptVerifyAgainAccessibility: String
    public let receiptFieldStatus: String
    public let receiptFieldModel: String
    public let receiptFieldTier: String
    public let receiptFieldQuoteHash: String
    public let receiptFieldMrtd: String
    public let receiptFieldPromptHash: String
    public let receiptFieldResponseHash: String
    public let receiptFieldUsage: String
    public let receiptCopyQuoteAccessibility: String
    public let receiptCopyMrtdAccessibility: String
    public let receiptCopyPromptHashAccessibility: String
    public let receiptCopyResponseHashAccessibility: String
    public let receiptOpenLedger: String
    public let receiptOpenLedgerAccessibility: String

    // MARK: Composer & inline scope hints

    public let composerPlaceholder: String
    public let composerAccessibility: String
    public let attach: String
    public let attachAccessibility: String
    public let collectTrace: String
    public let collectTraceAccessibility: String
    public let collectTraceHint: String
    public let collectTraceDisabledTemporaryHint: String
    public let send: String
    public let sendAccessibility: String
    public let stop: String
    public let stopAccessibility: String
    public let tierDisclosureNearAi: String
    public let tierDisclosureExternal: String
    public let tierDisclosureIncognito: String
    public let tierDisclosureTemporary: String

    // MARK: Delete confirmation

    public let deleteConfirmTitle: String
    public let deleteConfirmBody: String
    public let deleteConfirmTemporaryBody: String
    public let deleteConfirmAction: String
    public let deleteConfirmCancel: String

    // MARK: Chat tools (menu, call lines, approval card, privacy note)

    public let toolsMenuTitle: String
    public let toolsMenuAccessibility: String
    public let toolGroupFiles: String
    public let toolGroupWeb: String
    public let toolGroupGithub: String
    public let toolsNeedsFolder: String
    public let toolsNeedsBraveKey: String
    public let toolsNeedsGithubToken: String
    public let toolsModelUnsupported: String
    public let toolLineRunning: String
    public let toolLineDone: String
    public let toolLineDeclined: String
    public let toolLineError: String
    public let approvalTitle: String
    public let approvalAllow: String
    public let approvalAllowForChat: String
    public let approvalDeny: String
    public let approvalDenyReasonPlaceholder: String
    public let toolsPrivacyNote: String
    public let settingsBraveKeyHelp: String
    public let settingsGithubTokenHelp: String
    public let settingsCredentialPlaceholder: String
    public let settingsSave: String
    public let settingsAddFolder: String

    // MARK: Fixed error labels

    public let errors: [String: String]
    public let errorGeneric: String

    enum CodingKeys: String, CodingKey {
        case windowTitle = "window_title"
        case returnToChat = "return_to_chat"
        case returnToChatAccessibility = "return_to_chat_accessibility"
        case openMonitor = "open_monitor"
        case openMonitorAccessibility = "open_monitor_accessibility"

        case newChat = "new_chat"
        case newChatAccessibility = "new_chat_accessibility"
        case collapseSidebarAccessibility = "collapse_sidebar_accessibility"
        case expandSidebarAccessibility = "expand_sidebar_accessibility"
        case searchPlaceholder = "search_placeholder"
        case searchAccessibility = "search_accessibility"
        case groupPinned = "group_pinned"
        case groupToday = "group_today"
        case groupYesterday = "group_yesterday"
        case groupPrevious7Days = "group_previous_7_days"
        case groupOlder = "group_older"
        case noMatchingChats = "no_matching_chats"
        case noChatsYet = "no_chats_yet"
        case monitorLauncherTitle = "monitor_launcher_title"
        case monitorWaitingOne = "monitor_waiting_one"
        case monitorWaitingMany = "monitor_waiting_many"
        case monitorPaused = "monitor_paused"
        case accountSignIn = "account_sign_in"
        case railChat = "rail_chat"
        case railOpenChat = "rail_open_chat"
        case accountSettingsAccessibility = "account_settings_accessibility"
        case accountBalanceTitle = "account_balance_title"
        case unknownValue = "unknown_value"

        case modelPickerAccessibility = "model_picker_accessibility"
        case tierBadgeNearAi = "tier_badge_near_ai"
        case tierBadgeExternal = "tier_badge_external"
        case tierBadgeIncognito = "tier_badge_incognito"
        case tierBadgeUnknown = "tier_badge_unknown"
        case temporaryToggle = "temporary_toggle"
        case temporaryToggleAccessibility = "temporary_toggle_accessibility"
        case temporaryHint = "temporary_hint"
        case deploymentVerifiedAt = "deployment_verified_at"

        case emptyHeading = "empty_heading"
        case emptySubtitle = "empty_subtitle"
        case emptySubtitleTemporary = "empty_subtitle_temporary"
        case starters

        case copy
        case jumpToLatest = "jump_to_latest"
        case copied
        case copyResponseAccessibility = "copy_response_accessibility"
        case copyCodeAccessibility = "copy_code_accessibility"
        case copyCodePlainAccessibility = "copy_code_plain_accessibility"
        case regenerate
        case regenerateAccessibility = "regenerate_accessibility"
        case versionPrevious = "version_previous"
        case versionNext = "version_next"
        case versionPosition = "version_position"
        case pin
        case unpin
        case pinChatAccessibility = "pin_chat_accessibility"
        case unpinChatAccessibility = "unpin_chat_accessibility"
        case rename
        case renameChatAccessibility = "rename_chat_accessibility"
        case delete
        case deleteChatAccessibility = "delete_chat_accessibility"
        case removeAttachmentAccessibility = "remove_attachment_accessibility"
        case inspectReceiptAccessibility = "inspect_receipt_accessibility"
        case statusStreaming = "status_streaming"
        case statusCancelled = "status_cancelled"
        case statusFailed = "status_failed"

        case receiptTitle = "receipt_title"
        case receiptCloseAccessibility = "receipt_close_accessibility"
        case receiptNoProviderTee = "receipt_no_provider_tee"
        case receiptVerifiedSummary = "receipt_verified_summary"
        case receiptGatewayOnlySummary = "receipt_gateway_only_summary"
        case receiptPendingSummary = "receipt_pending_summary"
        case receiptUnverifiedSummary = "receipt_unverified_summary"
        case receiptFailedSummary = "receipt_failed_summary"
        case receiptSectionResponse = "receipt_section_response"
        case receiptSectionHardware = "receipt_section_hardware"
        case receiptTechnicalDetails = "receipt_technical_details"
        case receiptFieldScope = "receipt_field_scope"
        case receiptScopeModelTee = "receipt_scope_model_tee"
        case receiptScopeGateway = "receipt_scope_gateway"
        case receiptFieldCompletionId = "receipt_field_completion_id"
        case receiptFieldSigningAlgo = "receipt_field_signing_algo"
        case receiptFieldSigningAddress = "receipt_field_signing_address"
        case receiptCopySigningAddressAccessibility = "receipt_copy_signing_address_accessibility"
        case receiptFieldVerifiedAt = "receipt_field_verified_at"
        case receiptEarlierRounds = "receipt_earlier_rounds"
        case receiptVerifyAgain = "receipt_verify_again"
        case receiptVerifyAgainAccessibility = "receipt_verify_again_accessibility"
        case receiptFieldStatus = "receipt_field_status"
        case receiptFieldModel = "receipt_field_model"
        case receiptFieldTier = "receipt_field_tier"
        case receiptFieldQuoteHash = "receipt_field_quote_hash"
        case receiptFieldMrtd = "receipt_field_mrtd"
        case receiptFieldPromptHash = "receipt_field_prompt_hash"
        case receiptFieldResponseHash = "receipt_field_response_hash"
        case receiptFieldUsage = "receipt_field_usage"
        case receiptCopyQuoteAccessibility = "receipt_copy_quote_accessibility"
        case receiptCopyMrtdAccessibility = "receipt_copy_mrtd_accessibility"
        case receiptCopyPromptHashAccessibility = "receipt_copy_prompt_hash_accessibility"
        case receiptCopyResponseHashAccessibility = "receipt_copy_response_hash_accessibility"
        case receiptOpenLedger = "receipt_open_ledger"
        case receiptOpenLedgerAccessibility = "receipt_open_ledger_accessibility"

        case composerPlaceholder = "composer_placeholder"
        case composerAccessibility = "composer_accessibility"
        case attach
        case attachAccessibility = "attach_accessibility"
        case collectTrace = "collect_trace"
        case collectTraceAccessibility = "collect_trace_accessibility"
        case collectTraceHint = "collect_trace_hint"
        case collectTraceDisabledTemporaryHint = "collect_trace_disabled_temporary_hint"
        case send
        case sendAccessibility = "send_accessibility"
        case stop
        case stopAccessibility = "stop_accessibility"
        case tierDisclosureNearAi = "tier_disclosure_near_ai"
        case tierDisclosureExternal = "tier_disclosure_external"
        case tierDisclosureIncognito = "tier_disclosure_incognito"
        case tierDisclosureTemporary = "tier_disclosure_temporary"

        case deleteConfirmTitle = "delete_confirm_title"
        case deleteConfirmBody = "delete_confirm_body"
        case deleteConfirmTemporaryBody = "delete_confirm_temporary_body"
        case deleteConfirmAction = "delete_confirm_action"
        case deleteConfirmCancel = "delete_confirm_cancel"

        case toolsMenuTitle = "tools_menu_title"
        case toolsMenuAccessibility = "tools_menu_accessibility"
        case toolGroupFiles = "tool_group_files"
        case toolGroupWeb = "tool_group_web"
        case toolGroupGithub = "tool_group_github"
        case toolsNeedsFolder = "tools_needs_folder"
        case toolsNeedsBraveKey = "tools_needs_brave_key"
        case toolsNeedsGithubToken = "tools_needs_github_token"
        case toolsModelUnsupported = "tools_model_unsupported"
        case toolLineRunning = "tool_line_running"
        case toolLineDone = "tool_line_done"
        case toolLineDeclined = "tool_line_declined"
        case toolLineError = "tool_line_error"
        case approvalTitle = "approval_title"
        case approvalAllow = "approval_allow"
        case approvalAllowForChat = "approval_allow_for_chat"
        case approvalDeny = "approval_deny"
        case approvalDenyReasonPlaceholder = "approval_deny_reason_placeholder"
        case toolsPrivacyNote = "tools_privacy_note"
        case settingsBraveKeyHelp = "settings_brave_key_help"
        case settingsGithubTokenHelp = "settings_github_token_help"
        case settingsCredentialPlaceholder = "settings_credential_placeholder"
        case settingsSave = "settings_save"
        case settingsAddFolder = "settings_add_folder"

        case errors
        case errorGeneric = "error_generic"
    }

    /// Every `{name}` placeholder declared by `chat_copy::CHAT_PLACEHOLDERS`.
    public static let placeholders: [String] = [
        "model",
        "count",
        "tool",
        "target",
        "tier",
        "title",
        "language",
        "file_name",
        "proof",
    ]

    /// Every top-level payload field this shell decodes, by wire name.
    public static let consumedFields: [String] = [
        "window_title",
        "return_to_chat",
        "return_to_chat_accessibility",
        "open_monitor",
        "open_monitor_accessibility",
        "new_chat",
        "new_chat_accessibility",
        "collapse_sidebar_accessibility",
        "expand_sidebar_accessibility",
        "search_placeholder",
        "search_accessibility",
        "group_pinned",
        "group_today",
        "group_yesterday",
        "group_previous_7_days",
        "group_older",
        "no_matching_chats",
        "no_chats_yet",
        "monitor_launcher_title",
        "monitor_waiting_one",
        "monitor_waiting_many",
        "monitor_paused",
        "account_sign_in",
        "account_settings_accessibility",
        "account_balance_title",
        "unknown_value",
        "rail_chat",
        "rail_open_chat",
        "model_picker_accessibility",
        "tier_badge_near_ai",
        "tier_badge_external",
        "tier_badge_incognito",
        "tier_badge_unknown",
        "temporary_toggle",
        "temporary_toggle_accessibility",
        "temporary_hint",
        "deployment_verified_at",
        "empty_heading",
        "empty_subtitle",
        "empty_subtitle_temporary",
        "starters",
        "copy",
        "jump_to_latest",
        "copied",
        "copy_response_accessibility",
        "copy_code_accessibility",
        "copy_code_plain_accessibility",
        "regenerate",
        "regenerate_accessibility",
        "version_previous",
        "version_next",
        "version_position",
        "pin",
        "unpin",
        "pin_chat_accessibility",
        "unpin_chat_accessibility",
        "rename",
        "rename_chat_accessibility",
        "delete",
        "delete_chat_accessibility",
        "remove_attachment_accessibility",
        "inspect_receipt_accessibility",
        "status_streaming",
        "status_cancelled",
        "status_failed",
        "receipt_title",
        "receipt_close_accessibility",
        "receipt_no_provider_tee",
        "receipt_verified_summary",
        "receipt_gateway_only_summary",
        "receipt_pending_summary",
        "receipt_unverified_summary",
        "receipt_failed_summary",
        "receipt_section_response",
        "receipt_section_hardware",
        "receipt_technical_details",
        "receipt_field_scope",
        "receipt_scope_model_tee",
        "receipt_scope_gateway",
        "receipt_field_completion_id",
        "receipt_field_signing_algo",
        "receipt_field_signing_address",
        "receipt_copy_signing_address_accessibility",
        "receipt_field_verified_at",
        "receipt_earlier_rounds",
        "receipt_verify_again",
        "receipt_verify_again_accessibility",
        "receipt_field_status",
        "receipt_field_model",
        "receipt_field_tier",
        "receipt_field_quote_hash",
        "receipt_field_mrtd",
        "receipt_field_prompt_hash",
        "receipt_field_response_hash",
        "receipt_field_usage",
        "receipt_copy_quote_accessibility",
        "receipt_copy_mrtd_accessibility",
        "receipt_copy_prompt_hash_accessibility",
        "receipt_copy_response_hash_accessibility",
        "receipt_open_ledger",
        "receipt_open_ledger_accessibility",
        "composer_placeholder",
        "composer_accessibility",
        "attach",
        "attach_accessibility",
        "collect_trace",
        "collect_trace_accessibility",
        "collect_trace_hint",
        "collect_trace_disabled_temporary_hint",
        "send",
        "send_accessibility",
        "stop",
        "stop_accessibility",
        "tier_disclosure_near_ai",
        "tier_disclosure_external",
        "tier_disclosure_incognito",
        "tier_disclosure_temporary",
        "delete_confirm_title",
        "delete_confirm_body",
        "delete_confirm_temporary_body",
        "delete_confirm_action",
        "delete_confirm_cancel",
        "tools_menu_title",
        "tools_menu_accessibility",
        "tool_group_files",
        "tool_group_web",
        "tool_group_github",
        "tools_needs_folder",
        "tools_needs_brave_key",
        "tools_needs_github_token",
        "tools_model_unsupported",
        "tool_line_running",
        "tool_line_done",
        "tool_line_declined",
        "tool_line_error",
        "approval_title",
        "approval_allow",
        "approval_allow_for_chat",
        "approval_deny",
        "approval_deny_reason_placeholder",
        "tools_privacy_note",
        "settings_brave_key_help",
        "settings_github_token_help",
        "settings_credential_placeholder",
        "settings_save",
        "settings_add_folder",
        "errors",
        "error_generic",
    ]

    /// Nested object wire fields decoded by this shell, by wire name.
    public static let consumedTables: [String: [String]] = [
        "starters": ChatStarterCopy.consumedFields,
    ]

    /// Decode the JSON payload, returning `nil` if decoding fails or any
    /// required string is empty.
    public static func decode(fromJSON json: String?) -> ChatCopy? {
        guard let data = json?.data(using: .utf8),
              let copy = try? JSONDecoder().decode(ChatCopy.self, from: data)
        else {
            return nil
        }
        let words: [String] = [
            copy.windowTitle, copy.returnToChat, copy.returnToChatAccessibility,
            copy.openMonitor, copy.openMonitorAccessibility,
            copy.newChat, copy.newChatAccessibility, copy.collapseSidebarAccessibility,
            copy.expandSidebarAccessibility, copy.searchPlaceholder, copy.searchAccessibility,
            copy.groupPinned, copy.groupToday, copy.groupYesterday, copy.groupPrevious7Days,
            copy.groupOlder, copy.noMatchingChats, copy.noChatsYet, copy.monitorLauncherTitle,
            copy.monitorWaitingOne, copy.monitorWaitingMany, copy.monitorPaused,
            copy.accountSignIn, copy.accountSettingsAccessibility, copy.accountBalanceTitle, copy.unknownValue,
            copy.railChat, copy.railOpenChat,
            copy.modelPickerAccessibility, copy.tierBadgeNearAi, copy.tierBadgeExternal,
            copy.tierBadgeIncognito, copy.tierBadgeUnknown, copy.temporaryToggle,
            copy.temporaryToggleAccessibility, copy.temporaryHint,
            copy.emptyHeading, copy.emptySubtitle, copy.emptySubtitleTemporary,
            copy.copy, copy.copied, copy.copyResponseAccessibility, copy.copyCodeAccessibility,
            copy.copyCodePlainAccessibility, copy.regenerate, copy.regenerateAccessibility,
            copy.versionPrevious, copy.versionNext, copy.versionPosition,
            copy.pin, copy.unpin, copy.pinChatAccessibility, copy.unpinChatAccessibility,
            copy.rename, copy.renameChatAccessibility, copy.delete, copy.deleteChatAccessibility,
            copy.removeAttachmentAccessibility, copy.inspectReceiptAccessibility,
            copy.statusStreaming, copy.statusCancelled, copy.statusFailed,
            copy.receiptTitle, copy.receiptCloseAccessibility, copy.receiptNoProviderTee,
            copy.receiptVerifiedSummary, copy.receiptGatewayOnlySummary,
            copy.receiptPendingSummary, copy.receiptUnverifiedSummary,
            copy.receiptFailedSummary, copy.receiptSectionResponse,
            copy.receiptSectionHardware, copy.receiptTechnicalDetails,
            copy.receiptFieldScope, copy.receiptScopeModelTee, copy.receiptScopeGateway,
            copy.receiptFieldCompletionId, copy.receiptFieldSigningAlgo,
            copy.receiptFieldSigningAddress, copy.receiptCopySigningAddressAccessibility,
            copy.receiptFieldVerifiedAt, copy.receiptEarlierRounds,
            copy.receiptVerifyAgain, copy.receiptVerifyAgainAccessibility,
            copy.receiptFieldStatus, copy.receiptFieldModel, copy.receiptFieldTier,
            copy.receiptFieldQuoteHash, copy.receiptFieldMrtd, copy.receiptFieldPromptHash,
            copy.receiptFieldResponseHash, copy.receiptFieldUsage,
            copy.receiptCopyQuoteAccessibility, copy.receiptCopyMrtdAccessibility,
            copy.receiptCopyPromptHashAccessibility, copy.receiptCopyResponseHashAccessibility,
            copy.receiptOpenLedger, copy.receiptOpenLedgerAccessibility,
            copy.composerPlaceholder, copy.composerAccessibility,
            copy.attach, copy.attachAccessibility, copy.collectTrace, copy.collectTraceAccessibility,
            copy.collectTraceHint, copy.collectTraceDisabledTemporaryHint,
            copy.send, copy.sendAccessibility, copy.stop, copy.stopAccessibility,
            copy.tierDisclosureNearAi, copy.tierDisclosureExternal,
            copy.tierDisclosureIncognito, copy.tierDisclosureTemporary,
            copy.deleteConfirmTitle, copy.deleteConfirmBody, copy.deleteConfirmTemporaryBody,
            copy.deleteConfirmAction, copy.deleteConfirmCancel,
            copy.toolsMenuTitle, copy.toolsMenuAccessibility,
            copy.toolGroupFiles, copy.toolGroupWeb, copy.toolGroupGithub,
            copy.toolsNeedsFolder, copy.toolsNeedsBraveKey, copy.toolsNeedsGithubToken,
            copy.toolsModelUnsupported,
            copy.toolLineRunning, copy.toolLineDone, copy.toolLineDeclined, copy.toolLineError,
            copy.approvalTitle, copy.approvalAllow, copy.approvalAllowForChat,
            copy.approvalDeny, copy.approvalDenyReasonPlaceholder, copy.toolsPrivacyNote,
            copy.settingsBraveKeyHelp, copy.settingsGithubTokenHelp, copy.settingsCredentialPlaceholder,
            copy.settingsSave, copy.settingsAddFolder,
            copy.errorGeneric,
        ]
        guard !words.contains(where: \.isEmpty),
              copy.starters.allSatisfy(\.isWhole),
              !copy.errors.isEmpty,
              !copy.errors.values.contains(where: \.isEmpty)
        else {
            return nil
        }
        return copy
    }

    /// Replace declared `{name}` holes in `template`.
    public func format(_ template: String, values: [String: String]) -> String {
        var result = template
        for (key, value) in values {
            result = result.replacingOccurrences(of: "{\(key)}", with: value)
        }
        return result
    }

    /// User-facing inline error message for a fixed daemon `chat-*` label.
    public func errorMessage(for label: String?) -> String {
        guard let label, let message = errors[label], !message.isEmpty else { return errorGeneric }
        return message
    }

    /// Top-bar / turn pill label for a wire `tier` string.
    public func tierBadge(for tier: String?) -> String {
        switch tier {
        case "near_ai": return tierBadgeNearAi
        case "external": return tierBadgeExternal
        case "incognito": return tierBadgeIncognito
        default: return tierBadgeUnknown
        }
    }

    /// Composer disclosure line, failing closed for unknown or absent tiers
    /// to `tierDisclosureIncognito` (which claims the least).
    public func tierDisclosure(for tier: String?, temporary: Bool = false) -> String {
        if temporary { return tierDisclosureTemporary }
        switch tier {
        case "near_ai": return tierDisclosureNearAi
        case "external": return tierDisclosureExternal
        default: return tierDisclosureIncognito
        }
    }

    /// Sidebar bucket heading matching `ChatThreadGrouping.Bucket`.
    public func groupHeading(for bucket: ChatThreadGrouping.Bucket) -> String {
        switch bucket {
        case .pinned: return groupPinned
        case .today: return groupToday
        case .yesterday: return groupYesterday
        case .previous7Days: return groupPrevious7Days
        case .older: return groupOlder
        }
    }

    /// Waiting sessions label for the Monitor launcher card.
    public func waitingBadge(count: Int) -> String {
        count == 1 ? monitorWaitingOne : format(monitorWaitingMany, values: ["count": String(count)])
    }

    public func modelPickerLabel(model: String) -> String {
        format(modelPickerAccessibility, values: ["model": model])
    }

    public func emptySubtitleText(model: String, tier: String, temporary: Bool) -> String {
        format(
            temporary ? emptySubtitleTemporary : emptySubtitle,
            values: ["model": model, "tier": tier])
    }

    public func versionPositionText(index: Int, count: Int) -> String {
        format(versionPosition, values: ["index": String(index), "count": String(count)])
    }

    public func copyCodeLabel(language: String?) -> String {
        guard let language, !language.isEmpty else { return copyCodePlainAccessibility }
        return format(copyCodeAccessibility, values: ["language": language])
    }

    public func pinChatLabel(title: String, pinned: Bool) -> String {
        format(pinned ? unpinChatAccessibility : pinChatAccessibility, values: ["title": title])
    }

    public func renameChatLabel(title: String) -> String {
        format(renameChatAccessibility, values: ["title": title])
    }

    public func deleteChatLabel(title: String) -> String {
        format(deleteChatAccessibility, values: ["title": title])
    }

    public func removeAttachmentLabel(fileName: String) -> String {
        format(removeAttachmentAccessibility, values: ["file_name": fileName])
    }

    public func inspectReceiptLabel(proof: String, model: String) -> String {
        format(inspectReceiptAccessibility, values: ["proof": proof, "model": model])
    }

    public func toolGroupLabel(for group: String) -> String {
        switch group {
        case "files": return toolGroupFiles
        case "web": return toolGroupWeb
        case "github": return toolGroupGithub
        default: return group
        }
    }

    public func toolNeedsHint(for needs: String?) -> String? {
        switch needs {
        case "folder": return toolsNeedsFolder
        case "brave_key": return toolsNeedsBraveKey
        case "github_token": return toolsNeedsGithubToken
        default: return nil
        }
    }

    /// `outcome` is the daemon's `ToolOutcome` (`ran`, `declined`, `error`,
    /// `cancelled`), or nil while the call runs. Anything else, including an
    /// empty or missing outcome, never reads as success.
    public func toolLineText(tool: String, outcome: String?) -> String {
        switch outcome {
        case nil: return format(toolLineRunning, values: ["tool": tool])
        case "ran": return format(toolLineDone, values: ["tool": tool])
        case "declined", "cancelled": return format(toolLineDeclined, values: ["tool": tool])
        default: return format(toolLineError, values: ["tool": tool])
        }
    }

    public func approvalTitleText(tool: String, target: String?) -> String {
        format(approvalTitle, values: ["tool": tool, "target": target ?? ""])
            .trimmingCharacters(in: .whitespaces)
    }

    public func signatureScopeLabel(for signatureKind: String?) -> String? {
        switch signatureKind {
        case "provider_tee": return receiptScopeModelTee
        case "gateway": return receiptScopeGateway
        default: return nil
        }
    }

    public func earlierRoundsHeading(count: Int) -> String {
        format(receiptEarlierRounds, values: ["count": String(count)])
    }
}
