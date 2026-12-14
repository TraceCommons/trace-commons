using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using TraceCommons.Interop.Map;

namespace TraceCommons.Interop.Shell;

/// <summary>What the Monitor's inspector draws.</summary>
public enum InspectorContent
{
    /// <summary>An opened History row's details (<c>HistoryInspectorPane</c>).</summary>
    HistoryRow,

    /// <summary>The open folder's traces, this shell's stand-in for the selection's card.</summary>
    FolderSessions,

    /// <summary>The Summary: the inspector with nothing selected (<c>SummaryInspector</c>).</summary>
    Summary,
}

/// <summary>
/// Which inspector is drawn (MonitorWindowView.swift:645-651 over
/// <c>TracesInspectorHost.shown</c>, TracesInspectorHost.swift:34-38): an
/// opened History row while History is shown, else the selection, else the
/// Summary. Never nothing: with no row and no selection the inspector is the
/// Summary, not an empty pane.
/// </summary>
public static class InspectorShown
{
    public static InspectorContent For(bool historyRowShown, bool folderOpen) =>
        historyRowShown ? InspectorContent.HistoryRow
        : folderOpen ? InspectorContent.FolderSessions
        : InspectorContent.Summary;
}

/// <summary>
/// The Summary's words, each the core's: the Traces table's
/// <c>summary_panel</c>, <c>counts</c> and <c>inspector.decisions</c>
/// (<c>MonitorTracesCopy</c>), and the screens table's <c>summary</c>,
/// <c>pending</c>, <c>shared</c>, <c>kept</c> and <c>safeguards</c>
/// (<c>MonitorScreensCopy</c>). A table missing any field it needs is null,
/// as the Mac's decode refuses a partial table, and what it words is not drawn.
/// </summary>
public sealed record SummaryWords(SummaryWords.TracesWords? Traces, SummaryWords.ScreensWords? Screens)
{
    /// <summary>The Traces table's part (<c>MonitorSummaryCopy</c>, <c>MonitorCountsCopy</c>, <c>inspector.decisions</c>).</summary>
    public sealed record TracesWords(
        string ToolsWatched, string WaitingForYou, string Statistics, string TopProjects, string TopTools,
        string SessionsWaitingOne, string SessionsWaiting, string WaitingCount, string ContributedCount,
        string ProjectCountOne, string ProjectCount, string Decisions);

    /// <summary>The screens table's part (<c>MonitorScreensCopy</c>, <c>MonitorSafeguardsCopy</c>).</summary>
    public sealed record ScreensWords(
        string Summary, string Pending, string Shared, string Kept, string CoreUnreachable, string RequestFailed,
        string SafeguardsEyebrow, string SafeguardsHeading, string InferenceRouting, string DaemonOwned,
        string RowsUnavailableOne, string RowsUnavailable,
        string RoutingNotDeclared, string RoutingAwaitingRows, string RoutingRowsSeen, string RoutingTokenUnreadable, string RoutingUnknown);

    private static readonly Lazy<SummaryWords> CoreWords = new(() => Parse(
        NativeMethods.TakeOwnedString(NativeMethods.tc_monitor_traces_copy_json()),
        NativeMethods.TakeOwnedString(NativeMethods.tc_monitor_screens_copy_json())));

    /// <summary>The core's words, read once.</summary>
    public static SummaryWords Core => CoreWords.Value;

    /// <summary>Both tables' parts out of their JSON; a part with any field missing is null.</summary>
    public static SummaryWords Parse(string? tracesJson, string? screensJson) => new(ParseTraces(tracesJson), ParseScreens(screensJson));

    private static TracesWords? ParseTraces(string? json)
    {
        using JsonDocument? doc = Open(json);
        if (doc is null)
        {
            return null;
        }

        JsonElement root = doc.RootElement;
        string? Word(string table, string key) => Field(root, table, key);
        string?[] words =
        {
            Word("summary_panel", "tools_watched"), Word("summary_panel", "waiting_for_you"), Word("summary_panel", "statistics"),
            Word("summary_panel", "top_projects"), Word("summary_panel", "top_tools"),
            Word("counts", "sessions_waiting_one"), Word("counts", "sessions_waiting"), Word("counts", "waiting_count"),
            Word("counts", "contributed_count"), Word("counts", "project_count_one"), Word("counts", "project_count"),
            Word("inspector", "decisions"),
        };
        if (words.Any(w => w is null))
        {
            return null;
        }

        return new TracesWords(words[0]!, words[1]!, words[2]!, words[3]!, words[4]!, words[5]!, words[6]!, words[7]!,
            words[8]!, words[9]!, words[10]!, words[11]!);
    }

    private static ScreensWords? ParseScreens(string? json)
    {
        using JsonDocument? doc = Open(json);
        if (doc is null)
        {
            return null;
        }

        JsonElement root = doc.RootElement;
        string? Top(string key) => Field(root, null, key);
        string? Guard(string key) => Field(root, "safeguards", key);
        string?[] words =
        {
            Top("summary"), Top("pending"), Top("shared"), Top("kept"), Top("core_unreachable"), Top("request_failed"),
            Guard("eyebrow"), Guard("heading"), Guard("inference_routing"), Guard("daemon_owned"),
            Guard("rows_unavailable_one"), Guard("rows_unavailable"),
            Guard("routing_not_declared"), Guard("routing_awaiting_rows"), Guard("routing_rows_seen"),
            Guard("routing_token_unreadable"), Guard("routing_unknown"),
        };
        if (words.Any(w => w is null))
        {
            return null;
        }

        return new ScreensWords(words[0]!, words[1]!, words[2]!, words[3]!, words[4]!, words[5]!, words[6]!, words[7]!,
            words[8]!, words[9]!, words[10]!, words[11]!, words[12]!, words[13]!, words[14]!, words[15]!, words[16]!);
    }

    private static JsonDocument? Open(string? json)
    {
        if (string.IsNullOrEmpty(json))
        {
            return null;
        }

        try
        {
            JsonDocument doc = JsonDocument.Parse(json);
            if (doc.RootElement.ValueKind == JsonValueKind.Object)
            {
                return doc;
            }

            doc.Dispose();
        }
        catch (JsonException)
        {
        }

        return null;
    }

    private static string? Field(JsonElement root, string? table, string key)
    {
        if (table is not null && (!root.TryGetProperty(table, out root) || root.ValueKind != JsonValueKind.Object))
        {
            return null;
        }

        return root.TryGetProperty(key, out JsonElement word) && word.ValueKind == JsonValueKind.String ? word.GetString() : null;
    }
}

/// <summary>
/// The Summary's figures (<c>SummaryFacts</c>, SummaryInspector.swift:261-411),
/// pure so the rules are tested: a count the core did not give is a dash,
/// never zero and never derived from another, and a read that failed is not
/// shown as current.
/// </summary>
public static class SummaryFacts
{
    /// <summary>A statistic's line: a project or a tool, its counts, and the tile on its left.</summary>
    public sealed record Stat(string Id, string Title, string Sub, ToolTileKind? Tile);

    /// <summary>A safeguard cell: its label over its value.</summary>
    public sealed record Safeguard(string Label, string Value);

    /// <summary>
    /// The history statuses counted as contributed, by the core's rule for
    /// its <c>contributed</c> figure (SummaryInspector.swift:282): in the
    /// commons, or waiting to be scored. Held for privacy review is its own
    /// figure; withdrawn and expired are not counted.
    /// </summary>
    public static readonly IReadOnlySet<string> ContributedStatuses =
        new HashSet<string>(StringComparer.Ordinal) { "accepted", "submitted", "processing" };

    private const string Separator = " · ";

    /// <summary>Decisions owed, the badge's count; a dash when the core did not say. Never <c>queue_depth</c>.</summary>
    public static string Waiting(int? decisionsOwed, Func<ulong, string?> count) => HomeFacts.Count(decisionsOwed, count);

    /// <summary>Traces waiting in the tree; a dash before the tree is read.</summary>
    public static string Kept(bool loaded, int sessions, Func<ulong, string?> count) =>
        loaded ? HomeFacts.Count(sessions, count) : HomeFacts.Dash;

    /// <summary>The core's own Contributed figure (<c>HomeFormat.contributed</c>), read and never re-added.</summary>
    public static string Contributed(HistoryRollup? rollup, Func<ulong, string?> count) =>
        HomeFacts.Count(rollup?.AllTime.Contributed, count);

    /// <summary>Pending credit: a figure only beside the commons' condition (D6) and a rollup; a dash otherwise.</summary>
    public static string Pending(HistoryRollup? rollup, CommonsCredit? credit, Func<double, string?> figure) =>
        HomeFacts.PendingFigure(rollup is null ? null : rollup.CreditPending, credit, figure);

    /// <summary>A value as of a read that worked; null when its last read failed (<c>SummaryFacts.fresh</c>).</summary>
    public static T? Fresh<T>(T? value, bool failed) where T : class => failed ? null : value;

    /// <summary>
    /// The history page the statistics count, or null when it is unread or
    /// the daemon filled the page (<c>wholeHistory</c>): a capped page is not
    /// a whole count, so it counts nothing rather than a part.
    /// </summary>
    public static IReadOnlyList<MapHistoryRow>? WholeHistory(IReadOnlyList<MapHistoryRow>? history) =>
        history is not null && history.Count < MapContributions.HistoryLimit ? history : null;

    private static string Fill(string template, string count) => template.Replace("{count}", count, StringComparison.Ordinal);

    private static string Plain(int value) => value.ToString(CultureInfo.InvariantCulture);

    /// <summary>
    /// The header's sub line: tools watched, projects, traces waiting. A part
    /// the core has not said is left out, never filled with a dash.
    /// </summary>
    public static string Subline(SummaryWords.TracesWords words, MapDestinations? destinations, bool loaded, int folders, int sessions)
    {
        var parts = new List<string>();
        if (destinations is not null)
        {
            int watched = destinations.Tools.Count(t => t.Watch == "watched");
            parts.Add(words.ToolsWatched
                .Replace("{count}", Plain(watched), StringComparison.Ordinal)
                .Replace("{total}", Plain(destinations.Tools.Count), StringComparison.Ordinal));
        }

        if (loaded)
        {
            parts.Add(folders == 1 ? words.ProjectCountOne : Fill(words.ProjectCount, Plain(folders)));
            parts.Add(sessions == 1 ? words.SessionsWaitingOne : Fill(words.SessionsWaiting, Plain(sessions)));
        }

        return string.Join(Separator, parts);
    }

    /// <summary>
    /// The two projects with the most waiting plus contributed, with the
    /// folder's mode word. Contributed is a dash when history is unread or
    /// capped, and the ranking is then on waiting alone.
    /// </summary>
    public static IReadOnlyList<Stat> TopProjects(IReadOnlyList<TracesTree.FolderNode> folders, IReadOnlyList<MapHistoryRow>? history,
        SummaryWords.TracesWords words, Func<ulong, string?> count, Func<string, string> modeLabel)
    {
        IReadOnlyList<MapHistoryRow>? whole = WholeHistory(history);
        return folders
            .Select(folder => (Folder: folder, Contributed: whole is null
                ? (int?)null
                : whole.Count(row => row.ProjectId == folder.Id && ContributedStatuses.Contains(row.Status ?? string.Empty))))
            .Where(f => f.Folder.Sessions.Count + (f.Contributed ?? 0) > 0)
            .OrderByDescending(f => f.Folder.Sessions.Count + (f.Contributed ?? 0))
            .ThenBy(f => f.Folder.Label, StringComparer.Ordinal)
            .Take(2)
            .Select(f =>
            {
                var parts = new List<string>
                {
                    Fill(words.WaitingCount, HomeFacts.Count(f.Folder.Sessions.Count, count)),
                    Fill(words.ContributedCount, HomeFacts.Count(f.Contributed, count)),
                };
                if (MapModes.Known(f.Folder.Mode) is { } mode && modeLabel(mode) is { Length: > 0 } word)
                {
                    parts.Add(word);
                }

                return new Stat(f.Folder.Id, f.Folder.Label, string.Join(Separator, parts), ToolTileKind.Folder);
            })
            .ToList();
    }

    /// <summary>A tool's name (<c>InferenceTabView.toolName</c>): a known tool by name, the dash for <c>unknown</c>, anything else as given.</summary>
    public static string ToolName(string id) =>
        MapTools.Known(id) ? MapTools.DisplayName(id) : id == "unknown" ? HomeFacts.Dash : id;

    /// <summary>
    /// The two tools with the most waiting plus contributed, each trace
    /// under its own tool. Contributed is a dash when history is unread or
    /// capped, and the ranking is then on waiting alone.
    /// </summary>
    public static IReadOnlyList<Stat> TopTools(IReadOnlyList<MapEntry> sessions, IReadOnlyList<MapHistoryRow>? history,
        SummaryWords.TracesWords words, Func<ulong, string?> count)
    {
        IReadOnlyList<MapHistoryRow>? whole = WholeHistory(history);
        var waiting = new Dictionary<string, int>(StringComparer.Ordinal);
        foreach (MapEntry session in sessions)
        {
            string tool = session.DeclaredSource ?? session.Source;
            waiting[tool] = waiting.GetValueOrDefault(tool) + 1;
        }

        var contributed = new Dictionary<string, int>(StringComparer.Ordinal);
        foreach (MapHistoryRow row in whole ?? Array.Empty<MapHistoryRow>())
        {
            if (row.Source is { } source && ContributedStatuses.Contains(row.Status ?? string.Empty))
            {
                contributed[source] = contributed.GetValueOrDefault(source) + 1;
            }
        }

        return waiting.Keys.Union(contributed.Keys)
            .Select(tool => (Tool: tool, Total: waiting.GetValueOrDefault(tool) + contributed.GetValueOrDefault(tool)))
            .Where(t => t.Total > 0)
            .OrderByDescending(t => t.Total)
            .ThenBy(t => ToolName(t.Tool), StringComparer.Ordinal)
            .Take(2)
            .Select(t => new Stat(
                t.Tool,
                ToolName(t.Tool),
                Fill(words.WaitingCount, Plain(waiting.GetValueOrDefault(t.Tool)))
                    + Separator
                    + Fill(words.ContributedCount, whole is null ? HomeFacts.Dash : HomeFacts.Count(contributed.GetValueOrDefault(t.Tool), count)),
                ToolTile(t.Tool)))
            .ToList();
    }

    /// <summary>A tool's tile when this build knows it, by its id or with its underscores as hyphens; none otherwise.</summary>
    private static ToolTileKind? ToolTile(string tool) =>
        MapTools.Known(tool) ? new ToolTileKind.Tool(tool)
        : MapTools.Known(tool.Replace('_', '-')) ? new ToolTileKind.Tool(tool.Replace('_', '-'))
        : null;

    /// <summary>The routing state in the core's short words (<c>MonitorSafeguardsCopy.routingLabel</c>).</summary>
    public static string RoutingLabel(string state, SummaryWords.ScreensWords words) => state switch
    {
        "not_declared" => words.RoutingNotDeclared,
        "awaiting_rows" => words.RoutingAwaitingRows,
        "rows_seen" => words.RoutingRowsSeen,
        "token_unreadable" => words.RoutingTokenUnreadable,
        _ => words.RoutingUnknown,
    };

    /// <summary>
    /// The safeguards panel's rows: inference routing in the core's state
    /// word, and that the app owns it when it derived it. Nothing else: the
    /// daily upload limit is retired.
    /// </summary>
    public static IReadOnlyList<Safeguard> SafeguardRows(RoutingStatusSnapshot? routing, SummaryWords.ScreensWords words)
    {
        if (routing is null)
        {
            return Array.Empty<Safeguard>();
        }

        string state = RoutingLabel(routing.State, words);
        return new[] { new Safeguard(words.InferenceRouting, routing.Derived ? state + Separator + words.DaemonOwned : state) };
    }

    /// <summary>Ledger rows the daemon could not read, when there are any.</summary>
    public static string? UnreadableRows(RoutingStatusSnapshot? routing, SummaryWords.ScreensWords words) =>
        routing?.UnreadableRows is not int rows || rows <= 0 ? null
        : rows == 1 ? words.RowsUnavailableOne
        : Fill(words.RowsUnavailable, Plain(rows));

    /// <summary>The rollup's failure line (<c>MonitorScreensCopy.line(for:)</c>): unreachable, or the request failed.</summary>
    public static string FailureLine(bool unreachable, SummaryWords.ScreensWords words) =>
        unreachable ? words.CoreUnreachable : words.RequestFailed;
}
