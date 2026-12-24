using System;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.App;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

public sealed class ChatHandoffTests
{
    private static readonly Guid Challenge = Guid.NewGuid();
    private const string Scope = "test-account";

    private static ChatThreadSummary Saved(string id) =>
        new(id, "Private title", "model", "tier", false, false, false, 0, DateTimeOffset.UnixEpoch, DateTimeOffset.UnixEpoch);

    [Fact]
    public void PlainLaunchOrMalformedThreadNeverStartsANewChat()
    {
        Assert.Null(ChatHandoff.For(null, false));
        Assert.Null(ChatHandoff.For("", true));
        Assert.Null(ChatHandoff.For("tracecommons://thread/id", true));
        Assert.Null(ChatHandoff.For(Guid.Empty.ToString("D"), true));
    }

    [Fact]
    public void NewChatNeedsAnExplicitRequestAndASettledMatchingAccount()
    {
        var threads = Array.Empty<ChatThreadSummary>();
        byte[] answer = ChatHandoff.For(null, true)!.Answer(Challenge, Scope);
        Assert.Equal(32, answer.Length);
        Assert.Equal(new AppDestination.Chat(null), ChatHandoff.Resolve(Challenge, answer, Scope, threads));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, null, threads));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, "another-account", threads));
        Assert.Null(ChatHandoff.Resolve(Guid.NewGuid(), answer, Scope, threads));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer[..31], Scope, threads));
        answer[0] ^= 1;
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, Scope, threads));
    }

    [Fact]
    public void AThreadWinsOverAnEarlierNewChatAndMustStillBeSavedInThisAccount()
    {
        ChatThreadSummary one = Saved(SampleChat.ThreadTeeId);
        ChatThreadSummary two = Saved(SampleChat.ThreadIncognitoId);
        byte[] answer = ChatHandoff.For(two.Id, true)!.Answer(Challenge, Scope);
        ChatThreadSummary[] both = { one, two };
        Assert.Equal(new AppDestination.Chat(two.Id), ChatHandoff.Resolve(Challenge, answer, Scope, both));
        Assert.Null(ChatHandoff.Resolve(Guid.NewGuid(), answer, Scope, both));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, "switched", both));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, Scope, new[] { one }));
        Assert.Null(ChatHandoff.Resolve(Challenge, answer, Scope, new[] { two with { Temporary = true } }));
    }

    // The exact app transport with Windows' real PID discovery. Only package
    // lookup is substituted: the test process is not either signed MSIX.
    [Theory]
    [InlineData(true, true)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    public async Task WindowsPipeRequiresBothSiblingIdentitiesAndLeavesNoPendingRequest(bool gateway, bool chat)
    {
        if (!OperatingSystem.IsWindows())
        {
            return;
        }

        string directory = Guid.NewGuid().ToString("N");
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        bool Trusted(int pid, string package) => pid == Environment.ProcessId && (package switch
        {
            AppRoles.GatewayPackageName => gateway,
            AppRoles.ChatPackageName => chat,
            _ => false,
        });

        var request = ChatHandoff.For(SampleChat.ThreadTeeId, false)!;
        Task<byte[]?> read;
        using (var offer = ChatHandoffPipe.Offer(directory))
        {
            Assert.NotNull(offer);
            Task answer = ChatHandoffPipe.AnswerAsync(offer, request, Scope, Trusted, deadline.Token);
            read = ChatHandoffPipe.ReadAsync(directory, Challenge, Trusted, deadline.Token);
            await answer;
        }

        byte[]? received = await read;
        if (gateway && chat)
        {
            Assert.Equal(request.Answer(Challenge, Scope), received);
        }
        else
        {
            Assert.Null(received);
        }

        Assert.Null(await ChatHandoffPipe.ReadAsync(directory, Challenge, Trusted, deadline.Token));
        Assert.False(deadline.IsCancellationRequested);
    }

    [Theory]
    [InlineData("same")]
    [InlineData("account")]
    [InlineData("draft")]
    public async Task SavedThreadRechecksItsOwnerAndComposerAfterTheRead(string change)
    {
        var clock = new ManualChatClock();
        var daemon = new ChatFakeDaemon(clock.Now);
        var pending = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        DaemonCall call = async (method, json) =>
        {
            if (method == ChatMethods.GetThread)
            {
                await pending.Task;
            }

            return await daemon.Call(method, json);
        };
        var store = new ChatStore(call, new MemoryChatPreferences(), clock, _ => null);
        store.Attach();
        var account = new AccountGeneration();
        account.Observe(Scope);
        long stamp = account.Current;
        Guid composer = store.ComposerId;
        Task open = store.OpenSavedThreadAsync(SampleChat.ThreadTeeId,
            () => account.IsCurrent(stamp) && ChatHandoff.CanApply(store, composer));
        Assert.False(open.IsCompleted);
        if (change == "account")
        {
            account.Observe("switched");
        }
        else if (change == "draft")
        {
            store.Draft = "unfinished";
        }

        pending.SetResult();
        await open;
        Assert.Equal(change == "same" ? SampleChat.ThreadTeeId : null, store.ActiveThreadId);
        Assert.Equal(change == "draft" ? "unfinished" : "", store.Draft);
        if (change != "same")
        {
            Assert.Empty(store.Messages);
        }
    }

    [Fact]
    public async Task LateHandoffCannotDiscardTheComposerOrATemporaryConversation()
    {
        var clock = new ManualChatClock();
        var daemon = new ChatFakeDaemon(clock.Now);
        var store = new ChatStore(daemon.Call, new MemoryChatPreferences(), clock,
            _ => new ChatAttachmentFile("note.txt", "text/plain", "x", 1));
        Guid original = store.ComposerId;
        Assert.True(ChatHandoff.CanApply(store, original));
        store.Draft = "unfinished";
        Assert.False(ChatHandoff.CanApply(store, original));
        store.Draft = "";
        Assert.True(await store.AddAttachmentAsync("note.txt"));
        Assert.False(ChatHandoff.CanApply(store, original));
        store.RemoveAttachment(0);
        await store.StartNewChatAsync();
        Assert.False(ChatHandoff.CanApply(store, original));
        await store.SetTemporaryAsync(true);
        Assert.False(ChatHandoff.CanApply(store, store.ComposerId));
        Assert.Empty(daemon.Calls);
    }
}
