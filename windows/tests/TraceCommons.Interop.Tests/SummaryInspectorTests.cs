using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Nodes;
using TraceCommons.Interop.Map;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The inspector with nothing selected (the Mac's <c>SummaryInspector</c>,
/// pinned to SummaryInspectorTests.swift and TracesInspectorHost.swift): it
/// is drawn whenever no History row and no folder is open, its counts are
/// the core's, and a count the core did not give, or gave from a read that
/// failed or was capped, is a dash.
/// </summary>
public class SummaryInspectorTests
{
    private static readonly SummaryWords.TracesWords Words = SummaryWords.Core.Traces
        ?? throw new InvalidOperationException("the core's Traces table has no Summary words");

    private static readonly SummaryWords.ScreensWords Screens = SummaryWords.Core.Screens
        ?? throw new InvalidOperationException("the core's screens table has no Summary words");

    private static string? Count(ulong value) => HistoryCopy.CountFigure((long)value);

    private static string? Figure(double value) => HistoryCopy.CreditFigure(value);

    /// <summary>A normalDay recorded reply with <paramref name="edit"/> applied, decoded as the app decodes it.</summary>
    private static T Recorded<T>(string method, Action<JsonObject>? edit = null)
    {
        var reply = (JsonObject)JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "RecordedSamples", "normalDay", method + ".json")))!;
        edit?.Invoke(reply);
        return reply.Deserialize<T>()!;
    }

    private static MapEntry Session(string project = "p1", string tool = MapTools.ClaudeCode) =>
        new("e-" + project + tool, tool, tool, project, "api", null, null);

    private static IReadOnlyList<MapHistoryRow> Rows(int count, string? project = "p1", string tool = MapTools.ClaudeCode, string status = "accepted") =>
        Enumerable.Range(0, count).Select(i => new MapHistoryRow("row-" + i, null, project, "api", tool, status)).ToList();

    private static string Contributed(string n) => Words.ContributedCount.Replace("{count}", n, StringComparison.Ordinal);

    /// <summary>
    /// MonitorWindowView.swift:645-651 over TracesInspectorHost.swift:34-38:
    /// an opened History row, else the selection, else the Summary; the
    /// inspector is never left empty.
    /// </summary>
    [Theory]
    [InlineData(false, false, InspectorContent.Summary)]
    [InlineData(false, true, InspectorContent.FolderSessions)]
    [InlineData(true, false, InspectorContent.HistoryRow)]
    [InlineData(true, true, InspectorContent.HistoryRow)]
    public void TheInspectorIsTheSummaryWhenNothingIsOpen(bool historyRowShown, bool folderOpen, InspectorContent expected) =>
        Assert.Equal(expected, InspectorShown.For(historyRowShown, folderOpen));

    /// <summary>
    /// SummaryInspectorTests.swift:62-127 (test_aMissingCountIsADash) and
    /// :28-59 (pending credit needs a rollup beside the commons' condition).
    /// </summary>
    [Fact]
    public void AMissingCountIsADash()
    {
        DaemonStatus status = Recorded<DaemonStatus>("status");
        Assert.Equal("3", SummaryFacts.Waiting(status.DecisionsOwed, Count));
        DaemonStatus unsaid = Recorded<DaemonStatus>("status", o => o["decisions_owed"] = null);
        Assert.True(unsaid.QueueDepth > 0, "queue_depth is there and is never the waiting count");
        Assert.Equal("—", SummaryFacts.Waiting(unsaid.DecisionsOwed, Count));

        Assert.Equal("—", SummaryFacts.Kept(loaded: false, sessions: 1, Count));
        Assert.Equal("2", SummaryFacts.Kept(loaded: true, sessions: 2, Count));

        Assert.Equal("—", SummaryFacts.Contributed(null, Count));
        HistoryRollup rollup = Recorded<HistoryRollup>("history_rollup");
        Assert.Equal(1, rollup.AllTime.Quarantined);
        Assert.Equal("3", SummaryFacts.Contributed(rollup, Count));
        HistoryRollup older = Recorded<HistoryRollup>("history_rollup", o => ((JsonObject)o["all_time"]!).Remove("contributed"));
        Assert.Equal("—", SummaryFacts.Contributed(older, Count));
        HistoryRollup mixed = Recorded<HistoryRollup>("history_rollup", o => o["all_time"] = new JsonObject
        {
            ["submitted"] = 1, ["accepted"] = 56, ["quarantined"] = 3, ["withdrawn"] = 0, ["other"] = 0, ["contributed"] = 57,
        });
        Assert.Equal("57", SummaryFacts.Contributed(mixed, Count));

        var known = new CommonsCredit(PostureKnown: true, SettlementExplanation: "Scored when the commons reviews it.", PointsKnown: false, PointsLifetimeEarned: null, AccountSessionRequired: false);
        Assert.Equal(HomeFacts.Points(5.5, Figure), SummaryFacts.Pending(rollup, known, Figure));
        Assert.Equal("—", SummaryFacts.Pending(null, known, Figure));

        // The header's tools are said only when the core said which it reads.
        string unread = SummaryFacts.Subline(Words, null, loaded: true, folders: 2, sessions: 1);
        Assert.DoesNotContain("—", unread);
        Assert.DoesNotContain("{", unread);
        MapDestinations destinations = MapReads.Destinations(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "RecordedSamples", "normalDay", "tool_destinations.json")))!;
        string read = SummaryFacts.Subline(Words, destinations, loaded: true, folders: 2, sessions: 1);
        Assert.StartsWith(Words.ToolsWatched.Replace("{count}", "2").Replace("{total}", "7"), read);
        Assert.EndsWith(Words.SessionsWaitingOne, read);
        Assert.Equal(string.Empty, SummaryFacts.Subline(Words, null, loaded: false, folders: 0, sessions: 0));
    }

    /// <summary>
    /// SummaryInspectorTests.swift:134-163 (a page the daemon capped counts
    /// no contributed, and ranks on waiting alone) and :210-261 (a failed
    /// read is not shown as current).
    /// </summary>
    [Fact]
    public void ACappedOrFailedHistoryCountsNoContributed()
    {
        MapEntry session = Session();
        var folder = new TracesTree.FolderNode("p1", "api", null, new[] { session });
        string Mode(string mode) => string.Empty;

        IReadOnlyList<MapHistoryRow> whole = Rows(MapContributions.HistoryLimit - 1);
        Assert.Contains(Contributed("99"), SummaryFacts.TopProjects(new[] { folder }, whole, Words, Count, Mode).Single().Sub);
        Assert.Contains(Contributed("99"), SummaryFacts.TopTools(new[] { session }, whole, Words, Count).Single().Sub);

        foreach (IReadOnlyList<MapHistoryRow>? unknown in new[] { Rows(MapContributions.HistoryLimit), SummaryFacts.Fresh(Rows(3), failed: true) })
        {
            Assert.Contains(Contributed("—"), SummaryFacts.TopProjects(new[] { folder }, unknown, Words, Count, Mode).Single().Sub);
            Assert.Contains(Contributed("—"), SummaryFacts.TopTools(new[] { session }, unknown, Words, Count).Single().Sub);
        }

        Assert.Equal(3, SummaryFacts.Fresh(Rows(3), failed: false)!.Count);

        // A capped page ranks on waiting alone: a tool with only capped
        // history and nothing waiting is not a top tool.
        IReadOnlyList<MapHistoryRow> elsewhere = Rows(MapContributions.HistoryLimit, project: null, tool: MapTools.Codex);
        Assert.Equal(new[] { MapTools.ClaudeCode }, SummaryFacts.TopTools(new[] { session }, elsewhere, Words, Count).Select(s => s.Id));
    }

    /// <summary>
    /// SummaryInspectorTests.swift:281-288: the safeguards panel draws only
    /// inference routing, whatever an older daemon's <c>daily_budget</c>
    /// says, and the unreadable rows only when there are some.
    /// </summary>
    [Fact]
    public void TheSafeguardsSayOnlyInferenceRouting()
    {
        DaemonStatus status = Recorded<DaemonStatus>("status", o => o["daily_budget"] = new JsonObject { ["blocked"] = true, ["blocked_entries"] = 2, ["uploads_remaining"] = 46 });
        Assert.Equal(
            new[] { new SummaryFacts.Safeguard(Screens.InferenceRouting, Screens.RoutingRowsSeen + " · " + Screens.DaemonOwned) },
            SummaryFacts.SafeguardRows(status.Routing, Screens));
        Assert.Empty(SummaryFacts.SafeguardRows(null, Screens));

        Assert.Null(SummaryFacts.UnreadableRows(status.Routing, Screens));
        DaemonStatus three = Recorded<DaemonStatus>("status", o => o["routing"]!["unreadable_rows"] = 3);
        Assert.Equal(Screens.RowsUnavailable.Replace("{count}", "3"), SummaryFacts.UnreadableRows(three.Routing, Screens));
        DaemonStatus one = Recorded<DaemonStatus>("status", o => o["routing"]!["unreadable_rows"] = 1);
        Assert.Equal(Screens.RowsUnavailableOne, SummaryFacts.UnreadableRows(one.Routing, Screens));
    }
}
