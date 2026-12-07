using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// The Chat methods and opt-in events this shell uses, by name (checklist
/// F1). <see cref="All"/> is <c>CHAT_METHODS</c>
/// (crates/trace-commons-contributor/src/daemon/chat/mod.rs:61-71) in its
/// order; <see cref="OptInEvents"/> is <c>DaemonDataEvent.chatOptInEvents</c>
/// (DaemonDataClient.swift:524-531).
/// </summary>
public static class ChatMethods
{
    public const string ListModels = "chat_list_models";
    public const string ListThreads = "chat_list_threads";
    public const string GetThread = "chat_get_thread";
    public const string CreateThread = "chat_create_thread";
    public const string UpdateThread = "chat_update_thread";
    public const string SendMessage = "chat_send_message";
    public const string CancelStream = "chat_cancel_stream";
    public const string DeleteThread = "chat_delete_thread";
    public const string GetReceipt = "chat_get_receipt";

    public const string StreamDelta = "chat_stream_delta";
    public const string StreamDone = "chat_stream_done";
    public const string StreamError = "chat_stream_error";
    public const string ReceiptUpdated = "chat_receipt_updated";
    public const string ThreadsChanged = "chat_threads_changed";

    public static readonly IReadOnlyList<string> All = new[]
    {
        ListModels, ListThreads, GetThread, CreateThread, UpdateThread, SendMessage, CancelStream, DeleteThread, GetReceipt,
    };

    public static readonly IReadOnlyList<string> OptInEvents = new[]
    {
        StreamDelta, StreamDone, StreamError, ReceiptUpdated, ThreadsChanged,
    };
}

/// <summary>
/// The params each Chat method sends, exactly as <c>LiveDaemonClient</c>
/// builds them (LiveDaemonClient.swift:435-512): optional keys are left out
/// when unset, <c>cache_only</c> is sent only when true, <c>attachments</c>
/// only when there are some, and keys are sorted (<c>encode</c>,
/// :648-652, <c>.sortedKeys</c>). No params is <c>{}</c>. The daemon denies
/// unknown keys (<c>#[serde(deny_unknown_fields)]</c>), so a stray key here
/// would be a refused call.
/// </summary>
public static class ChatRequests
{
    public static string ListModels(bool cacheOnly) =>
        Encode(cacheOnly ? new() { ["cache_only"] = true } : new());

    public static string ListThreads(string? query, int? limit, string? cursor)
    {
        var p = new SortedDictionary<string, object?>(StringComparer.Ordinal);
        if (query is not null) p["query"] = query;
        if (limit is { } l) p["limit"] = l;
        if (cursor is not null) p["cursor"] = cursor;
        return Encode(p);
    }

    public static string GetThread(string threadId) => Encode(new() { ["thread_id"] = threadId });

    public static string CreateThread(string? modelId, bool temporary, bool collectTrace)
    {
        var p = new SortedDictionary<string, object?>(StringComparer.Ordinal)
        {
            ["temporary"] = temporary,
            ["collect_trace"] = collectTrace,
        };
        if (modelId is not null) p["model_id"] = modelId;
        return Encode(p);
    }

    public static string UpdateThread(string threadId, string? title, string? modelId, bool? pinned, bool? collectTrace)
    {
        var p = new SortedDictionary<string, object?>(StringComparer.Ordinal) { ["thread_id"] = threadId };
        if (title is not null) p["title"] = title;
        if (modelId is not null) p["model_id"] = modelId;
        if (pinned is { } pin) p["pinned"] = pin;
        if (collectTrace is { } collect) p["collect_trace"] = collect;
        return Encode(p);
    }

    public static string SendMessage(
        string? threadId, string? modelId, bool? temporary, bool? collectTrace, string content,
        IReadOnlyList<ChatAttachmentInput> attachments, string? regenerateMessageId)
    {
        var p = new SortedDictionary<string, object?>(StringComparer.Ordinal) { ["content"] = content };
        if (threadId is not null) p["thread_id"] = threadId;
        if (modelId is not null) p["model_id"] = modelId;
        if (temporary is { } temp) p["temporary"] = temp;
        if (collectTrace is { } collect) p["collect_trace"] = collect;
        if (attachments.Count > 0)
        {
            p["attachments"] = attachments.Select(a =>
            {
                var item = new SortedDictionary<string, object?>(StringComparer.Ordinal)
                {
                    ["display_name"] = a.DisplayName,
                    ["media_type"] = a.MediaType,
                };
                if (a.ContentText is not null) item["content_text"] = a.ContentText;
                if (a.Path is not null) item["path"] = a.Path;
                return (object?)item;
            }).ToList();
        }

        if (regenerateMessageId is not null) p["regenerate_message_id"] = regenerateMessageId;
        return Encode(p);
    }

    public static string CancelStream(string streamId) => Encode(new() { ["stream_id"] = streamId });

    public static string DeleteThread(string threadId) => Encode(new() { ["thread_id"] = threadId });

    public static string GetReceipt(string messageId) => Encode(new() { ["message_id"] = messageId });

    private static readonly JsonWriterOptions WriterOptions = new()
    {
        // Text stays as typed rather than \u-escaped; the daemon reads either.
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    private static string Encode(SortedDictionary<string, object?> p)
    {
        if (p.Count == 0)
        {
            return "{}";
        }

        using var stream = new MemoryStream();
        using (var writer = new Utf8JsonWriter(stream, WriterOptions))
        {
            Write(writer, p);
        }

        return Encoding.UTF8.GetString(stream.ToArray());
    }

    private static void Write(Utf8JsonWriter writer, object? value)
    {
        switch (value)
        {
            case null:
                writer.WriteNullValue();
                break;
            case string s:
                writer.WriteStringValue(s);
                break;
            case bool b:
                writer.WriteBooleanValue(b);
                break;
            case int i:
                writer.WriteNumberValue(i);
                break;
            case SortedDictionary<string, object?> o:
                writer.WriteStartObject();
                foreach (KeyValuePair<string, object?> pair in o)
                {
                    writer.WritePropertyName(pair.Key);
                    Write(writer, pair.Value);
                }

                writer.WriteEndObject();
                break;
            case IEnumerable<object?> list:
                writer.WriteStartArray();
                foreach (object? item in list)
                {
                    Write(writer, item);
                }

                writer.WriteEndArray();
                break;
            default:
                throw new ArgumentException("unsupported params value", nameof(value));
        }
    }
}
