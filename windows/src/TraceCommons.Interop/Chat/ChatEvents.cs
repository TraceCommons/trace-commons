using System.Text.Json;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// The events Chat reads (<c>DaemonDataEvent</c>'s chat cases,
/// DaemonDataClient.swift:557-566, parsed at :600-640). <c>snapshot</c>,
/// <c>resync_required</c> and <c>lagged</c> are all <see cref="Resync"/>:
/// events may have been lost and the store refetches (ChatStore.swift:985-993).
/// A chat frame that does not decode is no event, as Swift's <c>.unknown</c>
/// is ignored.
/// </summary>
public abstract record ChatEvent
{
    private ChatEvent()
    {
    }

    public sealed record Delta(ChatStreamDelta Value) : ChatEvent;

    public sealed record Done(ChatStreamDone Value) : ChatEvent;

    public sealed record Error(ChatStreamError Value) : ChatEvent;

    public sealed record ReceiptUpdated(ChatReceiptUpdated Value) : ChatEvent;

    public sealed record ThreadsChanged(ChatThreadsChanged Value) : ChatEvent;

    public sealed record ToolCallStarted(ChatToolCallStarted Value) : ChatEvent;

    public sealed record ToolApprovalRequested(ChatToolApprovalRequest Value) : ChatEvent;

    public sealed record ToolCallFinished(ChatToolCallFinished Value) : ChatEvent;

    public sealed record Resync : ChatEvent;

    /// <summary>The Chat reading of <paramref name="e"/>, or null for any other event.</summary>
    public static ChatEvent? Parse(DaemonEvent? e)
    {
        if (e is null)
        {
            return null;
        }

        if (e.Event is DaemonProtocol.Events.Snapshot or DaemonProtocol.Events.ResyncRequired or DaemonProtocol.Events.Lagged)
        {
            return new Resync();
        }

        // Swift reads a missing data object as {} (DaemonDataClient.swift:584).
        JsonElement data = e.Data is { ValueKind: JsonValueKind.Object } d ? d : EmptyObject;
        try
        {
            return e.Event switch
            {
                ChatMethods.StreamDelta => new Delta(ChatStreamDelta.Decode(data)),
                ChatMethods.StreamDone => new Done(ChatStreamDone.Decode(data)),
                ChatMethods.StreamError => new Error(ChatStreamError.Decode(data)),
                ChatMethods.ReceiptUpdated => new ReceiptUpdated(ChatReceiptUpdated.Decode(data)),
                ChatMethods.ThreadsChanged => new ThreadsChanged(ChatThreadsChanged.Decode(data)),
                ChatMethods.ToolCallStarted => new ToolCallStarted(ChatToolCallStarted.Decode(data)),
                ChatMethods.ToolApprovalRequested => new ToolApprovalRequested(ChatToolApprovalRequest.Decode(data)),
                ChatMethods.ToolCallFinished => new ToolCallFinished(ChatToolCallFinished.Decode(data)),
                _ => null,
            };
        }
        catch (ChatDecodeException)
        {
            return null;
        }
    }

    /// <summary>One raw frame, as the subscription callback delivers it.</summary>
    public static ChatEvent? Parse(string json) => Parse(DaemonEvent.Parse(json));

    private static readonly JsonElement EmptyObject = JsonDocument.Parse("{}").RootElement.Clone();
}
