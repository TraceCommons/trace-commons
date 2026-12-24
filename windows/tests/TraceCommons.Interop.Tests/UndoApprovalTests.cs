using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>An Undo takes back its own approval alone, and says what had gone.</summary>
public class UndoApprovalTests
{
    private const string Unanswered = "{\"error\":{\"code\":\"unavailable\",\"message\":\"daemon-gone\"}}";
    private const string Refused = "{\"error\":{\"code\":\"bad_params\",\"message\":\"entry_id\"}}";

    private static async Task<(UndoApproval.Answer Answer, List<string> Sent)> Undo(
        bool together, string[] ids, params string[] replies)
    {
        var sent = new List<string>();
        var left = new Queue<string>(replies);
        UndoApproval.Answer answer = await UndoApproval.RunAsync(
            (method, parameters) =>
            {
                Assert.Equal(DaemonProtocol.Methods.Cancel, method);
                sent.Add(parameters);
                return Task.FromResult(DaemonResponse.Parse(left.Dequeue()));
            },
            ids,
            together);
        return (answer, sent);
    }

    [Theory]
    [InlineData("{\"result\":{\"canceled\":2,\"sent\":0,\"message\":null}}", UndoOutcome.Undone, null)]
    [InlineData("{\"result\":{\"canceled\":1,\"sent\":1,\"message\":\"the core's words\"}}", UndoOutcome.AlreadySent, "the core's words")]
    [InlineData("{\"result\":{\"canceled\":1,\"sent\":1,\"message\":null}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"canceled\":0,\"sent\":0,\"unconfirmed\":0}}", UndoOutcome.Undone, null)]
    [InlineData("{\"result\":{\"canceled\":1,\"sent\":0}}", UndoOutcome.Undone, null)]
    [InlineData("{\"result\":{\"canceled\":0,\"sent\":1,\"unconfirmed\":0,\"message\":\"sent\"}}", UndoOutcome.AlreadySent, "sent")]
    [InlineData("{\"result\":{\"canceled\":1,\"sent\":0,\"unconfirmed\":1}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"canceled\":0,\"sent\":1,\"unconfirmed\":1,\"message\":\"sent\"}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"canceled\":1,\"sent\":1,\"message\":\"  \"}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"sent\":0}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"canceled\":1}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{\"canceled\":2,\"sent\":1,\"message\":\"sent\"}}", UndoOutcome.Unconfirmed, null)]
    [InlineData("{\"result\":{}}", UndoOutcome.Unconfirmed, null)]
    [InlineData(Unanswered, UndoOutcome.Unconfirmed, null)]
    public async Task OneCallNamesTheApprovalsOwnEntries(string reply, UndoOutcome outcome, string? message)
    {
        (UndoApproval.Answer answer, List<string> sent) = await Undo(true, new[] { "a", "b" }, reply);

        Assert.Equal("{\"entry_ids\":[\"a\",\"b\"]}", Assert.Single(sent));
        Assert.Equal(outcome, answer.Outcome);
        Assert.Equal(message, answer.Message);
    }

    [Theory]
    [InlineData("null")]
    [InlineData("-1")]
    [InlineData("0.5")]
    [InlineData("\"0\"")]
    [InlineData("false")]
    [InlineData("18446744073709551616")]
    public async Task MalformedCountsNeverConfirmAnUndo(string invalid)
    {
        foreach (string field in new[] { "canceled", "sent", "unconfirmed" })
        {
            const string valid = "{\"result\":{\"canceled\":0,\"sent\":0,\"unconfirmed\":0}}";
            string reply = valid.Replace($"\"{field}\":0", $"\"{field}\":{invalid}");
            var (answer, _) = await Undo(true, new[] { "a" }, reply);
            Assert.Equal(new UndoApproval.Answer(UndoOutcome.Unconfirmed, null), answer);
        }
    }

    [Theory]
    [InlineData("{\"result\":{\"ok\":true}}", "{\"result\":{\"ok\":true}}", UndoOutcome.Undone)]
    [InlineData(Refused, Refused, UndoOutcome.Unconfirmed)]
    [InlineData("{\"error\":{\"code\":\"bad_params\",\"message\":\"not-cancelable\"}}", Refused, UndoOutcome.Unconfirmed)]
    [InlineData("{\"result\":{\"ok\":false}}", "{\"result\":{\"ok\":true}}", UndoOutcome.Unconfirmed)]
    [InlineData("{\"result\":{}}", "{\"result\":{\"ok\":true}}", UndoOutcome.Unconfirmed)]
    [InlineData("{\"result\":{\"ok\":true}}", Refused, UndoOutcome.Unconfirmed)]
    [InlineData(Unanswered, Unanswered, UndoOutcome.Unconfirmed)]
    public async Task AnOlderCoreTakesOneAtATime(string first, string second, UndoOutcome outcome)
    {
        (UndoApproval.Answer answer, List<string> sent) = await Undo(false, new[] { "a", "b" }, first, second);

        Assert.Equal(new[] { "{\"entry_id\":\"a\"}", "{\"entry_id\":\"b\"}" }, sent);
        Assert.Equal(outcome, answer.Outcome);
    }

    [Fact]
    public async Task AGroupedRetryKeepsTheOriginalApprovalTimestampAtFullPrecision()
    {
        ApprovalHold hold = Assert.IsType<ApprovalHold>(ApprovalHold.Parse(DaemonResponse.Parse(
            """{"result":{"approved":1,"approved_ids":["a"],"approved_at":"2026-12-24T10:20:30.123456789Z"}}""")));
        var requests = new List<string>();
        Task<UndoApproval.Answer> Cancel() => UndoApproval.RunAsync(
            (method, parameters) =>
            {
                Assert.Equal(DaemonProtocol.Methods.Cancel, method);
                requests.Add(parameters);
                return Task.FromResult(DaemonResponse.Parse(requests.Count == 1
                    ? Unanswered : """{"result":{"canceled":1,"sent":0,"unconfirmed":0}}"""));
            },
            hold.ApprovedIds!, true, hold.ApprovedAt);

        Assert.Equal(UndoOutcome.Unconfirmed, (await Cancel()).Outcome);
        Assert.Equal(UndoOutcome.Undone, (await Cancel()).Outcome);
        const string expected = """{"entry_ids":["a"],"approved_at":"2026-12-24T10:20:30.123456789Z"}""";
        Assert.Equal(new[] { expected, expected }, requests);
    }

    [Fact]
    public void ABlankApprovalTimestampCannotBecomeAnUnscopedUndo()
    {
        Assert.Null(ApprovalHold.Parse(DaemonResponse.Parse(
            """{"result":{"approved":1,"approved_ids":["a"],"approved_at":"  "}}""")));
    }

    [Fact]
    public void TheCoresOwnListOfWhatItApprovedWins()
    {
        ApprovalHold named = ApprovalHold.Parse(DaemonResponse.Parse(
            "{\"result\":{\"approved\":1,\"approved_ids\":[\"b\"],\"skipped\":[]}}"))!;
        Assert.Equal(new[] { "b" }, named.ApprovedEntryIds(new[] { "a", "b" }));
        Assert.Null(named.ApprovedAt);

        ApprovalHold older = ApprovalHold.Parse(DaemonResponse.Parse("{\"result\":{\"approved\":2,\"skipped\":[]}}"))!;
        Assert.Null(older.ApprovedIds);
        Assert.Equal(new[] { "a", "b" }, older.ApprovedEntryIds(new[] { "a", "b" }).ToArray());
    }

    [Fact]
    public void TheUnansweredLineIsTheCores() =>
        Assert.False(string.IsNullOrWhiteSpace(Shell.MonitorWords.UndoUnconfirmed));
}
