//! Centralized UI wording for Near AI Gateway Chat, shared across all desktop
//! shells (macOS SwiftUI, Linux GTK, Windows WinUI) over the C ABI.
//!
//! Every new user-facing string here is marked `DRAFT, NEEDS APPROVAL` pending
//! owner sign-off (see `docs/superpowers/plans/2026-12-04-gateway-chat-main-experience.md`
//! §4.5 and `docs/ui-copy-guide.md`).
//!
//! Disclosures use platform-neutral `"this computer"` (never `"this Mac"`),
//! reuse `brand::APP_NAME` for the window title, and fail closed when a model's
//! tier is unknown.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::managed::models::ModelTier;

/// Every `{name}` placeholder that [`chat_copy`] templates may carry.
///
/// Shells substitute only these holes and never author fallback prose.
pub const CHAT_PLACEHOLDERS: &[&str] = &[
    "model",
    "count",
    "tier",
    "title",
    "language",
    "file_name",
    "proof",
    "tool",
    "target",
];

/// Composer 1-line disclosure for [`ModelTier::NearAi`].
/// DRAFT, NEEDS APPROVAL.
pub const TIER_DISCLOSURE_NEAR_AI: &str =
    "NEAR AI Confidential TEE \u{00b7} Chats stay on this computer";

/// Composer 1-line disclosure for [`ModelTier::External`].
/// DRAFT, NEEDS APPROVAL.
pub const TIER_DISCLOSURE_EXTERNAL: &str =
    "3P Confidential TEE \u{00b7} Chats stay on this computer";

/// Composer 1-line disclosure for [`ModelTier::Incognito`] and fail-closed
/// fallback for [`ModelTier::Unknown`].
/// DRAFT, NEEDS APPROVAL.
pub const TIER_DISCLOSURE_INCOGNITO: &str =
    "Routed via NEAR AI gateway \u{00b7} No provider TEE \u{00b7} Chats stay on this computer";

/// Composer 1-line disclosure when temporary chat is active.
/// DRAFT, NEEDS APPROVAL.
pub const TIER_DISCLOSURE_TEMPORARY: &str = "Temporary chat \u{00b7} Not saved on this computer";

/// One-line composer disclosure for `tier`.
///
/// Fails closed for [`ModelTier::Unknown`] to [`TIER_DISCLOSURE_INCOGNITO`],
/// which claims the least. Uses `"this computer"`, never a platform-specific
/// machine name.
#[must_use]
pub fn tier_disclosure(tier: ModelTier) -> &'static str {
    match tier {
        ModelTier::NearAi => TIER_DISCLOSURE_NEAR_AI,
        ModelTier::External => TIER_DISCLOSURE_EXTERNAL,
        ModelTier::Incognito | ModelTier::Unknown => TIER_DISCLOSURE_INCOGNITO,
    }
}

/// Starter card shown on the Chat empty state.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatStarterCopy {
    /// Stable starter identifier.
    pub id: String,
    /// Card title. DRAFT, NEEDS APPROVAL.
    pub title: String,
    /// Short card subtitle. DRAFT, NEEDS APPROVAL.
    pub subtitle: String,
    /// Prompt text inserted/sent when the card is chosen. DRAFT, NEEDS APPROVAL.
    pub prompt: String,
}

/// Complete Gateway Chat UI copy table exported across the C ABI.
///
/// Every new string carries `DRAFT, NEEDS APPROVAL` until owner review.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatCopy {
    // -- Window & cross-window navigation -----------------------------------
    /// Chat window title: "Chat" before the app's name, so it differs from
    /// the Monitor's title in the window switcher (owner, 2026-12-06).
    pub window_title: String,
    /// Monitor titlebar pill returning to Chat. DRAFT, NEEDS APPROVAL.
    pub return_to_chat: String,
    /// Accessible name for [`Self::return_to_chat`]. DRAFT, NEEDS APPROVAL.
    pub return_to_chat_accessibility: String,
    /// Top-bar button opening Gateway Monitor. DRAFT, NEEDS APPROVAL.
    pub open_monitor: String,
    /// Accessible name for [`Self::open_monitor`]. DRAFT, NEEDS APPROVAL.
    pub open_monitor_accessibility: String,

    // -- Sidebar: actions, search, groups, Monitor launcher, account --------
    /// Button starting a new chat thread. DRAFT, NEEDS APPROVAL.
    pub new_chat: String,
    /// Accessible name for [`Self::new_chat`]. DRAFT, NEEDS APPROVAL.
    pub new_chat_accessibility: String,
    /// Accessible name for the sidebar collapse control. DRAFT, NEEDS APPROVAL.
    pub collapse_sidebar_accessibility: String,
    /// Accessible name for the sidebar expand control. DRAFT, NEEDS APPROVAL.
    pub expand_sidebar_accessibility: String,
    /// Search input placeholder. DRAFT, NEEDS APPROVAL.
    pub search_placeholder: String,
    /// Search input accessible name. DRAFT, NEEDS APPROVAL.
    pub search_accessibility: String,
    /// Thread list group heading: pinned chats. DRAFT, NEEDS APPROVAL.
    pub group_pinned: String,
    /// Thread list group heading: today. DRAFT, NEEDS APPROVAL.
    pub group_today: String,
    /// Thread list group heading: yesterday. DRAFT, NEEDS APPROVAL.
    pub group_yesterday: String,
    /// Thread list group heading: previous 7 days. DRAFT, NEEDS APPROVAL.
    pub group_previous_7_days: String,
    /// Thread list group heading: older. DRAFT, NEEDS APPROVAL.
    pub group_older: String,
    /// Empty search result label. DRAFT, NEEDS APPROVAL.
    pub no_matching_chats: String,
    /// Empty thread list label when loaded with zero threads. DRAFT, NEEDS APPROVAL.
    pub no_chats_yet: String,
    /// Docked Monitor launcher card title. DRAFT, NEEDS APPROVAL.
    pub monitor_launcher_title: String,
    /// Waiting sessions badge singular. DRAFT, NEEDS APPROVAL.
    pub monitor_waiting_one: String,
    /// Waiting sessions badge plural (`{count}`). DRAFT, NEEDS APPROVAL.
    pub monitor_waiting_many: String,
    /// Monitor launcher status when watching is paused. DRAFT, NEEDS APPROVAL.
    pub monitor_paused: String,
    /// Account footer sign-in button. DRAFT, NEEDS APPROVAL.
    pub account_sign_in: String,
    /// Account footer settings gear accessible name. DRAFT, NEEDS APPROVAL.
    pub account_settings_accessibility: String,
    /// Chat sidebar account footer title, above the NEAR AI balance. Approved by the owner 2026-12-07.
    pub account_balance_title: String,
    /// Placeholder dash when a count or balance is unknown. DRAFT, NEEDS APPROVAL.
    pub unknown_value: String,

    // -- macOS edge rail: Chat peek -----------------------------------------
    /// Edge rail tile label and the Chat peek's heading. Approved by the owner 2026-12-06.
    pub rail_chat: String,
    /// Edge rail Chat peek row that opens the Chat window. Approved by the owner 2026-12-06.
    pub rail_open_chat: String,

    // -- Top bar, model picker & privacy tier pills -------------------------
    /// Model picker button accessible name (`{model}`). DRAFT, NEEDS APPROVAL.
    pub model_picker_accessibility: String,
    /// Tier badge for NEAR AI TEE models. DRAFT, NEEDS APPROVAL.
    pub tier_badge_near_ai: String,
    /// Tier badge for third-party TEE models. DRAFT, NEEDS APPROVAL.
    pub tier_badge_external: String,
    /// Top-bar / turn pill for Incognito / gateway-only models. DRAFT, NEEDS APPROVAL.
    pub tier_badge_incognito: String,
    /// Top-bar / turn pill when tier is unknown. DRAFT, NEEDS APPROVAL.
    pub tier_badge_unknown: String,
    /// Temporary chat toggle button label. DRAFT, NEEDS APPROVAL.
    pub temporary_toggle: String,
    /// Accessible name for [`Self::temporary_toggle`]. DRAFT, NEEDS APPROVAL.
    pub temporary_toggle_accessibility: String,
    /// Inline scope hint shown beside Temporary toggle when active/focused.
    /// DRAFT, NEEDS APPROVAL.
    pub temporary_hint: String,
    /// Label for the time a model's deployment quote was verified. DRAFT, NEEDS APPROVAL.
    pub deployment_verified_at: String,

    // -- Empty state & 4 starters -------------------------------------------
    /// Centered heading on the empty chat screen. DRAFT, NEEDS APPROVAL.
    pub empty_heading: String,
    /// Active model and tier summary (`{model}`, `{tier}`). DRAFT, NEEDS APPROVAL.
    pub empty_subtitle: String,
    /// Active model and tier summary while Temporary is on (`{model}`, `{tier}`).
    /// DRAFT, NEEDS APPROVAL.
    pub empty_subtitle_temporary: String,
    /// Three prompt starter cards. DRAFT, NEEDS APPROVAL.
    pub starters: Vec<ChatStarterCopy>,

    // -- Thread actions & Rule 5 accessible names ---------------------------
    /// Visible Copy button label. DRAFT, NEEDS APPROVAL.
    pub copy: String,
    /// Action that resumes following the latest turn. DRAFT, NEEDS APPROVAL.
    pub jump_to_latest: String,
    /// Brief in-place Copied confirmation label. DRAFT, NEEDS APPROVAL.
    pub copied: String,
    /// Accessible name for copying an assistant response. DRAFT, NEEDS APPROVAL.
    pub copy_response_accessibility: String,
    /// Accessible name for copying a labeled code block (`{language}`).
    /// DRAFT, NEEDS APPROVAL.
    pub copy_code_accessibility: String,
    /// Accessible name for copying an unlabeled code block. DRAFT, NEEDS APPROVAL.
    pub copy_code_plain_accessibility: String,
    /// Visible Regenerate button label. DRAFT, NEEDS APPROVAL.
    pub regenerate: String,
    /// Accessible name for regenerating an assistant response. DRAFT, NEEDS APPROVAL.
    pub regenerate_accessibility: String,
    /// Visible Pin button label. DRAFT, NEEDS APPROVAL.
    pub pin: String,
    /// Visible Unpin button label. DRAFT, NEEDS APPROVAL.
    pub unpin: String,
    /// Accessible name for pinning a thread (`{title}`). DRAFT, NEEDS APPROVAL.
    pub pin_chat_accessibility: String,
    /// Accessible name for unpinning a thread (`{title}`). DRAFT, NEEDS APPROVAL.
    pub unpin_chat_accessibility: String,
    /// Visible Rename button label. DRAFT, NEEDS APPROVAL.
    pub rename: String,
    /// Accessible name for renaming a thread (`{title}`). DRAFT, NEEDS APPROVAL.
    pub rename_chat_accessibility: String,
    /// Visible Delete button label. DRAFT, NEEDS APPROVAL.
    pub delete: String,
    /// Accessible name for deleting a thread (`{title}`). DRAFT, NEEDS APPROVAL.
    pub delete_chat_accessibility: String,
    /// Accessible name for removing an attached file chip (`{file_name}`).
    /// DRAFT, NEEDS APPROVAL.
    pub remove_attachment_accessibility: String,
    /// Accessible name for inspecting a turn's receipt pill (`{proof}`, `{model}`).
    /// DRAFT, NEEDS APPROVAL.
    pub inspect_receipt_accessibility: String,
    /// Inline status while streaming. DRAFT, NEEDS APPROVAL.
    pub status_streaming: String,
    /// Inline status when stopped by user. DRAFT, NEEDS APPROVAL.
    pub status_cancelled: String,
    /// Inline status when turn failed. DRAFT, NEEDS APPROVAL.
    pub status_failed: String,

    // -- Attestation receipt drawer -----------------------------------------
    /// Receipt drawer heading. DRAFT, NEEDS APPROVAL.
    pub receipt_title: String,
    /// Accessible name for closing the receipt drawer. DRAFT, NEEDS APPROVAL.
    pub receipt_close_accessibility: String,
    /// Badge shown when a model runs without a provider TEE. DRAFT, NEEDS APPROVAL.
    pub receipt_no_provider_tee: String,
    /// Summary sentence for a verified provider TEE receipt. DRAFT, NEEDS APPROVAL.
    pub receipt_verified_summary: String,
    /// Summary sentence for a gateway-only receipt. DRAFT, NEEDS APPROVAL.
    pub receipt_gateway_only_summary: String,
    /// Summary sentence while receipt verification is pending. DRAFT, NEEDS APPROVAL.
    pub receipt_pending_summary: String,
    /// Summary sentence when a receipt is unattested, unavailable, or unrecorded.
    /// DRAFT, NEEDS APPROVAL.
    pub receipt_unverified_summary: String,
    /// Summary sentence when a verification check actively failed. DRAFT, NEEDS APPROVAL.
    pub receipt_failed_summary: String,
    /// Response card section heading. DRAFT, NEEDS APPROVAL.
    pub receipt_section_response: String,
    /// Hardware attestation collapsible section heading. DRAFT, NEEDS APPROVAL.
    pub receipt_section_hardware: String,
    /// Technical details collapsible section heading. DRAFT, NEEDS APPROVAL.
    pub receipt_technical_details: String,
    /// Receipt field label: signature scope. DRAFT, NEEDS APPROVAL.
    pub receipt_field_scope: String,
    /// Signature scope value for provider TEE. DRAFT, NEEDS APPROVAL.
    pub receipt_scope_model_tee: String,
    /// Signature scope value for NEAR AI gateway. DRAFT, NEEDS APPROVAL.
    pub receipt_scope_gateway: String,
    /// Receipt field label: completion ID. DRAFT, NEEDS APPROVAL.
    pub receipt_field_completion_id: String,
    /// Receipt field label: signing algorithm. DRAFT, NEEDS APPROVAL.
    pub receipt_field_signing_algo: String,
    /// Receipt field label: signing address. DRAFT, NEEDS APPROVAL.
    pub receipt_field_signing_address: String,
    /// Accessible name for copying signing address. DRAFT, NEEDS APPROVAL.
    pub receipt_copy_signing_address_accessibility: String,
    /// Receipt field label: verification timestamp. DRAFT, NEEDS APPROVAL.
    pub receipt_field_verified_at: String,
    /// Earlier tool rounds section heading (`{count}`). DRAFT, NEEDS APPROVAL.
    pub receipt_earlier_rounds: String,
    /// Re-verify receipt button label. DRAFT, NEEDS APPROVAL.
    pub receipt_verify_again: String,
    /// Accessible name for [`Self::receipt_verify_again`]. DRAFT, NEEDS APPROVAL.
    pub receipt_verify_again_accessibility: String,
    /// Receipt field label: proof status. DRAFT, NEEDS APPROVAL.
    pub receipt_field_status: String,
    /// Receipt field label: model. DRAFT, NEEDS APPROVAL.
    pub receipt_field_model: String,
    /// Receipt field label: privacy tier. DRAFT, NEEDS APPROVAL.
    pub receipt_field_tier: String,
    /// Receipt field label: TDX quote hash. DRAFT, NEEDS APPROVAL.
    pub receipt_field_quote_hash: String,
    /// Receipt field label: MRTD measurement. DRAFT, NEEDS APPROVAL.
    pub receipt_field_mrtd: String,
    /// Receipt field label: prompt SHA-256. DRAFT, NEEDS APPROVAL.
    pub receipt_field_prompt_hash: String,
    /// Receipt field label: response SHA-256. DRAFT, NEEDS APPROVAL.
    pub receipt_field_response_hash: String,
    /// Receipt field label: token usage and priced cost. DRAFT, NEEDS APPROVAL.
    pub receipt_field_usage: String,
    /// Accessible name for copying TDX quote hash. DRAFT, NEEDS APPROVAL.
    pub receipt_copy_quote_accessibility: String,
    /// Accessible name for copying enclave MRTD. DRAFT, NEEDS APPROVAL.
    pub receipt_copy_mrtd_accessibility: String,
    /// Accessible name for copying prompt hash. DRAFT, NEEDS APPROVAL.
    pub receipt_copy_prompt_hash_accessibility: String,
    /// Accessible name for copying response hash. DRAFT, NEEDS APPROVAL.
    pub receipt_copy_response_hash_accessibility: String,
    /// Receipt drawer CTA button (Rule 1: 2 words). DRAFT, NEEDS APPROVAL.
    pub receipt_open_ledger: String,
    /// Accessible name for [`Self::receipt_open_ledger`]. DRAFT, NEEDS APPROVAL.
    pub receipt_open_ledger_accessibility: String,

    // -- Composer & inline scope hints --------------------------------------
    /// Composer text input placeholder. DRAFT, NEEDS APPROVAL.
    pub composer_placeholder: String,
    /// Composer text input accessible name. DRAFT, NEEDS APPROVAL.
    pub composer_accessibility: String,
    /// Visible Attach button label. DRAFT, NEEDS APPROVAL.
    pub attach: String,
    /// Accessible name for [`Self::attach`]. DRAFT, NEEDS APPROVAL.
    pub attach_accessibility: String,
    /// Visible Collect trace toggle label (off by default). DRAFT, NEEDS APPROVAL.
    pub collect_trace: String,
    /// Accessible name for [`Self::collect_trace`]. DRAFT, NEEDS APPROVAL.
    pub collect_trace_accessibility: String,
    /// Inline scope hint beside Collect trace when active/focused. DRAFT, NEEDS APPROVAL.
    pub collect_trace_hint: String,
    /// Inline hint explaining why Collect trace is disabled in temporary chats.
    /// DRAFT, NEEDS APPROVAL.
    pub collect_trace_disabled_temporary_hint: String,
    /// Visible Send button label. DRAFT, NEEDS APPROVAL.
    pub send: String,
    /// Accessible name for [`Self::send`]. DRAFT, NEEDS APPROVAL.
    pub send_accessibility: String,
    /// Visible Stop button label while streaming. DRAFT, NEEDS APPROVAL.
    pub stop: String,
    /// Accessible name for [`Self::stop`]. DRAFT, NEEDS APPROVAL.
    pub stop_accessibility: String,
    /// Composer disclosure line for `near_ai`. DRAFT, NEEDS APPROVAL.
    pub tier_disclosure_near_ai: String,
    /// Composer disclosure line for `external`. DRAFT, NEEDS APPROVAL.
    pub tier_disclosure_external: String,
    /// Composer disclosure line for `incognito` / unknown. DRAFT, NEEDS APPROVAL.
    pub tier_disclosure_incognito: String,
    /// Composer disclosure line when Temporary chat is enabled. DRAFT, NEEDS APPROVAL.
    pub tier_disclosure_temporary: String,

    // -- Delete confirmation ------------------------------------------------
    /// Delete chat confirmation title (Rule 4: distinct from button). DRAFT, NEEDS APPROVAL.
    pub delete_confirm_title: String,
    /// Delete chat confirmation body for saved chats. DRAFT, NEEDS APPROVAL.
    pub delete_confirm_body: String,
    /// Delete chat confirmation body for temporary chats. DRAFT, NEEDS APPROVAL.
    pub delete_confirm_temporary_body: String,
    /// Delete chat confirmation primary button. DRAFT, NEEDS APPROVAL.
    pub delete_confirm_action: String,
    /// Delete chat confirmation cancel button. DRAFT, NEEDS APPROVAL.
    pub delete_confirm_cancel: String,

    // -- Chat tools (menu, call lines, approval card, privacy note) ---------
    /// Composer Tools menu button label. DRAFT, NEEDS APPROVAL.
    pub tools_menu_title: String,
    /// Accessible name for [`Self::tools_menu_title`]. DRAFT, NEEDS APPROVAL.
    pub tools_menu_accessibility: String,
    /// Tool group label for local files. DRAFT, NEEDS APPROVAL.
    pub tool_group_files: String,
    /// Tool group label for web search and page fetch. DRAFT, NEEDS APPROVAL.
    pub tool_group_web: String,
    /// Tool group label for GitHub connector. DRAFT, NEEDS APPROVAL.
    pub tool_group_github: String,
    /// Setup hint when no local folder is picked. DRAFT, NEEDS APPROVAL.
    pub tools_needs_folder: String,
    /// Setup hint when no Brave Search key is stored. DRAFT, NEEDS APPROVAL.
    pub tools_needs_brave_key: String,
    /// Setup hint when no GitHub token is stored. DRAFT, NEEDS APPROVAL.
    pub tools_needs_github_token: String,
    /// Notice in Tools menu when the selected model rejected tools. DRAFT, NEEDS APPROVAL.
    pub tools_model_unsupported: String,
    /// Tool-call line while running (`{tool}`). DRAFT, NEEDS APPROVAL.
    pub tool_line_running: String,
    /// Tool-call line when completed (`{tool}`). DRAFT, NEEDS APPROVAL.
    pub tool_line_done: String,
    /// Tool-call line when declined (`{tool}`). DRAFT, NEEDS APPROVAL.
    pub tool_line_declined: String,
    /// Tool-call line on error (`{tool}`). DRAFT, NEEDS APPROVAL.
    pub tool_line_error: String,
    /// Write approval card title (`{tool}`, `{target}`). DRAFT, NEEDS APPROVAL.
    pub approval_title: String,
    /// Allow button on write approval card. DRAFT, NEEDS APPROVAL.
    pub approval_allow: String,
    /// Allow-for-this-chat button on write approval card. DRAFT, NEEDS APPROVAL.
    pub approval_allow_for_chat: String,
    /// Deny button on write approval card. DRAFT, NEEDS APPROVAL.
    pub approval_deny: String,
    /// Optional feedback placeholder when denying a write. DRAFT, NEEDS APPROVAL.
    pub approval_deny_reason_placeholder: String,
    /// Privacy note explaining where tool results go. DRAFT, NEEDS APPROVAL.
    pub tools_privacy_note: String,

    // -- Fixed `chat-*` error messages --------------------------------------
    /// Map from fixed daemon `chat-*` error label to user-facing message.
    /// DRAFT, NEEDS APPROVAL.
    pub errors: BTreeMap<String, String>,
    /// Fallback message for an unrecognised chat error label. DRAFT, NEEDS APPROVAL.
    pub error_generic: String,
}

/// Fixed daemon `chat-*` error label -> user-facing inline message.
///
/// DRAFT, NEEDS APPROVAL.
const CHAT_ERROR_ENTRIES: &[(&str, &str)] = &[
    (
        "chat-near-ai-sign-in-required",
        "Sign in to NEAR AI to send a message.",
    ),
    (
        "chat-near-ai-balance-too-low",
        "Add funds to your NEAR AI balance to send a message.",
    ),
    (
        "chat-model-unavailable",
        "That model isn't available on NEAR AI. Choose another.",
    ),
    ("chat-thread-not-found", "This chat could not be found."),
    (
        "chat-stream-already-active",
        "Wait for the current response to finish or choose Stop.",
    ),
    (
        "chat-temporary-cannot-collect",
        "Temporary chats can't be collected as traces.",
    ),
    (
        "chat-attachment-too-large",
        "That file is too large to attach to this chat.",
    ),
    (
        "chat-attachment-invalid",
        "That file can't be attached. Choose a plain UTF-8 text file.",
    ),
    (
        "chat-storage-unavailable",
        "Local chat storage isn't available on this computer.",
    ),
    (
        "chat-upstream-failed",
        "NEAR AI couldn't complete that request. Try again.",
    ),
    (
        "chat-upstream-rate-limited",
        "NEAR AI rate-limited this request. Wait a moment and try again.",
    ),
    (
        "chat-upstream-timeout",
        "The request to NEAR AI timed out. Try again.",
    ),
    (
        "chat-model-no-tools",
        "This model can't use tools. Turn tools off or switch models.",
    ),
    (
        "chat-tool-rounds-exceeded",
        "Stopped after reaching the tool step limit for this turn.",
    ),
    (
        "chat-tool-credential-unavailable",
        "Couldn't reach the credential store on this computer.",
    ),
];

/// Fallback message for an unrecognised `chat-*` error label.
/// DRAFT, NEEDS APPROVAL.
pub const ERROR_GENERIC: &str = "Something went wrong sending this message. Try again.";

/// Look up the user-facing inline message for a fixed daemon `chat-*` error
/// label, falling back to [`ERROR_GENERIC`].
#[must_use]
pub fn error_message(label: &str) -> &'static str {
    CHAT_ERROR_ENTRIES
        .iter()
        .find(|(key, _)| *key == label)
        .map_or(ERROR_GENERIC, |(_, message)| *message)
}

/// Build the complete Gateway Chat copy table.
#[must_use]
pub fn chat_copy() -> ChatCopy {
    let errors = CHAT_ERROR_ENTRIES
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();

    ChatCopy {
        window_title: concat!("Chat — ", crate::app_name!()).to_owned(),
        // DRAFT, NEEDS APPROVAL
        return_to_chat: "\u{2190} Chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        return_to_chat_accessibility: "Return to Chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        open_monitor: "Monitor".to_owned(),
        // DRAFT, NEEDS APPROVAL
        open_monitor_accessibility: "Open Gateway Monitor".to_owned(),

        // DRAFT, NEEDS APPROVAL
        new_chat: "New chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        new_chat_accessibility: "Start new chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        collapse_sidebar_accessibility: "Hide sidebar".to_owned(),
        // DRAFT, NEEDS APPROVAL
        expand_sidebar_accessibility: "Show sidebar".to_owned(),
        // DRAFT, NEEDS APPROVAL
        search_placeholder: "Search chats".to_owned(),
        // DRAFT, NEEDS APPROVAL
        search_accessibility: "Search local chats".to_owned(),
        // DRAFT, NEEDS APPROVAL
        group_pinned: "Pinned".to_owned(),
        // DRAFT, NEEDS APPROVAL
        group_today: "Today".to_owned(),
        // DRAFT, NEEDS APPROVAL
        group_yesterday: "Yesterday".to_owned(),
        // DRAFT, NEEDS APPROVAL
        group_previous_7_days: "Previous 7 days".to_owned(),
        // DRAFT, NEEDS APPROVAL
        group_older: "Older".to_owned(),
        // DRAFT, NEEDS APPROVAL
        no_matching_chats: "No matching chats".to_owned(),
        // DRAFT, NEEDS APPROVAL
        no_chats_yet: "No chats yet".to_owned(),
        // DRAFT, NEEDS APPROVAL
        monitor_launcher_title: "Gateway Monitor".to_owned(),
        // DRAFT, NEEDS APPROVAL
        monitor_waiting_one: "1 waiting".to_owned(),
        // DRAFT, NEEDS APPROVAL
        monitor_waiting_many: "{count} waiting".to_owned(),
        // DRAFT, NEEDS APPROVAL
        monitor_paused: "Paused".to_owned(),
        // DRAFT, NEEDS APPROVAL
        account_sign_in: "Sign in".to_owned(),
        // DRAFT, NEEDS APPROVAL
        account_settings_accessibility: "Open Settings".to_owned(),
        // Approved by the owner 2026-12-07.
        account_balance_title: "NEAR AI balance".to_owned(),
        // DRAFT, NEEDS APPROVAL
        unknown_value: "\u{2014}".to_owned(),

        rail_chat: "Chat".to_owned(),
        rail_open_chat: "Open Chat".to_owned(),

        // DRAFT, NEEDS APPROVAL
        model_picker_accessibility: "Choose model, currently {model}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_badge_near_ai: "NEAR AI TEE".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_badge_external: "3P TEE".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_badge_incognito: "Incognito".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_badge_unknown: "Unverified".to_owned(),
        // DRAFT, NEEDS APPROVAL
        temporary_toggle: "Temporary".to_owned(),
        // DRAFT, NEEDS APPROVAL
        temporary_toggle_accessibility: "Toggle temporary chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        temporary_hint: TIER_DISCLOSURE_TEMPORARY.to_owned(),
        deployment_verified_at: "Deployment verified".to_owned(),

        // DRAFT, NEEDS APPROVAL
        empty_heading: "Private chat on NEAR AI".to_owned(),
        // DRAFT, NEEDS APPROVAL
        empty_subtitle: "Using {model} \u{00b7} {tier}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        empty_subtitle_temporary: "Using {model} \u{00b7} {tier} \u{00b7} Temporary".to_owned(),
        // DRAFT, NEEDS APPROVAL
        starters: vec![
            ChatStarterCopy {
                id: "audit".to_owned(),
                title: "Audit webhook handler".to_owned(),
                subtitle: "Check Rust code for idempotency races".to_owned(),
                prompt: "Review webhook_handler.rs for idempotency race conditions and missing signature verification."
                    .to_owned(),
            },
            ChatStarterCopy {
                id: "tdx".to_owned(),
                title: "Explain TDX attestation".to_owned(),
                subtitle: "How MRTD and quote hashes verify enclaves".to_owned(),
                prompt: "How does Intel TDX MRTD verification prove this chat ran inside an attested TEE?"
                    .to_owned(),
            },
            ChatStarterCopy {
                id: "sqlite".to_owned(),
                title: "Write SQLite WAL test".to_owned(),
                subtitle: "Generate an isolated Rust integration test".to_owned(),
                prompt: "Write a minimal Rust test verifying SQLite WAL mode survives concurrent readers."
                    .to_owned(),
            },
        ],

        // DRAFT, NEEDS APPROVAL
        copy: "Copy".to_owned(),
        // DRAFT, NEEDS APPROVAL
        copied: "Copied".to_owned(),
        // DRAFT, NEEDS APPROVAL
        copy_response_accessibility: "Copy response".to_owned(),
        // DRAFT, NEEDS APPROVAL
        copy_code_accessibility: "Copy {language} code block".to_owned(),
        // DRAFT, NEEDS APPROVAL
        copy_code_plain_accessibility: "Copy code block".to_owned(),
        // DRAFT, NEEDS APPROVAL
        regenerate: "Regenerate".to_owned(),
        // DRAFT, NEEDS APPROVAL
        regenerate_accessibility: "Regenerate response".to_owned(),
        // DRAFT, NEEDS APPROVAL
        pin: "Pin".to_owned(),
        // DRAFT, NEEDS APPROVAL
        unpin: "Unpin".to_owned(),
        // DRAFT, NEEDS APPROVAL
        pin_chat_accessibility: "Pin chat {title}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        unpin_chat_accessibility: "Unpin chat {title}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        rename: "Rename".to_owned(),
        // DRAFT, NEEDS APPROVAL
        rename_chat_accessibility: "Rename chat {title}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete: "Delete".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete_chat_accessibility: "Delete chat {title}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        remove_attachment_accessibility: "Remove {file_name}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        inspect_receipt_accessibility: "Inspect {proof} receipt for {model}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        jump_to_latest: "Jump to latest".to_owned(),
        status_streaming: "Responding\u{2026}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        status_cancelled: "Stopped".to_owned(),
        // DRAFT, NEEDS APPROVAL
        status_failed: "Failed".to_owned(),

        // DRAFT, NEEDS APPROVAL
        receipt_title: "Attestation receipt".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_close_accessibility: "Close attestation receipt".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_no_provider_tee: "No provider TEE".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_verified_summary: "Intel TDX quote verified locally on this computer.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_gateway_only_summary:
            "Signed by NEAR AI gateway. Vendor servers do not publish a provider TEE quote."
                .to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_pending_summary: "Verification is in progress.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_unverified_summary:
            "This response does not have a verified provider TEE quote.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_failed_summary:
            "A verification check failed. Treat this response as unverified.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_section_response: "Response".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_section_hardware: "TDX Attestation (Intel)".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_technical_details: "Technical details".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_scope: "Signature scope".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_scope_model_tee: "Model TEE".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_scope_gateway: "Cloud gateway".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_completion_id: "Completion ID".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_signing_algo: "Signing algorithm".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_signing_address: "Signing address".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_copy_signing_address_accessibility: "Copy signing address".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_verified_at: "Verified".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_earlier_rounds: "Earlier rounds ({count})".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_verify_again: "Verify again".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_verify_again_accessibility: "Verify receipt again".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_status: "Proof".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_model: "Model".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_tier: "Privacy tier".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_quote_hash: "TDX quote hash".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_mrtd: "MRTD measurement".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_prompt_hash: "Prompt SHA-256".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_response_hash: "Response SHA-256".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_field_usage: "Usage and cost".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_copy_quote_accessibility: "Copy quote hash".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_copy_mrtd_accessibility: "Copy enclave MRTD".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_copy_prompt_hash_accessibility: "Copy prompt hash".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_copy_response_hash_accessibility: "Copy response hash".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_open_ledger: "Open ledger".to_owned(),
        // DRAFT, NEEDS APPROVAL
        receipt_open_ledger_accessibility: "Open in Private AI ledger".to_owned(),

        // DRAFT, NEEDS APPROVAL
        composer_placeholder: "Ask privately\u{2026}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        composer_accessibility: "Message input".to_owned(),
        // DRAFT, NEEDS APPROVAL
        attach: "Attach".to_owned(),
        // DRAFT, NEEDS APPROVAL
        attach_accessibility: "Attach local file".to_owned(),
        // DRAFT, NEEDS APPROVAL
        collect_trace: "Collect trace".to_owned(),
        // DRAFT, NEEDS APPROVAL
        collect_trace_accessibility: "Collect trace from this chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        collect_trace_hint:
            "Saves a local copy for your review in Traces before anything is sent.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        collect_trace_disabled_temporary_hint: "Unavailable in temporary chats.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        send: "Send".to_owned(),
        // DRAFT, NEEDS APPROVAL
        send_accessibility: "Send message".to_owned(),
        // DRAFT, NEEDS APPROVAL
        stop: "Stop".to_owned(),
        // DRAFT, NEEDS APPROVAL
        stop_accessibility: "Stop response".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_disclosure_near_ai: TIER_DISCLOSURE_NEAR_AI.to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_disclosure_external: TIER_DISCLOSURE_EXTERNAL.to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_disclosure_incognito: TIER_DISCLOSURE_INCOGNITO.to_owned(),
        // DRAFT, NEEDS APPROVAL
        tier_disclosure_temporary: TIER_DISCLOSURE_TEMPORARY.to_owned(),

        // DRAFT, NEEDS APPROVAL
        delete_confirm_title: "Delete this chat?".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete_confirm_body:
            "Removes this chat and its local receipts from this computer.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete_confirm_temporary_body: "Clears this temporary chat from memory.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete_confirm_action: "Delete".to_owned(),
        // DRAFT, NEEDS APPROVAL
        delete_confirm_cancel: "Cancel".to_owned(),

        // DRAFT, NEEDS APPROVAL
        tools_menu_title: "Tools".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_menu_accessibility: "Choose tools for this chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_group_files: "Local files".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_group_web: "Web search".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_group_github: "GitHub".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_needs_folder: "Pick a folder in Settings first".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_needs_brave_key: "Add a Brave Search key in Settings first".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_needs_github_token: "Add a GitHub token in Settings first".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_model_unsupported: "This model can't use tools.".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_line_running: "Running {tool}\u{2026}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_line_done: "Used {tool}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_line_declined: "Declined {tool}".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tool_line_error: "{tool} failed".to_owned(),
        // DRAFT, NEEDS APPROVAL
        approval_title: "Allow {tool} on {target}?".to_owned(),
        // DRAFT, NEEDS APPROVAL
        approval_allow: "Allow".to_owned(),
        // DRAFT, NEEDS APPROVAL
        approval_allow_for_chat: "Allow for this chat".to_owned(),
        // DRAFT, NEEDS APPROVAL
        approval_deny: "Deny".to_owned(),
        // DRAFT, NEEDS APPROVAL
        approval_deny_reason_placeholder: "Tell the model what to do instead".to_owned(),
        // DRAFT, NEEDS APPROVAL
        tools_privacy_note:
            "Tool results go to NEAR AI with this chat, and into collected traces when Collect trace is on."
                .to_owned(),

        errors,
        error_generic: ERROR_GENERIC.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_strings(value: &serde_json::Value, out: &mut Vec<String>) {
        match value {
            serde_json::Value::String(s) => out.push(s.clone()),
            serde_json::Value::Array(items) => {
                for item in items {
                    collect_strings(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                for v in map.values() {
                    collect_strings(v, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn tier_disclosure_is_platform_neutral_and_fails_closed() {
        assert_eq!(tier_disclosure(ModelTier::NearAi), TIER_DISCLOSURE_NEAR_AI);
        assert_eq!(
            tier_disclosure(ModelTier::External),
            TIER_DISCLOSURE_EXTERNAL
        );
        assert_eq!(
            tier_disclosure(ModelTier::Incognito),
            TIER_DISCLOSURE_INCOGNITO
        );
        // Unknown must fail closed to the least-claiming Incognito line.
        assert_eq!(
            tier_disclosure(ModelTier::Unknown),
            TIER_DISCLOSURE_INCOGNITO
        );
        for tier in [
            ModelTier::NearAi,
            ModelTier::External,
            ModelTier::Incognito,
            ModelTier::Unknown,
        ] {
            let line = tier_disclosure(tier);
            assert!(line.contains("this computer"), "{tier:?}: {line}");
            assert!(
                !line.to_ascii_lowercase().contains("this mac"),
                "{tier:?}: {line}"
            );
        }
    }

    #[test]
    fn chat_copy_round_trips_and_covers_all_fixed_error_labels() {
        let copy = chat_copy();
        let encoded = serde_json::to_string(&copy).expect("ChatCopy serializes");
        let decoded: ChatCopy = serde_json::from_str(&encoded).expect("ChatCopy deserializes");
        assert_eq!(decoded, copy);

        for label in [
            "chat-near-ai-sign-in-required",
            "chat-near-ai-balance-too-low",
            "chat-model-unavailable",
            "chat-thread-not-found",
            "chat-stream-already-active",
            "chat-temporary-cannot-collect",
            "chat-attachment-too-large",
            "chat-attachment-invalid",
            "chat-storage-unavailable",
            "chat-upstream-failed",
            "chat-upstream-rate-limited",
            "chat-upstream-timeout",
        ] {
            let msg = copy
                .errors
                .get(label)
                .unwrap_or_else(|| panic!("missing error message for {label}"));
            assert!(!msg.is_empty(), "{label}");
            assert_eq!(error_message(label), msg);
        }
        assert_eq!(
            error_message("chat-unrecognised-future-code"),
            ERROR_GENERIC
        );
    }

    #[test]
    fn chat_copy_never_uses_banned_phrases_or_platform_specific_nouns() {
        let value = serde_json::to_value(chat_copy()).expect("ChatCopy serializes");
        let mut strings = Vec::new();
        collect_strings(&value, &mut strings);
        assert!(!strings.is_empty());

        let internal_setting_name = concat!("private ", "inference");
        let commons_name = concat!("trace ", "commons");
        for text in &strings {
            let lower = text.to_ascii_lowercase();
            assert!(
                !lower.contains(internal_setting_name),
                "chat copy must not say internal setting name: {text}"
            );
            assert!(
                !lower.contains("this mac"),
                "chat copy must be platform-neutral ('this computer'): {text}"
            );
            assert!(
                !lower.contains(commons_name),
                "chat copy must not name the hosted commons: {text}"
            );
        }
    }

    #[test]
    fn all_placeholders_in_chat_copy_are_declared() {
        let value = serde_json::to_value(chat_copy()).expect("ChatCopy serializes");
        let mut strings = Vec::new();
        collect_strings(&value, &mut strings);

        for text in strings {
            let mut rest = text.as_str();
            while let Some(open) = rest.find('{') {
                let after = &rest[open + 1..];
                let close = after
                    .find('}')
                    .unwrap_or_else(|| panic!("unclosed placeholder in {text:?}"));
                let name = &after[..close];
                assert!(
                    CHAT_PLACEHOLDERS.contains(&name),
                    "undeclared placeholder {{{name}}} in {text:?}"
                );
                rest = &after[close + 1..];
            }
        }
    }

    #[test]
    fn chat_copy_has_three_prompt_starters() {
        let copy = chat_copy();
        assert_eq!(copy.starters.len(), 3);
        assert!(copy.starters.iter().all(|s| !s.prompt.is_empty()));
    }
}
