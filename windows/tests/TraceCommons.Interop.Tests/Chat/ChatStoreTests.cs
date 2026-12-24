using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json.Nodes;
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
    /// real reader: 256 KiB a file, 8 files, 1 MiB a turn, UTF-8 only.
    /// Each refusal carries its own label.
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

            var rig = new Rig();
            ChatStore store = rig.Store;
            Assert.False(await store.AddAttachmentAsync(overCap));
            Assert.Equal("chat-attachment-too-large", store.ErrorLabel);
            Assert.False(await store.AddAttachmentAsync(binary));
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
    /// Creating a symlink needs a Windows privilege that ordinary users may lack.
    /// Keep this check independent so the regular file checks still run there.
    /// </summary>
    [Fact]
    public async Task AttachmentReaderRefusesSymbolicLinks()
    {
        string dir = Directory.CreateTempSubdirectory("tc-chat-link-").FullName;
        try
        {
            string target = Path.Combine(dir, "small.txt");
            File.WriteAllText(target, "ok");
            string link = Path.Combine(dir, "link.txt");
            File.CreateSymbolicLink(link, target);

            ChatStore store = new Rig().Store;
            Assert.False(await store.AddAttachmentAsync(link));
            Assert.Equal("chat-attachment-invalid", store.ErrorLabel);
            Assert.Empty(store.PendingAttachments);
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

    private static ChatEvent Approval(string streamId, string threadId, string callId) =>
        new ChatEvent.ToolApprovalRequested(new ChatToolApprovalRequest(
            streamId, threadId, callId, "write_file", "write", "write", "notes.md", false,
            new ChatToolApprovalPreview.FileNew("notes.md", "hi")));

    private static ChatEvent Running(string streamId, string threadId, string callId) =>
        new ChatEvent.ToolCallStarted(new ChatToolCallStarted(streamId, threadId, "m-tool", callId, "read_file", "files", "read", "a.txt"));

    /// <summary>
    /// A resolve the daemon never received leaves the card up with the error,
    /// since the daemon still waits on it; a second click while the first is
    /// out sends nothing; a reply, even resolved=false, takes the card down.
    /// </summary>
    [Fact]
    public async Task ResolveKeepsTheCardUntilTheDaemonAnswersAndSendsOnce()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        string thread = store.Threads.First().Id;
        await store.OpenThreadAsync(thread);
        await store.HandleEventAsync(Approval("s-live", thread, "call-1"));
        Assert.Single(store.ActivePendingApprovals);

        rig.Daemon.Refusals[ChatMethods.ResolveToolCall] = ("internal", "chat-tool-resolve-failed");
        await store.ResolveToolCallAsync("call-1", ChatToolDecision.Allow);
        Assert.Single(store.ActivePendingApprovals);
        Assert.Equal("chat-tool-resolve-failed", store.ErrorLabel);
        Assert.False(store.IsResolvingToolCall("call-1"));

        rig.Daemon.Refusals.Remove(ChatMethods.ResolveToolCall);
        rig.Daemon.HoldResolves = new TaskCompletionSource();
        Task first = store.ResolveToolCallAsync("call-1", ChatToolDecision.Deny("not that file"));
        Task second = store.ResolveToolCallAsync("call-1", ChatToolDecision.Allow);
        Assert.True(store.IsResolvingToolCall("call-1"));
        Assert.Single(store.ActivePendingApprovals);
        rig.Daemon.HoldResolves.SetResult();
        await Task.WhenAll(first, second);

        Assert.Equal(2, rig.Daemon.CallsTo(ChatMethods.ResolveToolCall));
        Assert.Empty(store.ActivePendingApprovals);
        Assert.False(store.IsResolvingToolCall("call-1"));
        Assert.Null(store.ErrorLabel);
    }

    /// <summary>
    /// ChatStoreTests.swift test_approvalLifecycleFollowsEvents: a started
    /// call shows as running, its approval card comes up, resolving takes the
    /// card down, and the finished event takes the running line down.
    /// </summary>
    [Fact]
    public async Task ApprovalLifecycleFollowsEvents()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        string thread = store.Threads.First().Id;
        await store.OpenThreadAsync(thread);

        await store.HandleEventAsync(Running("s-1", thread, "c-1"));
        Assert.Equal(new[] { "c-1" }, store.ActiveRunningToolCalls.Select(c => c.CallId));

        await store.HandleEventAsync(Approval("s-1", thread, "c-1"));
        Assert.Equal(new[] { "c-1" }, store.ActivePendingApprovals.Select(a => a.CallId));

        await store.ResolveToolCallAsync("c-1", ChatToolDecision.Allow);
        Assert.Empty(store.ActivePendingApprovals);

        await store.HandleEventAsync(new ChatEvent.ToolCallFinished(
            new ChatToolCallFinished("s-1", thread, "c-1", "read_file", "ran", "m-tool-1")));
        Assert.Empty(store.ActiveRunningToolCalls);
    }

    /// <summary>
    /// A stream's end (done, error) takes down its running tool lines and
    /// approval cards even when no finished event came; a resync takes down
    /// every one not on the stream still running.
    /// </summary>
    [Theory]
    [InlineData("done")]
    [InlineData("error")]
    [InlineData("resync")]
    public async Task StreamEndAndResyncClearStaleToolState(string ending)
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        string thread = store.Threads.First().Id;
        await store.OpenThreadAsync(thread);
        await store.HandleEventAsync(Running("s-old", thread, "call-run"));
        await store.HandleEventAsync(Approval("s-old", thread, "call-ask"));
        Assert.Single(store.ActiveRunningToolCalls);
        Assert.Single(store.ActivePendingApprovals);

        ChatEvent end = ending switch
        {
            "done" => new ChatEvent.Done(new ChatStreamDone("s-old", thread, "m-gone", ChatMessageStatus.Cancelled, "Qwen/Qwen3.8-27B", "near_ai", "unrecorded")),
            "error" => new ChatEvent.Error(new ChatStreamError("s-old", thread, "m-gone", "chat-upstream-failed")),
            _ => new ChatEvent.Resync(),
        };
        await store.HandleEventAsync(end);

        Assert.Empty(store.ActiveRunningToolCalls);
        Assert.Empty(store.ActivePendingApprovals);
    }

    /// <summary>A resync keeps the card of the stream still running: the daemon still waits on it.</summary>
    [Fact]
    public async Task ResyncKeepsTheRunningStreamsApproval()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SendStarterAsync("Write notes");
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(Approval(ack.StreamId, ack.ThreadId, "call-live"));
        await store.HandleEventAsync(new ChatEvent.Resync());
        Assert.True(store.IsStreaming);
        Assert.Single(store.ActivePendingApprovals);
    }

    /// <summary>
    /// Settings' chat tools card (ChatToolsSettingsSection.swift): folders
    /// come from get_settings with their paths, an added or removed folder
    /// takes the daemon's list back, a stored key reads as stored, and a
    /// refused write keeps the list and shows the daemon's label.
    /// </summary>
    [Fact]
    public async Task ChatToolsSettingsReadsAndWritesFoldersAndKeys()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        var daemon = new ChatFakeDaemon(DateTimeOffset.FromUnixTimeSeconds(1_800_000_000));
        var settings = new ChatToolsSettings(daemon.Call);
        await settings.ReloadAsync();
        Assert.Empty(settings.Folders);
        Assert.False(settings.BraveStored);

        await settings.AddFolderAsync("/Users/me/notes");
        ChatToolFolder added = Assert.Single(settings.Folders);
        Assert.Equal("/Users/me/notes", added.Path);
        Assert.Equal("notes", added.DisplayName);

        await settings.SetCredentialAsync("brave", "key-1");
        Assert.True(settings.BraveStored);
        Assert.False(settings.GithubStored);

        daemon.Refusals["set_settings"] = ("bad_params", "chat-folder-invalid");
        await settings.RemoveFolderAsync(added.Id);
        Assert.Single(settings.Folders);
        Assert.Equal("chat-folder-invalid", settings.ErrorLabel);
        Assert.False(settings.Busy);

        daemon.Refusals.Remove("set_settings");
        await settings.RemoveFolderAsync(added.Id);
        Assert.Empty(settings.Folders);
        Assert.Null(settings.ErrorLabel);
        await settings.ReloadAsync();
        Assert.Empty(settings.Folders);
    }

    // ---- What a chat keeps, and what a late reply may change ------------------

    private static async Task<(Rig Rig, string Reply)> OpenTee()
    {
        var rig = new Rig();
        rig.Store.Attach();
        await rig.Store.LoadAsync();
        await rig.Store.OpenThreadAsync(SampleChat.ThreadTeeId);
        return (rig, rig.Store.LatestAssistantMessage!.Id);
    }

    /// <summary>A Collect trace reply, kept or refused, is about the chat it was pressed in, not the one open when it lands.</summary>
    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public async Task ALateCollectTraceReplyLeavesTheOpenChatAlone(bool refused, bool newChat)
    {
        (Rig rig, _) = await OpenTee();
        ChatStore store = rig.Store;
        rig.Daemon.HoldUpdates = new TaskCompletionSource();
        Task set = store.SetCollectTraceAsync(true);
        if (newChat)
        {
            await store.StartNewChatAsync();
        }
        else
        {
            await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        }

        // Off by the person in the chat now open, or never on; the refused
        // reply would put back "off", so turn the new chat's on first.
        bool mine = refused && newChat;
        if (mine)
        {
            await store.SetCollectTraceAsync(true);
        }

        if (refused)
        {
            rig.Daemon.RefuseHeldUpdates = ("unavailable", "chat-storage-unavailable");
        }

        rig.Daemon.HoldUpdates.SetResult();
        await set;

        Assert.Equal(mine, store.CollectTrace);
        Assert.Null(store.ErrorLabel);
        await store.SendStarterAsync("Next");
        string sent = rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SendMessage).Params;
        if (newChat)
        {
            Assert.Contains("\"collect_trace\":" + (mine ? "true" : "false"), sent);
        }
        else
        {
            Assert.DoesNotContain("\"collect_trace\"", sent);
        }

        if (!refused)
        {
            Assert.True(store.Threads.Single(t => t.Id == SampleChat.ThreadTeeId).CollectTrace);
        }
    }

    /// <summary>Sending into a saved chat must not undo a more recent opt-out in the other app.</summary>
    [Fact]
    public async Task ASavedChatSendDoesNotWriteBackTheComposersCachedCollectionChoice()
    {
        (Rig rig, _) = await OpenTee();
        await rig.Store.SetCollectTraceAsync(true);
        var other = new ChatDaemonClient(rig.Daemon.Call);
        await other.UpdateThreadAsync(SampleChat.ThreadTeeId, null, null, null, false);
        Assert.True(rig.Store.CollectTrace); // The other window's change event has not arrived yet.

        await rig.Store.SendStarterAsync("Follow up");
        string sent = rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SendMessage).Params;
        Assert.Contains(SampleChat.ThreadTeeId, sent);
        Assert.DoesNotContain("\"collect_trace\"", sent);
        await rig.Store.LoadThreadsAsync();
        Assert.False(rig.Store.CollectTrace);
    }

    /// <summary>A tool switch's reply changes its own chat's tools and never opens that chat again.</summary>
    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ALateToolReplyNeverChangesWhichChatIsOpen(bool newChat)
    {
        (Rig rig, _) = await OpenTee();
        ChatStore store = rig.Store;
        rig.Daemon.HoldUpdates = new TaskCompletionSource();
        Task set = store.SetToolEnabledAsync("web", true);
        if (newChat)
        {
            await store.StartNewChatAsync();
        }
        else
        {
            await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        }

        rig.Daemon.HoldUpdates.SetResult();
        await set;

        Assert.Equal(newChat ? null : SampleChat.ThreadIncognitoId, store.ActiveThreadId);
        Assert.Empty(store.ActiveEnabledTools);
        Assert.Equal(new[] { "web" }, store.Threads.Single(t => t.Id == SampleChat.ThreadTeeId).ActiveEnabledTools);
        await store.SendStarterAsync("Goes where I am");
        string sent = rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SendMessage).Params;
        Assert.DoesNotContain(SampleChat.ThreadTeeId, sent);
    }

    [Fact]
    public async Task ANewChatStartsWithNoToolsFromTheOneLeft()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SetToolEnabledAsync("web", true);
        Assert.Equal(new[] { "web" }, store.ActiveEnabledTools);

        await store.OpenThreadAsync(SampleChat.ThreadTeeId);
        await store.StartNewChatAsync();
        Assert.Empty(store.ActiveEnabledTools);
        await store.SendStarterAsync("No tools");
        Assert.DoesNotContain("enabled_tools", rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SendMessage).Params);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task SwitchingTemporaryDraftsDoesNotCarryOverTools(bool temporary)
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.LoadAsync();
        await store.SetTemporaryAsync(!temporary);
        await store.SetToolEnabledAsync("web", true);
        await store.SetTemporaryAsync(temporary);

        Assert.Empty(store.ActiveEnabledTools);
        await store.SendStarterAsync("No tools");
        Assert.DoesNotContain("enabled_tools", rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SendMessage).Params);
    }

    [Fact]
    public async Task ToolAvailabilityFollowsTheCurrentChatAndModelEvenWhenThePreviousReplyIsLate()
    {
        var rig = new Rig();
        var delayed = new TaskCompletionSource();
        DaemonCall call = async (method, json) =>
        {
            if (method == ChatMethods.ListTools)
            {
                if (json.Contains(SampleChat.ThreadTeeId, StringComparison.Ordinal))
                {
                    await delayed.Task;
                }

                if (json.Contains("gpt-6-sol", StringComparison.Ordinal))
                {
                    return DaemonResponse.Parse("""{"result":{"groups":[],"model_supports_tools":false,"folders":[]}}""");
                }
            }

            return await rig.Daemon.Call(method, json);
        };
        var store = new ChatStore(call, rig.Prefs, rig.Clock, _ => null);
        await store.LoadAsync();
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);
        await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        Assert.False(store.ToolList!.ModelSupportsTools);
        delayed.SetResult();
        await store.WhenIdleAsync();
        Assert.False(store.ToolList!.ModelSupportsTools);

        await store.StartNewChatAsync();
        Assert.True(store.ToolList!.ModelSupportsTools);
        store.SelectModel("openai/gpt-6-sol");
        Assert.False(store.ToolList!.ModelSupportsTools);
    }

    /// <summary>A long chat comes in parts, a long message too, and shows whole; no character is split.</summary>
    [Fact]
    public async Task ALongChatIsLoadedWhole()
    {
        var rig = new Rig();
        string[] texts = { "a", "\u00fc\u4e2d\U0001f600\u00fc\u4e2d\U0001f600", "c", "\U0001f600\U0001f600\U0001f600", "e" };
        rig.Daemon.Seed(SampleChat.ThreadTeeId, texts);
        rig.Daemon.MessagesPerRead = 2;
        rig.Daemon.BytesPerContent = 7;
        ChatStore store = rig.Store;
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);

        Assert.Null(store.ErrorLabel);
        Assert.Equal(new long[] { 1, 2, 3, 4, 5, 6, 7 }, store.Messages.Select(m => m.Seq));
        Assert.Equal(texts, store.Messages.Skip(2).Select(m => m.Content));
        Assert.StartsWith("Check webhook_handler.rs", store.Messages[0].Content);
        Assert.EndsWith("```", store.Messages[1].Content);
        Assert.DoesNotContain(store.Messages, m => m.ContentTruncated);
        string[] reads = rig.Daemon.Calls.Where(c => c.Method == ChatMethods.GetThread).Select(c => c.Params).ToArray();
        Assert.Equal("{\"thread_id\":\"" + SampleChat.ThreadTeeId + "\"}", reads[0]);
        Assert.Contains("\"before_seq\":6", reads[1]);
        Assert.Contains("\"before_seq\":4", reads[2]);
        Assert.Contains("\"before_seq\":2", reads[3]);
    }

    /// <summary>A two-byte prefix, then three and four UTF-8 bytes. A bad page leaves the previous chat intact.</summary>
    [Theory]
    [InlineData("missingPrefixTotal", 0)]
    [InlineData("prefixAlreadyAtEnd", 0)]
    [InlineData("missingPageTotal", 1)]
    [InlineData("wrongFirstTotal", 1)]
    [InlineData("wrongOffset", 1)]
    [InlineData("stuckOffset", 1)]
    [InlineData("gap", 1)]
    [InlineData("emptyChunk", 1)]
    [InlineData("changedTotal", 2)]
    [InlineData("shortLastChunk", 2)]
    [InlineData("pastEnd", 2)]
    [InlineData("nextAtEnd", 2)]
    public async Task AMessageMustAccountForEveryByteBeforeOpeningItsChat(string how, int expectedPages)
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        JsonObject thread = JsonNode.Parse(SampleChat.ThreadDetail(SampleChat.ThreadTeeId, false, rig.Clock.Now)!)!.AsObject();
        JsonObject message = thread["messages"]![1]!.AsObject();
        message["content"] = "\u00fc";
        message["content_truncated"] = true;
        if (how != "missingPrefixTotal")
        {
            message["content_total_bytes"] = how == "prefixAlreadyAtEnd" ? 2 : 9;
        }

        int pages = 0;
        rig.Daemon.OverrideRead = request =>
        {
            if (request["message_id"] is null)
            {
                return thread.ToJsonString();
            }

            bool first = ++pages == 1;
            var page = new JsonObject
            {
                ["thread_id"] = SampleChat.ThreadTeeId,
                ["message_id"] = message["id"]!.DeepClone(),
                ["offset"] = first ? 2 : 5,
                ["chunk"] = first ? "\u4e2d" : "\U0001f600",
                ["next_offset"] = first ? 5 : null,
                ["total_bytes"] = 9,
            };
            switch (how, first)
            {
                case ("missingPageTotal", true): page.Remove("total_bytes"); break;
                case ("wrongFirstTotal", true): page["total_bytes"] = 10; break;
                case ("wrongOffset", true): page["offset"] = 3; break;
                case ("stuckOffset", true): page["next_offset"] = 2; break;
                case ("gap", true): page["next_offset"] = 6; break;
                case ("emptyChunk", true): page["chunk"] = ""; page["next_offset"] = 2; break;
                case ("changedTotal", false): page["chunk"] = "\u4e2d"; page["total_bytes"] = 8; break;
                case ("shortLastChunk", false): page["chunk"] = "\u4e2d"; break;
                case ("pastEnd", false): page["chunk"] = "\U0001f600x"; break;
                case ("nextAtEnd", false): page["next_offset"] = 9; break;
            }

            return page.ToJsonString();
        };
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);

        Assert.Equal(expectedPages, pages);
        Assert.Equal(SampleChat.ThreadIncognitoId, store.ActiveThreadId);
        Assert.Equal(ChatStore.GenericErrorLabel, store.ErrorLabel);
    }

    /// <summary>A part that cannot be had, or that brings nothing new, fails the open: never a chat with a hole in it.</summary>
    [Theory]
    [InlineData("refused")]
    [InlineData("samePage")]
    [InlineData("emptyPage")]
    [InlineData("emptyLastPage")]
    [InlineData("shortLastPage")]
    public async Task APartThatFailsFailsTheOpen(string how)
    {
        var rig = new Rig();
        rig.Daemon.Seed(SampleChat.ThreadTeeId, "one", "two");
        ChatStore store = rig.Store;
        await store.OpenThreadAsync(SampleChat.ThreadIncognitoId);
        string whole = SampleChat.ThreadDetail(SampleChat.ThreadTeeId, false, rig.Clock.Now)!;
        string omitted = whole[..^1] + ",\"messages_omitted\":3}";
        rig.Daemon.OverrideRead = p => how switch
        {
            "refused" when p["before_seq"] is not null => "{}",
            "emptyLastPage" when p["before_seq"] is not null => whole[..whole.IndexOf(",\"messages\"", StringComparison.Ordinal)] + ",\"messages\":[]}",
            "shortLastPage" when p["before_seq"] is not null => whole,
            "shortLastPage" => omitted.Replace("\"seq\":1,", "\"seq\":4,", StringComparison.Ordinal).Replace("\"seq\":2,", "\"seq\":5,", StringComparison.Ordinal),
            "emptyPage" when p["before_seq"] is not null => whole[..whole.IndexOf(",\"messages\"", StringComparison.Ordinal)] + ",\"messages\":[],\"messages_omitted\":3}",
            _ => omitted,
        };
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);

        Assert.Equal(SampleChat.ThreadIncognitoId, store.ActiveThreadId);
        Assert.Equal(2, store.Messages.Count);
        Assert.Equal(ChatStore.GenericErrorLabel, store.ErrorLabel);
        Assert.True(rig.Daemon.CallsTo(ChatMethods.GetThread) <= 4);
    }

    [Fact]
    public async Task LeavingALongChatStopsLoadingIt()
    {
        var rig = new Rig();
        rig.Daemon.Seed(SampleChat.ThreadTeeId, "one", "two", "three", "four");
        rig.Daemon.MessagesPerRead = 1;
        ChatStore store = rig.Store;
        rig.Daemon.HoldReads = new TaskCompletionSource();
        Task open = store.OpenThreadAsync(SampleChat.ThreadTeeId);
        await store.StartNewChatAsync();
        rig.Daemon.HoldReads.SetResult();
        await open;

        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.GetThread));
        Assert.Null(store.ActiveThread);
        Assert.Empty(store.Messages);
        Assert.Null(store.ErrorLabel);
    }

    /// <summary>Regenerating the first reply keeps it and what followed as version 1, and the way back shows them.</summary>
    [Fact]
    public async Task ARegeneratedReplyKeepsTheEarlierVersion()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        rig.Daemon.Seed(SampleChat.ThreadTeeId, "second question", "second reply");
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);
        string[] before = store.Messages.Select(m => m.Id).ToArray();
        Assert.Empty(store.Versions);

        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        Assert.False(store.CanSelectVersion);
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 1, "New"));
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "New"));
        await store.WhenIdleAsync();
        Assert.Equal(new ChatMessageVersion(ack.MessageId, 2, 2), Assert.Single(store.Versions));
        Assert.Equal("New", store.LatestAssistantMessage!.Content);
        Assert.True(store.CanSelectVersion);

        await store.SelectVersionAsync(ack.MessageId, 1);
        Assert.Contains("{\"index\":1,\"message_id\":\"" + ack.MessageId + "\",\"thread_id\":", rig.Daemon.Calls.Last(c => c.Method == ChatMethods.SelectVersion).Params);
        Assert.Equal(before, store.Messages.Select(m => m.Id));
        Assert.Equal(new ChatMessageVersion(first, 1, 2), Assert.Single(store.Versions));

        await store.SelectVersionAsync(first, 0);
        await store.SelectVersionAsync(first, 3);
        await store.SelectVersionAsync(first, 1);
        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.SelectVersion));

        await store.SelectVersionAsync(first, 2);
        Assert.Equal("New", store.LatestAssistantMessage!.Content);
        await store.StartNewChatAsync();
        Assert.Empty(store.Versions);
    }

    /// <summary>A regenerate that fails or is stopped shows the old reply again, with the error kept.</summary>
    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task ARegenerateThatDoesNotFinishBringsTheOldReplyBack(bool failed)
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        ChatMessage[] before = store.Messages.ToArray();
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        if (!failed)
        {
            await store.StopAsync();
        }

        await store.HandleEventAsync(rig.Daemon.Restore(ack.ThreadId, ack.MessageId, failed));
        await store.WhenIdleAsync();

        Assert.Equal(before.Select(m => (m.Id, m.Content, m.Status)), store.Messages.Select(m => (m.Id, m.Content, m.Status)));
        Assert.Equal(failed ? "chat-upstream-failed" : null, store.ErrorLabel);
        Assert.False(store.IsStreaming);
        Assert.Empty(store.Versions);
    }

    /// <summary>The end event of a stopped regenerate never came: the timeout reads the thread instead.</summary>
    [Fact]
    public async Task AStoppedRegenerateWhoseEndIsLostStillBringsTheOldReplyBack()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        await store.StopAsync();
        _ = rig.Daemon.Restore(ack.ThreadId, ack.MessageId, failed: false);
        rig.Clock.Elapse();
        await store.WhenIdleAsync();
        Assert.Equal(first, store.LatestAssistantMessage!.Id);
        Assert.False(store.IsStreaming);
    }

    /// <summary>The core went away mid-regenerate: the next one put the reply back, and the open chat shows it.</summary>
    [Fact]
    public async Task ANewCoreShowsTheReplyARegenerateWasReplacing()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        store.EventsEnded();
        _ = rig.Daemon.Restore(ack.ThreadId, ack.MessageId, failed: false);
        store.Attach();
        await store.LoadAsync();
        await store.WhenIdleAsync();
        Assert.Equal(first, store.LatestAssistantMessage!.Id);
    }

    [Fact]
    public async Task ARefusedVersionChangeKeepsWhatIsShown()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "New"));
        await store.WhenIdleAsync();
        rig.Daemon.Refusals[ChatMethods.SelectVersion] = ("busy", "chat-stream-already-active");
        await store.SelectVersionAsync(ack.MessageId, 1);
        Assert.Equal("chat-stream-already-active", store.ErrorLabel);
        Assert.Equal(ack.MessageId, store.LatestAssistantMessage!.Id);
        Assert.True(store.CanSelectVersion);
    }

    /// <summary>The core changed the version but it could not be read: no follow-up goes to messages that are not shown.</summary>
    [Fact]
    public async Task AVersionNotYetReadTakesNoFollowUp()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "New"));
        await store.WhenIdleAsync();
        int sent = rig.Daemon.CallsTo(ChatMethods.SendMessage);

        rig.Daemon.Refusals[ChatMethods.GetThread] = ("unavailable", "chat-storage-unavailable");
        await store.SelectVersionAsync(ack.MessageId, 1);
        Assert.Equal(ack.MessageId, store.LatestAssistantMessage!.Id);
        Assert.NotNull(store.ErrorLabel);
        Assert.True(store.WaitingForVersion);
        store.Draft = "About the new reply";
        Assert.False(store.CanSend);
        await store.SendAsync();
        await store.SendStarterAsync("Starter");
        await store.RegenerateAsync(ack.MessageId);
        Assert.Equal(sent, rig.Daemon.CallsTo(ChatMethods.SendMessage));
        Assert.Equal("About the new reply", store.Draft);

        // Trying again reads; it does not change the version a second time.
        rig.Daemon.Refusals.Remove(ChatMethods.GetThread);
        await store.SelectVersionAsync(ack.MessageId, 1);
        Assert.Equal(1, rig.Daemon.CallsTo(ChatMethods.SelectVersion));
        Assert.Equal(first, store.LatestAssistantMessage!.Id);
        Assert.Null(store.ErrorLabel);
        Assert.False(store.WaitingForVersion);
        Assert.True(store.CanSend);
    }

    /// <summary>Leaving a chat whose chosen version was not read does not stop sends elsewhere.</summary>
    [Fact]
    public async Task AVersionNotYetReadHoldsOnlyItsOwnChat()
    {
        (Rig rig, string first) = await OpenTee();
        ChatStore store = rig.Store;
        await store.RegenerateAsync(first);
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "New"));
        await store.WhenIdleAsync();
        rig.Daemon.Refusals[ChatMethods.GetThread] = ("unavailable", "chat-storage-unavailable");
        await store.SelectVersionAsync(ack.MessageId, 1);
        Assert.True(store.WaitingForVersion);
        await store.StartNewChatAsync();
        Assert.False(store.WaitingForVersion);
        store.Draft = "Elsewhere";
        Assert.True(store.CanSend);
    }

    [Fact]
    public async Task ACompletedTurnWithoutDeltasReadsTheReplyBeforeShowingItAsComplete()
    {
        (Rig rig, _) = await OpenTee();
        ChatStore store = rig.Store;
        await store.SendStarterAsync("Lost events");
        ChatSendAckIds ack = rig.Ack();
        rig.Daemon.HoldReads = new TaskCompletionSource();
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Full answer"));
        Assert.NotEqual(ChatMessageStatus.Complete, store.LatestAssistantMessage!.Status);
        rig.Daemon.HoldReads.SetResult();
        await store.WhenIdleAsync();

        Assert.Equal(ChatMessageStatus.Complete, store.LatestAssistantMessage!.Status);
        Assert.Equal("Full answer", store.LatestAssistantMessage.Content);
    }

    [Fact]
    public async Task ADelayedRereadCannotHideTheNextTurn()
    {
        (Rig rig, _) = await OpenTee();
        ChatStore store = rig.Store;
        string id = rig.Daemon.StartElsewhere(SampleChat.ThreadTeeId);
        var delayed = new TaskCompletionSource();
        rig.Daemon.HoldReads = delayed;
        await store.HandleEventAsync(rig.Daemon.Finish(SampleChat.ThreadTeeId, id, "Earlier reply"));
        rig.Daemon.HoldReads = null;

        await store.SendStarterAsync("Next question");
        ChatSendAckIds ack = rig.Ack();
        await store.HandleEventAsync(ChatFakeDaemon.Delta(ack, 1, "Next answer"));
        delayed.SetResult();
        await store.WhenIdleAsync();
        Assert.Contains(store.Messages, m => m.Role == "user" && m.Content == "Next question");
        await store.HandleEventAsync(rig.Daemon.Finish(ack.ThreadId, ack.MessageId, "Next answer"));
        await store.WhenIdleAsync();

        Assert.Equal(new[] { "Earlier reply", "Next question", "Next answer" }, store.Messages.TakeLast(3).Select(m => m.Content));
    }

    /// <summary>A window opened while a reply was being written shows its text once it ends, never a blank finished reply.</summary>
    [Fact]
    public async Task AReplyThisWindowDidNotFollowIsReadWhenItEnds()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        string id = rig.Daemon.StartElsewhere(SampleChat.ThreadTeeId);
        await store.OpenThreadAsync(SampleChat.ThreadTeeId);
        Assert.Equal(ChatMessageStatus.Streaming, store.LatestAssistantMessage!.Status);
        Assert.False(store.CanSelectVersion);

        rig.Daemon.HoldReads = new TaskCompletionSource();
        await store.HandleEventAsync(rig.Daemon.Finish(SampleChat.ThreadTeeId, id, "The whole reply"));
        Assert.Equal(ChatMessageStatus.Streaming, store.LatestAssistantMessage.Status);
        rig.Daemon.HoldReads.SetResult();
        await store.WhenIdleAsync();
        Assert.Equal((ChatMessageStatus.Complete, "The whole reply"), (store.LatestAssistantMessage!.Status, store.LatestAssistantMessage.Content));

        // One begun after the chat was read, so not even listed here.
        string later = rig.Daemon.StartElsewhere(SampleChat.ThreadTeeId);
        await store.HandleEventAsync(rig.Daemon.Finish(SampleChat.ThreadTeeId, later, "And another"));
        await store.WhenIdleAsync();
        Assert.Equal("And another", store.LatestAssistantMessage!.Content);
    }

    /// <summary>The reply ended between the read's answer and its arrival, when no chat was open to end it in.</summary>
    [Fact]
    public async Task AReplyThatEndsWhileTheChatOpensIsReadAgain()
    {
        var rig = new Rig();
        ChatStore store = rig.Store;
        string id = rig.Daemon.StartElsewhere(SampleChat.ThreadTeeId);
        rig.Daemon.HoldReads = new TaskCompletionSource();
        Task open = store.OpenThreadAsync(SampleChat.ThreadTeeId);
        await store.HandleEventAsync(rig.Daemon.Finish(SampleChat.ThreadTeeId, id, "Done meanwhile"));
        rig.Daemon.HoldReads.SetResult();
        await open;
        await store.WhenIdleAsync();
        Assert.Equal((ChatMessageStatus.Complete, "Done meanwhile"), (store.LatestAssistantMessage!.Status, store.LatestAssistantMessage.Content));
    }

    /// <summary>An older core sends none of the new fields; a wrong type refuses the reply.</summary>
    [Fact]
    public void TheNewThreadFieldsAreOptional()
    {
        static System.Text.Json.JsonElement Json(string text) => System.Text.Json.JsonDocument.Parse(text).RootElement.Clone();
        string whole = SampleChat.ThreadDetail(SampleChat.ThreadTeeId, false, DateTimeOffset.UnixEpoch)!;
        ChatThread old = ChatThread.Decode(Json(whole));
        Assert.Empty(old.Versions);
        Assert.Equal(0, old.MessagesOmitted);
        Assert.Throws<ChatDecodeException>(() => ChatThread.Decode(Json(whole[..^1] + ",\"versions\":[{\"message_id\":\"m\"}]}")));
        const string error = "{\"stream_id\":\"s\",\"thread_id\":\"t\",\"message_id\":\"m\",\"error_label\":\"e\"";
        Assert.False(ChatStreamError.Decode(Json(error + "}")).Restored);
        Assert.True(ChatStreamError.Decode(Json(error + ",\"restored\":true}")).Restored);
        Assert.Throws<ChatDecodeException>(() => ChatStreamError.Decode(Json(error + ",\"restored\":1}")));
    }

    /// <summary>The control is under the first reply the regenerated part draws; a tool-only reply draws none.</summary>
    [Fact]
    public void VersionControlsAreUnderTheFirstReplyDrawn()
    {
        ChatMessage Row(string id, string role, string content, bool calls = false) => new(
            id, 1, role, content, null, null, ChatMessageStatus.Complete, null, DateTimeOffset.UnixEpoch, Array.Empty<ChatAttachment>(),
            ToolCalls: calls ? new[] { new ChatToolCallView("c", "read_file", "{}") } : null);
        ChatMessage[] messages = { Row("u", "user", "q"), Row("a", "assistant", "", calls: true), Row("t", "tool", "x"), Row("b", "assistant", "reply"), Row("u2", "user", "q2"), Row("c", "assistant", "reply 2") };
        var tools = new ChatMessageVersion("a", 1, 2);
        var last = new ChatMessageVersion("c", 2, 3);
        var rows = ChatPresentation.VersionRows(messages, new[] { tools, last, new ChatMessageVersion("gone", 1, 2) });
        Assert.Equal(new[] { "b", "c" }, rows.Keys.OrderBy(k => k));
        Assert.Equal(tools, Assert.Single(rows["b"]));
        Assert.Equal(last, Assert.Single(rows["c"]));
    }
}
