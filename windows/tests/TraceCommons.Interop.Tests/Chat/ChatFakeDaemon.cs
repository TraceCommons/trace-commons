using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Chat;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// A Chat daemon for the store's tests, standing where the Mac's tests use
/// SampleDaemonClient (SampleDaemonClient.swift:629-1037): seeded with the
/// sample threads, it keeps threads and messages, answers the nine methods
/// as the daemon does, and emits nothing on its own. A test drives the
/// stream by handing the store the events this builds, or by finishing the
/// turn here with none, as a lost event stream would.
/// </summary>
internal sealed class ChatFakeDaemon
{
    private readonly Dictionary<string, JsonObject> _threads = new(StringComparer.Ordinal);
    private readonly Dictionary<string, List<JsonObject>> _messages = new(StringComparer.Ordinal);
    private readonly Dictionary<string, string> _activeStreams = new(StringComparer.Ordinal); // stream id -> assistant message id
    private int _next;

    public ChatFakeDaemon(DateTimeOffset now)
    {
        Now = now;
        foreach (string id in new[] { SampleChat.ThreadTeeId, SampleChat.ThreadIncognitoId })
        {
            JsonObject detail = JsonNode.Parse(SampleChat.ThreadDetail(id, false, now)!)!.AsObject();
            _threads[id] = detail["thread"]!.AsObject().DeepClone().AsObject();
            _messages[id] = detail["messages"]!.AsArray().Select(m => m!.DeepClone().AsObject()).ToList();
        }
    }

    public DateTimeOffset Now { get; set; }

    public List<(string Method, string Params)> Calls { get; } = new();

    /// <summary>While set, chat_send_message waits on this before answering.</summary>
    public TaskCompletionSource? HoldSends { get; set; }

    /// <summary>While set, chat_resolve_tool_call waits on this before answering.</summary>
    public TaskCompletionSource? HoldResolves { get; set; }

    /// <summary>Methods refused with the given label.</summary>
    public Dictionary<string, (string Code, string Label)> Refusals { get; } = new(StringComparer.Ordinal);

    public int CallsTo(string method) => Calls.Count(c => c.Method == method);

    public bool HasThread(string id) => _threads.ContainsKey(id);

    public DaemonCall Call => CallAsync;

    private async Task<DaemonResponse> CallAsync(string method, string paramsJson)
    {
        Calls.Add((method, paramsJson));
        JsonObject p = JsonNode.Parse(paramsJson)!.AsObject();
        if (Refusals.TryGetValue(method, out (string Code, string Label) refusal))
        {
            return Error(refusal.Code, refusal.Label);
        }

        if (method == ChatMethods.SendMessage && HoldSends is { } hold)
        {
            await hold.Task.ConfigureAwait(false);
        }

        if (method == ChatMethods.ResolveToolCall && HoldResolves is { } holdResolve)
        {
            await holdResolve.Task.ConfigureAwait(false);
        }

        return method switch
        {
            ChatMethods.ListModels => Result(SampleChat.Models),
            ChatMethods.ListThreads => Result(new JsonObject
            {
                ["threads"] = new JsonArray(_threads.Values.Where(t => !(bool)t["temporary"]!).Select(t => (JsonNode)t.DeepClone()).ToArray()),
                ["next_cursor"] = null,
            }.ToJsonString()),
            ChatMethods.GetThread => Thread((string)p["thread_id"]!),
            ChatMethods.CreateThread => Result(new JsonObject { ["thread"] = _threads[NewThread(p)].DeepClone() }.ToJsonString()),
            ChatMethods.UpdateThread => Update(p),
            ChatMethods.SendMessage => Send(p),
            ChatMethods.CancelStream => Result("{\"cancelled\":" + (_activeStreams.Remove((string)p["stream_id"]!) ? "true" : "false") + "}"),
            ChatMethods.DeleteThread => Result("{\"deleted\":" + (Delete((string)p["thread_id"]!) ? "true" : "false") + "}"),
            ChatMethods.GetReceipt => Result(Receipt((string)p["message_id"]!)),
            ChatMethods.ListTools => Result("{\"groups\":[],\"model_supports_tools\":true,\"folders\":[]}"),
            ChatMethods.SetToolEnabled => Result("{\"enabled_tools\":[]}"),
            ChatMethods.ResolveToolCall => Result("{\"resolved\":true}"),
            ChatMethods.SetToolCredential => Result("{\"stored\":" + (p["value"] is null ? "false" : "true") + "}"),
            "get_settings" => Result(Settings()),
            "set_settings" => PatchFolders(p),
            _ => Error("unknown_method", "unknown_method"),
        };
    }

    private readonly List<JsonObject> _toolFolders = new();

    private string Settings() =>
        new JsonObject { ["chat_tool_folders"] = new JsonArray(_toolFolders.Select(f => (JsonNode)f.DeepClone()).ToArray()) }.ToJsonString();

    private DaemonResponse PatchFolders(JsonObject p)
    {
        JsonObject patch = p["chat_tool_folders"]!.AsObject();
        if (patch["add"] is JsonObject add)
        {
            string path = (string)add["path"]!;
            _toolFolders.Add(new JsonObject
            {
                ["id"] = "f-" + (++_next), ["display_name"] = path[(path.LastIndexOf('/') + 1)..], ["path"] = path,
            });
        }

        if ((string?)patch["remove"] is { } id)
        {
            _toolFolders.RemoveAll(f => (string)f["id"]! == id);
        }

        return Result(Settings());
    }

    private static DaemonResponse Result(string json) => DaemonResponse.Parse("{\"id\":1,\"result\":" + json + "}");

    private static DaemonResponse Error(string code, string label) =>
        DaemonResponse.Parse(new JsonObject { ["id"] = 1, ["error"] = new JsonObject { ["code"] = code, ["message"] = label } }.ToJsonString());

    private DaemonResponse Thread(string id) =>
        _threads.TryGetValue(id, out JsonObject? thread)
            ? Result(new JsonObject
            {
                ["thread"] = thread.DeepClone(),
                ["messages"] = new JsonArray(_messages[id].Select(m => (JsonNode)m.DeepClone()).ToArray()),
            }.ToJsonString())
            : Error("bad_params", "chat-thread-not-found");

    private DaemonResponse Update(JsonObject p)
    {
        if (!_threads.TryGetValue((string)p["thread_id"]!, out JsonObject? thread))
        {
            return Error("bad_params", "chat-thread-not-found");
        }

        foreach (string key in new[] { "title", "model_id", "pinned", "collect_trace" })
        {
            if (p[key] is { } value)
            {
                thread[key] = value.DeepClone();
            }
        }

        return Result(new JsonObject { ["thread"] = thread.DeepClone() }.ToJsonString());
    }

    private bool Delete(string id)
    {
        _messages.Remove(id);
        return _threads.Remove(id);
    }

    private DaemonResponse Send(JsonObject p)
    {
        string at = SampleChat.Iso(Now);
        (string modelId, string tier) = Resolve(p);
        string threadId;
        if ((string?)p["thread_id"] is { } existing)
        {
            if (!_threads.ContainsKey(existing))
            {
                return Error("bad_params", "chat-thread-not-found");
            }

            threadId = existing;
        }
        else
        {
            threadId = NewThread(p);
        }

        List<JsonObject> messages = _messages[threadId];
        long seq = messages.Count + 1;
        string userId = "u-" + (++_next);
        if ((string?)p["regenerate_message_id"] is null)
        {
            messages.Add(Message(userId, seq++, "user", (string)p["content"]!, "complete", at, null, null));
        }

        string assistantId = "a-" + (++_next);
        messages.Add(Message(assistantId, seq, "assistant", string.Empty, "streaming", at, modelId, tier));
        string streamId = "s-" + (++_next);
        _activeStreams[streamId] = assistantId;
        return Result(new JsonObject
        {
            ["thread_id"] = threadId, ["user_message_id"] = userId, ["assistant_message_id"] = assistantId,
            ["stream_id"] = streamId, ["model_id"] = modelId, ["tier"] = tier,
        }.ToJsonString());
    }

    private static (string ModelId, string Tier) Resolve(JsonObject p)
    {
        string modelId = (string?)p["model_id"] ?? "Qwen/Qwen3.8-27B";
        return (modelId, modelId == "openai/gpt-6-sol" ? "incognito" : modelId == "moonshotai/kimi-k3" ? "external" : "near_ai");
    }

    private string NewThread(JsonObject p)
    {
        string at = SampleChat.Iso(Now);
        (string modelId, string tier) = Resolve(p);
        string threadId = "t-" + (++_next);
        _threads[threadId] = new JsonObject
        {
            ["id"] = threadId, ["title"] = "Chat", ["model_id"] = modelId, ["tier"] = tier, ["pinned"] = false,
            ["collect_trace"] = (bool?)p["collect_trace"] ?? false, ["temporary"] = (bool?)p["temporary"] ?? false,
            ["message_count"] = 0, ["created_at"] = at, ["updated_at"] = at,
        };
        _messages[threadId] = new List<JsonObject>();
        return threadId;
    }

    private static JsonObject Message(string id, long seq, string role, string content, string status, string at, string? model, string? tier) => new()
    {
        ["id"] = id, ["seq"] = seq, ["role"] = role, ["content"] = content, ["model_id"] = model, ["tier"] = tier,
        ["status"] = status, ["error_label"] = null, ["created_at"] = at, ["attachments"] = new JsonArray(),
    };

    private string Receipt(string messageId)
    {
        if (messageId is SampleChat.MessageTeeId or SampleChat.MessageIncognitoId)
        {
            return SampleChat.Receipt(messageId, false, Now);
        }

        JsonObject? message = _messages.Values.SelectMany(m => m).FirstOrDefault(m => (string)m["id"]! == messageId);
        if (message?["receipt_summary"] is not JsonObject summary)
        {
            return "{\"found\":false,\"receipt\":null}";
        }

        bool verified = (string)summary["proof"]! == "verified";
        return new JsonObject
        {
            ["found"] = true,
            ["receipt"] = new JsonObject
            {
                ["message_id"] = messageId, ["model_id"] = summary["model_id"]!.DeepClone(), ["tier"] = summary["tier"]!.DeepClone(),
                ["proof"] = summary["proof"]!.DeepClone(), ["quote_sha256"] = verified ? "q-" + messageId : null,
                ["mrtd"] = verified ? "m-" + messageId : null,
            },
        }.ToJsonString();
    }

    // ---- What a test does to the stream --------------------------------------

    public string StreamOf(string messageId) => _activeStreams.First(s => s.Value == messageId).Key;

    /// <summary>
    /// Finishes a turn here: the reply's text, status and proof land in the
    /// daemon's copy, and the done event that would announce it is returned
    /// for the test to deliver, or drop.
    /// </summary>
    public ChatEvent Finish(string threadId, string messageId, string content, string status = "complete", string proof = "verified")
    {
        JsonObject message = _messages[threadId].First(m => (string)m["id"]! == messageId);
        message["content"] = content;
        message["status"] = status;
        string model = (string)message["model_id"]!;
        string tier = (string)message["tier"]!;
        if (status == "complete")
        {
            message["receipt_summary"] = new JsonObject
            {
                ["proof"] = proof, ["model_id"] = model, ["tier"] = tier, ["priced_micros"] = 1840,
                ["input_tokens"] = 412, ["output_tokens"] = 136,
            };
        }

        string? stream = _activeStreams.FirstOrDefault(s => s.Value == messageId).Key;
        if (stream is not null)
        {
            _activeStreams.Remove(stream);
        }

        return new ChatEvent.Done(new ChatStreamDone(
            stream ?? "gone", threadId, messageId,
            status switch { "complete" => ChatMessageStatus.Complete, "cancelled" => ChatMessageStatus.Cancelled, _ => ChatMessageStatus.Error },
            model, tier, proof, 412, 136, 1840));
    }

    public static ChatEvent Delta(ChatSendAckIds ack, ulong seq, string text) =>
        new ChatEvent.Delta(new ChatStreamDelta(ack.StreamId, ack.ThreadId, ack.MessageId, seq, text));
}

/// <summary>The ids a send's acknowledgement carried, read back from the store.</summary>
internal readonly record struct ChatSendAckIds(string ThreadId, string MessageId, string StreamId);

/// <summary>A clock a test moves: fixed now, a chosen zone, and delays completed by hand.</summary>
internal sealed class ManualChatClock : IChatClock
{
    private readonly List<(TaskCompletionSource Done, CancellationToken Token)> _delays = new();

    public DateTimeOffset Now { get; set; } = new(2026, 12, 6, 15, 0, 0, TimeSpan.Zero);

    public TimeZoneInfo Zone { get; set; } = TimeZoneInfo.Utc;

    public List<TimeSpan> Requested { get; } = new();

    public Task Delay(TimeSpan delay, CancellationToken token)
    {
        Requested.Add(delay);
        var done = new TaskCompletionSource();
        token.Register(() => done.TrySetCanceled(token));
        _delays.Add((done, token));
        return done.Task;
    }

    /// <summary>Completes every pending delay that was not cancelled.</summary>
    public void Elapse()
    {
        foreach ((TaskCompletionSource done, CancellationToken token) in _delays.ToList())
        {
            if (!token.IsCancellationRequested)
            {
                done.TrySetResult();
            }
        }

        _delays.Clear();
    }
}

/// <summary>Chat's persisted choices, in memory, with every write recorded.</summary>
internal sealed class MemoryChatPreferences : IChatPreferences
{
    private string? _model;
    private bool _sidebar = true;

    public List<string> Writes { get; } = new();

    public string? SelectedModelId
    {
        get => _model;
        set
        {
            Writes.Add(nameof(SelectedModelId));
            _model = value;
        }
    }

    public bool SidebarShown
    {
        get => _sidebar;
        set
        {
            Writes.Add(nameof(SidebarShown));
            _sidebar = value;
        }
    }
}
