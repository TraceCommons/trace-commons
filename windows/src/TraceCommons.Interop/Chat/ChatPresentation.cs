using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;

namespace TraceCommons.Interop.Chat;

/// <summary>Whether a read has answered: asked, answered, or failed (never a fake empty).</summary>
public enum ChatPhase
{
    Awaiting,
    Loaded,
    Unknown,
}

/// <summary>
/// A pill's tone (<c>GlassTag.Tone</c>, Indicators.swift:113). Unlike
/// <see cref="LedgerTone"/> it has <see cref="Accent"/>: Chat draws a
/// verified external TEE in the accent and a verified NEAR AI TEE as on.
/// </summary>
public enum ChatTone
{
    Neutral,
    On,
    Ask,
    Outside,
    Failed,
    Accent,
}

/// <summary>A tier dot (<c>ChatTierTone.dotStatus</c>, ChatWords.swift:211-218): NEAR AI on, external kept, incognito ask, else off.</summary>
public enum ChatDot
{
    On,
    Kept,
    Ask,
    Off,
}

/// <summary>What the composer's recovery bar holds (ChatComposerView.swift:114-157).</summary>
public enum ChatRecovery
{
    None,

    /// <summary>The sign-in-required line and the NEAR AI sign-in button.</summary>
    SignIn,

    /// <summary>The balance-too-low line and the add-funds row.</summary>
    Funding,

    /// <summary>The core's word for any other error label.</summary>
    Plain,
}

/// <summary>An account notice above the composer. Funding can be unavailable while the notice remains.</summary>
public sealed record ChatRecoveryNotice(string ErrorLabel, ChatRecovery Action);

/// <summary>
/// The Monitor badge (<c>GlassBadge</c>/<c>GlassTag</c>): a subtle dot, a
/// count, or the paused tag; null draws nothing.
/// </summary>
public sealed record ChatBadge(bool Subtle, int? Count, bool Paused)
{
    /// <summary>No badge: nothing is drawn.</summary>
    public static ChatBadge None { get; } = new(false, null, false);

    public bool IsNone => !Subtle && Count is null && !Paused;
}

/// <summary>One model-picker group: the tier and its models, in catalog order.</summary>
public sealed record ChatPickerSection(string Tier, IReadOnlyList<ChatModel> Models)
{
    /// <summary>The group of models no listed tier took, headed by the unknown tier badge.</summary>
    public bool Leftover { get; init; }
}

/// <summary>The status banner above the thread: a refused start, or the core-down line.</summary>
public sealed record ChatBanner(string Title, string? Detail, bool StartupRefused);

/// <summary>
/// Every show, hide and format decision of the Chat window, pure, so it is
/// tested here and the window only draws (Lane B).
/// </summary>
public static class ChatPresentation
{
    /// <summary>How long Copy reads Copied (ChatThreadView.swift:223, AttestationReceiptDrawer.swift:232).</summary>
    public static readonly TimeSpan CopiedFor = TimeSpan.FromSeconds(1.5);

    /// <summary>The tier order when the catalog gives none (ChatModelPickerView.swift:24).</summary>
    public static readonly IReadOnlyList<string> DefaultTierOrder = new[] { "near_ai", "external", "incognito" };

    /// <summary>
    /// A finished reply that only called tools draws no row of its own: its
    /// tool lines follow it.
    /// </summary>
    public static bool DrawsNothing(ChatMessage message) =>
        message.Role == "assistant"
        && message.Content.Length == 0
        && message.ToolCalls is { Count: > 0 }
        && message.Status == ChatMessageStatus.Complete;

    /// <summary>
    /// The version controls by the reply each is drawn under: the first
    /// message of the regenerated part, or, when that draws no reply row,
    /// the next reply that does.
    /// </summary>
    public static IReadOnlyDictionary<string, IReadOnlyList<ChatMessageVersion>> VersionRows(
        IReadOnlyList<ChatMessage> messages, IReadOnlyList<ChatMessageVersion> versions)
    {
        var rows = new Dictionary<string, List<ChatMessageVersion>>(StringComparer.Ordinal);
        foreach (ChatMessageVersion version in versions)
        {
            if (messages.SkipWhile(m => m.Id != version.MessageId).FirstOrDefault(m => m.Role == "assistant" && !DrawsNothing(m)) is { } row)
            {
                if (!rows.TryGetValue(row.Id, out List<ChatMessageVersion>? list))
                {
                    rows[row.Id] = list = new List<ChatMessageVersion>();
                }

                list.Add(version);
            }
        }

        return rows.ToDictionary(r => r.Key, r => (IReadOnlyList<ChatMessageVersion>)r.Value, StringComparer.Ordinal);
    }

    /// <summary>
    /// <c>isCoreLoading</c> (ChatWindowView.swift:51-53): the app is starting,
    /// or the store awaits a core.
    /// </summary>
    public static bool CoreLoading(ChatHostSnapshot host, bool storeAwaiting) =>
        (!host.CoreAvailable && host.StartupRefusedLine is null) || storeAwaiting;

    /// <summary><c>isCoreUnavailable</c> (:55-58): refused, loading, or the store found the core down.</summary>
    public static bool CoreUnavailable(ChatHostSnapshot host, bool storeAwaiting, bool storeCoreDown) =>
        !host.CoreAvailable || storeAwaiting || storeCoreDown;

    /// <summary>
    /// The banner (ChatWindowView.swift:60-71, :235-247): a refused start
    /// first; else, only when the store found the core down, the core-down
    /// line, then the request-failed word, then the unknown word; else none.
    /// </summary>
    public static ChatBanner? Banner(ChatHostSnapshot host, bool storeCoreDown)
    {
        if (host.StartupRefusedLine is { } refused)
        {
            // StartupRefusedBanner (FirstRunViews.swift:100-118): the core-down
            // title, else the unknown word, over the refusal's sentence.
            string title = host.CoreDownLine is { Length: > 0 } line ? line : host.UnknownWord ?? string.Empty;
            return new ChatBanner(title, refused, true);
        }

        if (!storeCoreDown)
        {
            return null;
        }

        if (host.CoreDownLine is { Length: > 0 } down)
        {
            return new ChatBanner(down, host.CoreDownDetail, false);
        }

        if (host.RequestFailedWord is { Length: > 0 } failed)
        {
            return new ChatBanner(failed, null, false);
        }

        return host.UnknownWord is { Length: > 0 } unknown ? new ChatBanner(unknown, null, false) : null;
    }

    /// <summary>The banner's title line only (plan 4.1 shape); null for none.</summary>
    public static string? BannerLine(ChatHostSnapshot host, ChatWords? words, bool storeCoreDown = false) =>
        Banner(host, storeCoreDown)?.Title;

    /// <summary>
    /// The recovery bar (ChatComposerView.swift:28-30, :114-157): sign-in when
    /// the store holds the sign-in error or the balance offers sign-in; else
    /// funding for a balance too low; else any other label.
    /// </summary>
    public static ChatRecovery Recovery(string? errorLabel, bool offersNearAiSignIn = false) =>
        errorLabel == ChatStore.SignInRequiredLabel || offersNearAiSignIn ? ChatRecovery.SignIn
        : errorLabel == ChatStore.BalanceTooLowLabel ? ChatRecovery.Funding
        : !string.IsNullOrEmpty(errorLabel) ? ChatRecovery.Plain
        : ChatRecovery.None;

    /// <summary>
    /// ChatComposerView's inline notice goes away only when the cause clears.
    /// A sign-in offer takes precedence even over a previous balance error.
    /// A missing funding action never hides the balance message.
    /// </summary>
    public static ChatRecoveryNotice? RecoveryNotice(string? errorLabel, bool offersNearAiSignIn, bool canAddFunds) =>
        Recovery(errorLabel, offersNearAiSignIn) switch
        {
            ChatRecovery.SignIn => new(ChatStore.SignInRequiredLabel, ChatRecovery.SignIn),
            ChatRecovery.Funding => new(ChatStore.BalanceTooLowLabel, canAddFunds ? ChatRecovery.Funding : ChatRecovery.None),
            _ => null,
        };

    /// <summary><c>isInputDisabled</c> (ChatComposerView.swift:32-34): core unavailable, or sign-in needed.</summary>
    public static bool InputDisabled(bool coreUnavailable, string? errorLabel, bool offersNearAiSignIn) =>
        coreUnavailable || Recovery(errorLabel, offersNearAiSignIn) == ChatRecovery.SignIn;

    /// <summary><c>canSend</c> (:36-40): input enabled, not streaming, and text or an attachment.</summary>
    public static bool CanSend(bool inputDisabled, bool streaming, string draft, int attachmentCount) =>
        !inputDisabled && !streaming && ((draft ?? string.Empty).Trim().Length > 0 || attachmentCount > 0);

    /// <summary><c>collectTraceDisabled</c> (:42-44).</summary>
    public static bool CollectTraceDisabled(bool coreUnavailable, bool temporary, bool requiresOnboarding) =>
        coreUnavailable || temporary || requiresOnboarding;

    /// <summary>The plan 4.1 shape: the core counts as unavailable unless the host says it runs and the store reached it.</summary>
    public static bool CollectTraceDisabled(ChatHostSnapshot host, bool temporary, bool storeAwaiting = false, bool storeCoreDown = false) =>
        CollectTraceDisabled(CoreUnavailable(host, storeAwaiting, storeCoreDown), temporary, host.RequiresOnboarding);

    /// <summary>The hint under the composer's toolbar (:76-86): the collect hint while on, the temporary one while temporary, else none.</summary>
    public static string? CollectTraceHintKey(bool collectTraceOn, bool temporary) =>
        collectTraceOn ? "collect_trace_hint" : temporary ? "collect_trace_disabled_temporary_hint" : null;

    /// <summary>The Collect trace switch's help (:225).</summary>
    public static string CollectTraceHelpKey(bool temporary) =>
        temporary ? "collect_trace_disabled_temporary_hint" : "collect_trace_hint";

    /// <summary>A starter card sends a prompt, so it is disabled while the core is unavailable (ChatEmptyStateView.swift).</summary>
    public static bool StarterEnabled(ChatStarter starter, bool coreUnavailable) =>
        !coreUnavailable;

    public static bool StarterEnabled(ChatStarter starter, ChatHostSnapshot host, bool storeAwaiting = false, bool storeCoreDown = false) =>
        StarterEnabled(starter, CoreUnavailable(host, storeAwaiting, storeCoreDown));

    /// <summary>
    /// A tier's pill tone, and a proof's when there is one
    /// (<c>ChatTierTone.tagTone</c>, ChatWords.swift:185-208): a verified
    /// proof is accent on external, on for NEAR AI and ask anywhere else;
    /// pending is neutral; failed and outside are failed; anything else asks.
    /// </summary>
    public static ChatTone Tone(string? tier, ProofLabel? proof = null)
    {
        if (proof is { } label)
        {
            return label switch
            {
                ProofLabel.Verified => tier == "external" ? ChatTone.Accent : tier == "near_ai" ? ChatTone.On : ChatTone.Ask,
                ProofLabel.Pending => ChatTone.Neutral,
                ProofLabel.Failed or ProofLabel.Outside => ChatTone.Failed,
                _ => ChatTone.Ask,
            };
        }

        return TierTone(tier);
    }

    /// <summary>The tier alone: NEAR AI on, external accent, incognito ask, else neutral.</summary>
    public static ChatTone TierTone(string? tier) => tier switch
    {
        "near_ai" => ChatTone.On,
        "external" => ChatTone.Accent,
        "incognito" => ChatTone.Ask,
        _ => ChatTone.Neutral,
    };

    public static ChatDot TierDot(string? tier) => tier switch
    {
        "near_ai" => ChatDot.On,
        "external" => ChatDot.Kept,
        "incognito" => ChatDot.Ask,
        _ => ChatDot.Off,
    };

    /// <summary>
    /// The pill's word (<c>ChatTierTone.pillLabel</c>, ChatWords.swift:222-232):
    /// a verified proof reads Verified only on a TEE tier and gateway-only
    /// elsewhere; every other proof is its own word. Never upgraded.
    /// </summary>
    public static string PillLabel(string? tier, ProofLabel proof, Func<string, string> monitorWord)
    {
        ArgumentNullException.ThrowIfNull(monitorWord);
        ProofLabel shown = proof == ProofLabel.Verified && tier is not ("near_ai" or "external") ? ProofLabel.GatewayOnly : proof;
        return monitorWord("proof_" + InferenceLedger.Wire(shown));
    }

    /// <summary>
    /// The proof pill of a reply: its receipt's proof (unrecorded without
    /// one) and tier, falling back to the message's tier
    /// (ChatTopBarView.swift:57-61; the turn footer adds <c>"unknown"</c>,
    /// ChatThreadView.swift:166-168).
    /// </summary>
    public static (string Label, ChatTone Tone) ProofPill(ChatReceiptSummary? summary, string? tier, Func<string, string> monitorWord)
    {
        ProofLabel proof = summary?.ProofLabel ?? ProofLabel.Unrecorded;
        string? effectiveTier = summary?.Tier ?? tier;
        return (PillLabel(effectiveTier, proof, monitorWord), Tone(effectiveTier, proof));
    }

    /// <summary>The top bar shows the pill only for a latest reply that completed (ChatTopBarView.swift:57).</summary>
    public static bool ShowsTopBarPill(ChatMessage? latestReply) => latestReply?.Status == ChatMessageStatus.Complete;

    /// <summary>A turn's footer shows the pill with a receipt or once complete (ChatThreadView.swift:263).</summary>
    public static bool ShowsTurnPill(ChatMessage message) =>
        message.ReceiptSummary is not null || message.Status == ChatMessageStatus.Complete;

    /// <summary>The model id a turn's footer shows (ChatThreadView.swift:170-172).</summary>
    public static string TurnModelId(ChatMessage message) => message.ReceiptSummary?.ModelId ?? message.ModelId ?? string.Empty;

    /// <summary>The tier a turn's pill reads (ChatThreadView.swift:166-168).</summary>
    public static string TurnTier(ChatMessage message) => message.ReceiptSummary?.Tier ?? message.Tier ?? "unknown";

    /// <summary>
    /// The picker's groups (ChatModelPickerView.swift:22-41): each tier of
    /// the catalog's order (the default order when it gives none) that has
    /// models, then <c>"unknown"</c> for every model left over.
    /// </summary>
    public static IReadOnlyList<ChatPickerSection> PickerSections(ChatModelCatalog? catalog)
    {
        if (catalog is null)
        {
            return Array.Empty<ChatPickerSection>();
        }

        IReadOnlyList<string> order = catalog.TierOrder.Count == 0 ? DefaultTierOrder : catalog.TierOrder;
        var sections = new List<ChatPickerSection>();
        var used = new HashSet<string>(StringComparer.Ordinal);
        foreach (string tier in order)
        {
            List<ChatModel> matching = catalog.Models.Where(m => m.TierLabel == tier).ToList();
            if (matching.Count == 0)
            {
                continue;
            }

            foreach (ChatModel model in matching)
            {
                used.Add(model.Id);
            }

            sections.Add(new ChatPickerSection(tier, matching));
        }

        List<ChatModel> remaining = catalog.Models.Where(m => !used.Contains(m.Id)).ToList();
        if (remaining.Count > 0)
        {
            sections.Add(new ChatPickerSection("unknown", remaining) { Leftover = true });
        }

        return sections;
    }

    /// <summary>
    /// A picker group's heading: the managed text <c>model_group_&lt;tier&gt;</c>,
    /// and for the leftover group the unknown tier badge (ChatModelPickerView.swift:32, :38).
    /// </summary>
    public static string PickerHeading(ChatPickerSection section, Func<string, string> managedText, ChatWords words)
    {
        ArgumentNullException.ThrowIfNull(section);
        ArgumentNullException.ThrowIfNull(managedText);
        ArgumentNullException.ThrowIfNull(words);
        return section.Leftover ? words.TierBadge("unknown") : managedText("model_group_" + section.Tier);
    }

    /// <summary>
    /// The receipt drawer's usage line (AttestationReceiptDrawer.swift:186-209):
    /// input and output tokens with Insights' labels, compact figures, and the
    /// USD cost at 2 to 4 decimals, joined with <c>" · "</c>; an unknown value
    /// is the core's unknown word, never zero.
    /// </summary>
    public static string UsageLine(long? inputTokens, long? outputTokens, long? pricedMicros, Func<string, string> insightsWord, string unknownValue)
    {
        ArgumentNullException.ThrowIfNull(insightsWord);
        string Figure(long? value) => value is { } v && v >= 0 ? InferenceLedger.CompactFigure((ulong)v) : unknownValue;
        string Part(string labelKey, long? value)
        {
            string label = insightsWord(labelKey);
            return string.IsNullOrEmpty(label) ? Figure(value) : label + " " + Figure(value);
        }

        string cost = pricedMicros is { } micros ? InferenceLedger.Money(micros) : unknownValue;
        return string.Join(" · ", Part("metric_input_tokens", inputTokens), Part("metric_output_tokens", outputTokens), cost);
    }

    public static string UsageLine(ChatReceipt receipt, Func<string, string> insightsWord, string unknownValue = InferenceLedger.Dash) =>
        UsageLine(receipt.InputTokens, receipt.OutputTokens, receipt.PricedMicros, insightsWord, unknownValue);

    public static string UsageLine(ChatReceiptSummary summary, Func<string, string> insightsWord, string unknownValue = InferenceLedger.Dash) =>
        UsageLine(summary.InputTokens, summary.OutputTokens, summary.PricedMicros, insightsWord, unknownValue);

    /// <summary>
    /// The receipt header's extra tag (AttestationReceiptDrawer): the
    /// no-provider-TEE tag when the proof is gateway-only or the tier is
    /// incognito.
    /// </summary>
    public static bool ShowsNoProviderTee(ProofLabel proof, string? tier) =>
        proof == ProofLabel.GatewayOnly || tier == "incognito";

    /// <summary>
    /// A model id cut in the middle to <paramref name="maxChars"/> text
    /// elements with an ellipsis, standing in for SwiftUI's
    /// <c>.truncationMode(.middle)</c> (ChatThreadView.swift:259), which
    /// WinUI's TextTrimming lacks. Cuts by characters, not pixels.
    /// </summary>
    public static string MiddleTruncate(string text, int maxChars)
    {
        ArgumentNullException.ThrowIfNull(text);
        var info = new StringInfo(text);
        if (maxChars <= 0)
        {
            return string.Empty;
        }

        if (info.LengthInTextElements <= maxChars)
        {
            return text;
        }

        if (maxChars == 1)
        {
            return "\u2026";
        }

        int keep = maxChars - 1;
        int head = (keep + 1) / 2;
        int tail = keep - head;
        return info.SubstringByTextElements(0, head) + "\u2026"
            + (tail > 0 ? info.SubstringByTextElements(info.LengthInTextElements - tail, tail) : string.Empty);
    }

    /// <summary>
    /// The Monitor badge (ChatTopBarView.swift:88-94, ChatSidebarView.swift:201-211):
    /// subtle while the core loads; the paused tag (the sidebar passes
    /// <c>model.status.paused</c>, the top bar false); the count when above
    /// zero; subtle when unknown; <see cref="ChatBadge.None"/> at zero.
    /// </summary>
    public static ChatBadge MonitorBadge(int? decisionsOwed, bool coreLoading, bool paused)
    {
        if (coreLoading)
        {
            return new ChatBadge(true, null, false);
        }

        if (paused)
        {
            return new ChatBadge(false, null, true);
        }

        if (decisionsOwed is { } count && count > 0)
        {
            return new ChatBadge(false, count, false);
        }

        return decisionsOwed is null ? new ChatBadge(true, null, false) : ChatBadge.None;
    }

    /// <summary>
    /// The Monitor launcher's tab pills (ChatSidebarView.swift:180-195):
    /// every tab but Private AI is disabled while onboarding is required.
    /// </summary>
    public static bool LauncherTabEnabled(Shell.MonitorTab tab, bool requiresOnboarding) =>
        tab == Shell.MonitorTab.Inference || !requiresOnboarding;

    /// <summary>
    /// The picker row's deployment line (ChatModelPickerView.swift:121-126):
    /// the core's word and the verification time, only when both exist.
    /// </summary>
    public static string? DeploymentVerifiedLine(ChatModelCatalog? catalog, string modelId, ChatWords words, Func<DateTimeOffset, string> formatDate)
    {
        ArgumentNullException.ThrowIfNull(formatDate);
        string word = words.Word("deployment_verified_at");
        if (catalog is null || word.Length == 0 || !catalog.DeploymentVerifiedAtUnix.TryGetValue(modelId, out ulong unix) || unix > long.MaxValue / 1000)
        {
            return null;
        }

        return word + " · " + formatDate(DateTimeOffset.FromUnixTimeSeconds((long)unix));
    }

    /// <summary>The picker row shows the id under the name only when they differ (ChatModelPickerView).</summary>
    public static bool ShowsModelId(ChatModel model) => model.DisplayName != model.Id;

    /// <summary>Formats a date as the Mac's <c>.formatted(date: .abbreviated, time: .shortened)</c>, near enough, in the reader's culture.</summary>
    public static string AbbreviatedDateTime(DateTimeOffset at, TimeZoneInfo zone, CultureInfo culture) =>
        TimeZoneInfo.ConvertTime(at, zone).ToString("MMM d, yyyy, " + culture.DateTimeFormat.ShortTimePattern, culture);
}
