using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>Chat's pure show, hide and tone decisions, the scroll follow, and the rail's list.</summary>
public sealed class ChatPresentationTests
{
    /// <summary>ChatStoreTests.swift:72-83, plus the pill word that never upgrades (ChatWords.swift:222-232).</summary>
    [Fact]
    public void ChatTierToneSeparatesTiersAndNeverUpgradesUnverifiedProof()
    {
        Assert.Equal(ChatTone.On, ChatPresentation.Tone("near_ai"));
        Assert.Equal(ChatTone.Accent, ChatPresentation.Tone("external"));
        Assert.Equal(ChatTone.Ask, ChatPresentation.Tone("incognito"));

        Assert.Equal(ChatTone.On, ChatPresentation.Tone("near_ai", ProofLabel.Verified));
        Assert.Equal(ChatTone.Accent, ChatPresentation.Tone("external", ProofLabel.Verified));
        Assert.Equal(ChatTone.Neutral, ChatPresentation.Tone("near_ai", ProofLabel.Pending));
        Assert.Equal(ChatTone.Ask, ChatPresentation.Tone("near_ai", ProofLabel.GatewayOnly));
        Assert.Equal(ChatTone.Failed, ChatPresentation.Tone("near_ai", ProofLabel.Failed));
        Assert.Equal(ChatTone.Ask, ChatPresentation.Tone("incognito", ProofLabel.Verified));

        static string Word(string key) => "<" + key + ">";
        Assert.Equal("<proof_verified>", ChatPresentation.PillLabel("near_ai", ProofLabel.Verified, Word));
        Assert.Equal("<proof_gateway_only>", ChatPresentation.PillLabel("incognito", ProofLabel.Verified, Word));
        Assert.Equal("<proof_pending>", ChatPresentation.PillLabel("external", ProofLabel.Pending, Word));
        Assert.Equal(("<proof_unrecorded>", ChatTone.Ask), ChatPresentation.ProofPill(null, "near_ai", Word));
    }

    /// <summary>
    /// The Monitor badge (ChatSidebarView.swift:201-211, ChatTopBarView.swift:88-94),
    /// the recovery bar (ChatComposerView.swift:28-30, :114-157) and the
    /// starter cards (ChatEmptyStateView.swift:96).
    /// </summary>
    [Fact]
    public void BadgeRecoveryAndStartersFollowTheMac()
    {
        Assert.Equal(new ChatBadge(true, null, false), ChatPresentation.MonitorBadge(3, coreLoading: true, paused: true));
        Assert.Equal(new ChatBadge(false, null, true), ChatPresentation.MonitorBadge(3, false, paused: true));
        Assert.Equal(new ChatBadge(false, 3, false), ChatPresentation.MonitorBadge(3, false, false));
        Assert.Equal(new ChatBadge(true, null, false), ChatPresentation.MonitorBadge(null, false, false));
        Assert.True(ChatPresentation.MonitorBadge(0, false, false).IsNone);

        Assert.Equal(ChatRecovery.SignIn, ChatPresentation.Recovery("chat-near-ai-sign-in-required"));
        Assert.Equal(ChatRecovery.SignIn, ChatPresentation.Recovery(null, offersNearAiSignIn: true));
        Assert.Equal(ChatRecovery.Funding, ChatPresentation.Recovery("chat-near-ai-balance-too-low"));
        Assert.Equal(ChatRecovery.Plain, ChatPresentation.Recovery("chat-upstream-failed"));
        Assert.Equal(ChatRecovery.None, ChatPresentation.Recovery(null));

        var prompt = new ChatStarter("s", "T", "S", "do it");
        Assert.False(ChatPresentation.StarterEnabled(prompt, coreUnavailable: true));
        Assert.True(ChatPresentation.StarterEnabled(prompt, coreUnavailable: false));
    }

    [Theory]
    [InlineData(null, true)]
    [InlineData(ChatStore.SignInRequiredLabel, false)]
    [InlineData(ChatStore.BalanceTooLowLabel, true)]
    [InlineData("chat-upstream-failed", true)]
    public void SignInTakesPriorityOverAnyStaleError(string? error, bool offered)
    {
        Assert.Equal(
            new ChatRecoveryNotice(ChatStore.SignInRequiredLabel, ChatRecovery.SignIn),
            ChatPresentation.RecoveryNotice(error, offered, canAddFunds: true));
        Assert.True(ChatPresentation.InputDisabled(false, error, offered));
    }

    [Theory]
    [InlineData(true, ChatRecovery.Funding)]
    [InlineData(false, ChatRecovery.None)]
    public void LowBalanceNoticeSurvivesAMissingFundingAction(bool canAddFunds, ChatRecovery action)
    {
        Assert.Equal(
            new ChatRecoveryNotice(ChatStore.BalanceTooLowLabel, action),
            ChatPresentation.RecoveryNotice(ChatStore.BalanceTooLowLabel, false, canAddFunds));
        Assert.False(ChatPresentation.InputDisabled(false, ChatStore.BalanceTooLowLabel, false));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("chat-upstream-failed")]
    public void ClearedAndOrdinaryErrorsShowNoAccountNotice(string? error)
    {
        Assert.Null(ChatPresentation.RecoveryNotice(error, offersNearAiSignIn: false, canAddFunds: true));
    }

    [Theory]
    [InlineData("org-a", true)]
    [InlineData("org-b", false)]
    public async Task ChatFundingOpensOnlyTheDestinationTheUserClicked(string organizationOnClick, bool opens)
    {
        var calls = new List<string>();
        var opened = new List<Uri>();
        var funding = new ChatFunding(new NearAiFunding(
            new PrivateInferenceCopy { BalanceAddFunds = "test-label" },
            parameters =>
            {
                calls.Add(parameters);
                return Task.FromResult(FundingReply(calls.Count == 1 ? "org-a" : organizationOnClick));
            },
            () => true, uri => { opened.Add(uri); return Task.FromResult(true); }, () => 1));
        ChatHostSnapshot host = ChatHostSnapshot.Unknown with { CoreAvailable = true };
        const string error = ChatStore.BalanceTooLowLabel;
        await funding.UpdateAsync(error, host, accountBusy: true);
        await funding.UpdateAsync(error, host with { OffersNearAiSignIn = true }, accountBusy: false);
        await funding.UpdateAsync(error, host with { SigningIn = true }, accountBusy: false);
        await funding.UpdateAsync(error, ChatHostSnapshot.Unknown, accountBusy: false);
        await funding.AddFundsAsync();
        Assert.Empty(calls);
        Assert.Empty(funding.Label);

        await funding.UpdateAsync(error, host, accountBusy: false);
        await funding.UpdateAsync(error, host, accountBusy: false);
        Assert.Equal("{}", Assert.Single(calls));
        Assert.Equal("test-label", funding.Label);
        Assert.Empty(opened);

        await funding.AddFundsAsync();
        Assert.Equal(2, calls.Count);
        using JsonDocument request = JsonDocument.Parse(calls[1]);
        Assert.Equal("org-a", request.RootElement.GetProperty("expected_organization_id").GetString());
        Assert.Equal(new string('a', 64), request.RootElement.GetProperty("expected_connection_revision").GetString());
        if (opens)
        {
            Assert.Equal("https://cloud.near.ai/dashboard/organizations/org-a/credits", Assert.Single(opened).AbsoluteUri);
        }
        else
        {
            Assert.Empty(opened);
            Assert.Empty(funding.Label);
        }
    }

    [Theory]
    [InlineData("credential")]
    [InlineData("cleared")]
    [InlineData("closed")]
    public async Task ChatFundingRejectsStaleBrowserOpens(string change)
    {
        var held = new TaskCompletionSource<DaemonResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
        bool opened = false;
        var funding = new ChatFunding(new NearAiFunding(
            new PrivateInferenceCopy { BalanceAddFunds = "test-label" },
            parameters => parameters == "{}" ? Task.FromResult(FundingReply("org-a")) : held.Task,
            () => true, _ => { opened = true; return Task.FromResult(true); }, () => 1));
        ChatHostSnapshot host = ChatHostSnapshot.Unknown with { CoreAvailable = true };
        await funding.UpdateAsync(ChatStore.BalanceTooLowLabel, host, accountBusy: false);
        Assert.NotEmpty(funding.Label);
        Task click = funding.AddFundsAsync();
        Assert.False(click.IsCompleted);
        if (change == "closed")
        {
            funding.Hide();
        }
        else
        {
            bool busy = change == "credential";
            await funding.UpdateAsync(busy ? ChatStore.BalanceTooLowLabel : null, host, accountBusy: busy);
        }

        held.SetResult(FundingReply("org-a"));
        await click;
        Assert.False(opened);
        Assert.Empty(funding.Label);
    }

    private static DaemonResponse FundingReply(string organization) => new()
    {
        Result = JsonSerializer.SerializeToElement(new
        {
            state = "ready",
            view = new { message = "test-message" },
            organization_id = organization,
            connection_revision = new string('a', 64),
            browser_url = "https://cloud.near.ai/dashboard/organizations/" + organization + "/credits",
        }),
    };

    /// <summary>The picker's groups (ChatModelPickerView.swift:22-41) and the receipt's usage line (AttestationReceiptDrawer.swift:186-209).</summary>
    [Fact]
    public void PickerGroupsByTierAndUsageReadsUnknownNotZero()
    {
        var catalog = new ChatModelCatalog(
            new[] { new ChatModel("a", null, "external"), new ChatModel("b", null, "near_ai"), new ChatModel("c", null, "mystery"), new ChatModel("d") },
            null, Array.Empty<string>(), Array.Empty<string>(), new Dictionary<string, ulong>());
        IReadOnlyList<ChatPickerSection> sections = ChatPresentation.PickerSections(catalog);
        Assert.Equal(new[] { "near_ai", "external", "unknown" }, sections.Select(s => s.Tier));
        Assert.Equal(new[] { "c", "d" }, sections[2].Models.Select(m => m.Id));
        Assert.True(sections[2].Leftover);
        Assert.False(sections[0].Leftover);

        static string Insights(string key) => key == "metric_input_tokens" ? "Input" : key == "metric_output_tokens" ? "Output" : "";
        Assert.Equal("Input 412 · Output 1.2K · $0.0018", ChatPresentation.UsageLine(412, 1200, 1840, Insights, "Unknown"));
        Assert.Equal("Input Unknown · Output Unknown · Unknown", ChatPresentation.UsageLine(null, null, null, Insights, "Unknown"));
        Assert.Equal("ab…yz", ChatPresentation.MiddleTruncate("abcdefwxyz", 5));
        Assert.Equal("short", ChatPresentation.MiddleTruncate("short", 5));
    }

    /// <summary>ChatStoreTests.swift:85-103, the Mac's frames read as the viewer's offset (minus the frame top) and extent.</summary>
    [Fact]
    public void TranscriptFollowsGrowthUntilReaderScrollsAway()
    {
        var follow = new ChatScrollFollow();
        void Scroll(double top, double height, double viewport = 400) => follow.Observe(-top, height, viewport);
        Scroll(-100, 500);
        Scroll(-100, 580);
        Assert.True(follow.Following);

        Scroll(-55, 580);
        Assert.False(follow.Following);
        Scroll(-55, 650);
        Scroll(-55, 650, viewport: 570);
        Assert.False(follow.Following);

        Scroll(-71, 650, viewport: 570);
        Assert.True(follow.Following);
    }

    private static ChatThreadSummary Thread(string id, DateTimeOffset updated, bool pinned = false, bool temporary = false) =>
        new(id, "Title " + id, "m", "near_ai", pinned, false, temporary, 1, updated, updated);

    /// <summary>EdgeRailChatPeekTests.swift theListDropsTemporaryChatsAndKeepsTheFiveMostRecent.</summary>
    [Fact]
    public void TheListDropsTemporaryChatsAndKeepsTheFiveMostRecent()
    {
        DateTimeOffset now = DateTimeOffset.FromUnixTimeSeconds(1_800_000_000);
        TimeSpan hour = TimeSpan.FromHours(1);
        ChatThreadSummary[] threads =
        {
            Thread("old", now - 30 * 24 * hour),
            Thread("temp-newest", now.AddSeconds(-60), temporary: true),
            Thread("today-1", now - hour),
            Thread("pinned-old", now - 40 * 24 * hour, pinned: true),
            Thread("today-2", now - 2 * hour),
            Thread("yesterday", now - 26 * hour),
            Thread("week", now - 4 * 24 * hour),
            Thread("temp-pinned", now.AddSeconds(-60), pinned: true, temporary: true),
            Thread("pinned-week", now - 5 * 24 * hour, pinned: true),
        };
        IReadOnlyList<EdgeRailChatRow> rows = EdgeRailChatList.Recent(threads, now, TimeZoneInfo.Utc);
        Assert.Equal(new[] { "today-1", "today-2", "yesterday", "week", "pinned-week" }, rows.Select(r => r.ThreadId));
        Assert.Equal(
            new[] { ChatThreadBucket.Today, ChatThreadBucket.Today, ChatThreadBucket.Yesterday, ChatThreadBucket.Previous7Days, ChatThreadBucket.Previous7Days },
            rows.Select(r => r.Bucket));
    }

    private static DaemonCall Answering(Func<string, string, string> body) =>
        (method, json) => Task.FromResult(DaemonResponse.Parse(body(method, json)));

    private const string Row = "{\"id\":\"ID\",\"title\":\"T\",\"model_id\":\"m\",\"tier\":\"near_ai\",\"pinned\":false,\"collect_trace\":false,\"temporary\":TEMP,\"message_count\":1,\"created_at\":\"AT\",\"updated_at\":\"AT\"}";

    private static string R(string id, string at, bool temporary = false) =>
        Row.Replace("ID", id).Replace("AT", at).Replace("TEMP", temporary ? "true" : "false");

    /// <summary>EdgeRailChatPeekTests.swift theListReadsEveryPage.</summary>
    [Fact]
    public async Task TheListReadsEveryPage()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        var list = new EdgeRailChatList(
            Answering((method, json) => json.Contains("cursor-2", StringComparison.Ordinal)
                ? "{\"result\":{\"threads\":[" + R("newest", "2026-12-06T00:00:00Z") + "],\"next_cursor\":null}}"
                : "{\"result\":{\"threads\":[" + R("recent", "2026-12-05T00:00:00Z") + "," + R("temp", "2026-12-05T00:00:00Z", true) + "],\"next_cursor\":\"cursor-2\"}}"),
            new ManualChatClock());
        await list.ReloadAsync();
        Assert.Equal(ChatPhase.Loaded, list.Phase);
        Assert.Equal(new[] { "newest", "recent" }, list.Rows.Select(r => r.ThreadId));
    }

    /// <summary>EdgeRailChatPeekTests.swift aFailedReadIsUnknownNotEmpty.</summary>
    [Fact]
    public async Task AFailedReadIsUnknownNotEmpty()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        foreach (string code in new[] { "internal", "unknown_method" })
        {
            var list = new EdgeRailChatList(Answering((_, _) => "{\"error\":{\"code\":\"" + code + "\",\"message\":\"chat_list_threads failed\"}}"), new ManualChatClock());
            await list.ReloadAsync();
            Assert.Equal(ChatPhase.Unknown, list.Phase);
        }

        var none = new EdgeRailChatList(Answering((_, _) => "{}"), new ManualChatClock());
        none.Attach(coreDown: true);
        Assert.Equal(ChatPhase.Unknown, none.Phase);
        var starting = new EdgeRailChatList(Answering((_, _) => "{}"), new ManualChatClock());
        starting.Attach(awaiting: true);
        Assert.Equal(ChatPhase.Awaiting, starting.Phase);
    }

    /// <summary>EdgeRailChatPeekTests.swift anAnsweredEmptyReadIsEmpty.</summary>
    [Fact]
    public async Task AnAnsweredEmptyReadIsEmpty()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        var list = new EdgeRailChatList(Answering((_, _) => "{\"result\":{\"threads\":[],\"next_cursor\":null}}"), new ManualChatClock());
        await list.ReloadAsync();
        Assert.Equal(ChatPhase.Loaded, list.Phase);
        Assert.Empty(list.Rows);
    }

    /// <summary>
    /// The lists that must agree by name: ChatMethods against the daemon's
    /// CHAT_METHODS (crates/trace-commons-contributor/src/daemon/chat/mod.rs),
    /// the other screens' fakes against ChatMethods (checklist item 7), and
    /// the sample, which answers every method but send.
    /// </summary>
    [Fact]
    public void ChatMethodListsAgreeByName()
    {
        string? dir = AppContext.BaseDirectory;
        string? source = null;
        while (dir is not null && source is null)
        {
            string candidate = Path.Combine(dir, "crates", "trace-commons-contributor", "src", "daemon", "chat", "mod.rs");
            source = File.Exists(candidate) ? File.ReadAllText(candidate) : null;
            dir = Path.GetDirectoryName(dir);
        }

        Assert.NotNull(source);
        Match block = Regex.Match(source!, @"CHAT_METHODS[^=]*=\s*&?\[(?<names>[^\]]*)\]", RegexOptions.Singleline);
        Assert.True(block.Success);
        string[] rust = Regex.Matches(block.Groups["names"].Value, "\"(chat_[a-z_]+)\"").Select(m => m.Groups[1].Value).ToArray();
        Assert.Equal(rust, ChatMethods.All);

        Assert.All(ChatMethods.All, m => Assert.True(ChatFakeRefusals.Refuses(m), m));
        Assert.False(ChatFakeRefusals.Refuses("chat_list_model"));

        DateTimeOffset now = DateTimeOffset.FromUnixTimeSeconds(1_800_000_000);
        foreach (string method in ChatMethods.All)
        {
            string paramsJson = method switch
            {
                ChatMethods.GetThread or ChatMethods.UpdateThread or ChatMethods.DeleteThread => "{\"thread_id\":\"" + SampleChat.ThreadTeeId + "\"}",
                ChatMethods.GetReceipt => "{\"message_id\":\"" + SampleChat.MessageTeeId + "\"}",
                ChatMethods.CancelStream => "{\"stream_id\":\"s\"}",
                _ => "{\"content\":\"hi\",\"temporary\":false,\"collect_trace\":false}",
            };
            DaemonResponse response = DaemonResponse.Parse(new SampleDaemon("normalDay", "unused") { Clock = () => now }.Call(method, paramsJson));
            if (method == ChatMethods.SendMessage)
            {
                Assert.Equal(SampleDaemon.UnrecordedLabel, response.Error?.Message);
                continue;
            }

            Assert.True(response.Error is null, method + ": " + response.Error?.Message);
            JsonDecodes(method, response.Result!.Value);
        }
    }

    /// <summary>
    /// The stateful chat fake answers every method by name (checklist item 7),
    /// and the sample's <c>chat</c> extra answers <c>feature_flags_snapshot</c>,
    /// read through the real flag parser.
    /// </summary>
    [Fact]
    public async Task TheFakeAnswersEveryMethodAndTheChatExtraAnswersFlags()
    {
        SynchronizationContext.SetSynchronizationContext(null);
        var fake = new ChatFakeDaemon(DateTimeOffset.FromUnixTimeSeconds(1_800_000_000));

        // A version can be chosen only where a reply was regenerated.
        DaemonResponse sent = await fake.Call(ChatMethods.SendMessage,
            "{\"thread_id\":\"" + SampleChat.ThreadIncognitoId + "\",\"regenerate_message_id\":\"" + SampleChat.MessageIncognitoId + "\",\"content\":\"\"}");
        string regenerated = sent.Result!.Value.GetProperty("assistant_message_id").GetString()!;
        fake.Finish(SampleChat.ThreadIncognitoId, regenerated, "Again.");
        foreach (string method in ChatMethods.All)
        {
            string paramsJson = method switch
            {
                ChatMethods.SelectVersion => ChatRequests.SelectVersion(SampleChat.ThreadIncognitoId, regenerated, 1),
                ChatMethods.SetToolEnabled => "{\"group\":\"g\",\"enabled\":true}",
                ChatMethods.GetThread or ChatMethods.UpdateThread or ChatMethods.DeleteThread => "{\"thread_id\":\"" + SampleChat.ThreadTeeId + "\"}",
                ChatMethods.GetReceipt => "{\"message_id\":\"" + SampleChat.MessageTeeId + "\"}",
                ChatMethods.CancelStream => "{\"stream_id\":\"s\"}",
                _ => "{\"content\":\"hi\",\"temporary\":false,\"collect_trace\":false}",
            };
            DaemonResponse response = await fake.Call(method, paramsJson);
            Assert.True(response.Error is null, method + ": " + response.Error?.Code);
        }

        string root = Path.Combine(AppContext.BaseDirectory, "RecordedSamples");
        Assert.NotNull(SampleDaemon.Extra(SampleDaemon.ChatExtra, root));
        SampleDaemon sample = SampleDaemon.FromValue("normalDay", root, _ => { }, SampleDaemon.ChatExtra)!;
        Assert.True(sample.AnswersFlags);
        DaemonResponse flags = DaemonResponse.Parse(sample.Call(FeatureFlagGate.SnapshotMethod));
        FeatureFlagSnapshot? snapshot = FeatureFlagSnapshot.Parse(flags.Result!.Value);
        Assert.NotNull(snapshot);
        Assert.Empty(snapshot!.Flags);
        Assert.False(SampleDaemon.FromValue("normalDay", root, _ => { }, null)!.AnswersFlags);
    }

    private static void JsonDecodes(string method, System.Text.Json.JsonElement result)
    {
        switch (method)
        {
            case ChatMethods.ListModels: ChatModelCatalog.Decode(result); break;
            case ChatMethods.ListThreads: Assert.Equal(2, ChatThreadList.Decode(result).Threads.Count); break;
            case ChatMethods.GetThread: Assert.Equal(2, ChatThread.Decode(result).Messages.Count); break;
            case ChatMethods.CreateThread or ChatMethods.UpdateThread: ChatThread.DecodeEnvelope(result); break;
            case ChatMethods.GetReceipt: Assert.True(ChatReceiptLookup.Decode(result).Receipt!.IsVerifiedTee); break;
            case ChatMethods.ListTools: Assert.Equal(3, ChatToolList.Decode(result).Groups.Count); break;
            default: Assert.Equal(System.Text.Json.JsonValueKind.Object, result.ValueKind); break;
        }
    }

    /// <summary>
    /// The banner as the Mac words it (FirstRunViews.swift:100-118, ChatWindowView.swift:62-73): a
    /// refused start is the core-down title over the refusal's sentence, else the unknown word; an
    /// empty core-down line is no line.
    /// </summary>
    [Fact]
    public void TheBannerNamesTheCoreDownTitleOverTheRefusalSentence()
    {
        ChatHostSnapshot refused = ChatHostSnapshot.Unknown with { StartupRefusedLine = "It could not start.", CoreDownLine = "Down." };
        Assert.Equal(new ChatBanner("Down.", "It could not start.", true), ChatPresentation.Banner(refused, false));

        ChatHostSnapshot noTitle = refused with { CoreDownLine = "", UnknownWord = "Unknown" };
        Assert.Equal("Unknown", ChatPresentation.Banner(noTitle, false)!.Title);

        ChatHostSnapshot down = ChatHostSnapshot.Unknown with
        {
            CoreDownLine = "Down.", CoreDownDetail = "Detail.", RequestFailedWord = "Failed", UnknownWord = "Unknown",
        };
        Assert.Equal(new ChatBanner("Down.", "Detail.", false), ChatPresentation.Banner(down, true));
        Assert.Equal("Failed", ChatPresentation.Banner(down with { CoreDownLine = "" }, true)!.Title);
        Assert.Null(ChatPresentation.Banner(down, false));
    }

    /// <summary>Chat's two kept choices write through without a Changed, so Home does not rebuild behind Chat (checklist O2).</summary>
    [Fact]
    public void TheChatChoicesRaiseNoSharedChange()
    {
        string dir = Path.Combine(Path.GetTempPath(), "tc-chat-prefs-" + Guid.NewGuid().ToString("N"));
        try
        {
            var prefs = new ShellPreferences(Path.Combine(dir, "shell-preferences.json"));
            int changes = 0;
            prefs.Changed += () => changes++;
            prefs.SelectedModelId = "model-a";
            prefs.SidebarShown = false;
            Assert.Equal(0, changes);
            Assert.Equal("model-a", prefs.SelectedModelId);
            Assert.False(prefs.SidebarShown);
        }
        finally
        {
            if (Directory.Exists(dir))
            {
                Directory.Delete(dir, true);
            }
        }
    }
}
