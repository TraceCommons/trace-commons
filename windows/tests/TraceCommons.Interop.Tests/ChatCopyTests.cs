using System;
using System.Collections.Generic;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading.Tasks;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Gateway Chat copy decoding, tier disclosure helper, feature flag fail-closed
/// defaults, and generated layout size tokens for Windows WinUI handoff.
/// </summary>
public sealed class ChatCopyTests
{
    private const string Digest = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    private const string Instance = "6f1c1d3e-6a0b-4b8e-9a64-0d1f2e3c4b5a";
    private static readonly BuildFeatureProfile Build = new(1, "testing", Digest);

    [Fact]
    public void ParseReadsTopLevelWordsAndNestedSections()
    {
        const string json = """
        {
          "window_title": "Chat — Near AI Gateway",
          "empty_heading": "Private chat on NEAR AI",
          "non_string_ignored": 42,
          "receipt": {
            "title": "Attestation receipt",
            "open_ledger": "Open ledger",
            "ignored_bool": true
          },
          "empty_section": {}
        }
        """;

        ChatCopyTable? table = ChatCopyTable.Parse(json);
        Assert.NotNull(table);
        Assert.Equal("Chat — Near AI Gateway", table!.Word("window_title"));
        Assert.Equal("Private chat on NEAR AI", table.Word("empty_heading"));
        Assert.Equal(string.Empty, table.Word("missing_key"));
        Assert.Equal(string.Empty, table.Word("non_string_ignored"));
        Assert.Equal("Attestation receipt", table.Section("receipt", "title"));
        Assert.Equal("Open ledger", table.Section("receipt", "open_ledger"));
        Assert.Equal(string.Empty, table.Section("receipt", "missing"));
        Assert.Equal(string.Empty, table.Section("missing_section", "title"));
        Assert.False(table.Sections.ContainsKey("empty_section"));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("not json")]
    [InlineData("null")]
    [InlineData("[]")]
    [InlineData("\"string\"")]
    [InlineData("123")]
    [InlineData("{}")]
    [InlineData("""{"only_number":1,"empty_obj":{}}""")]
    public void ParseFailsClosedToNullForEmptyOrUnusablePayloads(string? json)
    {
        Assert.Null(ChatCopyTable.Parse(json));
    }

    [Fact]
    public void TierDisclosureLinePassesTierAndFailsClosedToEmptyOnNull()
    {
        string? seen = "sentinel";
        string line = ChatCopy.TierDisclosureLine(
            ChatModelTiers.NearAi,
            tier =>
            {
                seen = tier;
                return "Verified in NEAR AI Confidential TEE · Chats stay on this computer";
            });

        Assert.Equal("near_ai", seen);
        Assert.Equal("Verified in NEAR AI Confidential TEE · Chats stay on this computer", line);

        seen = "sentinel";
        string nullTierLine = ChatCopy.TierDisclosureLine(
            null,
            tier =>
            {
                seen = tier;
                return "Routed via NEAR AI gateway · No provider TEE · Chats stay on this computer";
            });

        Assert.Null(seen);
        Assert.Equal("Routed via NEAR AI gateway · No provider TEE · Chats stay on this computer", nullTierLine);

        Assert.Equal(string.Empty, ChatCopy.TierDisclosureLine(ChatModelTiers.Incognito, _ => null));
        Assert.Equal(string.Empty, ChatCopy.TierDisclosureLine("unknown_tier", _ => string.Empty));
    }

    [Fact]
    public void PlaceholdersFormatDeterministically()
    {
        Assert.Equal(
            new[] { "model", "count", "tool", "target", "tier", "title", "language", "file_name", "proof" },
            ChatCopy.Placeholders);

        Assert.Equal(
            "Inspect Verified receipt for Qwen/Qwen3.8-27B",
            ChatCopy.Format(
                "Inspect {proof} receipt for {model}",
                new Dictionary<string, string>
                {
                    ["proof"] = "Verified",
                    ["model"] = "Qwen/Qwen3.8-27B",
                }));

        Assert.Equal("3 attachments", ChatCopy.FillCount("{count} attachments", 3));
        Assert.Equal("Copy rust code block", ChatCopy.Fill("Copy {language} code block", "language", "rust"));
        Assert.Equal(string.Empty, ChatCopy.Fill(string.Empty, "model", "x"));
    }

    [Fact]
    public async Task ChatMainExperienceFlagFailsClosedAndReadsNextStartDecision()
    {
        Assert.Equal("chat_main_experience", FeatureFlagGate.ChatMainExperience);

        var replies = new Queue<string>();
        Task<DaemonResponse> Call(string method, string parameters) =>
            Task.FromResult(DaemonResponse.Parse(replies.Dequeue()));

        var gate = new FeatureFlagGate(Call, () => Build);
        Assert.False(gate.IsChatMainExperienceEnabled);

        static string Envelope(bool? enabled, ulong generation, string digest = Digest)
        {
            var flags = new JsonObject();
            if (enabled is { } on)
            {
                flags[FeatureFlagGate.ChatMainExperience] = new JsonObject
                {
                    ["enabled"] = on,
                    ["pending"] = false,
                    ["capability_blocked"] = false,
                    ["timing"] = "next_start",
                };
            }

            var snapshot = new JsonObject
            {
                ["schema_version"] = 1,
                ["environment"] = "testing",
                ["profile_digest"] = digest,
                ["instance_id"] = Instance,
                ["generation"] = generation,
                ["sampled_at"] = "2026-12-04T20:00:00Z",
                ["source"] = "default",
                ["fresh"] = false,
                ["flags"] = flags,
            };

            return new JsonObject { ["id"] = 0, ["result"] = snapshot }.ToJsonString();
        }

        // Absent flag fails closed to false.
        replies.Enqueue(Envelope(null, generation: 1));
        await gate.RefreshAsync();
        Assert.False(gate.IsChatMainExperienceEnabled);

        // Explicit false stays false.
        replies.Enqueue(Envelope(false, generation: 2));
        await gate.RefreshAsync();
        Assert.False(gate.IsChatMainExperienceEnabled);

        // Matching build snapshot with enabled: true flips to true.
        replies.Enqueue(Envelope(true, generation: 3));
        await gate.RefreshAsync();
        Assert.True(gate.IsChatMainExperienceEnabled);

        // Mismatched build digest drops snapshot and fails closed to false.
        replies.Enqueue(Envelope(true, generation: 4, digest: new string('b', 64)));
        await gate.RefreshAsync();
        Assert.False(gate.IsChatMainExperienceEnabled);
    }

    [Fact]
    public void GeneratedChatSizeTokensMatchSpecification()
    {
        Assert.Equal(256.0, GlassTokens.Size.ChatSidebarWidth);
        Assert.Equal(720.0, GlassTokens.Size.ChatColumnMaxWidth);
        Assert.Equal(340.0, GlassTokens.Size.ChatReceiptDrawerWidth);
        Assert.Equal(1160.0, GlassTokens.Size.ChatWindowWidth);
        Assert.Equal(760.0, GlassTokens.Size.ChatWindowHeight);
        Assert.Equal(760.0, GlassTokens.Size.ChatWindowMinWidth);
        Assert.Equal(560.0, GlassTokens.Size.ChatWindowMinHeight);
    }
}
