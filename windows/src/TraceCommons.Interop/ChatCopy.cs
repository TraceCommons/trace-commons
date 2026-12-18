using System;
using System.Collections.Generic;
using System.Globalization;
using System.Text.Json;

namespace TraceCommons.Interop;

/// <summary>
/// Canonical model privacy tier wire labels passed to
/// <see cref="ChatCopy.TierDisclosureLine(string?)"/>.
/// </summary>
public static class ChatModelTiers
{
    public const string NearAi = "near_ai";
    public const string External = "external";
    public const string Incognito = "incognito";
}

/// <summary>
/// Decoded Gateway Chat copy payload from <c>tc_chat_copy_json</c>
/// (<c>chat_copy::chat_copy</c>). Holds top-level string fields and nested
/// string sections verbatim without authoring any wording in C#.
/// </summary>
public sealed class ChatCopyTable
{
    private readonly IReadOnlyDictionary<string, string> _top;
    private readonly IReadOnlyDictionary<string, IReadOnlyDictionary<string, string>> _sections;

    private ChatCopyTable(
        IReadOnlyDictionary<string, string> top,
        IReadOnlyDictionary<string, IReadOnlyDictionary<string, string>> sections)
    {
        _top = top;
        _sections = sections;
    }

    /// <summary>Every top-level string field in the payload, keyed by wire name.</summary>
    public IReadOnlyDictionary<string, string> Top => _top;

    /// <summary>Every nested string section in the payload, keyed by section name.</summary>
    public IReadOnlyDictionary<string, IReadOnlyDictionary<string, string>> Sections => _sections;

    /// <summary>A top-level word by wire key; empty when absent.</summary>
    public string Word(string key) =>
        _top.TryGetValue(key, out string? word) ? word : string.Empty;

    /// <summary>A word inside a nested section object; empty when absent.</summary>
    public string Section(string section, string key) =>
        _sections.TryGetValue(section, out IReadOnlyDictionary<string, string>? words)
        && words.TryGetValue(key, out string? word)
            ? word
            : string.Empty;

    /// <summary>
    /// Decodes a <c>tc_chat_copy_json</c> payload. Returns <c>null</c> for
    /// empty, malformed, non-object, or empty-object payloads so callers never
    /// mistake an unreadable payload for a populated table.
    /// </summary>
    public static ChatCopyTable? Parse(string? json)
    {
        if (string.IsNullOrWhiteSpace(json))
        {
            return null;
        }

        try
        {
            using JsonDocument doc = JsonDocument.Parse(json);
            if (doc.RootElement.ValueKind != JsonValueKind.Object)
            {
                return null;
            }

            var top = new Dictionary<string, string>(StringComparer.Ordinal);
            var sections = new Dictionary<string, IReadOnlyDictionary<string, string>>(StringComparer.Ordinal);

            foreach (JsonProperty field in doc.RootElement.EnumerateObject())
            {
                if (field.Value.ValueKind == JsonValueKind.String && field.Value.GetString() is { } word)
                {
                    top[field.Name] = word;
                }
                else if (field.Value.ValueKind == JsonValueKind.Object)
                {
                    var nested = new Dictionary<string, string>(StringComparer.Ordinal);
                    foreach (JsonProperty inner in field.Value.EnumerateObject())
                    {
                        if (inner.Value.ValueKind == JsonValueKind.String && inner.Value.GetString() is { } innerWord)
                        {
                            nested[inner.Name] = innerWord;
                        }
                    }

                    if (nested.Count > 0)
                    {
                        sections[field.Name] = nested;
                    }
                }
            }

            return top.Count == 0 && sections.Count == 0
                ? null
                : new ChatCopyTable(top, sections);
        }
        catch (JsonException)
        {
            return null;
        }
    }
}

/// <summary>
/// Gateway Chat words read from the Rust contributor core across the C ABI
/// (<c>tc_chat_copy_json</c> and <c>tc_chat_tier_disclosure_line</c>).
///
/// Nothing here is authored in C#: when the core library cannot be read or a
/// key is absent, lookups return <see cref="string.Empty"/> rather than
/// inventing prose or a privacy claim.
/// </summary>
public static class ChatCopy
{
    /// <summary>
    /// Placeholder names used by Gateway Chat templates
    /// (<c>chat_copy::CHAT_PLACEHOLDERS</c>).
    /// </summary>
    public static readonly IReadOnlyList<string> Placeholders = new[]
    {
        "model", "count", "tool", "target", "tier", "title", "language", "file_name", "proof",
    };

    private static readonly Lazy<ChatCopyTable?> Table = new(ReadTable);

    /// <summary>The decoded core copy table, read once; <c>null</c> if unavailable.</summary>
    public static ChatCopyTable? Current => Table.Value;

    /// <summary>A top-level word by wire key; empty when unavailable or absent.</summary>
    public static string Word(string key) => Current?.Word(key) ?? string.Empty;

    /// <summary>A nested section word by wire key; empty when unavailable or absent.</summary>
    public static string Section(string section, string key) => Current?.Section(section, key) ?? string.Empty;

    /// <summary>
    /// One-line composer tier disclosure from <c>tc_chat_tier_disclosure_line</c>.
    /// Unknown or <c>null</c> tiers fail closed on the Rust side to the
    /// <c>incognito</c> line; if the native export is unreachable, returns
    /// <see cref="string.Empty"/> rather than inventing a claim.
    /// </summary>
    public static string TierDisclosureLine(string? tier) =>
        TierDisclosureLine(tier, ReadTierDisclosureLine);

    internal static string TierDisclosureLine(string? tier, Func<string?, string?> reader)
    {
        ArgumentNullException.ThrowIfNull(reader);
        return reader(tier) ?? string.Empty;
    }

    /// <summary>Replaces <c>{name}</c> in <paramref name="template"/> with <paramref name="value"/>.</summary>
    public static string Fill(string template, string name, string value)
    {
        if (string.IsNullOrEmpty(template) || string.IsNullOrEmpty(name))
        {
            return template;
        }

        return template.Replace("{" + name + "}", value ?? string.Empty, StringComparison.Ordinal);
    }

    /// <summary>Replaces <c>{count}</c> in <paramref name="template"/> using invariant formatting.</summary>
    public static string FillCount(string template, long count) =>
        Fill(template, "count", count.ToString(CultureInfo.InvariantCulture));

    /// <summary>Replaces every <c>{key}</c> present in <paramref name="values"/>.</summary>
    public static string Format(string template, IReadOnlyDictionary<string, string> values)
    {
        ArgumentNullException.ThrowIfNull(values);
        if (string.IsNullOrEmpty(template) || values.Count == 0)
        {
            return template;
        }

        string rendered = template;
        foreach (KeyValuePair<string, string> pair in values)
        {
            rendered = Fill(rendered, pair.Key, pair.Value);
        }

        return rendered;
    }

    private static ChatCopyTable? ReadTable()
    {
        try
        {
            return ChatCopyTable.Parse(NativeMethods.TakeOwnedString(NativeMethods.tc_chat_copy_json()));
        }
        catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            return null;
        }
    }

    private static string? ReadTierDisclosureLine(string? tier)
    {
        try
        {
            return NativeMethods.TakeOwnedString(NativeMethods.tc_chat_tier_disclosure_line(tier));
        }
        catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            return null;
        }
    }
}

/// <summary>
/// The Chat app's words for adding the Gateway, read from the core's
/// launcher table (<c>tc_apps_manager_copy</c>, <c>apps_manager_copy.rs</c>),
/// the same words macOS Chat shows (<c>AppsManagerWords</c>; approved by
/// Zaki 2026-12-16). Nothing here is authored in C#: when the library or a
/// key is missing, a word is <see cref="string.Empty"/>, and the caller
/// shows no offer rather than blank buttons (<see cref="Complete"/>).
/// </summary>
public static class GatewayInstallWords
{
    private static readonly Lazy<ChatCopyTable?> Table = new(ReadTable);

    /// <summary>"Add the Gateway": the offer's title and the menu item.</summary>
    public static string OfferTitle => Word("gateway_offer_title");

    /// <summary>The offer's body: what the Gateway is (<c>gateway_line</c>).</summary>
    public static string GatewayLine => Word("gateway_line");

    /// <summary>"Install".</summary>
    public static string Install => Word("action_install");

    /// <summary>"Not now".</summary>
    public static string NotNow => Word("gateway_offer_not_now");

    /// <summary>"Downloading the Gateway".</summary>
    public static string Downloading => Word("gateway_downloading");

    /// <summary>"Installing the Gateway".</summary>
    public static string Installing => Word("gateway_installing");

    /// <summary>"Couldn't install the Gateway."</summary>
    public static string Failed => Word("gateway_install_failed");

    /// <summary>"Download in browser".</summary>
    public static string DownloadInBrowser => Word("gateway_download_in_browser");

    /// <summary>"Cancel", beside the download's progress.</summary>
    public static string Cancel => Word("gateway_install_cancel");

    /// <summary>Whether every word above is present, so the offer can show.</summary>
    public static bool Complete =>
        OfferTitle.Length > 0 && GatewayLine.Length > 0 && Install.Length > 0 && NotNow.Length > 0
        && Downloading.Length > 0 && Installing.Length > 0 && Failed.Length > 0
        && DownloadInBrowser.Length > 0 && Cancel.Length > 0;

    private static string Word(string key) => Table.Value?.Word(key) ?? string.Empty;

    private static ChatCopyTable? ReadTable()
    {
        try
        {
            return ChatCopyTable.Parse(NativeMethods.TakeOwnedString(NativeMethods.tc_apps_manager_copy()));
        }
        catch (Exception exception) when (exception is DllNotFoundException or EntryPointNotFoundException or BadImageFormatException)
        {
            return null;
        }
    }
}
