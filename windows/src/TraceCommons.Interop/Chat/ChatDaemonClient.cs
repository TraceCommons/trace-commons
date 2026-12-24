using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using System.Text.Json;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>How a Chat call failed: <c>DaemonDataError</c>'s cases that a live call can produce.</summary>
public enum ChatFailureKind
{
    /// <summary>No core to answer (<c>.unreachable</c>).</summary>
    Unreachable,

    /// <summary>The daemon refused with a fixed label (<c>.daemon(code, message)</c>).</summary>
    Daemon,

    /// <summary>The reply did not decode (<c>.undecodable</c>).</summary>
    Undecodable,
}

/// <summary>
/// A failed Chat call, as <c>DaemonFrame.result</c> and <c>decode</c> throw
/// it (LiveDaemonClient.swift:654-702). Code and message are the daemon's
/// fixed labels, safe to show and log.
/// </summary>
public sealed class ChatCallException : Exception
{
    public ChatCallException(ChatFailureKind kind, string method, string code = "", string label = "")
        : base("chat-call-failed:" + method)
    {
        Kind = kind;
        Method = method;
        Code = code;
        Label = label;
    }

    public ChatFailureKind Kind { get; }

    public string Method { get; }

    public string Code { get; }

    /// <summary>The daemon's message label, for <see cref="ChatFailureKind.Daemon"/>.</summary>
    public string Label { get; }
}

/// <summary>
/// The Chat calls over one <see cref="DaemonCall"/>, each sending what
/// <c>LiveDaemonClient</c> sends and decoding what it decodes, throwing
/// <see cref="ChatCallException"/> where Swift throws.
/// </summary>
public sealed class ChatDaemonClient
{
    /// <summary>
    /// The labels that mean no core answered: the Mac's
    /// (<c>DaemonFrame.unreachableMessages</c>, LiveDaemonClient.swift:684-687)
    /// plus this shell's (<see cref="InferenceLedgerModel.UnreachableMessages"/>).
    /// </summary>
    public static IReadOnlySet<string> UnreachableMessages => InferenceLedgerModel.UnreachableMessages;

    private readonly DaemonCall _call;

    public ChatDaemonClient(DaemonCall call)
    {
        _call = call ?? throw new ArgumentNullException(nameof(call));
    }

    public Task<ChatModelCatalog> ListModelsAsync(bool cacheOnly) =>
        Call(ChatMethods.ListModels, ChatRequests.ListModels(cacheOnly), ChatModelCatalog.Decode);

    public Task<ChatThreadList> ListThreadsAsync(string? query, int? limit, string? cursor) =>
        Call(ChatMethods.ListThreads, ChatRequests.ListThreads(query, limit, cursor), ChatThreadList.Decode);

    public Task<ChatThread> GetThreadAsync(string threadId) =>
        Call(ChatMethods.GetThread, ChatRequests.GetThread(threadId), ChatThread.Decode);

    /// <summary>
    /// The thread with every message whole. A long one comes over the shared
    /// connection in parts: older messages left out, and a message cut
    /// short. Null once <paramref name="stillWanted"/> is false, so a chat
    /// left meanwhile stops loading. A part that fails, or that brings
    /// nothing new, fails the read, never a thread with a hole in it.
    /// </summary>
    public async Task<ChatThread?> GetWholeThreadAsync(string threadId, Func<bool> stillWanted)
    {
        ArgumentNullException.ThrowIfNull(stillWanted);
        ChatThread thread = await GetThreadAsync(threadId).ConfigureAwait(true);
        var messages = thread.Messages.ToList();
        var versions = thread.Versions.ToList();
        ChatThread part = thread;
        while (part.MessagesOmitted > 0)
        {
            if (!stillWanted())
            {
                return null;
            }

            if (part.Messages.Count == 0)
            {
                throw new ChatCallException(ChatFailureKind.Undecodable, ChatMethods.GetThread);
            }

            long expected = part.MessagesOmitted;
            long oldest = part.Messages.Min(m => m.Seq);
            part = await Call(ChatMethods.GetThread, ChatRequests.GetThreadBefore(threadId, oldest), ChatThread.Decode).ConfigureAwait(true);
            // A changed history can end early with no omission marker.
            // Account for every message the previous part said was older.
            if (part.Thread.Id != threadId || part.Messages.Count == 0 || part.MessagesOmitted < 0
                || part.MessagesOmitted != expected - part.Messages.Count || part.Messages.Any(m => m.Seq >= oldest))
            {
                throw new ChatCallException(ChatFailureKind.Undecodable, ChatMethods.GetThread);
            }

            messages.InsertRange(0, part.Messages);
            versions.AddRange(part.Versions.Where(v => versions.All(known => known.MessageId != v.MessageId)).ToList());
        }

        for (int i = 0; i < messages.Count; i++)
        {
            if (messages[i].ContentTruncated)
            {
                if (await WholeContent(threadId, messages[i], stillWanted).ConfigureAwait(true) is not { } content)
                {
                    return null;
                }

                messages[i] = messages[i] with { Content = content, ContentTruncated = false, ContentTotalBytes = null };
            }
        }

        return stillWanted() ? new ChatThread(thread.Thread, messages, versions) : null;
    }

    private async Task<string?> WholeContent(string threadId, ChatMessage message, Func<bool> stillWanted)
    {
        // The prefix and every page refer to the same UTF-8 byte range.
        long offset = Encoding.UTF8.GetByteCount(message.Content);
        if (message.ContentTotalBytes is not { } total || total <= offset)
        {
            throw new ChatCallException(ChatFailureKind.Undecodable, ChatMethods.GetThread);
        }

        var content = new StringBuilder(message.Content);
        while (offset < total)
        {
            if (!stillWanted())
            {
                return null;
            }

            ChatMessagePage page = await Call(
                ChatMethods.GetThread, ChatRequests.GetMessagePage(threadId, message.Id, offset), ChatMessagePage.Decode).ConfigureAwait(true);
            long end = offset + Encoding.UTF8.GetByteCount(page.Chunk);
            long? next = end == total ? null : end;
            if (page.Offset != offset || page.TotalBytes != total || end <= offset || end > total || page.NextOffset != next)
            {
                throw new ChatCallException(ChatFailureKind.Undecodable, ChatMethods.GetThread);
            }

            content.Append(page.Chunk);
            offset = end;
        }

        return content.ToString();
    }

    /// <summary>Shows version <paramref name="index"/> (1-based) of a regenerated part; the thread is then read again.</summary>
    public Task<bool> SelectVersionAsync(string threadId, string messageId, int index) =>
        Call(
            ChatMethods.SelectVersion,
            ChatRequests.SelectVersion(threadId, messageId, index),
            e => ChatJson.Checked(e, "select_version", () => ChatJson.Bool(e, "selected", "select_version")));

    public Task<ChatThreadSummary> CreateThreadAsync(string? modelId, bool temporary, bool collectTrace, IReadOnlyList<string>? enabledTools = null) =>
        Call(ChatMethods.CreateThread, ChatRequests.CreateThread(modelId, temporary, collectTrace, enabledTools), ChatThread.DecodeEnvelope);

    public Task<ChatThreadSummary> UpdateThreadAsync(string threadId, string? title, string? modelId, bool? pinned, bool? collectTrace) =>
        Call(ChatMethods.UpdateThread, ChatRequests.UpdateThread(threadId, title, modelId, pinned, collectTrace), ChatThread.DecodeEnvelope);

    public Task<ChatSendAck> SendMessageAsync(
        string? threadId, string? modelId, bool? temporary, bool? collectTrace, string content,
        IReadOnlyList<ChatAttachmentInput> attachments, string? regenerateMessageId,
        IReadOnlyList<string>? enabledTools = null) =>
        Call(
            ChatMethods.SendMessage,
            ChatRequests.SendMessage(threadId, modelId, temporary, collectTrace, content, attachments, regenerateMessageId, enabledTools),
            ChatSendAck.Decode);

    public Task<bool> CancelStreamAsync(string streamId) =>
        Call(ChatMethods.CancelStream, ChatRequests.CancelStream(streamId), e => ChatJson.Checked(e, "cancel", () => ChatJson.Bool(e, "cancelled", "cancel")));

    public Task<bool> DeleteThreadAsync(string threadId) =>
        Call(ChatMethods.DeleteThread, ChatRequests.DeleteThread(threadId), e => ChatJson.Checked(e, "delete", () => ChatJson.Bool(e, "deleted", "delete")));

    public Task<ChatReceiptLookup> GetReceiptAsync(string messageId) =>
        Call(ChatMethods.GetReceipt, ChatRequests.GetReceipt(messageId), ChatReceiptLookup.Decode);

    public Task<ChatToolList> ListToolsAsync(string? threadId = null, string? modelId = null) =>
        Call(ChatMethods.ListTools, ChatRequests.ListTools(threadId, modelId), ChatToolList.Decode);

    public Task<IReadOnlyList<string>> SetToolEnabledAsync(string threadId, string group, bool enabled) =>
        Call(
            ChatMethods.SetToolEnabled,
            ChatRequests.SetToolEnabled(threadId, group, enabled),
            e => ChatJson.Checked(e, "set_tool_enabled", () => ChatJson.OptStrings(e, "enabled_tools", "set_tool_enabled") ?? Array.Empty<string>()));

    public Task<bool> ResolveToolCallAsync(string callId, ChatToolDecision decision) =>
        Call(
            ChatMethods.ResolveToolCall,
            ChatRequests.ResolveToolCall(callId, decision),
            e => ChatJson.Checked(e, "resolve_tool_call", () => ChatJson.Bool(e, "resolved", "resolve_tool_call")));

    public Task<bool> SetToolCredentialAsync(string kind, string? value) =>
        Call(
            ChatMethods.SetToolCredential,
            ChatRequests.SetToolCredential(kind, value),
            e => ChatJson.Checked(e, "set_tool_credential", () => ChatJson.Bool(e, "stored", "set_tool_credential")));

    public Task<IReadOnlyList<ChatToolFolder>> SetChatToolFoldersAsync(IReadOnlyList<string>? add = null, IReadOnlyList<string>? remove = null) =>
        Call(
            "set_settings",
            ChatRequests.SetChatToolFolders(add, remove),
            e => ChatJson.Checked(e, "set_settings", () => ChatJson.OptArray(e, "chat_tool_folders", "set_settings", ChatToolFolder.Decode) ?? Array.Empty<ChatToolFolder>()));

    /// <summary>The folders picked for chat tools, with their paths, from <c>get_settings</c>.</summary>
    public Task<IReadOnlyList<ChatToolFolder>> GetChatToolFoldersAsync() =>
        Call(
            "get_settings",
            "{}",
            e => ChatJson.Checked(e, "get_settings", () => ChatJson.OptArray(e, "chat_tool_folders", "get_settings", ChatToolFolder.Decode) ?? Array.Empty<ChatToolFolder>()));

    private async Task<T> Call<T>(string method, string paramsJson, Func<JsonElement, T> decode)
    {
        DaemonResponse response;
        try
        {
            response = await _call(method, paramsJson).ConfigureAwait(true);
        }
        catch (Exception)
        {
            // Swift's catch is catch-all: a transport that throws is unreachable,
            // never an exception that escapes the store and strands a turn.
            throw new ChatCallException(ChatFailureKind.Unreachable, method);
        }
        if (response.Error is { } error)
        {
            // An error frame's missing code reads "unavailable", its missing
            // message "unknown" (LiveDaemonClient.swift:694-695); DaemonError
            // holds empty strings for both.
            string code = string.IsNullOrEmpty(error.Code) ? "unavailable" : error.Code;
            string message = error.Message ?? string.Empty;
            if (UnreachableMessages.Contains(message))
            {
                throw new ChatCallException(ChatFailureKind.Unreachable, method);
            }

            throw new ChatCallException(ChatFailureKind.Daemon, method, code, message);
        }

        if (response.Result is not { } result)
        {
            throw new ChatCallException(ChatFailureKind.Undecodable, method);
        }

        try
        {
            return decode(result);
        }
        catch (Exception decodeFailure) when (decodeFailure is not ChatCallException)
        {
            throw new ChatCallException(ChatFailureKind.Undecodable, method);
        }
    }
}
