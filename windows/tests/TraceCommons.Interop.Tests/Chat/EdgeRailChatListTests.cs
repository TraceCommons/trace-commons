using System;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using TraceCommons.Interop.Chat;
using Xunit;

namespace TraceCommons.Interop.Tests;

public sealed class EdgeRailChatListTests
{
    private static DaemonResponse Page(int first, int last, string oldest = "Rust lifetimes", string? cursor = null)
    {
        var threads = Enumerable.Range(first, last - first + 1).Select(day => new
        {
            id = $"t{day}",
            title = day == 1 ? oldest : $"Plan {day}",
            model_id = day == 1 ? "old-model" : "new-model",
            tier = "near_ai",
            pinned = day == 1,
            collect_trace = false,
            temporary = day == 8,
            message_count = 1,
            created_at = $"2026-12-{day:00}T00:00:00Z",
            updated_at = $"2026-12-{day:00}T00:00:00Z",
        });
        return DaemonResponse.Parse(JsonSerializer.Serialize(new { result = new { threads, next_cursor = cursor } }));
    }

    [Fact]
    public async Task SearchMatchesTheSidebarAcrossPagesBeforeTakingFiveAndNeverQueriesTheDaemon()
    {
        int reads = 0;
        var list = new EdgeRailChatList((_, json) =>
        {
            reads++;
            return Task.FromResult(json.Contains("page2", StringComparison.Ordinal)
                ? Page(1, 3) : Page(4, 8, cursor: "page2"));
        }, new ManualChatClock());

        Assert.Empty(list.RowsMatching("rust"));
        await list.ReloadAsync();
        string[] newest = { "t7", "t6", "t5", "t4", "t3" };
        Assert.Equal(newest, list.RowsMatching("  ").Select(r => r.ThreadId));
        Assert.Equal(newest, list.RowsMatching("plan").Select(r => r.ThreadId));
        Assert.Equal(newest, list.RowsMatching("model").Select(r => r.ThreadId));
        Assert.Equal("t1", Assert.Single(list.RowsMatching("  RUST ")).ThreadId);
        Assert.Equal("t1", Assert.Single(list.RowsMatching("OLD-model")).ThreadId);
        Assert.Empty(list.RowsMatching("Plan 8"));
        Assert.Empty(list.RowsMatching("other"));
        Assert.Equal(2, reads);
    }

    [Fact]
    public async Task SearchRefreshesForOlderRenamesAndClearsAfterFailureOrReattachment()
    {
        DaemonResponse page = Page(1, 7);
        var list = new EdgeRailChatList((_, _) => Task.FromResult(page), new ManualChatClock());
        await list.ReloadAsync();
        bool changed = false;
        list.PropertyChanged += (_, e) => changed |= e.PropertyName == nameof(EdgeRailChatList.Rows);
        page = Page(1, 7, "Straße");
        await list.ReloadAsync();
        Assert.True(changed);
        Assert.Empty(list.RowsMatching("rust"));
        Assert.Equal("t1", Assert.Single(list.RowsMatching("STRASSE")).ThreadId);

        page = DaemonResponse.Parse("""{"error":{"code":"unavailable","message":"offline"}}""");
        await list.ReloadAsync();
        Assert.Equal(ChatPhase.Unknown, list.Phase);
        Assert.Empty(list.RowsMatching("STRASSE"));

        page = Page(1, 7);
        await list.ReloadAsync();
        Assert.Single(list.RowsMatching("rust"));
        list.Attach(awaiting: true);
        Assert.Equal(ChatPhase.Awaiting, list.Phase);
        Assert.Empty(list.RowsMatching("rust"));
    }

    [Fact]
    public async Task ClosingThePeekDropsCachedTitlesAndRejectsOutstandingReads()
    {
        var pending = new TaskCompletionSource<DaemonResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        int calls = 0;
        var list = new EdgeRailChatList((_, _) => ++calls == 1 ? Task.FromResult(Page(1, 7)) : pending.Task,
            new ManualChatClock());
        await list.ReloadAsync();
        Assert.Single(list.RowsMatching("rust"));
        Task outstanding = list.ReloadAsync();
        list.Clear();
        pending.SetResult(Page(1, 7));
        await outstanding;
        Assert.Equal(ChatPhase.Awaiting, list.Phase);
        Assert.Empty(list.Rows);
        Assert.Empty(list.RowsMatching("rust"));
    }

    [Fact]
    public async Task AnOlderReadCannotPutADeletedMatchBack()
    {
        var pending = new TaskCompletionSource<DaemonResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        int calls = 0;
        var list = new EdgeRailChatList((_, _) => ++calls == 1 ? pending.Task : Task.FromResult(Page(2, 7)),
            new ManualChatClock());
        Task older = list.ReloadAsync();
        await list.ReloadAsync();
        pending.SetResult(Page(1, 7));
        await older;
        Assert.Equal(ChatPhase.Loaded, list.Phase);
        Assert.Empty(list.RowsMatching("rust"));
    }
}
