using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using TraceCommons.App.ViewModels;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Another account signed in, or this device was set up again: nothing of the
/// last account's stays on screen, and one consent box writes one change.
/// </summary>
public class AccountChangeTests
{
    /// <summary>Answers each method from a table; a held method waits for its release.</summary>
    private sealed class Fake
    {
        public Dictionary<string, string> Answers { get; } = new(StringComparer.Ordinal);
        public Dictionary<string, TaskCompletionSource> Held { get; } = new(StringComparer.Ordinal);
        public List<(string Method, string Params)> Calls { get; } = new();

        public async Task<DaemonResponse> Call(string method, string parameters)
        {
            Calls.Add((method, parameters));
            string answer = Answers.TryGetValue(method, out string? result)
                ? result
                : "{\"error\":{\"code\":\"unavailable\",\"message\":\"unavailable\"}}";
            if (Held.Remove(method, out TaskCompletionSource? hold))
            {
                await hold.Task;
            }

            return DaemonResponse.Parse(answer);
        }

        public void Result(string method, string json) => Answers[method] = "{\"result\":" + json + "}";
    }

    private static AccountGeneration SignedInAs(string scope)
    {
        var account = new AccountGeneration();
        account.Observe(scope);
        return account;
    }

    private static string[] SentScopes(Fake daemon)
    {
        string sent = daemon.Calls.Single(call => call.Method == DaemonProtocol.Methods.SetConsentScopes).Params;
        using JsonDocument body = JsonDocument.Parse(sent);
        return body.RootElement.GetProperty("scopes").EnumerateArray().Select(s => s.GetString()!).ToArray();
    }

    [Fact]
    public async Task OneBoxChangesOnlyItsOwnScope()
    {
        var daemon = new Fake();
        daemon.Result(DaemonProtocol.Methods.Status, "{\"consent_scopes\":[\"base\",\"elsewhere\",\"unknown\"]}");
        daemon.Result(DaemonProtocol.Methods.SetConsentScopes, "{\"consent_scopes\":[\"base\",\"elsewhere\",\"unknown\",\"mine\"]}");

        ConsentScopeChange.Outcome outcome = await ConsentScopeChange.WriteAsync(
            daemon.Call, SignedInAs("a"), new[] { "base" }, "mine", granted: true);

        Assert.Equal(new[] { "base", "elsewhere", "unknown", "mine" }, SentScopes(daemon));
        Assert.Equal(new[] { "base", "elsewhere", "unknown" }, outcome.Before);
        Assert.Contains("mine", outcome.Confirmed!);
        Assert.False(outcome.Failed);
        Assert.False(outcome.Overtaken);
    }

    [Fact]
    public void TurningABoxOffLeavesTheOthersAndTheAlwaysOnScope()
    {
        Assert.Equal(new[] { "other", "base" }, ConsentScopeChange.Next(new[] { "mine", "other" }, new[] { "base" }, "mine", granted: false));
        Assert.Equal(new[] { "base" }, ConsentScopeChange.Next(new[] { "base" }, new[] { "base" }, "base", granted: false));
    }

    [Theory]
    [InlineData("{\"error\":{\"code\":\"unavailable\",\"message\":\"unavailable\"}}")]
    [InlineData("{\"result\":{}}")]
    public async Task ScopesThatCannotBeReadAreNotWritten(string status)
    {
        var daemon = new Fake();
        daemon.Answers[DaemonProtocol.Methods.Status] = status;

        ConsentScopeChange.Outcome outcome = await ConsentScopeChange.WriteAsync(
            daemon.Call, SignedInAs("a"), Array.Empty<string>(), "mine", granted: true);

        Assert.True(outcome.Failed);
        Assert.DoesNotContain(daemon.Calls, call => call.Method == DaemonProtocol.Methods.SetConsentScopes);
    }

    [Fact]
    public async Task AConsentPressFromBeforeAnAccountChangeIsNotWritten()
    {
        var daemon = new Fake();
        daemon.Result(DaemonProtocol.Methods.Status, "{\"consent_scopes\":[]}");
        TaskCompletionSource hold = daemon.Held[DaemonProtocol.Methods.Status] = new TaskCompletionSource();
        AccountGeneration account = SignedInAs("a");

        Task<ConsentScopeChange.Outcome> write = ConsentScopeChange.WriteAsync(
            daemon.Call, account, Array.Empty<string>(), "mine", granted: true);
        account.Observe("b");
        hold.SetResult();

        Assert.True((await write).Overtaken);
        Assert.DoesNotContain(daemon.Calls, call => call.Method == DaemonProtocol.Methods.SetConsentScopes);
    }

    [Fact]
    public async Task AnAccountChangeDropsTheProfileAndWhatWasTypedOverIt()
    {
        var daemon = new Fake();
        daemon.Result(DaemonProtocol.Methods.GetPublicProfile, "{\"handle\":\"first\",\"bio\":\"one\",\"on_roster\":true}");
        AccountGeneration account = SignedInAs("a");
        using var profile = new PublicProfileViewModel(daemon.Call, account);
        await profile.LoadAsync();
        Assert.Equal("first", profile.Handle);
        profile.Handle = "typed";
        profile.Bio = "typed too";
        bool dropped = false;
        profile.Dropped += () => dropped = true;

        daemon.Result(DaemonProtocol.Methods.GetPublicProfile, "{\"handle\":null,\"bio\":null,\"on_roster\":false}");
        account.Observe("b");

        Assert.True(dropped);
        Assert.Equal(string.Empty, profile.Handle);
        Assert.Equal(string.Empty, profile.Bio);
        Assert.True(profile.IsNotListed);
    }

    [Fact]
    public async Task ASaveThatAnswersAfterAnAccountChangeIsNotShown()
    {
        var daemon = new Fake();
        daemon.Result(DaemonProtocol.Methods.GetPublicProfile, "{\"handle\":null,\"bio\":null,\"on_roster\":false}");
        daemon.Result(DaemonProtocol.Methods.SetPublicProfile, "{\"handle\":\"first\",\"bio\":\"one\",\"on_roster\":true}");
        TaskCompletionSource hold = daemon.Held[DaemonProtocol.Methods.SetPublicProfile] = new TaskCompletionSource();
        AccountGeneration account = SignedInAs("a");
        using var profile = new PublicProfileViewModel(daemon.Call, account) { Handle = "first" };

        Task save = profile.SaveAsync();
        account.Boundary();
        hold.SetResult();
        await save;

        Assert.False(profile.IsListed);
        Assert.False(profile.HasNotice);
        Assert.True(profile.IsNotBusy);
    }

    [Fact]
    public void AClosedProfilePanelNoLongerReads()
    {
        var daemon = new Fake();
        AccountGeneration account = SignedInAs("a");
        new PublicProfileViewModel(daemon.Call, account).Dispose();
        account.Observe("b");
        Assert.Empty(daemon.Calls);
    }

    private static Fake HistoryOf(string submission)
    {
        var daemon = new Fake();
        SetHistory(daemon, submission);
        return daemon;
    }

    private static void SetHistory(Fake daemon, string submission)
    {
        daemon.Result(DaemonProtocol.Methods.HistoryRollup, "{\"quarantined\":3}");
        daemon.Result(DaemonProtocol.Methods.ListHistory,
            "{\"history\":[{\"submission_id\":\"" + submission + "\",\"project_label\":\"p\"}]}");
        daemon.Result(DaemonProtocol.Methods.QueueOutcomeCounts, "{\"reasons\":{}}");
        daemon.Result(DaemonProtocol.Methods.ListProjects, "{\"projects\":[]}");
    }

    [Fact]
    public async Task AnAccountChangeDropsTheOldTracesBeforeTheNewOnesAnswer()
    {
        Fake daemon = HistoryOf("old");
        AccountGeneration account = SignedInAs("a");
        var history = new HistoryViewModel(daemon.Call, account);
        await history.RefreshAsync();
        Assert.Equal("old", Assert.Single(history.Records).SubmissionId);
        Assert.True(history.HasHeld);

        SetHistory(daemon, "new");
        TaskCompletionSource hold = daemon.Held[DaemonProtocol.Methods.HistoryRollup] = new TaskCompletionSource();
        account.Observe("b");
        Assert.Empty(history.Records);
        Assert.Empty(history.Folders);
        Assert.False(history.HasHeld);
        Assert.False(history.IsEmpty);

        hold.SetResult();
        await Until(() => history.Records.Count == 1);
        Assert.Equal("new", history.Records[0].SubmissionId);
    }

    [Fact]
    public async Task AReadFromBeforeTheChangeIsReadAgain()
    {
        Fake daemon = HistoryOf("old");
        TaskCompletionSource hold = daemon.Held[DaemonProtocol.Methods.ListHistory] = new TaskCompletionSource();
        AccountGeneration account = SignedInAs("a");
        var history = new HistoryViewModel(daemon.Call, account);
        var seen = new List<string>();
        history.Records.CollectionChanged += (_, _) => seen.AddRange(history.Records.Select(row => row.SubmissionId));

        Task first = history.RefreshAsync();
        SetHistory(daemon, "new");
        account.Boundary();
        hold.SetResult();
        await first;

        Assert.Equal("new", Assert.Single(history.Records).SubmissionId);
        Assert.DoesNotContain("old", seen);
    }

    [Fact]
    public async Task AWithdrawalFromBeforeTheChangeSaysNothingToTheNextAccount()
    {
        Fake daemon = HistoryOf("old");
        AccountGeneration account = SignedInAs("a");
        var history = new HistoryViewModel(daemon.Call, account);
        await history.RefreshAsync();
        TaskCompletionSource hold = daemon.Held[DaemonProtocol.Methods.Withdraw] = new TaskCompletionSource();
        Task withdrawal = history.WithdrawAsync(history.Records[0]);
        SetHistory(daemon, "new");
        account.Observe("b");
        int reads = daemon.Calls.Count;
        hold.SetResult();
        await withdrawal;

        Assert.Equal("new", Assert.Single(history.Records).SubmissionId);
        Assert.Equal(reads, daemon.Calls.Count);
    }

    private static async Task Until(Func<bool> met)
    {
        for (int i = 0; i < 200 && !met(); i++)
        {
            await Task.Delay(10);
        }

        Assert.True(met());
    }
}
