#if DEBUG || TC_SAMPLE_TESTS
// The Gateway Chat replies of a sample launch: the Mac's hand-written chat
// sample (the Mac sample data, DataContract:407-458, marked "_sample":"hand-written"),
// ported byte for byte with its timestamps taken relative to the instant the
// call is answered, as the Mac's are. Like MissionSamples, synthetic and read
// by nothing outside a sample launch. Compiled out of a Release build.
// Every JSON literal here starts with "{" and takes its ids and instants
// by placeholder, so no literal reads as authored wording.
//
// The Mac's sample client is a small simulator (the Mac sample client, DataContract:
// 629-1037). This is not: the writes answer from the seeded threads and
// change nothing, so a reload shows the sample as it was. chat_send_message
// is refused with the fixed unrecorded label: an acknowledgement with no
// stream behind it would leave the window streaming forever.
using System;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace TraceCommons.Interop.Chat;

public static class SampleChat
{
    public const string ThreadTeeId = "00000000-0000-4000-8000-000000000101";
    public const string ThreadIncognitoId = "00000000-0000-4000-8000-000000000102";
    public const string MessageTeeId = "00000000-0000-4000-8000-000000000202";
    public const string MessageIncognitoId = "00000000-0000-4000-8000-000000000204";

    /// <summary>The sample client's fixed refusal, the same label it gives an unrecorded method.</summary>
    public const string UnrecordedLabel = "sample-unrecorded";

    /// <summary>The id a created thread is given; nothing stores it.</summary>
    public const string CreatedThreadId = "00000000-0000-4000-8000-000000000103";

    /// <summary>Whether <paramref name="method"/> is a Chat method this answers or refuses.</summary>
    public static bool Handles(string method) => ChatMethods.All.Contains(method);

    /// <summary>
    /// The result JSON of one Chat call, or the fixed error label to refuse
    /// it with. <paramref name="set"/> is never <c>coreDown</c>, whose calls
    /// the sample client refuses first.
    /// </summary>
    public static (string? Result, string? ErrorLabel, string ErrorCode) Answer(string set, string method, string paramsJson, DateTimeOffset now)
    {
        bool empty = set == "empty";
        JsonObject p = Params(paramsJson);
        switch (method)
        {
            case ChatMethods.ListModels:
                return (Models, null, string.Empty);
            case ChatMethods.ListThreads:
                return (Threads(empty, now), null, string.Empty);
            case ChatMethods.GetThread:
                return ThreadDetail(Str(p, "thread_id"), empty, now) is { } detail
                    ? (detail, null, string.Empty)
                    : (null, "chat-thread-not-found", "bad_params");
            case ChatMethods.GetReceipt:
                return (Receipt(Str(p, "message_id"), empty, now), null, string.Empty);
            case ChatMethods.CancelStream:
                return ("{\"cancelled\":false}", null, string.Empty);
            case ChatMethods.DeleteThread:
                return ("{\"deleted\":" + (!empty && Seeded(Str(p, "thread_id")) ? "true" : "false") + "}", null, string.Empty);
            case ChatMethods.CreateThread:
                return Create(p, now);
            case ChatMethods.UpdateThread:
                return Update(p, empty, now);
            case ChatMethods.SelectVersion:
                return ("{\"selected\":false}", null, string.Empty);
            case ChatMethods.ListTools:
                return (Tools, null, string.Empty);
            case ChatMethods.SetToolEnabled:
                return ("{\"enabled_tools\":[]}", null, string.Empty);
            case ChatMethods.ResolveToolCall:
                return ("{\"resolved\":false}", null, string.Empty);
            case ChatMethods.SetToolCredential:
                return ("{\"stored\":false}", null, string.Empty);
            default:
                return (null, UnrecordedLabel, "unavailable");
        }
    }

    // ---- The Mac's strings ---------------------------------------------------

    /// <summary><c>chatModels</c> (the Mac sample data, DataContract:414-416), every set.</summary>
    public const string Models =
        "{\"_sample\":\"hand-written\",\"models\":[{\"id\":\"Qwen/Qwen3.8-27B\",\"name\":\"Qwen 3.8 27B\",\"tier\":\"near_ai\",\"context_length\":131072,\"max_output_length\":16384},{\"id\":\"z-ai/glm-5.3\",\"name\":\"GLM 5.3\",\"tier\":\"near_ai\",\"context_length\":131072,\"max_output_length\":16384},{\"id\":\"moonshotai/kimi-k3\",\"name\":\"Kimi K3\",\"tier\":\"external\",\"context_length\":131072,\"max_output_length\":16384},{\"id\":\"openai/gpt-6-sol\",\"name\":\"GPT-6 Sol\",\"tier\":\"incognito\",\"context_length\":200000,\"max_output_length\":32768}],\"default\":\"Qwen/Qwen3.8-27B\",\"tier_order\":[\"near_ai\",\"external\",\"incognito\"],\"favorites\":[\"Qwen/Qwen3.8-27B\"]}";

    /// <summary>
    /// <c>chatListTools</c> (the Mac sample data): the three groups,
    /// none on and none ready, for a model that takes tools. The sample
    /// changes nothing, so a group switched on reads off again.
    /// </summary>
    public const string Tools =
        "{\"_sample\":\"hand-written\",\"groups\":[{\"group\":\"files\",\"enabled\":false,\"ready\":false,\"needs\":\"folder\",\"tools\":[\"list_files\",\"read_file\",\"search_text\",\"find_files\",\"write_file\",\"edit_file\",\"make_dir\",\"move_file\"]},{\"group\":\"web\",\"enabled\":false,\"ready\":false,\"needs\":\"brave_key\",\"tools\":[\"web_search\",\"fetch_page\"]},{\"group\":\"github\",\"enabled\":false,\"ready\":false,\"needs\":\"github_token\",\"tools\":[\"get_me\",\"list_issues\",\"issue_write\"]}],\"model_supports_tools\":true,\"folders\":[]}";

    /// <summary><c>ISO8601DateFormatter().string(from:)</c>: UTC, whole seconds, <c>Z</c>.</summary>
    public static string Iso(DateTimeOffset at) =>
        at.ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'", CultureInfo.InvariantCulture);

    private static string Today(DateTimeOffset now) => Iso(now.AddSeconds(-600));

    private static string Yesterday(DateTimeOffset now) => Iso(now.AddSeconds(-90_000));

    private const string TeeSummaryTemplate =
        "{\"id\":\"@TEE_THREAD@\",\"title\":\"Audit webhook idempotency handler\",\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"pinned\":true,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@TODAY@\",\"updated_at\":\"@TODAY@\",\"last_proof\":\"verified\"}";

    private const string IncognitoSummaryTemplate =
        "{\"id\":\"@INCOGNITO_THREAD@\",\"title\":\"Compare SQLite WAL checkpoint modes\",\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"pinned\":false,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@YESTERDAY@\",\"updated_at\":\"@YESTERDAY@\",\"last_proof\":\"gateway_only\"}";

    private const string ThreadsTemplate =
        "{\"_sample\":\"hand-written\",\"threads\":[{\"id\":\"@TEE_THREAD@\",\"title\":\"Audit webhook idempotency handler\",\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"pinned\":true,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@TODAY@\",\"updated_at\":\"@TODAY@\",\"last_proof\":\"verified\"},{\"id\":\"@INCOGNITO_THREAD@\",\"title\":\"Compare SQLite WAL checkpoint modes\",\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"pinned\":false,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@YESTERDAY@\",\"updated_at\":\"@YESTERDAY@\",\"last_proof\":\"gateway_only\"}],\"next_cursor\":null}";

    private const string TeeDetailTemplate =
        "{\"_sample\":\"hand-written\",\"thread\":{\"id\":\"@TEE_THREAD@\",\"title\":\"Audit webhook idempotency handler\",\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"pinned\":true,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@TODAY@\",\"updated_at\":\"@TODAY@\",\"last_proof\":\"verified\"},\"messages\":[{\"id\":\"00000000-0000-4000-8000-000000000201\",\"seq\":1,\"role\":\"user\",\"content\":\"Check webhook_handler.rs for idempotency race conditions.\",\"model_id\":null,\"tier\":null,\"status\":\"complete\",\"error_label\":null,\"created_at\":\"@TODAY@\",\"attachments\":[{\"id\":\"00000000-0000-4000-8000-000000000301\",\"display_name\":\"webhook_handler.rs\",\"media_type\":\"text/plain\",\"byte_len\":1420,\"content_sha256\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}],\"receipt_summary\":null},{\"id\":\"@TEE_MESSAGE@\",\"seq\":2,\"role\":\"assistant\",\"content\":\"Insert the idempotency key inside the same transaction using INSERT OR IGNORE:\\n\\n```rust\\nlet inserted = tx.execute(\\n    'INSERT OR IGNORE INTO processed_events (id) VALUES (?1)',\\n    [event_id],\\n)?;\\nif inserted == 0 {\\n    return Ok(());\\n}\\n```\",\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"status\":\"complete\",\"error_label\":null,\"created_at\":\"@TODAY@\",\"attachments\":[],\"receipt_summary\":{\"proof\":\"verified\",\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"priced_micros\":1840,\"input_tokens\":412,\"output_tokens\":136}}]}";

    private const string IncognitoDetailTemplate =
        "{\"_sample\":\"hand-written\",\"thread\":{\"id\":\"@INCOGNITO_THREAD@\",\"title\":\"Compare SQLite WAL checkpoint modes\",\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"pinned\":false,\"collect_trace\":false,\"temporary\":false,\"message_count\":2,\"created_at\":\"@YESTERDAY@\",\"updated_at\":\"@YESTERDAY@\",\"last_proof\":\"gateway_only\"},\"messages\":[{\"id\":\"00000000-0000-4000-8000-000000000203\",\"seq\":1,\"role\":\"user\",\"content\":\"Summarize PASSIVE versus TRUNCATE checkpoints in SQLite WAL.\",\"model_id\":null,\"tier\":null,\"status\":\"complete\",\"error_label\":null,\"created_at\":\"@YESTERDAY@\",\"attachments\":[],\"receipt_summary\":null},{\"id\":\"@INCOGNITO_MESSAGE@\",\"seq\":2,\"role\":\"assistant\",\"content\":\"PASSIVE checkpoints frames without blocking readers; TRUNCATE waits for readers and resets the WAL file to zero bytes.\",\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"status\":\"complete\",\"error_label\":null,\"created_at\":\"@YESTERDAY@\",\"attachments\":[],\"receipt_summary\":{\"proof\":\"gateway_only\",\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"priced_micros\":2400,\"input_tokens\":84,\"output_tokens\":38}}]}";

    private const string TeeReceiptTemplate =
        "{\"_sample\":\"hand-written\",\"found\":true,\"receipt\":{\"message_id\":\"@TEE_MESSAGE@\",\"chat_id\":\"chatcmpl-sample-tee-01\",\"ledger_row_id\":281474976710657,\"model_id\":\"Qwen/Qwen3.8-27B\",\"tier\":\"near_ai\",\"proof\":\"verified\",\"signature_kind\":\"provider_tee\",\"signing_algo\":\"ed25519\",\"signing_address\":\"0xSAMPLE0000000000000000000000000000000101\",\"quote_sha256\":\"a9f3c1e8b4d2076f5123456789abcdef0123456789abcdef0123456789abcdef\",\"mrtd\":\"4b8e2f0a19c7d361e804f2a5b6c7d8e9f0123456789abcdef0123456789abcd1\",\"request_sha256\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"response_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\",\"input_tokens\":412,\"output_tokens\":136,\"priced_micros\":1840,\"verified_at\":\"@VERIFIED_AT@\"}}";

    private const string IncognitoReceiptTemplate =
        "{\"_sample\":\"hand-written\",\"found\":true,\"receipt\":{\"message_id\":\"@INCOGNITO_MESSAGE@\",\"chat_id\":\"chatcmpl-sample-incog-02\",\"ledger_row_id\":281474976710658,\"model_id\":\"openai/gpt-6-sol\",\"tier\":\"incognito\",\"proof\":\"gateway_only\",\"signature_kind\":\"gateway\",\"signing_algo\":\"ed25519\",\"signing_address\":\"0xSAMPLE0000000000000000000000000000000102\",\"quote_sha256\":null,\"mrtd\":null,\"request_sha256\":\"3333333333333333333333333333333333333333333333333333333333333333\",\"response_sha256\":\"4444444444444444444444444444444444444444444444444444444444444444\",\"input_tokens\":84,\"output_tokens\":38,\"priced_micros\":2400,\"verified_at\":null}}";

    /// <summary>Fills a template's ids and instants.</summary>
    private static string Fill(string template, DateTimeOffset now) => template
        .Replace("@TEE_THREAD@", ThreadTeeId, StringComparison.Ordinal)
        .Replace("@INCOGNITO_THREAD@", ThreadIncognitoId, StringComparison.Ordinal)
        .Replace("@TEE_MESSAGE@", MessageTeeId, StringComparison.Ordinal)
        .Replace("@INCOGNITO_MESSAGE@", MessageIncognitoId, StringComparison.Ordinal)
        .Replace("@TODAY@", Today(now), StringComparison.Ordinal)
        .Replace("@YESTERDAY@", Yesterday(now), StringComparison.Ordinal)
        .Replace("@VERIFIED_AT@", Iso(now.AddSeconds(-595)), StringComparison.Ordinal);

    private static string TeeSummary(DateTimeOffset now) => Fill(TeeSummaryTemplate, now);

    private static string IncognitoSummary(DateTimeOffset now) => Fill(IncognitoSummaryTemplate, now);

    /// <summary><c>chatThreads</c> (the Mac sample data, DataContract:418-425).</summary>
    public static string Threads(bool empty, DateTimeOffset now) =>
        empty
            ? "{\"_sample\":\"hand-written\",\"threads\":[],\"next_cursor\":null}"
            : Fill(ThreadsTemplate, now);

    /// <summary><c>chatThreadDetail</c> (the Mac sample data, DataContract:427-439); null for an unknown thread.</summary>
    public static string? ThreadDetail(string? threadId, bool empty, DateTimeOffset now)
    {
        if (empty)
        {
            return null;
        }

        return threadId switch
        {
            ThreadTeeId => Fill(TeeDetailTemplate, now),
            ThreadIncognitoId => Fill(IncognitoDetailTemplate, now),
            _ => null,
        };
    }

    /// <summary><c>chatReceipt</c> (the Mac sample data, DataContract:441-456).</summary>
    public static string Receipt(string? messageId, bool empty, DateTimeOffset now)
    {
        const string notFound = "{\"_sample\":\"hand-written\",\"found\":false,\"receipt\":null}";
        if (empty)
        {
            return notFound;
        }

        return messageId switch
        {
            MessageTeeId => Fill(TeeReceiptTemplate, now),
            MessageIncognitoId => Fill(IncognitoReceiptTemplate, now),
            _ => notFound,
        };
    }

    // ---- The writes, answered and forgotten ---------------------------------

    private static bool Seeded(string? threadId) => threadId is ThreadTeeId or ThreadIncognitoId;

    /// <summary>The Mac's model resolution (the Mac sample client, DataContract:613-627).</summary>
    private static (string Id, string Tier)? Resolve(string? requested)
    {
        using JsonDocument catalog = JsonDocument.Parse(Models);
        string? wanted = requested ?? catalog.RootElement.GetProperty("default").GetString();
        foreach (JsonElement model in catalog.RootElement.GetProperty("models").EnumerateArray())
        {
            if (model.GetProperty("id").GetString() == wanted)
            {
                return (wanted!, model.GetProperty("tier").GetString()!);
            }
        }

        return null;
    }

    private static (string?, string?, string) Create(JsonObject p, DateTimeOffset now)
    {
        bool temporary = Bool(p, "temporary") ?? false;
        bool collect = Bool(p, "collect_trace") ?? false;
        if (temporary && collect)
        {
            return (null, "chat-temporary-cannot-collect", "bad_params");
        }

        if (Resolve(Str(p, "model_id")) is not { } model)
        {
            return (null, "chat-model-unavailable", "unavailable");
        }

        string at = Iso(now);
        var thread = new JsonObject
        {
            ["id"] = CreatedThreadId,
            ["title"] = "Chat",
            ["model_id"] = model.Id,
            ["tier"] = model.Tier,
            ["pinned"] = false,
            ["collect_trace"] = collect,
            ["temporary"] = temporary,
            ["message_count"] = 0,
            ["created_at"] = at,
            ["updated_at"] = at,
            ["last_proof"] = null,
        };
        return (new JsonObject { ["_sample"] = "hand-written", ["thread"] = thread }.ToJsonString(), null, string.Empty);
    }

    private static (string?, string?, string) Update(JsonObject p, bool empty, DateTimeOffset now)
    {
        string? threadId = Str(p, "thread_id");
        string? summary = empty ? null : threadId switch
        {
            ThreadTeeId => TeeSummary(now),
            ThreadIncognitoId => IncognitoSummary(now),
            _ => null,
        };
        if (summary is null)
        {
            return (null, "chat-thread-not-found", "bad_params");
        }

        var thread = JsonNode.Parse(summary)!.AsObject();
        if (Str(p, "model_id") is { } modelId)
        {
            if (Resolve(modelId) is not { } model)
            {
                return (null, "chat-model-unavailable", "unavailable");
            }

            thread["model_id"] = model.Id;
            thread["tier"] = model.Tier;
        }

        if (Str(p, "title") is { } title)
        {
            thread["title"] = title;
        }

        if (Bool(p, "pinned") is { } pinned)
        {
            thread["pinned"] = pinned;
        }

        if (Bool(p, "collect_trace") is { } collect)
        {
            thread["collect_trace"] = collect;
        }

        return (new JsonObject { ["_sample"] = "hand-written", ["thread"] = thread }.ToJsonString(), null, string.Empty);
    }

    private static JsonObject Params(string paramsJson)
    {
        try
        {
            return JsonNode.Parse(string.IsNullOrEmpty(paramsJson) ? "{}" : paramsJson) as JsonObject ?? new JsonObject();
        }
        catch (JsonException)
        {
            return new JsonObject();
        }
    }

    private static string? Str(JsonObject p, string key) =>
        p[key] is JsonValue v && v.TryGetValue(out string? s) ? s : null;

    private static bool? Bool(JsonObject p, string key) =>
        p[key] is JsonValue v && v.TryGetValue(out bool b) ? b : null;
}
#endif
