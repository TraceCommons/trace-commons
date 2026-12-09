using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Nodes;
using TraceCommons.Interop.Chat;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The Chat wire models, events, sidebar grouping, Markdown blocks and
/// words: ports of macos/Tests/TCShellCoreTests/ChatModelsTests.swift, plus
/// the port traps each pinned with what a Swift probe printed (Swift 6,
/// macOS 27; values quoted beside each row).
/// </summary>
public sealed class ChatModelsTests
{
    private static JsonElement Json(string text) => JsonDocument.Parse(text).RootElement.Clone();

    /// <summary>ChatModelsTests.swift:10-53.</summary>
    [Fact]
    public void ChatModelCatalogDecodesCanonicalWireJson()
    {
        ChatModelCatalog catalog = ChatModelCatalog.Decode(Json("""
            {"models":[{"id":"Qwen/Qwen3.8-27B","name":"Qwen 3.8 27B","tier":"near_ai","context_length":131072,"max_output_length":16384},
            {"id":"moonshotai/kimi-k3","tier":"external"},{"id":"openai/gpt-6-sol","name":"GPT-6 Sol","tier":"incognito"}],
            "default":"Qwen/Qwen3.8-27B","tier_order":["near_ai","external","incognito"],"favorites":["Qwen/Qwen3.8-27B"],
            "deployment_verified_at_unix":{"Qwen/Qwen3.8-27B":1796407200}}
            """));
        Assert.Equal("Qwen/Qwen3.8-27B", catalog.Default);
        Assert.Equal(new[] { "near_ai", "external", "incognito" }, catalog.TierOrder);
        Assert.Equal(new[] { "Qwen/Qwen3.8-27B" }, catalog.Favorites);
        Assert.Equal(3, catalog.Models.Count);
        Assert.Equal("Qwen 3.8 27B", catalog.Models[0].DisplayName);
        Assert.Equal("moonshotai/kimi-k3", catalog.Models[1].DisplayName);
        Assert.Equal("external", catalog.Models[1].TierLabel);
        Assert.Equal(1796407200UL, catalog.DeploymentVerifiedAtUnix["Qwen/Qwen3.8-27B"]);
        Assert.False(catalog.DeploymentVerifiedAtUnix.ContainsKey("openai/gpt-6-sol"));

        // Absent optional lists default to empty; a model with no tier reads "unknown".
        ChatModelCatalog bare = ChatModelCatalog.Decode(Json("""{"models":[{"id":"x"}]}"""));
        Assert.Empty(bare.TierOrder);
        Assert.Empty(bare.Favorites);
        Assert.Empty(bare.DeploymentVerifiedAtUnix);
        Assert.Equal("unknown", bare.Models[0].TierLabel);
    }

    /// <summary>ChatModelsTests.swift:55-102: the quote and MRTD only for a verified proof; a TEE only on a TEE tier.</summary>
    [Fact]
    public void ChatReceiptFailsClosedOnUnverifiedProofs()
    {
        ChatReceipt verified = ChatReceiptLookup.Decode(Json("""
            {"found":true,"receipt":{"message_id":"msg-1","chat_id":"chatcmpl-123","ledger_row_id":281474976710657,"model_id":"Qwen/Qwen3.8-27B",
            "tier":"near_ai","proof":"verified","signature_kind":"provider_tee","signing_algo":"ed25519","signing_address":"0xabc",
            "quote_sha256":"aaa111","mrtd":"bbb222","request_sha256":"req111","response_sha256":"res222","input_tokens":120,
            "output_tokens":48,"priced_micros":950,"verified_at":"2026-12-04T18:00:00Z"}}
            """)).Receipt!;
        Assert.True(verified.IsVerifiedTee);
        Assert.Equal("aaa111", verified.VerifiedQuoteSha256);
        Assert.Equal("bbb222", verified.VerifiedMrtd);
        Assert.Equal(281_474_976_710_657L, verified.LedgerRowId);

        var gatewayOnly = new ChatReceipt("msg-2", "openai/gpt-6-sol", "incognito", "gateway_only", QuoteSha256: "should-not-expose", Mrtd: "should-not-expose");
        Assert.False(gatewayOnly.IsVerifiedTee);
        Assert.Null(gatewayOnly.VerifiedQuoteSha256);
        Assert.Null(gatewayOnly.VerifiedMrtd);

        Assert.False(new ChatReceipt("msg-3", "openai/gpt-6-sol", "incognito", "verified").IsVerifiedTee);
        // An unknown proof word is unrecorded, never verified.
        Assert.Equal(ProofLabel.Unrecorded, new ChatReceipt("m", "x", "near_ai", "verified-ish", QuoteSha256: "q").ProofLabel);
        Assert.Null(new ChatReceipt("m", "x", "near_ai", "verified-ish", QuoteSha256: "q").VerifiedQuoteSha256);
    }

    /// <summary>
    /// What Swift's synthesized Codable rejects is rejected here: a missing
    /// required key, a null one, a wrong type, and a status outside the four.
    /// </summary>
    [Theory]
    [InlineData("""{"id":"m","seq":1,"role":"user","content":"c","status":"complete","created_at":"2026-12-04T18:00:00Z"}""", true)]
    [InlineData("""{"id":"m","seq":1,"role":"user","content":"c","status":"queued","created_at":"2026-12-04T18:00:00Z"}""", false)]
    [InlineData("""{"id":"m","seq":1,"role":"user","status":"complete","created_at":"2026-12-04T18:00:00Z"}""", false)]
    [InlineData("""{"id":"m","seq":1,"role":"user","content":null,"status":"complete","created_at":"2026-12-04T18:00:00Z"}""", false)]
    [InlineData("""{"id":"m","seq":"1","role":"user","content":"c","status":"complete","created_at":"2026-12-04T18:00:00Z"}""", false)]
    [InlineData("""{"id":"m","seq":1,"role":"user","content":"c","status":"complete","created_at":"2026-12-04 18:00:00Z"}""", false)]
    public void AMessageDecodesOnlyInTheShapeSwiftAccepts(string message, bool decodes)
    {
        string thread = """{"thread":{"id":"t","title":"T","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":1,"created_at":"2026-12-04T18:00:00Z","updated_at":"2026-12-04T18:00:00Z"},"messages":[""" + message + "]}";
        if (decodes)
        {
            ChatThread decoded = ChatThread.Decode(Json(thread));
            Assert.Empty(decoded.Messages[0].Attachments);
        }
        else
        {
            Assert.Throws<ChatDecodeException>(() => ChatThread.Decode(Json(thread)));
        }
    }

    /// <summary>
    /// DaemonTimestamp.parse, probed in Swift (unix seconds printed by the probe):
    /// fractions cut to milliseconds, offsets with or without a colon, and
    /// lower case, a space, no zone or an empty fraction rejected.
    /// </summary>
    [Theory]
    [InlineData("2026-12-04T18:00:00Z", 1796407200000L)]
    [InlineData("2026-12-04T18:00:00.123Z", 1796407200123L)]
    [InlineData("2026-12-04T18:00:00+00:00", 1796407200000L)]
    [InlineData("2026-12-04T20:00:00.5+02:00", 1796407200500L)]
    [InlineData("2026-12-04T18:00:00.123456789Z", 1796407200123L)]
    [InlineData("2026-12-04T18:00:00.1234567Z", 1796407200123L)]
    [InlineData("2026-12-04T18:00:00+0000", 1796407200000L)]
    [InlineData("2026-12-04T18:00:00", null)]
    [InlineData("2026-12-04 18:00:00Z", null)]
    [InlineData("2026-12-04t18:00:00z", null)]
    [InlineData("2026-12-04T18:00:00.Z", null)]
    [InlineData("2026-12-04T18:00:0\u0661Z", null)]
    public void TimestampsReadAsTheMacReadsThem(string text, long? unixMillis)
    {
        Assert.Equal(unixMillis, ChatTimestamp.Parse(text)?.ToUnixTimeMilliseconds());
    }

    /// <summary>ChatModelsTests.swift:104-146, plus the three resync words and an undecodable frame.</summary>
    [Fact]
    public void OptInChatEventsParseCanonicalFrames()
    {
        Assert.Equal(
            new[]
            {
                "chat_stream_delta", "chat_stream_done", "chat_stream_error",
                "chat_receipt_updated", "chat_threads_changed",
                "chat_tool_call_started", "chat_tool_approval_requested", "chat_tool_call_finished",
            },
            ChatMethods.OptInEvents);

        Assert.Equal(
            new ChatEvent.Delta(new ChatStreamDelta("s1", "t1", "m1", 2, "hi")),
            ChatEvent.Parse("""{"event":"chat_stream_delta","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","seq":2,"delta":"hi"}}"""));
        Assert.Equal(
            new ChatEvent.Done(new ChatStreamDone("s1", "t1", "m1", ChatMessageStatus.Complete, "Qwen/Qwen3.8-27B", "near_ai", "pending", 10, 20, 100)),
            ChatEvent.Parse("""{"event":"chat_stream_done","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","status":"complete","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","proof":"pending","input_tokens":10,"output_tokens":20,"priced_micros":100}}"""));
        Assert.Equal(
            new ChatEvent.Error(new ChatStreamError("s1", "t1", "m1", "chat-upstream-timeout")),
            ChatEvent.Parse("""{"event":"chat_stream_error","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","error_label":"chat-upstream-timeout"}}"""));
        Assert.Equal(
            new ChatEvent.ReceiptUpdated(new ChatReceiptUpdated("t1", "m1", "verified", "near_ai", "Qwen/Qwen3.8-27B", 42, "q1", "m9")),
            ChatEvent.Parse("""{"event":"chat_receipt_updated","data":{"thread_id":"t1","message_id":"m1","proof":"verified","tier":"near_ai","model_id":"Qwen/Qwen3.8-27B","ledger_row_id":42,"quote_sha256":"q1","mrtd":"m9"}}"""));
        Assert.Equal(
            new ChatEvent.ThreadsChanged(new ChatThreadsChanged("t1", "deleted")),
            ChatEvent.Parse("""{"event":"chat_threads_changed","data":{"thread_id":"t1","reason":"deleted"}}"""));

        foreach (string resync in new[] { "snapshot", "resync_required", "lagged" })
        {
            Assert.IsType<ChatEvent.Resync>(ChatEvent.Parse("{\"event\":\"" + resync + "\",\"data\":{}}"));
        }

        Assert.Null(ChatEvent.Parse("""{"event":"chat_stream_delta","data":{"stream_id":"s1"}}"""));
        Assert.Null(ChatEvent.Parse("""{"event":"queue_changed","data":{}}"""));

        var started = Assert.IsType<ChatEvent.ToolCallStarted>(ChatEvent.Parse(
            """{"event":"chat_tool_call_started","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","call_id":"c1","tool":"read_file","group":"files","class":"read_only","target":"f0/README.md"}}"""));
        Assert.Equal("read_file", started.Value.Tool);
        Assert.Equal("f0/README.md", started.Value.Target);

        var approval = Assert.IsType<ChatEvent.ToolApprovalRequested>(ChatEvent.Parse(
            """{"event":"chat_tool_approval_requested","data":{"stream_id":"s1","thread_id":"t1","call_id":"c1","tool":"edit_file","action":"edit_file","class":"write_confirmable","target":"f0/a.rs","offer_allow_for_chat":true,"preview":{"kind":"file_diff","path":"a.rs","diff":"--- a.rs\n+++ a.rs\n@@ -1 +1 @@\n-x\n+y\n"}}}"""));
        Assert.True(approval.Value.OfferAllowForChat);
        Assert.IsType<ChatToolApprovalPreview.FileDiff>(approval.Value.Preview);

        var unknownPreview = Assert.IsType<ChatEvent.ToolApprovalRequested>(ChatEvent.Parse(
            """{"event":"chat_tool_approval_requested","data":{"stream_id":"s1","thread_id":"t1","call_id":"c2","tool":"future","action":"future","class":"write_always_confirm","offer_allow_for_chat":false,"preview":{"kind":"future_kind"}}}"""));
        Assert.Equal(new ChatToolApprovalPreview.Unsupported("future_kind"), unknownPreview.Value.Preview);

        var finished = Assert.IsType<ChatEvent.ToolCallFinished>(ChatEvent.Parse(
            """{"event":"chat_tool_call_finished","data":{"stream_id":"s1","thread_id":"t1","call_id":"c1","tool":"read_file","outcome":"ran","tool_message_id":"m2"}}"""));
        Assert.Equal("ran", finished.Value.Outcome);
    }

    private static ChatThreadSummary Thread(string id, string title, string model, string tier, DateTimeOffset updated, bool pinned = false) =>
        new(id, title, model, tier, pinned, false, false, 1, updated, updated);

    /// <summary>ChatModelsTests.swift:148-188, in UTC.</summary>
    [Fact]
    public void ThreadGroupingPartitionsBucketsAndFiltersByQuery()
    {
        var now = new DateTimeOffset(2026, 12, 10, 15, 0, 0, TimeSpan.Zero);
        ChatThreadSummary[] threads =
        {
            Thread("t-older", "SQLite WAL", "Qwen/Qwen3.8-27B", "near_ai", now.AddDays(-14)),
            Thread("t-pinned", "Audit webhook", "Qwen/Qwen3.8-27B", "near_ai", now.AddDays(-14), pinned: true),
            Thread("t-week", "TDX quote flow", "moonshotai/kimi-k3", "external", now.AddDays(-4)),
            Thread("t-yesterday", "Review diffs", "openai/gpt-6-sol", "incognito", now.AddDays(-1)),
            Thread("t-today", "Today chat", "Qwen/Qwen3.8-27B", "near_ai", now.AddHours(-2)),
        };

        IReadOnlyList<ChatThreadSection> sections = ChatThreadGrouping.Group(threads, "", now, TimeZoneInfo.Utc);
        Assert.Equal(
            new[] { ChatThreadBucket.Pinned, ChatThreadBucket.Today, ChatThreadBucket.Yesterday, ChatThreadBucket.Previous7Days, ChatThreadBucket.Older },
            sections.Select(s => s.Bucket));
        Assert.Equal(new[] { "t-pinned", "t-today", "t-yesterday", "t-week", "t-older" }, sections.Select(s => s.Threads.Single().Id));

        IReadOnlyList<ChatThreadSection> filtered = ChatThreadGrouping.Group(threads, "kimi", now, TimeZoneInfo.Utc);
        Assert.Equal("t-week", filtered.Single().Threads.Single().Id);
    }

    /// <summary>
    /// Port traps of the grouping: a day is the local day of the injected
    /// zone, not UTC's; ties go by ordinal id ("B" before "a"); and search is
    /// localizedCaseInsensitiveContains, probed in Swift: Straße~STRASSE
    /// true, Café~cafe false (accents count), ﬁle~FILE true.
    /// </summary>
    [Fact]
    public void GroupingCountsLocalDaysTiesByOrdinalIdAndSearchesAsFoundationDoes()
    {
        TimeZoneInfo plus10 = TimeZoneInfo.CreateCustomTimeZone("plus10", TimeSpan.FromHours(10), "plus10", "plus10");
        var now = new DateTimeOffset(2026, 12, 10, 1, 0, 0, TimeSpan.FromHours(10)); // 15:00 UTC on the 9th
        DateTimeOffset localYesterdayEvening = new(2026, 12, 9, 20, 0, 0, TimeSpan.FromHours(10)); // same UTC day as now
        IReadOnlyList<ChatThreadSection> local = ChatThreadGrouping.Group(
            new[] { Thread("a", "x", "m", "near_ai", localYesterdayEvening) }, "", now, plus10);
        Assert.Equal(ChatThreadBucket.Yesterday, local.Single().Bucket);

        DateTimeOffset same = now.AddHours(-1);
        IReadOnlyList<ChatThreadSection> tie = ChatThreadGrouping.Group(
            new[] { Thread("a", "x", "m", "near_ai", same), Thread("B", "y", "m", "near_ai", same) }, "", now, plus10);
        Assert.Equal(new[] { "B", "a" }, tie.Single().Threads.Select(t => t.Id));

        var culture = CultureInfo.GetCultureInfo("en-US");
        bool Finds(string title, string query) =>
            ChatThreadGrouping.Group(new[] { Thread("t", title, "m", "near_ai", same) }, query, now, plus10, culture).Count == 1;
        Assert.True(Finds("Straße", "STRASSE"));
        Assert.False(Finds("Café", "cafe"));
        Assert.True(Finds("KIMI", "kimi"));
        Assert.True(Finds("ﬁle", "FILE"));
    }

    /// <summary>ChatModelsTests.swift:190-216 (the first three rows) and the probed fence and newline cases.</summary>
    [Fact]
    public void MarkdownParserSplitsProseCodeBlocksAndUnclosedStreamingFence()
    {
        ChatMarkdownBlock P(string text) => new ChatMarkdownBlock.Prose(text);
        ChatMarkdownBlock C(string? language, string code) => new ChatMarkdownBlock.Code(language, code);
        var cases = new (string Input, ChatMarkdownBlock[] Blocks)[]
        {
            ("Intro line.\n\n```rust\nfn ok() -> bool { true }\n```\n\nClosing note.",
                new[] { P("Intro line."), C("rust", "fn ok() -> bool { true }"), P("Closing note.") }),
            ("Streaming:\n```swift\nlet x = 1", new[] { P("Streaming:"), C("swift", "let x = 1") }),
            ("", Array.Empty<ChatMarkdownBlock>()),
            ("a\r\nb\r```py\r\nx\r\n```", new[] { P("a\nb"), C("py", "x") }),
            ("    ```rust\ncode\n```", new[] { P("    ```rust\ncode"), C(null, "") }),
            ("   ```rust\ncode\n   ```  ", new[] { C("rust", "code") }),
            ("``` js `x`\nnot code", new[] { P("``` js `x`\nnot code") }),
            ("````md\n```\ninner\n````", new[] { C("md", "```\ninner") }),
            ("```\nplain\n```", new[] { C(null, "plain") }),
            ("```rust extra words\nx\n``` trailing", new[] { C("rust", "x\n``` trailing") }),
            ("\n\n\u2028lead\u2029\n\n", new[] { P("lead") }),
            ("\u0085x\u0085", new[] { P("x") }),
            ("``\nnot fence", new[] { P("``\nnot fence") }),
            ("```\t go \nx\n```", new[] { C("go", "x") }),
        };
        foreach ((string input, ChatMarkdownBlock[] blocks) in cases)
        {
            Assert.Equal(blocks, ChatMarkdownBlock.Parse(input));
        }
    }

    /// <summary>
    /// The new thread's fallback title (ChatStore.swift:1067-1068), probed in
    /// Swift: the first non-empty line by Character.isNewline, then 120
    /// grapheme clusters (130 "é" give 240 UTF-16 units; 121 flags give 480).
    /// </summary>
    [Fact]
    public void TheFallbackTitleIsTheFirstLineCutTo120GraphemeClusters()
    {
        Assert.Equal("first", ChatStore.FallbackTitle("first\u2028second"));
        Assert.Equal("third", ChatStore.FallbackTitle("\n\nthird\nfourth"));
        foreach (string separator in new[] { "\u0085", "\u000B", "\u000C" })
        {
            Assert.Equal("a", ChatStore.FallbackTitle("a" + separator + "b"));
        }

        Assert.Equal(240, ChatStore.FallbackTitle(string.Concat(Enumerable.Repeat("é", 130))).Length);
        Assert.Equal(480, ChatStore.FallbackTitle(string.Concat(Enumerable.Repeat("\U0001F1FA\U0001F1F8", 121))).Length);
    }

    /// <summary>
    /// ChatModelsTests.swift:218-223, and ChatCopy.decode's all-or-nothing
    /// rules (ChatCopy.swift:465-520) applied to the core's own table: it
    /// decodes; dropping or emptying one word, emptying a starter's title, or
    /// emptying the errors gives no table; leaving out an optional word does not.
    /// </summary>
    [Fact]
    public void ChatCopyRejectsMalformedOrEmptyJson()
    {
        Assert.Null(ChatWords.Decode(null));
        Assert.Null(ChatWords.Decode("{}"));
        Assert.Null(ChatWords.Decode("not-json"));

        string core = NativeMethods.TakeOwnedString(NativeMethods.tc_chat_copy_json())!;
        ChatWords words = Assert.IsType<ChatWords>(ChatWords.Decode(core));
        Assert.NotEmpty(words.Starters);
        Assert.All(words.Starters, s => Assert.False(string.IsNullOrEmpty(s.Id)));
        Assert.NotNull(ChatWords.Load());

        JsonObject Mutated(Action<JsonObject> change)
        {
            JsonObject root = JsonNode.Parse(core)!.AsObject();
            change(root);
            return root;
        }

        Assert.Null(ChatWords.Decode(Mutated(r => r.Remove("send")).ToJsonString()));
        Assert.Null(ChatWords.Decode(Mutated(r => r["window_title"] = "").ToJsonString()));
        Assert.Null(ChatWords.Decode(Mutated(r => r["starters"]![0]!["title"] = "").ToJsonString()));
        Assert.Null(ChatWords.Decode(Mutated(r => r["errors"] = new JsonObject()).ToJsonString()));
        Assert.NotNull(ChatWords.Decode(Mutated(r => r.Remove("jump_to_latest")).ToJsonString()));

        // Each required word is one the core sends.
        JsonObject table = JsonNode.Parse(core)!.AsObject();
        Assert.All(ChatWords.RequiredWords, key => Assert.True(table.ContainsKey(key), key));
    }

    /// <summary>
    /// Owner, 2026-12-07: the sidebar footer's title is the core's "NEAR AI
    /// balance" word; the snapshot no longer carries the sign-in method tag
    /// (<c>account_login</c>, "google") for it.
    /// </summary>
    /// <summary>
    /// The tool line follows the daemon's ToolOutcome values (ran, declined,
    /// error, cancelled); an unknown or missing outcome never reads as success.
    /// </summary>
    [Fact]
    public void ToolLineFollowsTheDaemonsOutcomes()
    {
        ChatWords words = Assert.IsType<ChatWords>(ChatWords.Load());
        string done = words.ToolLineText("read_file", "ran");
        string declined = words.ToolLineText("read_file", "declined");
        string failed = words.ToolLineText("read_file", "error");
        Assert.NotEqual(done, failed);
        Assert.NotEqual(declined, failed);
        Assert.Equal(declined, words.ToolLineText("read_file", "cancelled"));
        foreach (string unknown in new[] { "", "ok", "something-new" })
        {
            Assert.Equal(failed, words.ToolLineText("read_file", unknown));
        }
    }

    [Fact]
    public void SidebarFooterTitleIsTheBalanceWordNotTheSignInMethod()
    {
        ChatWords words = Assert.IsType<ChatWords>(ChatWords.Load());
        Assert.Equal("NEAR AI balance", words.Word("account_balance_title"));
        Assert.Null(typeof(ChatHostSnapshot).GetProperty("AccountLine"));
    }
}
