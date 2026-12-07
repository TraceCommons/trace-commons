using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Chat;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Ports of macos/Tests/TraceCommonsAppTests/ChatStoreTests.swift, by name.
/// Where the Mac drives SampleDaemonClient's simulated stream, these hand
/// the store the same events from <see cref="ChatFakeDaemon"/>; where it
/// waits on wall time, they complete the store's one delay by hand.
/// </summary>
public sealed class ChatStoreTests
{
    private sealed class Rig
    {
        public readonly ManualChatClock Clock = new();
        public readonly MemoryChatPreferences Prefs = new();
        public readonly ChatFakeDaemon Daemon;
        public readonly ChatStore Store;
        public Func<string, ChatAttachmentFile?> Reader = ChatAttachmentReader.Read;

        public Rig()
        {
            // Continuations run inline as each reply is released (ArmingOfferFlowTests idiom).
            SynchronizationContext.SetSynchronizationContext(null);
            Daemon = new ChatFakeDaemon(Clock.Now);
            Store = new ChatStore(Daemon.Call, Prefs, Clock, path => Reader(path));
        }

        public ChatSendAckIds Ack()
        {
            ChatMessage assistant = Store.LatestAssistantMessage!;
            return new ChatSendAckIds(Store.ActiveThreadId!, assistant.Id, Daemon.StreamOf(assistant.Id));
        }
    }

    private static ChatModelCatalog Catalog() =>
        new(new[]
            {
                new ChatModel("openai/gpt-6-sol", "GPT-6 Sol", "incognito"),
                new ChatModel("Qwen/Qwen3.8-27B", "Qwen 3.8 27B", "near_ai"),
                new ChatModel("moonshotai/kimi-k3", "Kimi K3", "external"),
            },
            null, new[] { "near_ai", "external", "incognito" }, Array.Empty<string>(), new System.Collections.Generic.Dictionary<string, ulong>());

    /// <summary>ChatStoreTests.swift:21-40.</summary>
    [Fact]
    public void ReconcileModelSelectionNeverDowngradesToIncognitoWhileTeeExists()
    {
        Assert.Equal("Qwen/Qwen3.8-27B", ChatStore.ReconcileModelSelection("removed/model", Catalog()));
        Assert.Equal("moonshotai/kimi-k3", ChatStore.ReconcileModelSelection("moonshotai/kimi-k3", Catalog()));
        var externalOnly = Catalog() with { Models = new[] { new ChatModel("openai/gpt-6-sol", null, "incognito"), new ChatModel("moonshotai/kimi-k3", null, "external") } };
        Assert.Equal("moonshotai/kimi-k3", ChatStore.ReconcileModelSelection(null, externalOnly));
    }

    /// <summary>ChatStoreTests.swift:42-57.</summary>
    [Fact]
    public async Task CollectTraceDefaultsFalseAndTemporaryDisablesCollectTrace()
    {
        ChatStore store = new Rig().Store;
        Assert.False(store.CollectTrace);
        Assert.False(store.Temporary);

        await store.SetCollectTraceAsync(true);
        Assert.True(store.CollectTrace);

        await store.SetTemporaryAsync(true);
        Assert.True(store.Temporary);
        Assert.False(store.CollectTrace);

        await store.SetCollectTraceAsync(true);
        Assert.False(store.CollectTrace);
        Assert.Equal("chat-temporary-cannot-collect", store.ErrorLabel);
    }

    /// <summary>ChatStoreTests.swift:59-70.</summary>
    [Fact]
    public void AttachAwaitingStaysLoadingWhileNilWithoutAwaitingIsCoreDown()
    {
        ChatStore store = new Rig().Store;
        store.Attach(awaiting: true);
        Assert.Equal(ChatStorePhase.Loading, store.Phase);
        Assert.True(store.Awaiting);
        Assert.False(store.IsCoreDown);

        store.Attach(coreDown: true);
        Assert.Equal(ChatStorePhase.Failed, store.Phase);
        Assert.False(store.Awaiting);
        Assert.True(store.IsCoreDown);
        Assert.Equal(ChatPhase.Unknown, store.ThreadsPhase);
    }

    /// <summary>ChatStoreTests.swift:105-139.</summary>
    [Fact]
    public async Task ComposerDraftsAndAttachmentsStayWithTheirConversation()
    {
        var rig = new Rig();
        rig.Reader = path => new ChatAttachmentFile(Path.GetFileName(path), "text/plain", "draft attachment", 16);
        ChatStore store = rig.Store;
        await store.LoadAsync();
        string thread = store.Threads.First().Id;

        store.Draft = "New chat draft";
        Guid newComposer = store.ComposerId;
        await store.OpenThreadAsync(thread);
        Assert.NotEqual(newComposer, store.ComposerId);
        Assert.Empty(store.Draft);
        store.Draft = "Saved conversation draft";
        Assert.True(await store.AddAttachmentAsync("/tmp/note.txt"));
        Assert.Single(store.PendingAttachments);

        await store.StartNewChatAsync();
        Assert.Equal("New chat draft", store.Draft);
        Assert.Empty(store.PendingAttachments);
        Guid regularComposer = store.ComposerId;
        await store.SetTemporaryAsync(true);
        Assert.NotEqual(regularComposer, store.ComposerId);
        Assert.Empty(store.Draft);
        store.Draft = "Temporary draft";
        await store.AddAttachmentAsync("/tmp/note.txt");

        await store.OpenThreadAsync(thread);
        Assert.Equal("Saved conversation draft", store.Draft);
        Assert.Equal(new[] { "note.txt" }, store.PendingAttachments.Select(a => a.DisplayName));
        await store.StartNewChatAsync(temporary: true);
        Assert.Empty(store.Draft);
        Assert.Empty(store.PendingAttachments);
    }

    /// <summary>
    /// ChatStoreTests.swift:141-188: a turn streams, completes verified, and
    /// its receipt shows the quote; drafts and searches are never persisted.
    /// A replayed delta is not appended twice.
    /// </summary>
    [Fact]
    public async Task SampleStreamingLifecycleAndReceiptSettlement()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        store.Attach();
        await store.LoadAsync();
        Assert.Equal(ChatStorePhase.Loaded, store.Phase);
        Assert.NotNull(store.Catalog);
        Assert.NotEmpty(store.Threads);

        await store.StartNewChatAsync();
        store.Draft = "Hello private TEE";
        await store.SendAsync();
        Assert.Equal(string.Empty, store.Draft);
        Assert.NotNull(store.ActiveThread);
        Assert.True(store.IsStreaming);

        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 1, "Verified "));
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 1, "Verified "));
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 2, "TEE reply"));
        Assert.Equal("Verified TEE reply", store.LatestAssistantMessage!.Content);
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Verified TEE reply"));

        ChatMessage assistant = store.LatestAssistantMessage!;
        Assert.Equal(ChatMessageStatus.Complete, assistant.Status);
        Assert.Contains("Verified TEE", assistant.Content);
        Assert.Equal(ProofLabel.Verified, assistant.ReceiptSummary!.ProofLabel);
        Assert.False(store.IsStreaming);

        await store.InspectReceiptAsync(assistant.Id);
        ChatReceipt receipt = store.Receipt!;
        Assert.True(receipt.IsVerifiedTee);
        Assert.NotNull(receipt.VerifiedQuoteSha256);
        Assert.NotNull(receipt.VerifiedMrtd);

        store.SearchQuery = "secret search";
        store.Draft = "unsent prompt";
        Assert.Equal(new[] { nameof(IChatPreferences.SelectedModelId) }, rig.Prefs.Writes.Distinct());
        Assert.Equal("Qwen/Qwen3.8-27B", rig.Prefs.SelectedModelId);
    }

    /// <summary>ChatStoreTests.swift:190-218: Stop cancels the turn, the partial reply stays, and the next send streams.</summary>
    [Fact]
    public async Task StopStreamingCancelsActiveTurn()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SendStarterAsync("Cancel me");
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 1, "Partial"));
        Assert.True(store.IsStreaming);

        await store.StopAsync();
        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.CancelStream));
        Assert.True(store.IsStopping);
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Partial", status: "cancelled"));
        Assert.False(store.IsStreaming);
        Assert.False(store.IsStopping);
        Assert.Equal(ChatMessageStatus.Cancelled, store.LatestAssistantMessage!.Status);
        Assert.NotEmpty(store.LatestAssistantMessage.Content);

        await store.SendStarterAsync("Follow up");
        ChatSendAckIds second = rig.Ack();
        await store.HandleEventAsync(rig.Daemon.Finish(second.ThreadId, second.MessageId, "Done"));
        Assert.Equal(ChatMessageStatus.Complete, store.LatestAssistantMessage!.Status);
        Assert.Contains(store.Messages, m => m.Content == "Follow up");
    }

    /// <summary>ChatStoreTests.swift:220-245: closing the window ends a temporary chat; it is in no list afterwards.</summary>
    [Fact]
    public async Task TemporaryTurnStaysOutOfReopenedChatHistory()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SetTemporaryAsync(true);
        await store.SendStarterAsync("Temporary turn");
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Reply"));
        string temporaryId = store.ActiveThreadId!;
        store.Draft = "Temporary unsent text";

        await store.DiscardTemporaryChatOnCloseAsync();
        await store.WhenIdleAsync();
        Assert.False(store.Temporary);
        Assert.Empty(store.Draft);

        await store.LoadAsync();
        Assert.Null(store.ActiveThread);
        Assert.Empty(store.Messages);
        Assert.DoesNotContain(store.Threads, t => t.Id == temporaryId);
        Assert.False(rig.Daemon.HasThread(temporaryId));
    }

    /// <summary>ChatStoreTests.swift:247-265: a stop after the daemon finished, with its done event lost, settles from the daemon.</summary>
    [Fact]
    public async Task StopRecoversWhenCompletionEventWasMissed()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SendStarterAsync("Complete while disconnected from events");
        ChatSendAckIds ack = rig.Ack();
        _ = rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Finished meanwhile");
        Assert.True(store.IsStreaming);

        await store.StopAsync();
        Assert.False(store.IsStreaming);
        Assert.False(store.IsStopping);
        Assert.Equal(ChatMessageStatus.Complete, store.LatestAssistantMessage!.Status);
    }

    /// <summary>ChatStoreTests.swift:267-294: leaving a temporary chat cancels its stream, then deletes it.</summary>
    [Fact]
    public async Task LeavingATemporaryChatDeletesItFromTheDaemon()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SetTemporaryAsync(true);
        await store.SendStarterAsync("Temporary prompt");
        string temporaryId = store.ActiveThreadId!;
        Assert.True(rig.Daemon.HasThread(temporaryId));

        await store.StartNewChatAsync();
        await store.WhenIdleAsync();

        Assert.False(rig.Daemon.HasThread(temporaryId));
        Assert.Equal(
            new[] { ChatMethods.CancelStream, ChatMethods.DeleteThread },
            rig.Daemon.Calls.Select(c => c.Method).SkipWhile(m => m != ChatMethods.CancelStream));
    }

    /// <summary>ChatStoreTests.swift:296-311.</summary>
    [Fact]
    public async Task OpeningAnIncognitoThreadLeavesTheNewChatDefault()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        Assert.Equal("Qwen/Qwen3.8-27B", store.ActiveModelId);

        await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        Assert.Equal("openai/gpt-6-sol", store.ActiveModelId);

        await store.StartNewChatAsync();
        Assert.Equal("Qwen/Qwen3.8-27B", store.ActiveModelId);
        Assert.Equal("Qwen/Qwen3.8-27B", rig.Prefs.SelectedModelId);
    }

    /// <summary>ChatStoreTests.swift:313-342.</summary>
    [Fact]
    public async Task ResyncRefetchesTheTurnAndStaleDeltasAreDropped()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SendStarterAsync("Finish while events are dropped");
        ChatSendAckIds ack = rig.Ack();
        _ = rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "The whole reply");
        Assert.True(store.IsStreaming);

        await store.HandleEventAsync(new ChatEvent.Resync());
        Assert.False(store.IsStreaming);
        Assert.Equal(ack.MessageId, store.LatestAssistantMessage!.Id);
        Assert.Equal("The whole reply", store.LatestAssistantMessage.Content);
        Assert.Equal(ChatMessageStatus.Complete, store.LatestAssistantMessage.Status);

        await store.HandleEventAsync(new ChatEvent.Delta(new ChatStreamDelta("abandoned-stream", ack.ThreadId, ack.MessageId, 99, " again")));
        Assert.Equal("The whole reply", store.LatestAssistantMessage!.Content);
    }

    /// <summary>ChatStoreTests.swift:344-363: a cancel accepted whose done never comes settles after the timeout.</summary>
    [Fact]
    public async Task StopSettlesWhenTheDoneEventNeverArrives()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SendStarterAsync("Never reports done");
        Assert.True(store.IsStreaming);

        await store.StopAsync();
        Assert.True(store.IsStopping);
        Assert.Equal(new[] { ChatStore.DefaultStopTimeout }, rig.Clock.Requested);

        rig.Clock.Elapse();
        await store.WhenIdleAsync();
        Assert.False(store.IsStopping);
        Assert.False(store.IsStreaming);
        Assert.NotEqual(ChatMessageStatus.Streaming, store.LatestAssistantMessage!.Status);
    }

    /// <summary>ChatStoreTests.swift:367-380, over this shell's failure kinds.</summary>
    [Fact]
    public void EveryFailedActionShowsAnErrorLabel()
    {
        Assert.Equal(
            "chat-stream-already-active",
            ChatStore.ExtractChatErrorLabel(new ChatCallException(ChatFailureKind.Daemon, "chat_send_message", "busy", "chat-stream-already-active")));
        Exception[] unlabelled =
        {
            new ChatCallException(ChatFailureKind.Unreachable, "chat_send_message"),
            new ChatCallException(ChatFailureKind.Daemon, "chat_send_message", "internal", ""),
            new ChatCallException(ChatFailureKind.Undecodable, "chat_send_message"),
            new OperationCanceledException(),
        };
        Assert.All(unlabelled, e => Assert.Equal(ChatStore.GenericErrorLabel, ChatStore.ExtractChatErrorLabel(e)));
    }

    /// <summary>ChatStoreTests.swift:426-472.</summary>
    [Fact]
    public async Task PendingSendAcknowledgementBlocksConcurrentSend()
    {
        var rig = new Rig();
        rig.Daemon.HoldSends = new TaskCompletionSource();
        ChatStore store = rig.Store;
        store.Attach();

        Task first = store.SendStarterAsync("First prompt");
        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.SendMessage));
        Assert.True(store.IsStreaming, "a pending send ack counts as streaming");
        Assert.True(store.SendPending);
        await store.StartNewChatAsync();
        Assert.True(store.IsStreaming);

        await store.SendStarterAsync("Second concurrent prompt");
        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.SendMessage));
        Assert.Equal("chat-stream-already-active", store.ErrorLabel);

        rig.Daemon.HoldSends.SetResult();
        await first;
        Assert.Equal("t-1", store.ActiveThreadId);
    }

    /// <summary>ChatStoreTests.swift:474-492.</summary>
    [Fact]
    public async Task LoadThreadsFollowsPaginationCursor()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        const string row = "{\"id\":\"ID\",\"title\":\"T\",\"model_id\":\"m\",\"tier\":\"near_ai\",\"pinned\":false,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"2026-12-05T00:00:00Z\",\"updated_at\":\"2026-12-05T00:00:00Z\",\"last_proof\":\"verified\"}";
        var seen = new System.Collections.Generic.List<string>();
        DaemonCall call = (method, json) =>
        {
            seen.Add(json);
            string body = method != ChatMethods.ListThreads
                ? "{\"error\":{\"code\":\"unknown_method\",\"message\":\"unknown\"}}"
                : json.Contains("cursor-2", StringComparison.Ordinal)
                    ? "{\"result\":{\"threads\":[" + row.Replace("ID", "t-page-2") + "],\"next_cursor\":null}}"
                    : "{\"result\":{\"threads\":[" + row.Replace("ID", "t-page-1") + "],\"next_cursor\":\"cursor-2\"}}";
            return Task.FromResult(DaemonResponse.Parse(body));
        };
        var store = new ChatStore(call, new MemoryChatPreferences(), new ManualChatClock(), _ => null);
        store.Attach();
        await store.LoadThreadsAsync();
        Assert.Equal(new[] { "t-page-1", "t-page-2" }, store.Threads.Select(t => t.Id));
        Assert.Equal(new[] { "{}", "{\"cursor\":\"cursor-2\"}" }, seen);
    }

    /// <summary>ChatStoreTests.swift:494-512.</summary>
    [Fact]
    public async Task ClearSignInRequiredErrorOnlyClearsAuthError()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        store.Attach();
        rig.Daemon.Refusals[ChatMethods.SendMessage] = ("auth_required", "chat-near-ai-sign-in-required");
        await store.SendStarterAsync("Hello");
        Assert.True(store.IsSignInRequiredError);
        store.ClearSignInRequiredError();
        Assert.False(store.IsSignInRequiredError);
        Assert.Null(store.ErrorLabel);

        rig.Daemon.Refusals[ChatMethods.SendMessage] = ("busy", "chat-near-ai-balance-too-low");
        await store.SendStarterAsync("Hello");
        store.ClearSignInRequiredError();
        Assert.Equal("chat-near-ai-balance-too-low", store.ErrorLabel);
    }

    /// <summary>
    /// The attachment limits (ChatStore.swift:68-70, :905-948) through the
    /// real reader: 256 KiB a file, 8 files, 1 MiB a turn, UTF-8 only, no
    /// links; each refusal with its label. Untrusted input, so kept.
    /// </summary>
    [Fact]
    public async Task AttachmentsAreBoundedUtf8RegularFiles()
    {
        string dir = Directory.CreateTempSubdirectory("tc-chat-attach-").FullName;
        try
        {
            string Write(string name, byte[] bytes)
            {
                string path = Path.Combine(dir, name);
                File.WriteAllBytes(path, bytes);
                return path;
            }

            byte[] Text(long length) => Enumerable.Repeat((byte)'a', (int)length).ToArray();
            string atCap = Write("cap.md", Text(ChatStore.MaxAttachmentBytes));
            string overCap = Write("over.txt", Text(ChatStore.MaxAttachmentBytes + 1));
            string binary = Write("bin.json", new byte[] { 0xC3, 0x28 });
            string small = Write("small.txt", Encoding.UTF8.GetBytes("ok"));
            string link = Path.Combine(dir, "link.txt");
            File.CreateSymbolicLink(link, small);

            var rig = new Rig();
            ChatStore store = rig.Store;
            Assert.False(await store.AddAttachmentAsync(overCap));
            Assert.Equal("chat-attachment-too-large", store.ErrorLabel);
            Assert.False(await store.AddAttachmentAsync(binary));
            Assert.Equal("chat-attachment-invalid", store.ErrorLabel);
            Assert.False(await store.AddAttachmentAsync(link));
            Assert.Equal("chat-attachment-invalid", store.ErrorLabel);
            Assert.False(await store.AddAttachmentAsync(Path.Combine(dir, "missing.txt")));
            Assert.Equal("chat-attachment-invalid", store.ErrorLabel);

            Assert.True(await store.AddAttachmentAsync(atCap));
            Assert.Null(store.ErrorLabel);
            Assert.Equal("text/markdown", store.PendingAttachments[0].MediaType);
            for (int i = 0; i < 3; i++)
            {
                Assert.True(await store.AddAttachmentAsync(atCap));
            }

            // Four files at the cap fill the 1 MiB turn.
            Assert.False(await store.AddAttachmentAsync(small));
            Assert.Equal("chat-attachment-too-large", store.ErrorLabel);

            for (int i = 0; i < 4; i++)
            {
                store.RemoveAttachment(0);
            }

            for (int i = 0; i < ChatStore.MaxAttachmentsPerTurn; i++)
            {
                Assert.True(await store.AddAttachmentAsync(small));
            }

            Assert.False(await store.AddAttachmentAsync(small));
            Assert.Equal("chat-attachment-too-large", store.ErrorLabel);
            Assert.Equal("text/plain", store.PendingAttachments[0].MediaType);
            Assert.Equal("ok", store.PendingAttachments[0].ContentText);
        }
        finally
        {
            Directory.Delete(dir, recursive: true);
        }
    }

    /// <summary>
    /// The send params (LiveDaemonClient.swift:435-512): unset keys left
    /// out, cache_only only when true, attachments only when some, keys
    /// sorted; the daemon denies unknown keys.
    /// </summary>
    [Fact]
    public void EachRequestSendsOnlyTheKeysItSets()
    {
        Assert.Equal("{}", ChatRequests.ListModels(false));
        Assert.Equal("{\"cache_only\":true}", ChatRequests.ListModels(true));
        Assert.Equal("{}", ChatRequests.ListThreads(null, null, null));
        Assert.Equal("{\"cursor\":\"c\",\"limit\":5,\"query\":\"q\"}", ChatRequests.ListThreads("q", 5, "c"));
        Assert.Equal("{\"thread_id\":\"t\"}", ChatRequests.GetThread("t"));
        Assert.Equal("{\"collect_trace\":false,\"temporary\":true}", ChatRequests.CreateThread(null, true, false));
        Assert.Equal("{\"collect_trace\":true,\"model_id\":\"m\",\"temporary\":false}", ChatRequests.CreateThread("m", false, true));
        Assert.Equal("{\"thread_id\":\"t\"}", ChatRequests.UpdateThread("t", null, null, null, null));
        Assert.Equal(
            "{\"collect_trace\":false,\"model_id\":\"m\",\"pinned\":true,\"thread_id\":\"t\",\"title\":\"Ü\"}",
            ChatRequests.UpdateThread("t", "Ü", "m", true, false));
        Assert.Equal("{\"content\":\"hi\"}", ChatRequests.SendMessage(null, null, null, null, "hi", Array.Empty<ChatAttachmentInput>(), null));
        Assert.Equal(
            "{\"attachments\":[{\"content_text\":\"x\",\"display_name\":\"a.md\",\"media_type\":\"text/markdown\"}],\"collect_trace\":false,\"content\":\"\",\"model_id\":\"m\",\"regenerate_message_id\":\"r\",\"temporary\":true,\"thread_id\":\"t\"}",
            ChatRequests.SendMessage("t", "m", true, false, "", new[] { new ChatAttachmentInput("a.md", "text/markdown", "x") }, "r"));
        Assert.Equal("{\"stream_id\":\"s\"}", ChatRequests.CancelStream("s"));
        Assert.Equal("{\"thread_id\":\"t\"}", ChatRequests.DeleteThread("t"));
        Assert.Equal("{\"message_id\":\"m\"}", ChatRequests.GetReceipt("m"));
    }
}
