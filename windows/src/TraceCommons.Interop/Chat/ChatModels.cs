using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace TraceCommons.Interop.Chat;

// The Gateway Chat wire models, ported from
// macos/Sources/TCShellCore/DataContract/ChatModels.swift:5-689.
//
// Decoding is by hand, field by field, so that it fails where Swift's
// synthesized Codable fails: a missing or null required key, a value of the
// wrong type, or an unknown message status rejects the whole reply. A
// System.Text.Json default would instead fill a missing stream_id with null
// and let a broken ack through as a send.

/// <summary>A reply did not have the shape the Mac decodes.</summary>
public sealed class ChatDecodeException : Exception
{
    public ChatDecodeException(string path)
        : base("chat-undecodable:" + path)
    {
        Path = path;
    }

    /// <summary>Where decoding stopped: keys only, never a value.</summary>
    public string Path { get; }
}

/// <summary>A single model of <c>chat_list_models</c> (ChatModels.swift:7-45).</summary>
public sealed record ChatModel(string Id, string? Name = null, string? Tier = null, long? ContextLength = null, long? MaxOutputLength = null)
{
    /// <summary>The name NEAR AI gave, or the id when it gave none (:36-39).</summary>
    public string DisplayName => string.IsNullOrEmpty(Name) ? Id : Name;

    /// <summary>The wire tier, <c>"unknown"</c> when absent (:42-44).</summary>
    public string TierLabel => Tier ?? "unknown";

    internal static ChatModel Decode(JsonElement e, string path) => ChatJson.Checked(e, path, () => new ChatModel(
        ChatJson.Str(e, "id", path),
        ChatJson.OptStr(e, "name", path),
        ChatJson.OptStr(e, "tier", path),
        ChatJson.OptI64(e, "context_length", path),
        ChatJson.OptI64(e, "max_output_length", path)));
}

/// <summary><c>chat_list_models</c> (ChatModels.swift:48-87).</summary>
public sealed record ChatModelCatalog(
    IReadOnlyList<ChatModel> Models,
    string? Default,
    IReadOnlyList<string> TierOrder,
    IReadOnlyList<string> Favorites,
    IReadOnlyDictionary<string, ulong> DeploymentVerifiedAtUnix)
{
    public static ChatModelCatalog Decode(JsonElement e)
    {
        const string path = "catalog";
        ChatJson.Object(e, path);
        return new ChatModelCatalog(
            ChatJson.Array(e, "models", path, ChatModel.Decode),
            ChatJson.OptStr(e, "default", path),
            ChatJson.OptStrings(e, "tier_order", path) ?? Array.Empty<string>(),
            ChatJson.OptStrings(e, "favorites", path) ?? Array.Empty<string>(),
            ChatJson.OptU64Map(e, "deployment_verified_at_unix", path) ?? new Dictionary<string, ulong>(StringComparer.Ordinal));
    }
}

/// <summary>A message's lifecycle (ChatModels.swift:90-95). Any other wire value fails the decode, as in Swift.</summary>
public enum ChatMessageStatus
{
    Streaming,
    Complete,
    Cancelled,
    Error,
}

/// <summary>A persisted or temporary thread (ChatModels.swift:98-150).</summary>
public sealed record ChatThreadSummary(
    string Id,
    string Title,
    string ModelId,
    string Tier,
    bool Pinned,
    bool CollectTrace,
    bool Temporary,
    int MessageCount,
    DateTimeOffset CreatedAt,
    DateTimeOffset UpdatedAt,
    string? LastProof = null,
    IReadOnlyList<string>? EnabledTools = null)
{
    public ProofLabel? LastProofLabel => LastProof is null ? null : InferenceLedger.ParseProof(LastProof) ?? ProofLabel.Unrecorded;

    public IReadOnlyList<string> ActiveEnabledTools => EnabledTools ?? Array.Empty<string>();

    internal static ChatThreadSummary Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatThreadSummary(
            ChatJson.Str(e, "id", path),
            ChatJson.Str(e, "title", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.Str(e, "tier", path),
            ChatJson.Bool(e, "pinned", path),
            ChatJson.Bool(e, "collect_trace", path),
            ChatJson.Bool(e, "temporary", path),
            ChatJson.I32(e, "message_count", path),
            ChatJson.Date(e, "created_at", path),
            ChatJson.Date(e, "updated_at", path),
            ChatJson.OptStr(e, "last_proof", path),
            ChatJson.OptStrings(e, "enabled_tools", path) ?? Array.Empty<string>());
    }
}

/// <summary><c>chat_list_threads</c> (ChatModels.swift:153-166).</summary>
public sealed record ChatThreadList(IReadOnlyList<ChatThreadSummary> Threads, string? NextCursor)
{
    public static ChatThreadList Decode(JsonElement e)
    {
        const string path = "threads";
        ChatJson.Object(e, path);
        return new ChatThreadList(
            ChatJson.Array(e, "threads", path, ChatThreadSummary.Decode),
            ChatJson.OptStr(e, "next_cursor", path));
    }
}

/// <summary>Attachment metadata on a message (ChatModels.swift:169-197).</summary>
public sealed record ChatAttachment(string Id, string DisplayName, string MediaType, long ByteLen, string? ContentSha256 = null)
{
    internal static ChatAttachment Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatAttachment(
            ChatJson.Str(e, "id", path),
            ChatJson.Str(e, "display_name", path),
            ChatJson.Str(e, "media_type", path),
            ChatJson.I64(e, "byte_len", path),
            ChatJson.OptStr(e, "content_sha256", path));
    }
}

/// <summary>An outbound attachment (ChatModels.swift:200-234): <c>content_text</c> and <c>path</c> are sent only when set.</summary>
public sealed record ChatAttachmentInput(string DisplayName, string MediaType, string? ContentText = null, string? Path = null);

/// <summary>The receipt summary on an assistant message (ChatModels.swift:237-276).</summary>
public sealed record ChatReceiptSummary(
    string Proof, string ModelId, string Tier, long? PricedMicros = null, long? InputTokens = null, long? OutputTokens = null)
{
    public ProofLabel ProofLabel => InferenceLedger.ParseProof(Proof) ?? ProofLabel.Unrecorded;

    /// <summary>Verified, and on a TEE tier: never for incognito or an unknown tier (:273-275).</summary>
    public bool IsVerifiedTee => ProofLabel == ProofLabel.Verified && Tier is "near_ai" or "external";

    internal static ChatReceiptSummary Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatReceiptSummary(
            ChatJson.Str(e, "proof", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.Str(e, "tier", path),
            ChatJson.OptI64(e, "priced_micros", path),
            ChatJson.OptI64(e, "input_tokens", path),
            ChatJson.OptI64(e, "output_tokens", path));
    }
}

/// <summary>One user or assistant turn (ChatModels.swift:279-340).</summary>
public sealed record ChatMessage(
    string Id,
    long Seq,
    string Role,
    string Content,
    string? ModelId,
    string? Tier,
    ChatMessageStatus Status,
    string? ErrorLabel,
    DateTimeOffset CreatedAt,
    IReadOnlyList<ChatAttachment> Attachments,
    ChatReceiptSummary? ReceiptSummary = null,
    string? TurnId = null,
    IReadOnlyList<ChatToolCallView>? ToolCalls = null,
    ChatToolResultView? Tool = null,
    bool ContentTruncated = false,
    long? ContentTotalBytes = null)
{
    internal static ChatMessage Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatMessage(
            ChatJson.Str(e, "id", path),
            ChatJson.I64(e, "seq", path),
            ChatJson.Str(e, "role", path),
            ChatJson.Str(e, "content", path),
            ChatJson.OptStr(e, "model_id", path),
            ChatJson.OptStr(e, "tier", path),
            ChatJson.Status(e, "status", path),
            ChatJson.OptStr(e, "error_label", path),
            ChatJson.Date(e, "created_at", path),
            ChatJson.OptArray(e, "attachments", path, ChatAttachment.Decode) ?? Array.Empty<ChatAttachment>(),
            ChatJson.OptObject(e, "receipt_summary", path, ChatReceiptSummary.Decode),
            ChatJson.OptStr(e, "turn_id", path),
            ChatJson.OptArray(e, "tool_calls", path, ChatToolCallView.Decode),
            ChatJson.OptObject(e, "tool", path, ChatToolResultView.Decode),
            ChatJson.OptBool(e, "content_truncated", path) ?? false,
            ChatJson.OptI64(e, "content_total_bytes", path));
    }
}

/// <summary>
/// The versions a regenerated part of the thread keeps:
/// <paramref name="MessageId"/> is the part's first message as shown, and
/// <paramref name="Index"/> is 1-based.
/// </summary>
public sealed record ChatMessageVersion(string MessageId, int Index, int Count)
{
    internal static ChatMessageVersion Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatMessageVersion(
            ChatJson.Str(e, "message_id", path),
            ChatJson.I32(e, "index", path),
            ChatJson.I32(e, "count", path));
    }
}

/// <summary>A piece of one message's text; <paramref name="NextOffset"/> is null on the last.</summary>
public sealed record ChatMessagePage(string Chunk, long Offset, long? NextOffset, long TotalBytes)
{
    public static ChatMessagePage Decode(JsonElement e)
    {
        const string path = "message_page";
        ChatJson.Object(e, path);
        return new ChatMessagePage(
            ChatJson.Str(e, "chunk", path),
            ChatJson.I64(e, "offset", path),
            ChatJson.OptI64(e, "next_offset", path),
            ChatJson.I64(e, "total_bytes", path));
    }
}

/// <summary>
/// <c>chat_get_thread</c> (ChatModels.swift:343-351).
/// <paramref name="MessagesOmitted"/> counts the older messages this reply
/// left out; <see cref="ChatDaemonClient.GetWholeThreadAsync"/> fetches them.
/// </summary>
public sealed record ChatThread(
    ChatThreadSummary Thread, IReadOnlyList<ChatMessage> Messages, IReadOnlyList<ChatMessageVersion> Versions, long MessagesOmitted = 0)
{
    public static ChatThread Decode(JsonElement e)
    {
        const string path = "thread";
        ChatJson.Object(e, path);
        return new ChatThread(
            ChatJson.Required(e, "thread", path, ChatThreadSummary.Decode),
            ChatJson.Array(e, "messages", path, ChatMessage.Decode),
            ChatJson.OptArray(e, "versions", path, ChatMessageVersion.Decode) ?? Array.Empty<ChatMessageVersion>(),
            ChatJson.OptI64(e, "messages_omitted", path) ?? 0);
    }

    /// <summary>The <c>{thread}</c> envelope of <c>chat_create_thread</c> and <c>chat_update_thread</c> (:354-356).</summary>
    public static ChatThreadSummary DecodeEnvelope(JsonElement e)
    {
        const string path = "envelope";
        ChatJson.Object(e, path);
        return ChatJson.Required(e, "thread", path, ChatThreadSummary.Decode);
    }
}

/// <summary><c>chat_send_message</c>'s acknowledgement (ChatModels.swift:359-391).</summary>
public sealed record ChatSendAck(
    string ThreadId, string UserMessageId, string AssistantMessageId, string StreamId, string ModelId, string Tier)
{
    public static ChatSendAck Decode(JsonElement e)
    {
        const string path = "ack";
        ChatJson.Object(e, path);
        return new ChatSendAck(
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "user_message_id", path),
            ChatJson.Str(e, "assistant_message_id", path),
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.Str(e, "tier", path));
    }
}

/// <summary>The full receipt of <c>chat_get_receipt</c> (ChatModels.swift:412-505).</summary>
public sealed record ChatReceipt(
    string MessageId,
    string ModelId,
    string Tier,
    string Proof,
    string? ChatId = null,
    long? LedgerRowId = null,
    string? SignatureKind = null,
    string? SigningAlgo = null,
    string? SigningAddress = null,
    string? QuoteSha256 = null,
    string? Mrtd = null,
    string? RequestSha256 = null,
    string? ResponseSha256 = null,
    long? InputTokens = null,
    long? OutputTokens = null,
    long? PricedMicros = null,
    DateTimeOffset? VerifiedAt = null)
{
    public ProofLabel ProofLabel => InferenceLedger.ParseProof(Proof) ?? ProofLabel.Unrecorded;

    /// <summary>A locally verified provider TEE quote, on a TEE tier only (:492-494).</summary>
    public bool IsVerifiedTee => ProofLabel == ProofLabel.Verified && Tier is "near_ai" or "external";

    /// <summary>The quote hash only when the proof is verified (:497-499).</summary>
    public string? VerifiedQuoteSha256 => ProofLabel == ProofLabel.Verified ? QuoteSha256 : null;

    /// <summary>The MRTD only when the proof is verified (:502-504).</summary>
    public string? VerifiedMrtd => ProofLabel == ProofLabel.Verified ? Mrtd : null;

    internal static ChatReceipt Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatReceipt(
            ChatJson.Str(e, "message_id", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.Str(e, "tier", path),
            ChatJson.Str(e, "proof", path),
            ChatJson.OptStr(e, "chat_id", path),
            ChatJson.OptI64(e, "ledger_row_id", path),
            ChatJson.OptStr(e, "signature_kind", path),
            ChatJson.OptStr(e, "signing_algo", path),
            ChatJson.OptStr(e, "signing_address", path),
            ChatJson.OptStr(e, "quote_sha256", path),
            ChatJson.OptStr(e, "mrtd", path),
            ChatJson.OptStr(e, "request_sha256", path),
            ChatJson.OptStr(e, "response_sha256", path),
            ChatJson.OptI64(e, "input_tokens", path),
            ChatJson.OptI64(e, "output_tokens", path),
            ChatJson.OptI64(e, "priced_micros", path),
            ChatJson.OptDate(e, "verified_at", path));
    }
}

/// <summary><c>chat_get_receipt</c> (ChatModels.swift:508-516).</summary>
public sealed record ChatReceiptLookup(bool Found, ChatReceipt? Receipt, IReadOnlyList<ChatReceipt>? EarlierRounds = null)
{
    public static ChatReceiptLookup Decode(JsonElement e)
    {
        const string path = "receipt_lookup";
        ChatJson.Object(e, path);
        return new ChatReceiptLookup(
            ChatJson.Bool(e, "found", path),
            ChatJson.OptObject(e, "receipt", path, ChatReceipt.Decode),
            ChatJson.OptArray(e, "earlier_rounds", path, ChatReceipt.Decode));
    }
}

/// <summary><c>chat_stream_delta</c> (ChatModels.swift:521-542).</summary>
public sealed record ChatStreamDelta(string StreamId, string ThreadId, string MessageId, ulong Seq, string Delta)
{
    public static ChatStreamDelta Decode(JsonElement e)
    {
        const string path = "chat_stream_delta";
        ChatJson.Object(e, path);
        return new ChatStreamDelta(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "message_id", path),
            ChatJson.U64(e, "seq", path),
            ChatJson.Str(e, "delta", path));
    }
}

/// <summary>
/// <c>chat_stream_done</c> (ChatModels.swift:545-595).
/// <paramref name="Restored"/>: a regenerated reply did not complete and the
/// service put the earlier version back.
/// </summary>
public sealed record ChatStreamDone(
    string StreamId, string ThreadId, string MessageId, ChatMessageStatus Status, string ModelId, string Tier, string Proof,
    long? InputTokens = null, long? OutputTokens = null, long? PricedMicros = null, bool Restored = false)
{
    public ProofLabel ProofLabel => InferenceLedger.ParseProof(Proof) ?? ProofLabel.Unrecorded;

    public static ChatStreamDone Decode(JsonElement e)
    {
        const string path = "chat_stream_done";
        ChatJson.Object(e, path);
        return new ChatStreamDone(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "message_id", path),
            ChatJson.Status(e, "status", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.Str(e, "tier", path),
            ChatJson.Str(e, "proof", path),
            ChatJson.OptI64(e, "input_tokens", path),
            ChatJson.OptI64(e, "output_tokens", path),
            ChatJson.OptI64(e, "priced_micros", path),
            ChatJson.OptBool(e, "restored", path) ?? false);
    }
}

/// <summary><c>chat_stream_error</c> (ChatModels.swift:598-617). <paramref name="Restored"/> as in <see cref="ChatStreamDone"/>.</summary>
public sealed record ChatStreamError(string StreamId, string ThreadId, string MessageId, string ErrorLabel, bool Restored = false)
{
    public static ChatStreamError Decode(JsonElement e)
    {
        const string path = "chat_stream_error";
        ChatJson.Object(e, path);
        return new ChatStreamError(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "message_id", path),
            ChatJson.Str(e, "error_label", path),
            ChatJson.OptBool(e, "restored", path) ?? false);
    }
}

/// <summary><c>chat_receipt_updated</c> (ChatModels.swift:620-672).</summary>
public sealed record ChatReceiptUpdated(
    string ThreadId, string MessageId, string Proof, string Tier, string ModelId,
    long? LedgerRowId = null, string? QuoteSha256 = null, string? Mrtd = null)
{
    public ProofLabel ProofLabel => InferenceLedger.ParseProof(Proof) ?? ProofLabel.Unrecorded;

    public string? VerifiedQuoteSha256 => ProofLabel == ProofLabel.Verified ? QuoteSha256 : null;

    public string? VerifiedMrtd => ProofLabel == ProofLabel.Verified ? Mrtd : null;

    public static ChatReceiptUpdated Decode(JsonElement e)
    {
        const string path = "chat_receipt_updated";
        ChatJson.Object(e, path);
        return new ChatReceiptUpdated(
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "message_id", path),
            ChatJson.Str(e, "proof", path),
            ChatJson.Str(e, "tier", path),
            ChatJson.Str(e, "model_id", path),
            ChatJson.OptI64(e, "ledger_row_id", path),
            ChatJson.OptStr(e, "quote_sha256", path),
            ChatJson.OptStr(e, "mrtd", path));
    }
}

/// <summary><c>chat_threads_changed</c> (ChatModels.swift:675-688).</summary>
public sealed record ChatThreadsChanged(string ThreadId, string Reason)
{
    public static ChatThreadsChanged Decode(JsonElement e)
    {
        const string path = "chat_threads_changed";
        ChatJson.Object(e, path);
        return new ChatThreadsChanged(ChatJson.Str(e, "thread_id", path), ChatJson.Str(e, "reason", path));
    }
}

// ---- Chat tools wire models -------------------------------------------------

public sealed record ChatToolGroupStatus(
    string Group,
    bool Enabled,
    bool Ready,
    string? Needs,
    IReadOnlyList<string> Tools)
{
    internal static ChatToolGroupStatus Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolGroupStatus(
            ChatJson.Str(e, "group", path),
            ChatJson.Bool(e, "enabled", path),
            ChatJson.Bool(e, "ready", path),
            ChatJson.OptStr(e, "needs", path),
            ChatJson.OptStrings(e, "tools", path) ?? Array.Empty<string>());
    }
}

public sealed record ChatToolFolderRef(string Id, string DisplayName)
{
    internal static ChatToolFolderRef Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolFolderRef(
            ChatJson.Str(e, "id", path),
            ChatJson.Str(e, "display_name", path));
    }
}

public sealed record ChatToolFolder(string Id, string DisplayName, string Path)
{
    internal static ChatToolFolder Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolFolder(
            ChatJson.Str(e, "id", path),
            ChatJson.Str(e, "display_name", path),
            ChatJson.Str(e, "path", path));
    }
}

public sealed record ChatToolList(
    IReadOnlyList<ChatToolGroupStatus> Groups,
    bool ModelSupportsTools,
    IReadOnlyList<ChatToolFolderRef> Folders)
{
    public static ChatToolList Decode(JsonElement e)
    {
        const string path = "chat_tool_list";
        ChatJson.Object(e, path);
        return new ChatToolList(
            ChatJson.Array(e, "groups", path, ChatToolGroupStatus.Decode),
            ChatJson.Bool(e, "model_supports_tools", path),
            ChatJson.OptArray(e, "folders", path, ChatToolFolderRef.Decode) ?? Array.Empty<ChatToolFolderRef>());
    }
}

public sealed record ChatToolCallView(string Id, string Name, string Arguments)
{
    internal static ChatToolCallView Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolCallView(
            ChatJson.Str(e, "id", path),
            ChatJson.Str(e, "name", path),
            ChatJson.Str(e, "arguments", path));
    }
}

public sealed record ChatToolResultView(
    string ToolCallId,
    string Name,
    string Class,
    string? Target,
    string Outcome)
{
    internal static ChatToolResultView Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolResultView(
            ChatJson.Str(e, "tool_call_id", path),
            ChatJson.Str(e, "name", path),
            ChatJson.Str(e, "class", path),
            ChatJson.OptStr(e, "target", path),
            ChatJson.Str(e, "outcome", path));
    }
}

public sealed record ChatToolDecision(string WireValue, string? Feedback = null)
{
    public static ChatToolDecision Allow { get; } = new("allow");
    public static ChatToolDecision AllowForChat { get; } = new("allow_for_chat");
    public static ChatToolDecision Deny(string? feedback = null) => new("deny", feedback);
}

public sealed record ChatToolCallStarted(
    string StreamId,
    string ThreadId,
    string MessageId,
    string CallId,
    string Tool,
    string Group,
    string Class,
    string? Target)
{
    public static ChatToolCallStarted Decode(JsonElement e)
    {
        const string path = "chat_tool_call_started";
        ChatJson.Object(e, path);
        return new ChatToolCallStarted(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "message_id", path),
            ChatJson.Str(e, "call_id", path),
            ChatJson.Str(e, "tool", path),
            ChatJson.Str(e, "group", path),
            ChatJson.Str(e, "class", path),
            ChatJson.OptStr(e, "target", path));
    }
}

public sealed record ChatToolApprovalField(string Name, string Value)
{
    internal static ChatToolApprovalField Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        return new ChatToolApprovalField(
            ChatJson.Str(e, "name", path),
            ChatJson.Str(e, "value", path));
    }
}

public abstract record ChatToolApprovalPreview
{
    private ChatToolApprovalPreview()
    {
    }

    public sealed record FileNew(string Path, string Content) : ChatToolApprovalPreview;
    public sealed record FileDiff(string Path, string Diff) : ChatToolApprovalPreview;
    public sealed record FileMkdir(string Path) : ChatToolApprovalPreview;
    public sealed record FileMove(string From, string To) : ChatToolApprovalPreview;
    public sealed record Fields(IReadOnlyList<ChatToolApprovalField> Items) : ChatToolApprovalPreview;
    public sealed record Unsupported(string Kind) : ChatToolApprovalPreview;

    internal static ChatToolApprovalPreview Decode(JsonElement e, string path)
    {
        ChatJson.Object(e, path);
        string kind = ChatJson.OptStr(e, "kind", path) ?? "unknown";
        return kind switch
        {
            "file_new" => new FileNew(ChatJson.Str(e, "path", path), ChatJson.Str(e, "content", path)),
            "file_diff" => new FileDiff(ChatJson.Str(e, "path", path), ChatJson.Str(e, "diff", path)),
            "file_mkdir" => new FileMkdir(ChatJson.Str(e, "path", path)),
            "file_move" => new FileMove(ChatJson.Str(e, "from", path), ChatJson.Str(e, "to", path)),
            "fields" => new Fields(ChatJson.OptArray(e, "fields", path, ChatToolApprovalField.Decode) ?? Array.Empty<ChatToolApprovalField>()),
            _ => new Unsupported(kind),
        };
    }
}

public sealed record ChatToolApprovalRequest(
    string StreamId,
    string ThreadId,
    string CallId,
    string Tool,
    string Action,
    string Class,
    string? Target,
    bool OfferAllowForChat,
    ChatToolApprovalPreview Preview)
{
    public static ChatToolApprovalRequest Decode(JsonElement e)
    {
        const string path = "chat_tool_approval_requested";
        ChatJson.Object(e, path);
        return new ChatToolApprovalRequest(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "call_id", path),
            ChatJson.Str(e, "tool", path),
            ChatJson.Str(e, "action", path),
            ChatJson.Str(e, "class", path),
            ChatJson.OptStr(e, "target", path),
            ChatJson.Bool(e, "offer_allow_for_chat", path),
            ChatJson.Required(e, "preview", path, ChatToolApprovalPreview.Decode));
    }
}

public sealed record ChatToolCallFinished(
    string StreamId,
    string ThreadId,
    string CallId,
    string Tool,
    string Outcome,
    string ToolMessageId)
{
    public static ChatToolCallFinished Decode(JsonElement e)
    {
        const string path = "chat_tool_call_finished";
        ChatJson.Object(e, path);
        return new ChatToolCallFinished(
            ChatJson.Str(e, "stream_id", path),
            ChatJson.Str(e, "thread_id", path),
            ChatJson.Str(e, "call_id", path),
            ChatJson.Str(e, "tool", path),
            ChatJson.Str(e, "outcome", path),
            ChatJson.Str(e, "tool_message_id", path));
    }
}

/// <summary>
/// The daemon's RFC 3339 instants, read as <c>DaemonTimestamp.parse</c>
/// (DaemonDataModels.swift:56-60, :93-100) reads them: ISO 8601 internet
/// date-time with an upper-case <c>T</c>, an optional fraction, and
/// <c>Z</c> or an offset (with or without the colon). Foundation's
/// formatter keeps milliseconds, so a longer fraction is cut there, which
/// can make two instants equal for the id tie-break. Lower-case <c>t</c> or
/// <c>z</c>, a space, a missing zone or an empty fraction are rejected.
/// </summary>
/// <remarks>
/// One divergence, unreachable from chrono's output: Foundation rolls an
/// impossible day over (<c>2026-02-30</c> reads as 2 March); this rejects it.
/// </remarks>
public static class ChatTimestamp
{
    private static readonly Regex Shape = new(
        @"^([0-9]{4})-([0-9]{2})-([0-9]{2})T([0-9]{2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?(Z|[+-][0-9]{2}:?[0-9]{2})$",
        RegexOptions.CultureInvariant);

    public static DateTimeOffset? Parse(string? text)
    {
        if (text is null)
        {
            return null;
        }

        Match m = Shape.Match(text);
        if (!m.Success)
        {
            return null;
        }

        int Part(int group) => int.Parse(m.Groups[group].Value, NumberStyles.None, CultureInfo.InvariantCulture);
        TimeSpan offset = TimeSpan.Zero;
        string zone = m.Groups[8].Value;
        if (zone != "Z")
        {
            string digits = zone.Replace(":", string.Empty, StringComparison.Ordinal);
            int hours = int.Parse(digits.AsSpan(1, 2), NumberStyles.None, CultureInfo.InvariantCulture);
            int minutes = int.Parse(digits.AsSpan(3, 2), NumberStyles.None, CultureInfo.InvariantCulture);
            if (hours > 23 || minutes > 59)
            {
                return null;
            }

            offset = new TimeSpan(hours, minutes, 0);
            if (zone[0] == '-')
            {
                offset = -offset;
            }
        }

        int millis = 0;
        if (m.Groups[7].Success)
        {
            string fraction = (m.Groups[7].Value + "000")[..3];
            millis = int.Parse(fraction, NumberStyles.None, CultureInfo.InvariantCulture);
        }

        try
        {
            return new DateTimeOffset(Part(1), Part(2), Part(3), Part(4), Part(5), Part(6), millis, offset);
        }
        catch (ArgumentOutOfRangeException)
        {
            return null;
        }
    }
}

/// <summary>The field readers: Swift's synthesized <c>Codable</c> rules, one field at a time.</summary>
internal static class ChatJson
{
    public static void Object(JsonElement e, string path)
    {
        if (e.ValueKind != JsonValueKind.Object)
        {
            throw new ChatDecodeException(path);
        }
    }

    public static T Checked<T>(JsonElement e, string path, Func<T> decode)
    {
        Object(e, path);
        return decode();
    }

    private static bool Present(JsonElement e, string key, out JsonElement value) =>
        e.TryGetProperty(key, out value) && value.ValueKind != JsonValueKind.Null;

    private static JsonElement Req(JsonElement e, string key, string path) =>
        Present(e, key, out JsonElement value) ? value : throw new ChatDecodeException(path + "." + key);

    public static string Str(JsonElement e, string key, string path)
    {
        JsonElement v = Req(e, key, path);
        return v.ValueKind == JsonValueKind.String ? v.GetString()! : throw new ChatDecodeException(path + "." + key);
    }

    public static string? OptStr(JsonElement e, string key, string path)
    {
        if (!Present(e, key, out JsonElement v))
        {
            return null;
        }

        return v.ValueKind == JsonValueKind.String ? v.GetString() : throw new ChatDecodeException(path + "." + key);
    }

    public static bool Bool(JsonElement e, string key, string path) => Req(e, key, path).ValueKind switch
    {
        JsonValueKind.True => true,
        JsonValueKind.False => false,
        _ => throw new ChatDecodeException(path + "." + key),
    };

    public static bool? OptBool(JsonElement e, string key, string path) =>
        !Present(e, key, out JsonElement v) ? null
        : v.ValueKind is JsonValueKind.True or JsonValueKind.False ? v.ValueKind == JsonValueKind.True
        : throw new ChatDecodeException(path + "." + key);

    public static long I64(JsonElement e, string key, string path) =>
        Req(e, key, path) is { ValueKind: JsonValueKind.Number } v && v.TryGetInt64(out long n)
            ? n
            : throw new ChatDecodeException(path + "." + key);

    public static int I32(JsonElement e, string key, string path) =>
        Req(e, key, path) is { ValueKind: JsonValueKind.Number } v && v.TryGetInt32(out int n)
            ? n
            : throw new ChatDecodeException(path + "." + key);

    public static ulong U64(JsonElement e, string key, string path) =>
        Req(e, key, path) is { ValueKind: JsonValueKind.Number } v && v.TryGetUInt64(out ulong n)
            ? n
            : throw new ChatDecodeException(path + "." + key);

    public static long? OptI64(JsonElement e, string key, string path) =>
        !Present(e, key, out JsonElement v) ? null
        : v.ValueKind == JsonValueKind.Number && v.TryGetInt64(out long n) ? n
        : throw new ChatDecodeException(path + "." + key);

    public static DateTimeOffset Date(JsonElement e, string key, string path) =>
        ChatTimestamp.Parse(Str(e, key, path)) ?? throw new ChatDecodeException(path + "." + key);

    public static DateTimeOffset? OptDate(JsonElement e, string key, string path) =>
        OptStr(e, key, path) is not { } text ? null
        : ChatTimestamp.Parse(text) ?? throw new ChatDecodeException(path + "." + key);

    public static ChatMessageStatus Status(JsonElement e, string key, string path) => Str(e, key, path) switch
    {
        "streaming" => ChatMessageStatus.Streaming,
        "complete" => ChatMessageStatus.Complete,
        "cancelled" => ChatMessageStatus.Cancelled,
        "error" => ChatMessageStatus.Error,
        _ => throw new ChatDecodeException(path + "." + key),
    };

    public static T Required<T>(JsonElement e, string key, string path, Func<JsonElement, string, T> decode) =>
        decode(Req(e, key, path), path + "." + key);

    public static T? OptObject<T>(JsonElement e, string key, string path, Func<JsonElement, string, T> decode)
        where T : class =>
        Present(e, key, out JsonElement v) ? decode(v, path + "." + key) : null;

    public static IReadOnlyList<T> Array<T>(JsonElement e, string key, string path, Func<JsonElement, string, T> decode) =>
        Items(Req(e, key, path), path + "." + key, decode);

    public static IReadOnlyList<T>? OptArray<T>(JsonElement e, string key, string path, Func<JsonElement, string, T> decode) =>
        Present(e, key, out JsonElement v) ? Items(v, path + "." + key, decode) : null;

    private static IReadOnlyList<T> Items<T>(JsonElement v, string path, Func<JsonElement, string, T> decode)
    {
        if (v.ValueKind != JsonValueKind.Array)
        {
            throw new ChatDecodeException(path);
        }

        var items = new List<T>(v.GetArrayLength());
        int i = 0;
        foreach (JsonElement item in v.EnumerateArray())
        {
            items.Add(decode(item, path + "[" + i.ToString(CultureInfo.InvariantCulture) + "]"));
            i++;
        }

        return items;
    }

    public static IReadOnlyList<string>? OptStrings(JsonElement e, string key, string path) =>
        OptArray(e, key, path, (item, at) => item.ValueKind == JsonValueKind.String ? item.GetString()! : throw new ChatDecodeException(at));

    public static IReadOnlyDictionary<string, ulong>? OptU64Map(JsonElement e, string key, string path)
    {
        if (!Present(e, key, out JsonElement v))
        {
            return null;
        }

        if (v.ValueKind != JsonValueKind.Object)
        {
            throw new ChatDecodeException(path + "." + key);
        }

        var map = new Dictionary<string, ulong>(StringComparer.Ordinal);
        foreach (JsonProperty p in v.EnumerateObject())
        {
            map[p.Name] = p.Value.ValueKind == JsonValueKind.Number && p.Value.TryGetUInt64(out ulong n)
                ? n
                : throw new ChatDecodeException(path + "." + key);
        }

        return map;
    }
}
