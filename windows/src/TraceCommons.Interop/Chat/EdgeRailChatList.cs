using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>One row of the rail's Chat peek: a saved chat and its recency word, never Pinned.</summary>
public sealed record EdgeRailChatRow(string ThreadId, string Title, ChatThreadBucket Bucket);

/// <summary>
/// The edge rail's Chat peek read (<c>EdgeRailChatList</c>,
/// macos/Sources/TraceCommonsApp/Views/EdgeRail/EdgeRailChat.swift:10-136):
/// the five most recently updated saved chats, every page read, reading only
/// and never writing. A failed read is unknown, never an empty list.
/// </summary>
public sealed class EdgeRailChatList : INotifyPropertyChanged
{
    /// <summary>The most rows the peek lists (:14).</summary>
    public const int Limit = 5;

    private readonly ChatDaemonClient _client;
    private readonly IChatClock _clock;
    private bool _hasClient = true;
    private bool _awaiting;
    private int _generation;

    public EdgeRailChatList(DaemonCall call, IChatClock clock)
    {
        _client = new ChatDaemonClient(call);
        _clock = clock ?? throw new ArgumentNullException(nameof(clock));
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    public ChatPhase Phase { get; private set; } = ChatPhase.Awaiting;

    /// <summary>The rows once loaded; empty otherwise (read <see cref="Phase"/> first).</summary>
    public IReadOnlyList<EdgeRailChatRow> Rows { get; private set; } = Array.Empty<EdgeRailChatRow>();

    /// <summary>
    /// The listed chats (<c>recent</c>, :47-69): temporary ones dropped,
    /// newest updated first with ties by id, the first <see cref="Limit"/>,
    /// each with its recency bucket. A pinned chat gets no precedence.
    /// </summary>
    public static IReadOnlyList<EdgeRailChatRow> Recent(IEnumerable<ChatThreadSummary> threads, DateTimeOffset now, TimeZoneInfo zone)
    {
        ChatThreadGrouping.Bounds bounds = ChatThreadGrouping.DayBounds(now, zone);
        return ChatThreadGrouping.NewestFirst(threads.Where(t => !t.Temporary))
            .Take(Limit)
            .Select(t => new EdgeRailChatRow(t.Id, t.Title, ChatThreadGrouping.Recency(t.UpdatedAt, bounds)))
            .ToList();
    }

    /// <summary>A new core, or none (:72-78); drops any read from an earlier one.</summary>
    public void Attach(bool awaiting = false, bool coreDown = false)
    {
        _hasClient = !(awaiting || coreDown);
        _awaiting = awaiting && !_hasClient;
        _generation++;
        Set(_hasClient || _awaiting ? ChatPhase.Awaiting : ChatPhase.Unknown, Array.Empty<EdgeRailChatRow>());
    }

    /// <summary>Reads every page of <c>chat_list_threads</c> (:108-135).</summary>
    public async Task ReloadAsync()
    {
        if (_awaiting)
        {
            return;
        }

        if (!_hasClient)
        {
            Set(ChatPhase.Unknown, Array.Empty<EdgeRailChatRow>());
            return;
        }

        int mine = _generation;
        try
        {
            var all = new List<ChatThreadSummary>();
            var seen = new HashSet<string>(StringComparer.Ordinal);
            string? cursor = null;
            for (int page = 0; page < ChatStore.MaxThreadPages; page++)
            {
                ChatThreadList list = await _client.ListThreadsAsync(null, null, cursor).ConfigureAwait(true);
                if (mine != _generation)
                {
                    return;
                }

                foreach (ChatThreadSummary thread in list.Threads)
                {
                    if (seen.Add(thread.Id))
                    {
                        all.Add(thread);
                    }
                }

                if (list.NextCursor is not { Length: > 0 } next || next == cursor)
                {
                    break;
                }

                cursor = next;
            }

            Set(ChatPhase.Loaded, Recent(all, _clock.Now, _clock.Zone));
        }
        catch (ChatCallException)
        {
            if (mine != _generation)
            {
                return;
            }

            Set(ChatPhase.Unknown, Array.Empty<EdgeRailChatRow>());
        }
    }

    /// <summary>Reads again on a thread change or a resync (:90-95).</summary>
    public void HandleEvent(ChatEvent e)
    {
        if (e is ChatEvent.ThreadsChanged or ChatEvent.Resync)
        {
            _ = ReloadQuietly();
        }
    }

    private async Task ReloadQuietly()
    {
        try
        {
            await ReloadAsync().ConfigureAwait(true);
        }
        catch (Exception exception) when (exception is not OutOfMemoryException)
        {
            Set(ChatPhase.Unknown, Array.Empty<EdgeRailChatRow>());
        }
    }

    private void Set(ChatPhase phase, IReadOnlyList<EdgeRailChatRow> rows)
    {
        bool phaseChanged = Phase != phase;
        bool rowsChanged = !Rows.SequenceEqual(rows);
        Phase = phase;
        Rows = rows;
        if (phaseChanged)
        {
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Phase)));
        }

        if (rowsChanged)
        {
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Rows)));
        }
    }
}
