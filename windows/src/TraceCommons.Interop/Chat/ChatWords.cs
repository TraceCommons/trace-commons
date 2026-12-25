using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// One empty-state starter (<c>ChatStarterCopy</c>, ChatCopy.swift): a
/// prompt to send.
/// </summary>
public sealed record ChatStarter(string Id, string Title, string Subtitle, string Prompt);

/// <summary>
/// The Chat words, decoded all or nothing from <c>tc_chat_copy_json</c> as
/// <c>ChatCopy.decode</c> does (ChatCopy.swift:465-520): a payload that does
/// not parse, lacks or empties any required word, holds an incomplete
/// starter, or has no error words is no table at all (null). No word is
/// authored here.
/// </summary>
public sealed class ChatWords
{
    /// <summary>The required words, by wire key, in <c>ChatCopy.decode</c>'s order (ChatCopy.swift:472-510).</summary>
    public static readonly IReadOnlyList<string> RequiredWords = new[]
    {
        "window_title", "return_to_chat", "return_to_chat_accessibility",
        "open_monitor", "open_monitor_accessibility",
        "new_chat", "new_chat_accessibility", "collapse_sidebar_accessibility",
        "expand_sidebar_accessibility", "search_placeholder", "search_accessibility",
        "group_pinned", "group_today", "group_yesterday", "group_previous_7_days",
        "group_older", "no_matching_chats", "no_chats_yet", "monitor_launcher_title",
        "monitor_waiting_one", "monitor_waiting_many", "monitor_paused",
        "account_sign_in", "account_settings_accessibility", "account_balance_title", "unknown_value",
        "rail_chat", "rail_open_chat",
        "model_picker_accessibility", "tier_badge_near_ai", "tier_badge_external",
        "tier_badge_incognito", "tier_badge_unknown", "temporary_toggle",
        "temporary_toggle_accessibility", "temporary_hint",
        "empty_heading", "empty_subtitle", "empty_subtitle_temporary",
        "copy", "copied", "copy_response_accessibility", "copy_code_accessibility",
        "copy_code_plain_accessibility", "regenerate", "regenerate_accessibility",
        "version_previous", "version_next", "version_position",
        "pin", "unpin", "pin_chat_accessibility", "unpin_chat_accessibility",
        "rename", "rename_chat_accessibility", "delete", "delete_chat_accessibility",
        "remove_attachment_accessibility", "inspect_receipt_accessibility",
        "status_streaming", "status_cancelled", "status_failed",
        "receipt_title", "receipt_close_accessibility", "receipt_no_provider_tee",
        "receipt_verified_summary", "receipt_gateway_only_summary",
        "receipt_pending_summary", "receipt_unverified_summary",
        "receipt_failed_summary", "receipt_section_response",
        "receipt_section_hardware", "receipt_technical_details",
        "receipt_field_scope", "receipt_scope_model_tee", "receipt_scope_gateway",
        "receipt_field_completion_id", "receipt_field_signing_algo",
        "receipt_field_signing_address", "receipt_copy_signing_address_accessibility",
        "receipt_field_verified_at", "receipt_earlier_rounds",
        "receipt_verify_again", "receipt_verify_again_accessibility",
        "receipt_field_status", "receipt_field_model", "receipt_field_tier",
        "receipt_field_quote_hash", "receipt_field_mrtd", "receipt_field_prompt_hash",
        "receipt_field_response_hash", "receipt_field_usage",
        "receipt_copy_quote_accessibility", "receipt_copy_mrtd_accessibility",
        "receipt_copy_prompt_hash_accessibility", "receipt_copy_response_hash_accessibility",
        "receipt_open_ledger", "receipt_open_ledger_accessibility",
        "composer_placeholder", "composer_accessibility",
        "attach", "attach_accessibility", "collect_trace", "collect_trace_accessibility",
        "collect_trace_hint", "collect_trace_disabled_temporary_hint",
        "send", "send_accessibility", "stop", "stop_accessibility",
        "tier_disclosure_near_ai", "tier_disclosure_external",
        "tier_disclosure_incognito", "tier_disclosure_temporary",
        "delete_confirm_title", "delete_confirm_body", "delete_confirm_temporary_body",
        "delete_confirm_action", "delete_confirm_cancel",
        "tools_menu_title", "tools_menu_accessibility",
        "tool_group_files", "tool_group_web", "tool_group_github",
        "tools_needs_folder", "tools_needs_brave_key", "tools_needs_github_token",
        "tools_model_unsupported",
        "tool_line_running", "tool_line_done", "tool_line_declined", "tool_line_error",
        "approval_title", "approval_allow", "approval_allow_for_chat",
        "approval_deny", "approval_deny_reason_placeholder", "tools_privacy_note",
        "settings_brave_key_help", "settings_github_token_help", "settings_credential_placeholder",
        "settings_save", "settings_add_folder",
        "error_generic",
    };

    /// <summary>The two optional words (<c>String?</c> in ChatCopy.swift:105, :116): absent reads as empty.</summary>
    public static readonly IReadOnlyList<string> OptionalWords = new[] { "deployment_verified_at", "jump_to_latest" };

    private readonly Dictionary<string, string> _words;
    private readonly Dictionary<string, string> _errors;
    private readonly Func<string?, string?> _coreDisclosure;

    private ChatWords(
        Dictionary<string, string> words, Dictionary<string, string> errors, IReadOnlyList<ChatStarter> starters,
        Func<string?, string?> coreDisclosure)
    {
        _words = words;
        _errors = errors;
        Starters = starters;
        _coreDisclosure = coreDisclosure;
    }

    /// <summary>The empty state's starters, in the core's order.</summary>
    public IReadOnlyList<ChatStarter> Starters { get; }

    /// <summary>The core's error words by label.</summary>
    public IReadOnlyDictionary<string, string> Errors => _errors;

    /// <summary>
    /// Decodes a payload; null where Swift's <c>ChatCopy.decode</c> is nil.
    /// <paramref name="coreDisclosure"/> is <c>tc_chat_tier_disclosure_line</c>
    /// (<see cref="ChatCopy.TierDisclosureLine(string?)"/> by default).
    /// </summary>
    public static ChatWords? Decode(string? json, Func<string?, string?>? coreDisclosure = null)
    {
        if (string.IsNullOrEmpty(json))
        {
            return null;
        }

        try
        {
            using JsonDocument doc = JsonDocument.Parse(json);
            JsonElement root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                return null;
            }

            var words = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (string key in RequiredWords)
            {
                if (!root.TryGetProperty(key, out JsonElement v) || v.ValueKind != JsonValueKind.String || v.GetString() is not { Length: > 0 } word)
                {
                    return null;
                }

                words[key] = word;
            }

            foreach (string key in OptionalWords)
            {
                if (!root.TryGetProperty(key, out JsonElement v) || v.ValueKind == JsonValueKind.Null)
                {
                    continue;
                }

                if (v.ValueKind != JsonValueKind.String)
                {
                    return null;
                }

                words[key] = v.GetString()!;
            }

            if (!root.TryGetProperty("starters", out JsonElement startersArray) || startersArray.ValueKind != JsonValueKind.Array)
            {
                return null;
            }

            var starters = new List<ChatStarter>();
            foreach (JsonElement item in startersArray.EnumerateArray())
            {
                if (Starter(item) is not { } starter)
                {
                    return null;
                }

                starters.Add(starter);
            }

            if (!root.TryGetProperty("errors", out JsonElement errorsObject) || errorsObject.ValueKind != JsonValueKind.Object)
            {
                return null;
            }

            var errors = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (JsonProperty p in errorsObject.EnumerateObject())
            {
                if (p.Value.ValueKind != JsonValueKind.String || p.Value.GetString() is not { Length: > 0 } message)
                {
                    return null;
                }

                errors[p.Name] = message;
            }

            if (errors.Count == 0)
            {
                return null;
            }

            return new ChatWords(words, errors, starters, coreDisclosure ?? (tier => ChatCopy.TierDisclosureLine(tier)));
        }
        catch (JsonException)
        {
            return null;
        }
    }

    /// <summary>One starter: id, title, subtitle and prompt, each required and non-empty (ChatCopy.swift).</summary>
    private static ChatStarter? Starter(JsonElement item)
    {
        if (item.ValueKind != JsonValueKind.Object)
        {
            return null;
        }

        string? Req(string key) =>
            item.TryGetProperty(key, out JsonElement v) && v.ValueKind == JsonValueKind.String ? v.GetString() : null;

        if (Req("id") is not { Length: > 0 } id || Req("title") is not { Length: > 0 } title || Req("subtitle") is not { Length: > 0 } subtitle
            || Req("prompt") is not { Length: > 0 } prompt)
        {
            return null;
        }

        return new ChatStarter(id, title, subtitle, prompt);
    }

    /// <summary>The core's table, read once across the C ABI; null when it is unreadable.</summary>
    public static ChatWords? Load()
    {
        try
        {
            return Decode(NativeMethods.TakeOwnedString(NativeMethods.tc_chat_copy_json()));
        }
        catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            return null;
        }
    }

    /// <summary>A word by wire key; empty for an optional word the core left out.</summary>
    public string Word(string key) => _words.TryGetValue(key, out string? word) ? word : string.Empty;

    /// <summary>Replaces each <c>{key}</c> (<c>ChatCopy.format</c>, ChatCopy.swift:524-530).</summary>
    public static string Format(string template, params (string Key, string Value)[] values) =>
        values.Aggregate(template, (text, hole) => text.Replace("{" + hole.Key + "}", hole.Value, StringComparison.Ordinal));

    /// <summary>The core's word for a <c>chat-*</c> label, or its generic line (ChatCopy.swift:533-536).</summary>
    public string ErrorMessage(string? label) =>
        label is not null && _errors.TryGetValue(label, out string? message) && message.Length > 0 ? message : Word("error_generic");

    /// <summary>The tier pill's word (ChatCopy.swift:539-546).</summary>
    public string TierBadge(string? tier) => tier switch
    {
        "near_ai" => Word("tier_badge_near_ai"),
        "external" => Word("tier_badge_external"),
        "incognito" => Word("tier_badge_incognito"),
        _ => Word("tier_badge_unknown"),
    };

    /// <summary>
    /// The composer's disclosure line: the temporary line while temporary,
    /// else <c>tc_chat_tier_disclosure_line</c>, else the table's line,
    /// unknown tiers failing to the incognito line, which claims least
    /// (ChatWords.swift:144-150, ChatCopy.swift:550-557).
    /// </summary>
    public string TierDisclosure(string? tier, bool temporary)
    {
        if (temporary)
        {
            return Word("tier_disclosure_temporary");
        }

        if (_coreDisclosure(tier) is { Length: > 0 } line)
        {
            return line;
        }

        return tier switch
        {
            "near_ai" => Word("tier_disclosure_near_ai"),
            "external" => Word("tier_disclosure_external"),
            _ => Word("tier_disclosure_incognito"),
        };
    }

    /// <summary>The sidebar group heading (ChatCopy.swift:560-568).</summary>
    public string GroupHeading(ChatThreadBucket bucket) => bucket switch
    {
        ChatThreadBucket.Pinned => Word("group_pinned"),
        ChatThreadBucket.Today => Word("group_today"),
        ChatThreadBucket.Yesterday => Word("group_yesterday"),
        ChatThreadBucket.Previous7Days => Word("group_previous_7_days"),
        _ => Word("group_older"),
    };

    /// <summary>The Monitor card's waiting count (ChatCopy.swift:571-573).</summary>
    public string WaitingBadge(int count) =>
        count == 1 ? Word("monitor_waiting_one") : Format(Word("monitor_waiting_many"), ("count", count.ToString(CultureInfo.InvariantCulture)));

    public string ModelPickerLabel(string model) => Format(Word("model_picker_accessibility"), ("model", model));

    public string EmptySubtitleText(string model, string tier, bool temporary) =>
        Format(Word(temporary ? "empty_subtitle_temporary" : "empty_subtitle"), ("model", model), ("tier", tier));

    public string CopyCodeLabel(string? language) =>
        string.IsNullOrEmpty(language) ? Word("copy_code_plain_accessibility") : Format(Word("copy_code_accessibility"), ("language", language));

    public string PinChatLabel(string title, bool pinned) =>
        Format(Word(pinned ? "unpin_chat_accessibility" : "pin_chat_accessibility"), ("title", title));

    public string RenameChatLabel(string title) => Format(Word("rename_chat_accessibility"), ("title", title));

    public string DeleteChatLabel(string title) => Format(Word("delete_chat_accessibility"), ("title", title));

    public string RemoveAttachmentLabel(string fileName) => Format(Word("remove_attachment_accessibility"), ("file_name", fileName));

    public string InspectReceiptLabel(string proof, string model) =>
        Format(Word("inspect_receipt_accessibility"), ("proof", proof), ("model", model));

    /// <summary>Which version of a regenerated part shows: "2 of 3".</summary>
    public string VersionPosition(int index, int count) => Format(
        Word("version_position"),
        ("index", index.ToString(CultureInfo.InvariantCulture)),
        ("count", count.ToString(CultureInfo.InvariantCulture)));

    public string ToolGroupLabel(string group) => group switch
    {
        "files" => Word("tool_group_files"),
        "web" => Word("tool_group_web"),
        "github" => Word("tool_group_github"),
        _ => group,
    };

    public string? ToolNeedsHint(string? needs) => needs switch
    {
        "folder" => Word("tools_needs_folder"),
        "brave_key" => Word("tools_needs_brave_key"),
        "github_token" => Word("tools_needs_github_token"),
        _ => null,
    };

    /// <summary>
    /// <paramref name="outcome"/> is the daemon's ToolOutcome (ran, declined,
    /// error, cancelled), or null while the call runs. Anything else,
    /// including an empty or missing outcome, never reads as success.
    /// </summary>
    public string ToolLineText(string tool, string? outcome) => outcome switch
    {
        null => Format(Word("tool_line_running"), ("tool", tool)),
        "ran" => Format(Word("tool_line_done"), ("tool", tool)),
        "declined" or "cancelled" => Format(Word("tool_line_declined"), ("tool", tool)),
        _ => Format(Word("tool_line_error"), ("tool", tool)),
    };

    public string ApprovalTitleText(string tool, string? target) =>
        Format(Word("approval_title"), ("tool", tool), ("target", target ?? string.Empty)).Trim();

    public string? SignatureScopeLabel(string? signatureKind) => signatureKind switch
    {
        "provider_tee" => Word("receipt_scope_model_tee"),
        "gateway" => Word("receipt_scope_gateway"),
        _ => null,
    };

    public string EarlierRoundsHeading(int count) =>
        Format(Word("receipt_earlier_rounds"), ("count", count.ToString(CultureInfo.InvariantCulture)));

}
