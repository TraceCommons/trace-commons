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
/// the five most recently updated matches across all saved chats. Searching
/// is local and never includes temporary threads. A failed read is unknown, never an empty list.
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
    private IReadOnlyList<ChatThreadSummary> _saved = Array.Empty<ChatThreadSummary>();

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

    /// <summary>Match title or model as the sidebar does, then order by recency without a pinned section.</summary>
    public IReadOnlyList<EdgeRailChatRow> RowsMatching(string query)
    {
        if (Phase != ChatPhase.Loaded || string.IsNullOrWhiteSpace(query))
        {
            return Rows;
        }

        DateTimeOffset now = _clock.Now;
        TimeZoneInfo zone = _clock.Zone;
        return Recent(ChatThreadGrouping.Group(_saved, query, now, zone).SelectMany(section => section.Threads), now, zone);
    }

    /// <summary>A new core, or none (:72-78); drops any read from an earlier one.</summary>
    public void Attach(bool awaiting = false, bool coreDown = false)
    {
        _hasClient = !(awaiting || coreDown);
        _awaiting = awaiting && !_hasClient;
        Clear();
    }

    /// <summary>Drop the cached summaries and invalidate any in-flight read as the peek closes.</summary>
    public void Clear()
    {
        _generation++;
        Set(_hasClient || _awaiting ? ChatPhase.Awaiting : ChatPhase.Unknown);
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
            Set(ChatPhase.Unknown);
            return;
        }

        // An older page arriving late must not put a deleted chat back into search.
        int mine = ++_generation;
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
                    if (seen.Add(thread.Id) && !thread.Temporary)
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

            Set(ChatPhase.Loaded, all);
        }
        catch (ChatCallException)
        {
            if (mine != _generation)
            {
                return;
            }

            Set(ChatPhase.Unknown);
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
            Set(ChatPhase.Unknown);
        }
    }

    private void Set(ChatPhase phase, IReadOnlyList<ChatThreadSummary>? saved = null)
    {
        saved ??= Array.Empty<ChatThreadSummary>();
        IReadOnlyList<EdgeRailChatRow> rows = saved.Count == 0
            ? Array.Empty<EdgeRailChatRow>()
            : Recent(saved, _clock.Now, _clock.Zone);
        bool phaseChanged = Phase != phase;
        // A rename beyond the five most recent rows can still change an active search.
        bool rowsChanged = !Rows.SequenceEqual(rows) || !_saved.SequenceEqual(saved);
        Phase = phase;
        _saved = saved;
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
