using System;
using System.Collections.Generic;
using System.Security.Cryptography;
using System.Text;
using TraceCommons.Interop.Chat;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// One explicit Gateway navigation. A regular open has no handoff. Only the
/// two verified packages exchange a fresh challenge and a single digest on
/// their private pipe. No prompt, thread ID or account identifier travels.
/// The digest binds the choice to this connection and account. It does not
/// authenticate the peer; both ends check Windows package identity first.
/// </summary>
public sealed class ChatHandoff
{
    private readonly string _target;

    private ChatHandoff(string target) => _target = target;

    public static ChatHandoff? For(string? threadId, bool newChat)
    {
        if (threadId is null)
        {
            return newChat ? new ChatHandoff("new") : null;
        }

        // The core's ThreadId is a UUID. Never turn a malformed ID into New.
        return Guid.TryParseExact(threadId, "D", out Guid id) && id != Guid.Empty
            ? new ChatHandoff(id.ToString("D"))
            : null;
    }

    public byte[] Answer(Guid challenge, string accountScope)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(accountScope);
        return SHA256.HashData(Encoding.UTF8.GetBytes($"chat/v1:{challenge:D}:{accountScope}:{_target}"));
    }

    /// <summary>
    /// Match locally, only among this account's current saved conversations.
    /// Even a valid request cannot send, open a temporary conversation, or
    /// choose a thread the receiving core no longer lists.
    /// </summary>
    public static AppDestination.Chat? Resolve(Guid challenge, byte[] answer, string? accountScope, IEnumerable<ChatThreadSummary> threads)
    {
        if (challenge == Guid.Empty || answer.Length != SHA256.HashSizeInBytes || string.IsNullOrWhiteSpace(accountScope))
        {
            return null;
        }

        bool Matches(ChatHandoff request) =>
            CryptographicOperations.FixedTimeEquals(answer, request.Answer(challenge, accountScope));

        if (Matches(new ChatHandoff("new")))
        {
            return new AppDestination.Chat(null);
        }

        foreach (ChatThreadSummary thread in threads)
        {
            if (!thread.Temporary && For(thread.Id, false) is { } request && Matches(request))
            {
                return new AppDestination.Chat(thread.Id);
            }
        }

        return null;
    }

    /// <summary>Do not let a delayed activation clear a draft or discard a temporary chat.</summary>
    public static bool CanApply(ChatStore store, Guid composer) =>
        store.ComposerId == composer && !store.Temporary && !store.IsStreaming
        && store.Draft.Length == 0 && store.PendingAttachments.Count == 0;
}
