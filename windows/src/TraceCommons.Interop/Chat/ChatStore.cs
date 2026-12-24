using System;
using System.Collections;
using System.Collections.Generic;
using System.ComponentModel;
using System.Globalization;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Chat;

/// <summary>Where the store's first read stands (<c>ChatStore.Phase</c>, ChatStore.swift:17-21).</summary>
public enum ChatStorePhase
{
    Loading,
    Loaded,
    Failed,
}

/// <summary>One attachment from disk (<see cref="ChatAttachmentReader.Read"/>).</summary>
/// <remarks>
/// A file over the per-file cap comes back unread, with its size and empty
/// <see cref="Text"/>, so the store can label it too large without reading
/// it; null from the reader means refused (a link, not a regular file, not
/// UTF-8, unreadable), which the store labels <c>chat-attachment-invalid</c>.
/// </remarks>
public sealed record ChatAttachmentFile(string DisplayName, string MediaType, string Text, long ByteLength);

/// <summary>
/// The Gateway Chat window's state and streaming lifecycle, a port of
/// <c>ChatStore</c> (macos/Sources/TraceCommonsApp/Views/Chat/ChatStore.swift).
/// </summary>
/// <remarks>
/// Single-thread affinity: every member is called on the thread that built
/// it (the UI dispatcher in the app; a test thread with no synchronization
/// context in tests). The default model is the only Chat choice persisted
/// (<see cref="IChatPreferences.SelectedModelId"/>); drafts, search text and
/// file paths never are. Log nothing: failures surface as fixed
/// <c>chat-*</c> labels only.
/// </remarks>
public sealed class ChatStore : INotifyPropertyChanged
{
    /// <summary>A client-side failure with no daemon label: the core's generic line (:60).</summary>
    public const string GenericErrorLabel = "chat-client-failed";

    public const string SignInRequiredLabel = "chat-near-ai-sign-in-required";
    public const string BalanceTooLowLabel = "chat-near-ai-balance-too-low";
    public const string AttachmentTooLargeLabel = "chat-attachment-too-large";
    public const string AttachmentInvalidLabel = "chat-attachment-invalid";
    public const string TemporaryCannotCollectLabel = "chat-temporary-cannot-collect";
    public const string StreamAlreadyActiveLabel = "chat-stream-already-active";
    public const string ModelUnavailableLabel = "chat-model-unavailable";

    /// <summary>How long a stop may wait for its done event (:63).</summary>
    public static readonly TimeSpan DefaultStopTimeout = TimeSpan.FromSeconds(5);

    /// <summary>The attachment caps (:68-70).</summary>
    public const long MaxAttachmentBytes = 256 * 1024;
    public const int MaxAttachmentsPerTurn = 8;
    public const long MaxTurnAttachmentBytes = 1024 * 1024;

    /// <summary>The most pages one thread read follows (:341).</summary>
    public const int MaxThreadPages = 100;

    /// <summary>The fallback title's length, in grapheme clusters (:1068).</summary>
    public const int FallbackTitleLength = 120;

    private sealed record PendingAttachment(Guid Id, ChatAttachmentInput Input, long ByteLen);

    private sealed record ComposerDraft(string Text, IReadOnlyList<PendingAttachment> Attachments);

    private readonly ChatDaemonClient _client;
    private readonly IChatPreferences _prefs;
    private readonly IChatClock _clock;
    private readonly Func<string, ChatAttachmentFile?> _readAttachment;
    private readonly TimeSpan _stopTimeout;

    private ChatStorePhase _phase = ChatStorePhase.Loading;
    private ChatFailureKind? _phaseFailure;
    private bool _hasClient = true;
    private bool _awaiting;
    private int _generation;

    private ChatModelCatalog? _catalog;
    private List<ChatThreadSummary> _threads = new();
    private ChatThreadSummary? _activeThread;
    private List<ChatMessage> _messages = new();
    private IReadOnlyList<ChatMessageVersion> _versions = Array.Empty<ChatMessageVersion>();
    private string? _selectedModelId;
    private string? _defaultModelId;
    private bool _temporaryChat;
    private bool _collectTrace;
    private string _searchQuery = string.Empty;
    private string _draft = string.Empty;
    private List<PendingAttachment> _pending = new();
    private Guid _composerId = Guid.NewGuid();
    private readonly Dictionary<string, ComposerDraft> _savedDrafts = new(StringComparer.Ordinal);
    private ComposerDraft? _savedNewChatDraft;
    private Guid _threadLoadId = Guid.NewGuid();

    private string? _activeStreamId;
    private string? _activeStreamMessageId;
    private bool _isStopping;
    private ulong? _lastAppliedDeltaSeq;
    private bool _streamMissedDeltas;

    /// <summary>The stream replaces a reply, so the thread the core holds is not the one drawn here until it is read again.</summary>
    private bool _regenerating;
    private CancellationTokenSource? _stopTimeoutCts;

    /// <summary>
    /// Re-reads of the open thread asked for, and the last one a read has
    /// answered. One that could not run (a send was out, the core was gone)
    /// stays owed, and the next stream end or load runs it.
    /// </summary>
    private int _rereadsWanted;
    private int _rereadsDone;
    private int _refetches;
    private int _refetchApplied;

    /// <summary>Counts streams ended, so a read that raced one is not taken for the finished reply.</summary>
    private int _streamsEnded;

    /// <summary>The thread whose version is being changed.</summary>
    private string? _selectingVersionIn;

    /// <summary>
    /// The re-read that shows the version last chosen. Until it is answered
    /// the messages shown are the earlier branch, while the core would add a
    /// follow-up to the chosen one.
    /// </summary>
    private int _versionReread;

    private string? _inlineErrorLabel;
    private string? _inspectedReceiptMessageId;
    private ChatReceipt? _inspectedReceipt;
    private IReadOnlyList<ChatReceipt> _inspectedEarlierRounds = Array.Empty<ChatReceipt>();
    private bool _receiptLoading;
    private ChatToolList? _toolList;
    private int _toolsRequest;
    private readonly HashSet<string> _pendingEnabledTools = new(StringComparer.Ordinal);
    private readonly List<ChatToolCallStarted> _runningToolCalls = new();
    private readonly Dictionary<string, List<ChatToolApprovalRequest>> _pendingApprovalsByThread = new(StringComparer.Ordinal);
    private readonly HashSet<string> _resolvingToolCalls = new(StringComparer.Ordinal);

    /// <summary>The error label a failed resolve set, so a later successful resolve clears that error and no other.</summary>
    private string? _resolveErrorLabel;
    private readonly Dictionary<string, ChatFailureKind> _failures = new(StringComparer.Ordinal);

    private readonly Dictionary<string, List<ChatStreamDelta>> _bufferedDeltas = new(StringComparer.Ordinal);
    private readonly Dictionary<string, ChatStreamDone> _bufferedDone = new(StringComparer.Ordinal);
    private readonly Dictionary<string, ChatStreamError> _bufferedError = new(StringComparer.Ordinal);
    private readonly Dictionary<string, ChatReceiptUpdated> _bufferedReceipts = new(StringComparer.Ordinal);

    private readonly Queue<(ChatEvent Event, TaskCompletionSource Done)> _events = new();
    private bool _draining;
    private readonly List<Task> _background = new();
    private Dictionary<string, object?> _published = new(StringComparer.Ordinal);

    public ChatStore(DaemonCall call, IChatPreferences prefs, IChatClock clock, Func<string, ChatAttachmentFile?> readAttachment)
        : this(call, prefs, clock, readAttachment, DefaultStopTimeout)
    {
    }

    public ChatStore(
        DaemonCall call, IChatPreferences prefs, IChatClock clock, Func<string, ChatAttachmentFile?> readAttachment, TimeSpan stopTimeout)
    {
        _client = new ChatDaemonClient(call);
        _prefs = prefs ?? throw new ArgumentNullException(nameof(prefs));
        _clock = clock ?? throw new ArgumentNullException(nameof(clock));
        _readAttachment = readAttachment ?? throw new ArgumentNullException(nameof(readAttachment));
        _stopTimeout = stopTimeout;
        string? stored = prefs.SelectedModelId;
        _defaultModelId = stored;
        _selectedModelId = stored;
        _published = Snapshot();
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    // ---- State ---------------------------------------------------------------

    public ChatStorePhase Phase => _phase;

    /// <summary>The store found no core (<c>isCoreDown</c>, :208-211).</summary>
    public bool IsCoreDown => _phase == ChatStorePhase.Failed && _phaseFailure == ChatFailureKind.Unreachable;

    /// <summary>Waiting for a core that has not started (<c>awaiting</c>).</summary>
    public bool Awaiting => _awaiting;

    public ChatPhase ModelsPhase =>
        _catalog is not null ? ChatPhase.Loaded
        : _failures.ContainsKey(ChatMethods.ListModels) || IsCoreDown ? ChatPhase.Unknown
        : ChatPhase.Awaiting;

    public ChatPhase ThreadsPhase =>
        _failures.ContainsKey(ChatMethods.ListThreads) || IsCoreDown ? ChatPhase.Unknown
        : _phase == ChatStorePhase.Loaded ? ChatPhase.Loaded
        : ChatPhase.Awaiting;

    public ChatModelCatalog? Catalog => _catalog;

    public ChatToolList? ToolList => _toolList;

    public IReadOnlyList<string> ActiveEnabledTools =>
        _activeThread is not null
            ? _activeThread.ActiveEnabledTools
            : _pendingEnabledTools.OrderBy(x => x, StringComparer.Ordinal).ToArray();

    public IReadOnlyList<ChatToolCallStarted> ActiveRunningToolCalls =>
        _activeThread is { Id: var id }
            ? _runningToolCalls.Where(c => c.ThreadId == id).ToArray()
            : Array.Empty<ChatToolCallStarted>();

    public IReadOnlyList<ChatToolApprovalRequest> ActivePendingApprovals =>
        _activeThread is { Id: var id } && _pendingApprovalsByThread.TryGetValue(id, out List<ChatToolApprovalRequest>? list)
            ? list.ToArray()
            : Array.Empty<ChatToolApprovalRequest>();

    /// <summary>The model shown for the open thread, or the default for a new chat.</summary>
    public string? SelectedModelId => _selectedModelId;

    /// <summary>The persisted default for new chats; never an opened thread's model.</summary>
    public string? DefaultModelId => _defaultModelId;

    public IReadOnlyList<ChatThreadSummary> Threads => _threads.ToArray();

    public string SearchQuery
    {
        get => _searchQuery;
        set
        {
            _searchQuery = value ?? string.Empty;
            Publish();
        }
    }

    public IReadOnlyList<ChatThreadSection> VisibleSections =>
        ChatThreadGrouping.Group(_threads, _searchQuery, _clock.Now, _clock.Zone);

    public string? ActiveThreadId => _activeThread?.Id;

    public ChatThreadSummary? ActiveThread => _activeThread;

    public IReadOnlyList<ChatMessage> Messages => _messages.ToArray();

    /// <summary>The regenerated parts of the open thread that keep more than one version.</summary>
    public IReadOnlyList<ChatMessageVersion> Versions => _versions;

    /// <summary>Not while a reply is written, here or by another window, and one change at a time.</summary>
    public bool CanSelectVersion =>
        _hasClient && !IsStreaming && !SelectingVersion && _messages.All(m => m.Status != ChatMessageStatus.Streaming);

    private bool SelectingVersion => _selectingVersionIn is not null && _selectingVersionIn == _activeThread?.Id;

    private bool VersionUnread => _rereadsDone < _versionReread;

    /// <summary>A version is being changed, or was and its messages are not shown yet: nothing may be sent.</summary>
    public bool WaitingForVersion => SelectingVersion || VersionUnread;

    public string Draft
    {
        get => _draft;
        set
        {
            _draft = value ?? string.Empty;
            Publish();
        }
    }

    public IReadOnlyList<ChatAttachmentInput> PendingAttachments => _pending.Select(p => p.Input).ToArray();

    /// <summary>Bytes of each pending attachment, in the same order.</summary>
    public IReadOnlyList<long> PendingAttachmentBytes => _pending.Select(p => p.ByteLen).ToArray();

    /// <summary>Changes whenever the composer swaps drafts (<c>composerID</c>), so the view drops its local state.</summary>
    public Guid ComposerId => _composerId;

    /// <summary><c>isTemporaryActive</c> (:176-178).</summary>
    public bool Temporary => _activeThread?.Temporary ?? _temporaryChat;

    /// <summary><c>isCollectTraceOn</c> (:180-182): never while temporary.</summary>
    public bool CollectTrace => !Temporary && (_activeThread?.CollectTrace ?? _collectTrace);

    public bool IsStreaming => _activeStreamId is not null || _activeStreamMessageId is not null;

    public bool IsStopping => _isStopping;

    /// <summary>A send awaits its acknowledgement (<c>isAwaitingStreamAcknowledgement</c>, :1002-1004).</summary>
    public bool SendPending => _activeStreamMessageId is not null && _activeStreamId is null;

    /// <summary>The fixed <c>chat-*</c> label shown above the composer.</summary>
    public string? ErrorLabel => _inlineErrorLabel;

    public bool IsSignInRequiredError => _inlineErrorLabel == SignInRequiredLabel;

    public bool IsBalanceTooLow => _inlineErrorLabel == BalanceTooLowLabel;

    public string? ReceiptMessageId => _inspectedReceiptMessageId;

    public ChatReceipt? Receipt => _inspectedReceipt;

    public IReadOnlyList<ChatReceipt> EarlierRounds => _inspectedEarlierRounds;

    public bool ReceiptLoading => _receiptLoading;

    /// <summary>Text or an attachment, nothing streaming, no sign-in owed (the host's half is <see cref="ChatPresentation.CanSend"/>).</summary>
    public bool CanSend =>
        !IsStreaming && !WaitingForVersion && !IsSignInRequiredError && (_draft.Trim().Length > 0 || _pending.Count > 0);

    public bool CanToggleTemporary => _activeThread is null && !IsStreaming;

    public bool CanToggleCollectTrace => !Temporary;

    /// <summary><c>activeModel</c> (:153-162).</summary>
    public ChatModel? ActiveModel
    {
        get
        {
            if (_catalog is not { } catalog)
            {
                return null;
            }

            return (_selectedModelId is { } selected ? catalog.Models.FirstOrDefault(m => m.Id == selected) : null)
                ?? (catalog.Default is { } d ? catalog.Models.FirstOrDefault(m => m.Id == d) : null)
                ?? catalog.Models.FirstOrDefault();
        }
    }

    public string? ActiveModelId => ActiveModel?.Id ?? _selectedModelId ?? _catalog?.Default;

    /// <summary>The model's name, else its id; null where the Mac shows the unknown word (:168-170).</summary>
    public string? ActiveModelDisplayName => ActiveModel?.DisplayName ?? ActiveModelId;

    public string ActiveTier => ActiveModel?.TierLabel ?? _activeThread?.Tier ?? "unknown";

    public ChatMessage? LatestAssistantMessage => _messages.LastOrDefault(m => m.Role == "assistant");

    /// <summary>The per-method failures, cleared when the method next succeeds.</summary>
    public IReadOnlyDictionary<string, ChatFailureKind> Failures => new Dictionary<string, ChatFailureKind>(_failures);

    // ---- Model reconciliation ------------------------------------------------

    /// <summary>
    /// Keeps a stored choice still listed; else the daemon's default; else the
    /// first NEAR AI model, then the first external one; never a silent
    /// downgrade to Incognito while a TEE model exists (:219-238).
    /// </summary>
    public static string? ReconcileModelSelection(string? stored, ChatModelCatalog catalog)
    {
        ArgumentNullException.ThrowIfNull(catalog);
        if (stored is not null && catalog.Models.Any(m => m.Id == stored))
        {
            return stored;
        }

        if (catalog.Default is { } defaultId && catalog.Models.Any(m => m.Id == defaultId))
        {
            return defaultId;
        }

        if (catalog.Models.FirstOrDefault(m => m.Tier == "near_ai") is { } nearAi)
        {
            return nearAi.Id;
        }

        if (catalog.Models.FirstOrDefault(m => m.Tier == "external") is { } external)
        {
            return external.Id;
        }

        return catalog.Default ?? catalog.Models.FirstOrDefault()?.Id;
    }

    // ---- Lifecycle -----------------------------------------------------------

    /// <summary>
    /// A new core, or none (:244-263). <paramref name="awaiting"/>: no core
    /// yet and one is starting. <paramref name="coreDown"/>: no core, and none
    /// is starting. Drops every reply of an earlier core.
    /// </summary>
    public void Attach(bool awaiting = false, bool coreDown = false)
    {
        MarkActiveStreamAborted();
        _hasClient = !(awaiting || coreDown);
        _awaiting = awaiting && !_hasClient;
        _generation++;
        _failures.Clear();
        _inlineErrorLabel = null;
        _bufferedDeltas.Clear();
        _bufferedDone.Clear();
        _bufferedError.Clear();
        _bufferedReceipts.Clear();
        if (!_hasClient)
        {
            SetPhase(_awaiting ? ChatStorePhase.Loading : ChatStorePhase.Failed, _awaiting ? null : ChatFailureKind.Unreachable);
            if (!_awaiting)
            {
                _failures[ChatMethods.ListThreads] = ChatFailureKind.Unreachable;
            }
        }
        else
        {
            SetPhase(ChatStorePhase.Loading, null);
        }

        Publish();
    }

    /// <summary>The event stream ended (<c>run</c>, :276-279): the core is gone.</summary>
    public void EventsEnded()
    {
        MarkActiveStreamAborted();
        _failures["events"] = ChatFailureKind.Unreachable;
        SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
        Publish();
    }

    /// <summary>Models and threads together (:282-299).</summary>
    public async Task LoadAsync()
    {
        if (_awaiting)
        {
            return;
        }

        if (!_hasClient)
        {
            SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            _failures[ChatMethods.ListThreads] = ChatFailureKind.Unreachable;
            Publish();
            return;
        }

        Task models = LoadModelsAsync(false);
        Task threads = LoadThreadsAsync();
        Task tools = LoadToolsAsync();
        await Task.WhenAll(models, threads, tools).ConfigureAwait(true);
        if (Failure(ChatMethods.ListThreads) == ChatFailureKind.Unreachable && Failure(ChatMethods.ListModels) == ChatFailureKind.Unreachable)
        {
            SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
        }
        else if (Failure(ChatMethods.ListThreads) is { } error && _threads.Count == 0 && _catalog is null)
        {
            SetPhase(ChatStorePhase.Failed, error);
        }
        else
        {
            SetPhase(ChatStorePhase.Loaded, null);
        }

        Publish();
        await RunOwedReread().ConfigureAwait(true);
    }

    public async Task LoadModelsAsync(bool cacheOnly)
    {
        if (!_hasClient)
        {
            _failures[ChatMethods.ListModels] = ChatFailureKind.Unreachable;
            Publish();
            return;
        }

        int mine = _generation;
        try
        {
            ChatModelCatalog loaded = await _client.ListModelsAsync(cacheOnly).ConfigureAwait(true);
            if (mine != _generation)
            {
                return;
            }

            _failures.Remove(ChatMethods.ListModels);
            _catalog = loaded;
            string? reconciled = ReconcileModelSelection(_defaultModelId, loaded);
            if (reconciled is not null && reconciled != _defaultModelId)
            {
                _defaultModelId = reconciled;
                _prefs.SelectedModelId = reconciled;
            }

            if (_activeThread is null)
            {
                _selectedModelId = _defaultModelId;
            }
        }
        catch (ChatCallException error)
        {
            if (mine != _generation)
            {
                return;
            }

            _failures[ChatMethods.ListModels] = error.Kind;
        }

        Publish();
    }

    /// <summary>Every page of threads, at most <see cref="MaxThreadPages"/>, deduplicated by id (:331-379).</summary>
    public async Task LoadThreadsAsync()
    {
        if (!_hasClient)
        {
            _failures[ChatMethods.ListThreads] = ChatFailureKind.Unreachable;
            Publish();
            return;
        }

        int mine = _generation;
        try
        {
            var all = new List<ChatThreadSummary>();
            var seen = new HashSet<string>(StringComparer.Ordinal);
            string? nextCursor = null;
            for (int page = 0; page < MaxThreadPages; page++)
            {
                ChatThreadList list = await _client.ListThreadsAsync(null, null, nextCursor).ConfigureAwait(true);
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

                if (list.NextCursor is not { Length: > 0 } cursor || cursor == nextCursor)
                {
                    break;
                }

                nextCursor = cursor;
            }

            _failures.Remove(ChatMethods.ListThreads);
            _threads = all;
            if (_activeThread is { } current && all.FirstOrDefault(t => t.Id == current.Id) is { } updated)
            {
                _activeThread = updated;
                if (!updated.Temporary)
                {
                    _collectTrace = updated.CollectTrace;
                }
            }

            if (_phase == ChatStorePhase.Loading)
            {
                SetPhase(ChatStorePhase.Loaded, null);
            }
        }
        catch (ChatCallException error)
        {
            if (mine != _generation)
            {
                return;
            }

            _failures[ChatMethods.ListThreads] = error.Kind;
            if (error.Kind == ChatFailureKind.Unreachable)
            {
                SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            }
        }

        Publish();
    }

    // ---- Actions -------------------------------------------------------------

    /// <summary>The person's pick: shown, persisted as the default, and set on the open thread (:383-404).</summary>
    public void SelectModel(string modelId)
    {
        ArgumentNullException.ThrowIfNull(modelId);
        _selectedModelId = modelId;
        _defaultModelId = modelId;
        _prefs.SelectedModelId = modelId;
        if (_inlineErrorLabel == ModelUnavailableLabel)
        {
            _inlineErrorLabel = null;
        }

        _toolList = null;
        Track(LoadToolsAsync());
        Publish();
        if (_activeThread is not { } thread || !_hasClient)
        {
            return;
        }

        int mine = _generation;
        Track(UpdateModel());

        async Task UpdateModel()
        {
            try
            {
                ChatThreadSummary updated = await _client.UpdateThreadAsync(thread.Id, null, modelId, null, null).ConfigureAwait(true);
                if (mine != _generation)
                {
                    return;
                }

                ApplyUpdatedThread(updated);
            }
            catch (ChatCallException error)
            {
                if (mine != _generation)
                {
                    return;
                }

                _inlineErrorLabel = ExtractChatErrorLabel(error);
            }

            Publish();
        }
    }

    /// <summary>A new chat, temporary when asked (:406-436). Leaving a temporary thread deletes it.</summary>
    public Task StartNewChatAsync(bool? temporary = null)
    {
        StartNewChat(temporary);
        return Task.CompletedTask;
    }

    private void StartNewChat(bool? temporary = null)
    {
        if (SendPending)
        {
            return;
        }

        _threadLoadId = Guid.NewGuid();
        string? previousModel = ActiveModelId;
        bool wasElsewhere = _activeThread is not null || Temporary;
        LeaveActiveThread();
        if (wasElsewhere)
        {
            SwitchDraft(null, temporary ?? false);
        }
        else
        {
            _draft = string.Empty;
            _pending = new List<PendingAttachment>();
            _composerId = Guid.NewGuid();
        }

        _activeThread = null;
        _messages = new List<ChatMessage>();
        _versions = Array.Empty<ChatMessageVersion>();
        _rereadsDone = _rereadsWanted;
        _pendingEnabledTools.Clear();
        _inspectedReceiptMessageId = null;
        _inspectedReceipt = null;
        _receiptLoading = false;
        _inlineErrorLabel = null;
        _collectTrace = false;
        _temporaryChat = temporary ?? false;
        _selectedModelId = _catalog is { } catalog ? ReconcileModelSelection(_defaultModelId, catalog) : _defaultModelId;
        if (previousModel != ActiveModelId)
        {
            _toolList = null;
            Track(LoadToolsAsync());
        }

        Publish();
    }

    /// <summary>The temporary switch, before the first turn only (:438-449).</summary>
    public Task SetTemporaryAsync(bool on)
    {
        if (_activeThread is not null || IsStreaming || on == _temporaryChat)
        {
            return Task.CompletedTask;
        }

        _threadLoadId = Guid.NewGuid();
        SwitchDraft(null, on);
        _pendingEnabledTools.Clear();
        _temporaryChat = on;
        if (on)
        {
            _collectTrace = false;
        }

        if (_inlineErrorLabel == TemporaryCannotCollectLabel)
        {
            _inlineErrorLabel = null;
        }

        Publish();
        return Task.CompletedTask;
    }

    /// <summary>Closing the window ends a temporary chat (:455-461).</summary>
    public Task DiscardTemporaryChatOnCloseAsync()
    {
        if (!Temporary)
        {
            return Task.CompletedTask;
        }

        if (SendPending)
        {
            MarkActiveStreamAborted();
        }

        StartNewChat();
        return Task.CompletedTask;
    }

    /// <summary>Collect trace, optimistic, reverted on failure (:463-489).</summary>
    public async Task SetCollectTraceAsync(bool on)
    {
        if (Temporary)
        {
            _collectTrace = false;
            if (on)
            {
                _inlineErrorLabel = TemporaryCannotCollectLabel;
            }

            Publish();
            return;
        }

        bool previous = _collectTrace;
        _collectTrace = on;
        if (_inlineErrorLabel == TemporaryCannotCollectLabel)
        {
            _inlineErrorLabel = null;
        }

        Publish();
        if (_activeThread is not { } thread || !_hasClient)
        {
            return;
        }

        int mine = _generation;
        try
        {
            ChatThreadSummary updated = await _client.UpdateThreadAsync(thread.Id, null, null, null, on).ConfigureAwait(true);
            if (mine != _generation)
            {
                return;
            }

            ApplyUpdatedThread(updated);

            // The composer's flag belongs to the chat now open.
            if (_activeThread?.Id == thread.Id)
            {
                _collectTrace = updated.CollectTrace;
            }
        }
        catch (ChatCallException error)
        {
            if (mine != _generation || _activeThread?.Id != thread.Id)
            {
                return;
            }

            _collectTrace = previous;
            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    /// <summary>Opens a thread: its model is shown, the default kept (:491-528).</summary>
    public Task OpenThreadAsync(string threadId) => ReadThreadAsync(threadId, null);

    /// <summary>A sibling request expires if its account or composer changes during the read.</summary>
    public Task OpenSavedThreadAsync(string threadId, Func<bool> stillCurrent)
    {
        ArgumentNullException.ThrowIfNull(stillCurrent);
        return ReadThreadAsync(threadId, stillCurrent);
    }

    private async Task ReadThreadAsync(string threadId, Func<bool>? stillCurrent)
    {
        ArgumentNullException.ThrowIfNull(threadId);
        if (SendPending || (_activeThread?.Id == threadId && IsStreaming) || stillCurrent?.Invoke() == false)
        {
            return;
        }

        if (!_hasClient)
        {
            SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            Publish();
            return;
        }

        Guid requestId = Guid.NewGuid();
        _threadLoadId = requestId;
        int mine = _generation;
        int ended = _streamsEnded;
        bool Wanted() => mine == _generation && requestId == _threadLoadId && !SendPending && stillCurrent?.Invoke() != false;
        try
        {
            if (await _client.GetWholeThreadAsync(threadId, Wanted).ConfigureAwait(true) is not { } loaded
                || (stillCurrent is not null && (loaded.Thread.Temporary || loaded.Thread.Id != threadId)))
            {
                return;
            }

            if (_activeThread?.Id != loaded.Thread.Id)
            {
                LeaveActiveThread();
                SwitchDraft(loaded.Thread.Id, loaded.Thread.Temporary);
            }
            else if (IsStreaming)
            {
                return;
            }

            _failures.Remove(ChatMethods.GetThread);
            _activeThread = loaded.Thread;
            _messages = loaded.Messages.ToList();
            _versions = KeptVersions(loaded);
            _rereadsDone = _rereadsWanted;
            _temporaryChat = loaded.Thread.Temporary;
            _collectTrace = !loaded.Thread.Temporary && loaded.Thread.CollectTrace;
            _selectedModelId = loaded.Thread.ModelId;
            _inspectedReceiptMessageId = null;
            _inspectedReceipt = null;
            _receiptLoading = false;
            _inlineErrorLabel = null;
            _toolList = null;
            Track(LoadToolsAsync());
            if (ended != _streamsEnded && _messages.Any(m => m.Status == ChatMessageStatus.Streaming))
            {
                // A reply finished while this was read, and its event found
                // no chat here to finish.
                RequestReread();
            }
        }
        catch (ChatCallException error)
        {
            if (mine != _generation || requestId != _threadLoadId || stillCurrent?.Invoke() == false)
            {
                return;
            }

            _failures[ChatMethods.GetThread] = error.Kind;
            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    /// <summary>Sends the draft (:530-635).</summary>
    public Task SendAsync() => Send(null);

    /// <summary>Sends a starter's prompt, leaving the draft as it is.</summary>
    public Task SendStarterAsync(string prompt) => Send(prompt ?? throw new ArgumentNullException(nameof(prompt)));

    private async Task Send(string? promptOverride)
    {
        string trimmed = (promptOverride ?? _draft).Trim();
        if ((trimmed.Length == 0 && _pending.Count == 0) || WaitingForVersion)
        {
            return;
        }

        if (IsStreaming)
        {
            _inlineErrorLabel = StreamAlreadyActiveLabel;
            Publish();
            return;
        }

        if (!_hasClient)
        {
            SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            Publish();
            return;
        }

        int mine = _generation;
        List<PendingAttachment> toSend = _pending;
        string savedDraft = _draft;
        if (promptOverride is null)
        {
            _draft = string.Empty;
        }

        _pending = new List<PendingAttachment>();
        _inlineErrorLabel = null;

        string? modelId = ActiveModelId;
        string tierGuess = ActiveTier;
        string? existingThreadId = _activeThread?.Id;
        bool? temporary = existingThreadId is null ? _temporaryChat : _activeThread?.Temporary;
        bool collect = temporary != true && _collectTrace;

        string provisionalUser = "pending-user-" + Guid.NewGuid().ToString("D");
        string provisionalAssistant = "pending-assistant-" + Guid.NewGuid().ToString("D");
        long nextSeq = (_messages.LastOrDefault()?.Seq ?? 0) + 1;
        DateTimeOffset now = _clock.Now;

        _messages.Add(new ChatMessage(
            provisionalUser, nextSeq, "user", trimmed, null, null, ChatMessageStatus.Complete, null, now,
            toSend.Select(p => new ChatAttachment(p.Id.ToString("D"), p.Input.DisplayName, p.Input.MediaType, p.ByteLen)).ToArray()));
        _messages.Add(new ChatMessage(
            provisionalAssistant, nextSeq + 1, "assistant", string.Empty, modelId, tierGuess, ChatMessageStatus.Streaming, null, now,
            Array.Empty<ChatAttachment>()));
        _activeStreamMessageId = provisionalAssistant;
        Publish();

        try
        {
            IReadOnlyList<string>? initialTools = existingThreadId is null && _pendingEnabledTools.Count > 0
                ? _pendingEnabledTools.OrderBy(x => x, StringComparer.Ordinal).ToArray()
                : null;
            // On a saved thread, sending a cached choice could undo another
            // window's opt-out. Only an explicit toggle may change it.
            ChatSendAck ack = await _client.SendMessageAsync(
                existingThreadId, modelId, temporary, existingThreadId is null ? collect : null,
                trimmed, toSend.Select(p => p.Input).ToArray(), null, initialTools).ConfigureAwait(true);
            if (mine != _generation || _activeStreamMessageId != provisionalAssistant)
            {
                await DiscardUnownedTurn(ack, temporary == true).ConfigureAwait(true);
                return;
            }

            ReconcileAck(ack, provisionalUser, provisionalAssistant, trimmed, temporary ?? false, collect);
        }
        catch (ChatCallException error)
        {
            if (mine != _generation || _activeStreamMessageId != provisionalAssistant)
            {
                return;
            }

            _messages.RemoveAll(m => m.Id == provisionalUser || m.Id == provisionalAssistant);
            ClearStreamState();
            if (promptOverride is null)
            {
                _draft = savedDraft;
            }

            _pending = toSend;
            if (error.Kind == ChatFailureKind.Unreachable)
            {
                SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            }
            else
            {
                _inlineErrorLabel = ExtractChatErrorLabel(error);
            }

            RereadAfterUnfollowedEnd();
        }

        Publish();
    }

    /// <summary>
    /// Asks again from <paramref name="messageId"/> on (:637-696). The part
    /// replaced leaves the screen at once; the core keeps it as an earlier
    /// version, and the thread is read again when the stream ends.
    /// </summary>
    public async Task RegenerateAsync(string messageId)
    {
        if (_activeThread is not { } thread || IsStreaming || WaitingForVersion || !_hasClient)
        {
            return;
        }

        int targetIndex = _messages.FindIndex(m => m.Id == messageId);
        if (targetIndex < 0)
        {
            return;
        }

        int mine = _generation;
        List<ChatMessage> previous = _messages.ToList();
        _inlineErrorLabel = null;
        string provisionalAssistant = "pending-regen-" + Guid.NewGuid().ToString("D");
        long seq = _messages[targetIndex].Seq;
        string modelId = ActiveModelId ?? thread.ModelId;
        string tierGuess = ActiveTier;
        _messages.RemoveRange(targetIndex, _messages.Count - targetIndex);
        _messages.Add(new ChatMessage(
            provisionalAssistant, seq, "assistant", string.Empty, modelId, tierGuess, ChatMessageStatus.Streaming, null, _clock.Now,
            Array.Empty<ChatAttachment>()));
        _activeStreamMessageId = provisionalAssistant;
        _regenerating = true;
        Publish();

        try
        {
            ChatSendAck ack = await _client.SendMessageAsync(
                thread.Id, modelId, thread.Temporary, null, string.Empty, Array.Empty<ChatAttachmentInput>(), messageId).ConfigureAwait(true);
            if (mine != _generation || _activeStreamMessageId != provisionalAssistant)
            {
                await DiscardUnownedTurn(ack, thread.Temporary).ConfigureAwait(true);
                return;
            }

            ReconcileAck(ack, null, provisionalAssistant, thread.Title, thread.Temporary, thread.CollectTrace);
        }
        catch (ChatCallException error)
        {
            if (mine != _generation || _activeStreamMessageId != provisionalAssistant)
            {
                return;
            }

            _messages = previous;
            ClearStreamState();
            if (error.Kind == ChatFailureKind.Unreachable)
            {
                // The request may still have been taken: the next load reads the thread.
                _rereadsWanted++;
                SetPhase(ChatStorePhase.Failed, ChatFailureKind.Unreachable);
            }
            else
            {
                _inlineErrorLabel = ExtractChatErrorLabel(error);
            }

            RereadAfterUnfollowedEnd();
        }

        Publish();
    }

    /// <summary>
    /// Shows version <paramref name="index"/> (1-based) of the regenerated
    /// part that starts at <paramref name="messageId"/>, then reads the
    /// thread again. The core refuses while the thread streams. After a
    /// choice whose messages could not be read, only the read is tried again.
    /// </summary>
    public async Task SelectVersionAsync(string messageId, int index)
    {
        if (_activeThread is not { } thread || !CanSelectVersion
            || _versions.FirstOrDefault(v => v.MessageId == messageId) is not { } version
            || index < 1 || index > version.Count || index == version.Index)
        {
            return;
        }

        int mine = _generation;
        _selectingVersionIn = thread.Id;
        _inlineErrorLabel = null;
        Publish();
        try
        {
            bool chosen = VersionUnread;
            if (!chosen)
            {
                await _client.SelectVersionAsync(thread.Id, messageId, index).ConfigureAwait(true);
            }

            if (mine == _generation && _activeThread?.Id == thread.Id)
            {
                int wanted = ++_rereadsWanted;
                if (!chosen)
                {
                    _versionReread = wanted;
                }

                await RefetchActiveThread().ConfigureAwait(true);
                if (mine == _generation && _activeThread?.Id == thread.Id && _rereadsDone < wanted)
                {
                    // Chosen, but the messages still shown are the old ones.
                    _inlineErrorLabel = GenericErrorLabel;
                }
            }
        }
        catch (ChatCallException error)
        {
            if (mine == _generation && _activeThread?.Id == thread.Id)
            {
                _inlineErrorLabel = ExtractChatErrorLabel(error);
            }
        }
        finally
        {
            if (_selectingVersionIn == thread.Id)
            {
                _selectingVersionIn = null;
            }

            Publish();
        }
    }

    /// <summary>Stop: cancel the stream, and settle from the daemon after the timeout (:698-776).</summary>
    public async Task StopAsync()
    {
        if (!IsStreaming || _isStopping)
        {
            return;
        }

        _isStopping = true;
        ArmStopTimeout();
        Publish();
        if (_activeStreamId is { } streamId && _hasClient)
        {
            await RequestStop(streamId).ConfigureAwait(true);
        }
    }

    private async Task RequestStop(string streamId)
    {
        try
        {
            bool cancelled = await _client.CancelStreamAsync(streamId).ConfigureAwait(true);
            if (!cancelled)
            {
                await ReconcileStoppedStream(streamId).ConfigureAwait(true);
            }
        }
        catch (ChatCallException error)
        {
            if (_activeStreamId != streamId)
            {
                return;
            }

            _isStopping = false;
            CancelStopTimeout();
            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    private async Task ReconcileStoppedStream(string streamId)
    {
        if (_activeStreamId != streamId || _activeThread?.Id is not { } threadId || _activeStreamMessageId is not { } messageId)
        {
            return;
        }

        int mine = _generation;
        try
        {
            if (await _client.GetWholeThreadAsync(threadId, () => mine == _generation && _activeStreamId == streamId).ConfigureAwait(true) is not { } loaded)
            {
                return;
            }

            ChatMessage? message = loaded.Messages.FirstOrDefault(m => m.Id == messageId);
            if (_regenerating && message?.Status != ChatMessageStatus.Streaming)
            {
                // Completed, or put back: either way the thread is the core's to tell.
                ClearStreamState();
                RequestReread();
                return;
            }

            if (message is null || message.Status == ChatMessageStatus.Streaming)
            {
                return;
            }

            int index = _messages.FindIndex(m => m.Id == messageId);
            if (index < 0)
            {
                return;
            }

            _messages[index] = message;
            ClearStreamState();
        }
        catch (ChatCallException error)
        {
            if (mine != _generation || _activeStreamId != streamId)
            {
                return;
            }

            _isStopping = false;
            CancelStopTimeout();
            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    private void ArmStopTimeout()
    {
        _stopTimeoutCts?.Cancel();
        var cts = new CancellationTokenSource();
        _stopTimeoutCts = cts;
        int mine = _generation;
        Track(Wait());

        async Task Wait()
        {
            try
            {
                await _clock.Delay(_stopTimeout, cts.Token).ConfigureAwait(true);
            }
            catch (OperationCanceledException)
            {
                return;
            }

            if (cts.IsCancellationRequested || mine != _generation || !_isStopping)
            {
                return;
            }

            await SettleStopAfterTimeout().ConfigureAwait(true);
        }
    }

    private void CancelStopTimeout()
    {
        _stopTimeoutCts?.Cancel();
        _stopTimeoutCts = null;
    }

    private async Task SettleStopAfterTimeout()
    {
        string? messageId = _activeStreamMessageId;
        int mine = _generation;
        if (messageId is not null && _activeThread?.Id is { } threadId && _hasClient)
        {
            try
            {
                bool Wanted() => mine == _generation && _isStopping && _activeStreamMessageId == messageId;
                if (await _client.GetWholeThreadAsync(threadId, Wanted).ConfigureAwait(true) is { } loaded
                    && loaded.Messages.FirstOrDefault(m => m.Id == messageId) is { } message
                    && message.Status != ChatMessageStatus.Streaming)
                {
                    int index = _messages.FindIndex(m => m.Id == messageId);
                    if (index >= 0)
                    {
                        _messages[index] = message;
                    }
                }
            }
            catch (ChatCallException)
            {
                // Settled below either way.
            }
        }

        if (mine != _generation || !_isStopping || _activeStreamMessageId != messageId)
        {
            return;
        }

        MarkActiveStreamAborted();
        await RunOwedReread().ConfigureAwait(true);
        Publish();
    }

    private void AbandonStream()
    {
        string? streamId = _activeStreamId;
        MarkActiveStreamAborted();
        if (streamId is not null && _hasClient)
        {
            Track(Quietly(() => _client.CancelStreamAsync(streamId)));
        }
    }

    /// <summary>
    /// Leaves the open thread: its stream is cancelled, then a temporary
    /// thread is deleted from the daemon's RAM-only store (:793-807).
    /// </summary>
    private void LeaveActiveThread()
    {
        ChatThreadSummary? leaving = _activeThread;
        string? streamId = _activeStreamId;
        MarkActiveStreamAborted();
        string? temporaryId = leaving?.Temporary == true ? leaving.Id : null;
        if (!_hasClient || (streamId is null && temporaryId is null))
        {
            return;
        }

        Track(Leave());

        async Task Leave()
        {
            if (streamId is not null)
            {
                await Quietly(() => _client.CancelStreamAsync(streamId)).ConfigureAwait(true);
            }

            if (temporaryId is not null)
            {
                await Quietly(() => _client.DeleteThreadAsync(temporaryId)).ConfigureAwait(true);
            }
        }
    }

    /// <summary>A turn the store gave up on before its ack: cancel it, and delete a temporary thread no one shows (:813-820).</summary>
    private async Task DiscardUnownedTurn(ChatSendAck ack, bool temporary)
    {
        await Quietly(() => _client.CancelStreamAsync(ack.StreamId)).ConfigureAwait(true);
        if (temporary && _activeThread?.Id != ack.ThreadId)
        {
            await Quietly(() => _client.DeleteThreadAsync(ack.ThreadId)).ConfigureAwait(true);
        }
    }

    public async Task TogglePinAsync(string threadId)
    {
        if (!_hasClient || FindThread(threadId) is not { } thread)
        {
            return;
        }

        int mine = _generation;
        try
        {
            ChatThreadSummary updated = await _client.UpdateThreadAsync(thread.Id, null, null, !thread.Pinned, null).ConfigureAwait(true);
            if (mine != _generation)
            {
                return;
            }

            ApplyUpdatedThread(updated);
        }
        catch (ChatCallException error)
        {
            if (mine != _generation)
            {
                return;
            }

            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    public async Task RenameAsync(string threadId, string title)
    {
        string trimmed = (title ?? string.Empty).Trim();
        if (trimmed.Length == 0 || !_hasClient || FindThread(threadId) is not { } thread)
        {
            return;
        }

        int mine = _generation;
        try
        {
            ChatThreadSummary updated = await _client.UpdateThreadAsync(thread.Id, trimmed, null, null, null).ConfigureAwait(true);
            if (mine != _generation)
            {
                return;
            }

            ApplyUpdatedThread(updated);
        }
        catch (ChatCallException error)
        {
            if (mine != _generation)
            {
                return;
            }

            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    public async Task DeleteAsync(string threadId)
    {
        if (!_hasClient || (_activeThread?.Id == threadId && SendPending))
        {
            return;
        }

        int mine = _generation;
        if (_activeThread?.Id == threadId)
        {
            StartNewChat();
        }

        try
        {
            await _client.DeleteThreadAsync(threadId).ConfigureAwait(true);
            if (mine != _generation)
            {
                return;
            }

            _threads.RemoveAll(t => t.Id == threadId);
            _savedDrafts.Remove(threadId);
        }
        catch (ChatCallException error)
        {
            if (mine != _generation)
            {
                return;
            }

            _inlineErrorLabel = ExtractChatErrorLabel(error);
        }

        Publish();
    }

    /// <summary>Opens the receipt drawer on a reply (:877-895).</summary>
    public async Task InspectReceiptAsync(string messageId)
    {
        _inspectedReceiptMessageId = messageId;
        _receiptLoading = true;
        Publish();
        if (!_hasClient)
        {
            _receiptLoading = false;
            Publish();
            return;
        }

        int mine = _generation;
        try
        {
            ChatReceiptLookup lookup = await _client.GetReceiptAsync(messageId).ConfigureAwait(true);
            if (mine != _generation || _inspectedReceiptMessageId != messageId)
            {
                return;
            }

            _inspectedReceipt = lookup.Found ? lookup.Receipt : null;
            _inspectedEarlierRounds = lookup.Found && lookup.EarlierRounds is not null
                ? lookup.EarlierRounds
                : Array.Empty<ChatReceipt>();
            _receiptLoading = false;
        }
        catch (ChatCallException)
        {
            if (mine != _generation || _inspectedReceiptMessageId != messageId)
            {
                return;
            }

            _inspectedReceipt = null;
            _inspectedEarlierRounds = Array.Empty<ChatReceipt>();
            _receiptLoading = false;
        }

        Publish();
    }

    public Task VerifyReceiptAgainAsync() =>
        _inspectedReceiptMessageId is { } id ? InspectReceiptAsync(id) : Task.CompletedTask;

    public void CloseReceipt()
    {
        _inspectedReceiptMessageId = null;
        _inspectedReceipt = null;
        _inspectedEarlierRounds = Array.Empty<ChatReceipt>();
        _receiptLoading = false;
        Publish();
    }

    /// <summary>
    /// Stages a file for the next turn (:905-948): eight at most, 256 KiB
    /// each, 1 MiB a turn, UTF-8 text only, never a link. False with a label
    /// when refused.
    /// </summary>
    public Task<bool> AddAttachmentAsync(string path)
    {
        bool added = AddAttachment(path);
        Publish();
        return Task.FromResult(added);
    }

    private bool AddAttachment(string path)
    {
        if (_pending.Count >= MaxAttachmentsPerTurn)
        {
            _inlineErrorLabel = AttachmentTooLargeLabel;
            return false;
        }

        ChatAttachmentFile? file;
        try
        {
            file = string.IsNullOrEmpty(path) ? null : _readAttachment(path);
        }
        catch (Exception exception) when (exception is System.IO.IOException or UnauthorizedAccessException or ArgumentException or NotSupportedException)
        {
            file = null;
        }

        if (file is null)
        {
            _inlineErrorLabel = AttachmentInvalidLabel;
            return false;
        }

        long total = _pending.Sum(p => p.ByteLen);
        if (file.ByteLength > MaxAttachmentBytes || total + file.ByteLength > MaxTurnAttachmentBytes)
        {
            _inlineErrorLabel = AttachmentTooLargeLabel;
            return false;
        }

        _pending.Add(new PendingAttachment(Guid.NewGuid(), new ChatAttachmentInput(file.DisplayName, file.MediaType, file.Text), file.ByteLength));
        if (_inlineErrorLabel is AttachmentTooLargeLabel or AttachmentInvalidLabel)
        {
            _inlineErrorLabel = null;
        }

        return true;
    }

    public void RemoveAttachment(int index)
    {
        if (index >= 0 && index < _pending.Count)
        {
            _pending = _pending.Where((_, i) => i != index).ToList();
            Publish();
        }
    }

    public void ClearInlineError()
    {
        _inlineErrorLabel = null;
        Publish();
    }

    public void ClearSignInRequiredError()
    {
        if (IsSignInRequiredError)
        {
            _inlineErrorLabel = null;
            Publish();
        }
    }

    public async Task LoadToolsAsync()
    {
        if (!_hasClient)
        {
            return;
        }

        int mine = _generation;
        int request = ++_toolsRequest;
        string? threadId = _activeThread?.Id;
        string? modelId = ActiveModelId;
        try
        {
            ChatToolList loaded = await _client.ListToolsAsync(threadId, modelId).ConfigureAwait(true);
            if (mine != _generation || request != _toolsRequest)
            {
                return;
            }

            // The first send or the initial model list may have resolved
            // while we waited, without another tools request.
            if (threadId != _activeThread?.Id || modelId != ActiveModelId)
            {
                await LoadToolsAsync().ConfigureAwait(true);
                return;
            }

            _toolList = loaded;
            Publish();
        }
        catch (ChatCallException)
        {
            // Older daemons without chat_list_tools leave ToolList null.
        }
    }

    public async Task SetToolEnabledAsync(string group, bool enabled)
    {
        if (!_hasClient)
        {
            return;
        }

        if (_activeThread is { } thread)
        {
            int mine = _generation;
            try
            {
                IReadOnlyList<string> updatedTools = await _client.SetToolEnabledAsync(thread.Id, group, enabled).ConfigureAwait(true);
                if (mine != _generation)
                {
                    return;
                }

                int tIdx = _threads.FindIndex(t => t.Id == thread.Id);
                if (tIdx >= 0)
                {
                    _threads[tIdx] = _threads[tIdx] with { EnabledTools = updatedTools };
                }

                // The person may have opened another chat meanwhile: this
                // reply is only about the one it was asked for.
                if (_activeThread?.Id == thread.Id)
                {
                    _activeThread = _activeThread with { EnabledTools = updatedTools };
                    await LoadToolsAsync().ConfigureAwait(true);
                }
            }
            catch (ChatCallException error)
            {
                if (mine != _generation || _activeThread?.Id != thread.Id)
                {
                    return;
                }

                _inlineErrorLabel = ExtractChatErrorLabel(error);
            }
        }
        else
        {
            if (enabled)
            {
                _pendingEnabledTools.Add(group);
            }
            else
            {
                _pendingEnabledTools.Remove(group);
            }

            if (_toolList is not null)
            {
                _toolList = _toolList with
                {
                    Groups = _toolList.Groups
                        .Select(g => g.Group == group ? g with { Enabled = enabled } : g)
                        .ToArray(),
                };
            }
        }

        Publish();
    }

    /// <summary>Whether a resolve for <paramref name="callId"/> is out to the daemon; its card's actions wait.</summary>
    public bool IsResolvingToolCall(string callId) => _resolvingToolCalls.Contains(callId);

    /// <summary>The call ids whose resolve is out to the daemon, in ordinal order.</summary>
    public IReadOnlyList<string> ResolvingToolCallIds => _resolvingToolCalls.OrderBy(id => id, StringComparer.Ordinal).ToArray();

    /// <summary>
    /// Sends an approval card's decision. The card stays up until the daemon
    /// answers: a call that fails never reached it, so the daemon still waits
    /// and the card stays, with the error. Any answer, <c>resolved</c> or not,
    /// means the daemon no longer waits on it, and the card goes. A second
    /// decision while one is out is dropped.
    /// </summary>
    public async Task ResolveToolCallAsync(string callId, ChatToolDecision decision)
    {
        if (!_hasClient || !_resolvingToolCalls.Add(callId))
        {
            return;
        }

        Publish();
        try
        {
            await _client.ResolveToolCallAsync(callId, decision).ConfigureAwait(true);
            RemovePendingApproval(callId);
            if (_resolveErrorLabel is not null && _inlineErrorLabel == _resolveErrorLabel)
            {
                _inlineErrorLabel = null;
            }

            _resolveErrorLabel = null;
        }
        catch (ChatCallException error)
        {
            _inlineErrorLabel = ExtractChatErrorLabel(error);
            _resolveErrorLabel = _inlineErrorLabel;
        }
        finally
        {
            _resolvingToolCalls.Remove(callId);
            Publish();
        }
    }

    /// <summary><c>mediaType(for:)</c> (:1279-1288): JSON, Markdown, else plain text.</summary>
    public static string MediaType(string? extension) => (extension ?? string.Empty).TrimStart('.').ToLowerInvariant() switch
    {
        "json" => "application/json",
        "md" or "markdown" => "text/markdown",
        _ => "text/plain",
    };

    // ---- Events ----------------------------------------------------------------

    /// <summary>Applies one event; events are applied one at a time, in order, as the Mac's loop does (:272-275).</summary>
    public void HandleEvent(ChatEvent e) => Track(HandleEventAsync(e));

    /// <summary>As <see cref="HandleEvent"/>, completing once this event has been applied.</summary>
    public Task HandleEventAsync(ChatEvent e)
    {
        ArgumentNullException.ThrowIfNull(e);
        var done = new TaskCompletionSource(TaskCreationOptions.None);
        _events.Enqueue((e, done));
        if (!_draining)
        {
            Track(Drain());
        }

        return done.Task;
    }

    private async Task Drain()
    {
        _draining = true;
        try
        {
            while (_events.Count > 0)
            {
                (ChatEvent next, TaskCompletionSource done) = _events.Dequeue();
                try
                {
                    await Apply(next).ConfigureAwait(true);
                }
                finally
                {
                    Publish();
                    done.TrySetResult();
                }
            }
        }
        finally
        {
            _draining = false;
        }
    }

    private async Task Apply(ChatEvent e)
    {
        switch (e)
        {
            case ChatEvent.Delta d:
                ApplyStreamDelta(d.Value);
                break;
            case ChatEvent.Done d:
                ApplyStreamDone(d.Value);
                break;
            case ChatEvent.Error err:
                ApplyStreamError(err.Value);
                break;
            case ChatEvent.ReceiptUpdated r:
                await ApplyReceiptUpdated(r.Value).ConfigureAwait(true);
                break;
            case ChatEvent.ThreadsChanged changed:
                if (changed.Value.Reason == "deleted")
                {
                    if (_activeThread?.Id == changed.Value.ThreadId)
                    {
                        AbandonStream();
                        StartNewChat();
                    }

                    _savedDrafts.Remove(changed.Value.ThreadId);
                    _pendingApprovalsByThread.Remove(changed.Value.ThreadId);
                }

                await LoadThreadsAsync().ConfigureAwait(true);
                break;
            case ChatEvent.ToolCallStarted started:
                _runningToolCalls.RemoveAll(c => c.CallId == started.Value.CallId);
                _runningToolCalls.Add(started.Value);
                break;
            case ChatEvent.ToolApprovalRequested req:
                if (!_pendingApprovalsByThread.TryGetValue(req.Value.ThreadId, out List<ChatToolApprovalRequest>? pendingList))
                {
                    pendingList = new List<ChatToolApprovalRequest>();
                    _pendingApprovalsByThread[req.Value.ThreadId] = pendingList;
                }

                pendingList.RemoveAll(a => a.CallId == req.Value.CallId);
                pendingList.Add(req.Value);
                break;
            case ChatEvent.ToolCallFinished finished:
                _runningToolCalls.RemoveAll(c => c.CallId == finished.Value.CallId);
                RemovePendingApproval(finished.Value.CallId);
                if (_activeThread?.Id == finished.Value.ThreadId)
                {
                    await RefetchActiveThread().ConfigureAwait(true);
                }

                break;
            case ChatEvent.Resync:
                if (IsStreaming)
                {
                    _streamMissedDeltas = true;
                }

                await LoadAsync().ConfigureAwait(true);
                await RefetchActiveThread().ConfigureAwait(true);
                if (_isStopping && _activeStreamId is { } streamId && _hasClient)
                {
                    await ReconcileStoppedStream(streamId).ConfigureAwait(true);
                }

                // Finished events may have been dropped: only the stream
                // still running can have a tool call out or a card the
                // daemon waits on.
                ClearToolState(streamId => streamId != _activeStreamId);
                break;
        }
    }

    private void ApplyStreamDelta(ChatStreamDelta delta)
    {
        int index = _messages.FindIndex(m => m.Id == delta.MessageId);
        if (index >= 0)
        {
            if (delta.StreamId != _activeStreamId || delta.MessageId != _activeStreamMessageId)
            {
                return;
            }

            if (_lastAppliedDeltaSeq is { } last)
            {
                if (delta.Seq <= last)
                {
                    return;
                }

                if (delta.Seq > unchecked(last + 1))
                {
                    _streamMissedDeltas = true;
                }
            }

            _lastAppliedDeltaSeq = delta.Seq;
            _messages[index] = _messages[index] with { Content = _messages[index].Content + delta.Delta };
        }
        else if (AwaitingProvisional)
        {
            if (!_bufferedDeltas.TryGetValue(delta.MessageId, out List<ChatStreamDelta>? list))
            {
                _bufferedDeltas[delta.MessageId] = list = new List<ChatStreamDelta>();
            }

            list.Add(delta);
        }
    }

    private void ApplyStreamDone(ChatStreamDone done)
    {
        _streamsEnded++;
        ClearToolState(streamId => streamId == done.StreamId);
        int index = _messages.FindIndex(m => m.Id == done.MessageId);
        if (index < 0)
        {
            if (AwaitingProvisional)
            {
                _bufferedDone[done.MessageId] = done;
            }
            else if (_activeThread?.Id == done.ThreadId)
            {
                RequestReread();
            }

            return;
        }

        if (_activeStreamId != done.StreamId && _activeStreamMessageId != done.MessageId)
        {
            // A reply this window did not follow: its text was never applied,
            // so it is not marked finished until it has been read.
            RequestReread();
            return;
        }

        ChatMessage message = _messages[index] with { Status = done.Status };
        if (done.Status == ChatMessageStatus.Complete)
        {
            message = message with
            {
                ReceiptSummary = new ChatReceiptSummary(done.Proof, done.ModelId, done.Tier, done.PricedMicros, done.InputTokens, done.OutputTokens),
            };
        }

        // Losing every delta leaves no sequence gap to detect. Keep the
        // placeholder until we have the actual reply (or its tool calls).
        bool missingText = done.Status == ChatMessageStatus.Complete && message.Content.Length == 0;
        if (!missingText)
        {
            _messages[index] = message;
        }

        if (missingText || _streamMissedDeltas || _regenerating || done.Restored)
        {
            _rereadsWanted++;
        }

        ClearStreamState();
        Track(RunOwedReread());

        DateTimeOffset now = _clock.Now;
        if (_activeThread?.Id == done.ThreadId)
        {
            _activeThread = _activeThread with { LastProof = done.Proof, UpdatedAt = now };
        }

        int t = _threads.FindIndex(x => x.Id == done.ThreadId);
        if (t >= 0)
        {
            _threads[t] = _threads[t] with { LastProof = done.Proof, UpdatedAt = now };
        }
    }

    private void ApplyStreamError(ChatStreamError error)
    {
        _streamsEnded++;
        ClearToolState(streamId => streamId == error.StreamId);
        int index = _messages.FindIndex(m => m.Id == error.MessageId);
        if (index < 0)
        {
            if (AwaitingProvisional)
            {
                _bufferedError[error.MessageId] = error;
            }
            else if (_activeThread?.Id == error.ThreadId)
            {
                RequestReread();
            }

            return;
        }

        _messages[index] = _messages[index] with { Status = ChatMessageStatus.Error, ErrorLabel = error.ErrorLabel };
        _inlineErrorLabel = error.ErrorLabel;
        bool followed = _activeStreamId == error.StreamId || _activeStreamMessageId == error.MessageId;
        if (!followed || _regenerating || error.Restored)
        {
            // The error stays above the composer while the thread is read.
            _rereadsWanted++;
        }

        if (followed)
        {
            ClearStreamState();
        }

        Track(RunOwedReread());
    }

    private async Task ApplyReceiptUpdated(ChatReceiptUpdated updated)
    {
        int index = _messages.FindIndex(m => m.Id == updated.MessageId);
        if (index < 0)
        {
            if (AwaitingProvisional)
            {
                _bufferedReceipts[updated.MessageId] = updated;
            }

            return;
        }

        ChatReceiptSummary? existing = _messages[index].ReceiptSummary;
        _messages[index] = _messages[index] with
        {
            ReceiptSummary = new ChatReceiptSummary(
                updated.Proof, updated.ModelId, updated.Tier, existing?.PricedMicros, existing?.InputTokens, existing?.OutputTokens),
        };
        if (_activeThread?.Id == updated.ThreadId)
        {
            _activeThread = _activeThread with { LastProof = updated.Proof };
        }

        int t = _threads.FindIndex(x => x.Id == updated.ThreadId);
        if (t >= 0)
        {
            _threads[t] = _threads[t] with { LastProof = updated.Proof };
        }

        if (_inspectedReceiptMessageId == updated.MessageId)
        {
            await InspectReceiptAsync(updated.MessageId).ConfigureAwait(true);
        }
    }

    // ---- Helpers -------------------------------------------------------------

    private bool AwaitingProvisional => _activeStreamMessageId?.StartsWith("pending-", StringComparison.Ordinal) == true;

    private ChatFailureKind? Failure(string method) => _failures.TryGetValue(method, out ChatFailureKind kind) ? kind : null;

    private ChatThreadSummary? FindThread(string threadId) =>
        _threads.FirstOrDefault(t => t.Id == threadId) ?? (_activeThread?.Id == threadId ? _activeThread : null);

    private void SetPhase(ChatStorePhase phase, ChatFailureKind? failure)
    {
        _phase = phase;
        _phaseFailure = phase == ChatStorePhase.Failed ? failure : null;
    }

    /// <summary>Parks the composer of the thread being left and restores the next one's (:1006-1019).</summary>
    private void SwitchDraft(string? threadId, bool temporary)
    {
        if (!Temporary)
        {
            string? key = _activeThread?.Id;
            ComposerDraft? parked = _draft.Length == 0 && _pending.Count == 0 ? null : new ComposerDraft(_draft, _pending.ToList());
            if (key is null)
            {
                _savedNewChatDraft = parked;
            }
            else if (parked is null)
            {
                _savedDrafts.Remove(key);
            }
            else
            {
                _savedDrafts[key] = parked;
            }
        }

        ComposerDraft? next = null;
        if (!temporary)
        {
            if (threadId is null)
            {
                next = _savedNewChatDraft;
                _savedNewChatDraft = null;
            }
            else if (_savedDrafts.Remove(threadId, out ComposerDraft? found))
            {
                next = found;
            }
        }

        _draft = next?.Text ?? string.Empty;
        _pending = next?.Attachments.ToList() ?? new List<PendingAttachment>();
        _composerId = Guid.NewGuid();
    }

    private void ReconcileAck(
        ChatSendAck ack, string? provisionalUser, string provisionalAssistant, string fallbackTitle, bool temporary, bool collectTrace)
    {
        // Reads started before the ack do not contain this turn. Ignore
        // those snapshots and honor any owed reread at stream end.
        _threadLoadId = Guid.NewGuid();
        if (provisionalUser is not null)
        {
            int u = _messages.FindIndex(m => m.Id == provisionalUser);
            if (u >= 0)
            {
                _messages[u] = _messages[u] with { Id = ack.UserMessageId };
            }
        }

        int a = _messages.FindIndex(m => m.Id == provisionalAssistant);
        if (a >= 0)
        {
            _messages[a] = _messages[a] with
            {
                Id = ack.AssistantMessageId,
                Role = "assistant",
                ModelId = ack.ModelId,
                Tier = ack.Tier,
                Status = ChatMessageStatus.Streaming,
                ErrorLabel = null,
                Attachments = Array.Empty<ChatAttachment>(),
                ReceiptSummary = null,
            };
        }

        _activeStreamId = ack.StreamId;
        _activeStreamMessageId = ack.AssistantMessageId;
        _lastAppliedDeltaSeq = null;
        _streamMissedDeltas = false;

        if (_activeThread is null)
        {
            DateTimeOffset now = _clock.Now;
            var summary = new ChatThreadSummary(
                ack.ThreadId, FallbackTitle(fallbackTitle), ack.ModelId, ack.Tier, false, !temporary && collectTrace, temporary,
                _messages.Count, now, now);
            _activeThread = summary;
            if (!temporary)
            {
                ApplyUpdatedThread(summary);
            }
        }

        if (_bufferedDeltas.Remove(ack.AssistantMessageId, out List<ChatStreamDelta>? deltas))
        {
            foreach (ChatStreamDelta delta in deltas)
            {
                ApplyStreamDelta(delta);
            }
        }

        if (_bufferedDone.Remove(ack.AssistantMessageId, out ChatStreamDone? done))
        {
            ApplyStreamDone(done);
        }

        if (_bufferedError.Remove(ack.AssistantMessageId, out ChatStreamError? error))
        {
            ApplyStreamError(error);
        }

        if (_bufferedReceipts.Remove(ack.AssistantMessageId, out ChatReceiptUpdated? receipt))
        {
            Track(ApplyReceiptAndPublish(receipt));
        }

        RereadAfterUnfollowedEnd();

        if (_isStopping && _activeStreamId == ack.StreamId && _hasClient)
        {
            Track(RequestStop(ack.StreamId));
        }
    }

    private async Task ApplyReceiptAndPublish(ChatReceiptUpdated receipt)
    {
        await ApplyReceiptUpdated(receipt).ConfigureAwait(true);
        Publish();
    }

    /// <summary>
    /// A new thread's title before the daemon names it (:1067-1068): the
    /// first non-empty line (any Unicode newline), cut to 120 grapheme clusters.
    /// </summary>
    public static string FallbackTitle(string text)
    {
        string firstLine = (text ?? string.Empty)
            .Split(new[] { '\n', '\r', '\u000B', '\u000C', '\u0085', '\u2028', '\u2029' }, StringSplitOptions.RemoveEmptyEntries)
            .FirstOrDefault() ?? string.Empty;
        var info = new StringInfo(firstLine);
        return info.LengthInTextElements <= FallbackTitleLength ? firstLine : info.SubstringByTextElements(0, FallbackTitleLength);
    }

    private void ApplyUpdatedThread(ChatThreadSummary updated)
    {
        if (_activeThread?.Id == updated.Id)
        {
            _activeThread = updated;
        }

        if (updated.Temporary)
        {
            return;
        }

        int index = _threads.FindIndex(t => t.Id == updated.Id);
        if (index >= 0)
        {
            _threads[index] = updated;
        }
        else
        {
            _threads.Insert(0, updated);
        }
    }

    private void MarkActiveStreamAborted()
    {
        if (_activeStreamMessageId is { } messageId)
        {
            int index = _messages.FindIndex(m => m.Id == messageId);
            if (index >= 0 && _messages[index].Status == ChatMessageStatus.Streaming)
            {
                _messages[index] = _messages[index] with { Status = ChatMessageStatus.Cancelled };
            }
        }

        if (_regenerating)
        {
            // The core puts the replaced reply back; this list still lacks it.
            _rereadsWanted++;
        }

        ClearStreamState();
    }

    private void ClearStreamState()
    {
        _activeStreamId = null;
        _activeStreamMessageId = null;
        _isStopping = false;
        _lastAppliedDeltaSeq = null;
        _streamMissedDeltas = false;
        _regenerating = false;
        CancelStopTimeout();
    }

    /// <summary>Only what there is a choice between.</summary>
    private static IReadOnlyList<ChatMessageVersion> KeptVersions(ChatThread loaded) =>
        loaded.Versions.Where(v => v.Count >= 2).ToArray();

    private void RequestReread()
    {
        _rereadsWanted++;
        Track(RunOwedReread());
    }

    private Task RunOwedReread() => _rereadsDone < _rereadsWanted ? RefetchActiveThread() : Task.CompletedTask;

    /// <summary>
    /// After a send is settled: an end event held for it that was about
    /// another reply in this thread asks for the thread to be read again.
    /// </summary>
    private void RereadAfterUnfollowedEnd()
    {
        string? threadId = _activeThread?.Id;
        bool unfollowed = threadId is not null
            && (_bufferedDone.Values.Any(d => d.ThreadId == threadId) || _bufferedError.Values.Any(e => e.ThreadId == threadId));
        _bufferedDone.Clear();
        _bufferedError.Clear();
        if (unfollowed)
        {
            RequestReread();
        }
    }

    /// <summary>
    /// Re-reads the open thread after events may have been lost
    /// (:1238-1262), a reply was regenerated, or one finished that this
    /// window did not follow.
    /// </summary>
    private async Task RefetchActiveThread()
    {
        if (_activeThread?.Id is not { } threadId || !_hasClient || SendPending)
        {
            return;
        }

        int mine = _generation;
        Guid requestId = _threadLoadId;
        int answers = _rereadsWanted;
        int serial = ++_refetches;
        int ended = _streamsEnded;
        bool Wanted() =>
            mine == _generation && requestId == _threadLoadId && _activeThread?.Id == threadId && !SendPending && serial > _refetchApplied;
        ChatThread? loaded;
        try
        {
            loaded = await _client.GetWholeThreadAsync(threadId, Wanted).ConfigureAwait(true);
        }
        catch (ChatCallException)
        {
            return;
        }

        if (loaded is null)
        {
            return;
        }

        List<ChatMessage> refreshed = loaded.Messages.ToList();
        if (_activeStreamMessageId is { } streamingId)
        {
            int index = refreshed.FindIndex(m => m.Id == streamingId);
            if (index >= 0 ? refreshed[index].Status != ChatMessageStatus.Streaming : _regenerating)
            {
                // Finished; or a regenerated reply that is no longer there,
                // because the core put the earlier version back.
                ClearStreamState();
            }
            else if (_messages.FirstOrDefault(m => m.Id == streamingId) is { } local)
            {
                if (index >= 0)
                {
                    refreshed[index] = local;
                }
                else
                {
                    refreshed.Add(local);
                }
            }
        }

        if (ended != _streamsEnded && refreshed.Any(m => m.Status == ChatMessageStatus.Streaming && m.Id != _activeStreamMessageId))
        {
            // Read before a reply finished that has finished since.
            await RefetchActiveThread().ConfigureAwait(true);
            return;
        }

        _refetchApplied = serial;
        _rereadsDone = Math.Max(_rereadsDone, answers);
        _messages = refreshed;
        _versions = KeptVersions(loaded);
        _activeThread = loaded.Thread;
        Publish();
    }

    /// <summary>The label for a failed action: the daemon's fixed label, else the generic one (:1267-1277).</summary>
    public static string ExtractChatErrorLabel(Exception error) =>
        error is ChatCallException { Kind: ChatFailureKind.Daemon, Label: { Length: > 0 } label } ? label : GenericErrorLabel;

    private static async Task Quietly(Func<Task> call)
    {
        try
        {
            await call().ConfigureAwait(true);
        }
        catch (ChatCallException)
        {
            // Failures of clean-up calls are dropped, as the Mac drops them.
        }
    }

    private void Track(Task task)
    {
        if (task.IsCompleted)
        {
            return;
        }

        _background.Add(task);
        _ = task.ContinueWith(
            t =>
            {
                _ = t.Exception;
            },
            CancellationToken.None,
            TaskContinuationOptions.OnlyOnFaulted | TaskContinuationOptions.ExecuteSynchronously,
            TaskScheduler.Default);
    }

    /// <summary>Completes when every call and event the store started has finished. For tests.</summary>
    internal async Task WhenIdleAsync()
    {
        while (true)
        {
            _background.RemoveAll(t => t.IsCompleted);
            if (_background.Count == 0)
            {
                return;
            }

            await Task.WhenAny(_background).ConfigureAwait(true);
        }
    }

    // ---- Change notification -------------------------------------------------

    private static readonly string[] Published =
    {
        nameof(Phase), nameof(IsCoreDown), nameof(Awaiting), nameof(ModelsPhase), nameof(ThreadsPhase), nameof(Catalog),
        nameof(SelectedModelId), nameof(DefaultModelId), nameof(Threads), nameof(SearchQuery), nameof(VisibleSections),
        nameof(ActiveThreadId), nameof(ActiveThread), nameof(Messages), nameof(Versions), nameof(CanSelectVersion), nameof(WaitingForVersion), nameof(Draft), nameof(PendingAttachments),
        nameof(ComposerId), nameof(Temporary), nameof(CollectTrace), nameof(IsStreaming), nameof(IsStopping),
        nameof(SendPending), nameof(ErrorLabel), nameof(IsSignInRequiredError), nameof(IsBalanceTooLow),
        nameof(ReceiptMessageId), nameof(Receipt), nameof(EarlierRounds), nameof(ReceiptLoading), nameof(CanSend), nameof(CanToggleTemporary),
        nameof(CanToggleCollectTrace), nameof(ActiveModelId), nameof(ActiveModelDisplayName), nameof(ActiveTier),
        nameof(LatestAssistantMessage), nameof(ToolList), nameof(ActiveEnabledTools),
        nameof(ActiveRunningToolCalls), nameof(ActivePendingApprovals), nameof(ResolvingToolCallIds),
    };

    private Dictionary<string, object?> Snapshot()
    {
        var values = new Dictionary<string, object?>(StringComparer.Ordinal);
        values[nameof(Phase)] = Phase;
        values[nameof(IsCoreDown)] = IsCoreDown;
        values[nameof(Awaiting)] = Awaiting;
        values[nameof(ModelsPhase)] = ModelsPhase;
        values[nameof(ThreadsPhase)] = ThreadsPhase;
        values[nameof(Catalog)] = Catalog;
        values[nameof(SelectedModelId)] = SelectedModelId;
        values[nameof(DefaultModelId)] = DefaultModelId;
        values[nameof(Threads)] = Threads;
        values[nameof(SearchQuery)] = SearchQuery;
        values[nameof(VisibleSections)] = VisibleSections.SelectMany(s => s.Threads.Select(t => (s.Bucket, t))).ToArray();
        values[nameof(ActiveThreadId)] = ActiveThreadId;
        values[nameof(ActiveThread)] = ActiveThread;
        values[nameof(Messages)] = Messages;
        values[nameof(Versions)] = Versions;
        values[nameof(CanSelectVersion)] = CanSelectVersion;
        values[nameof(WaitingForVersion)] = WaitingForVersion;
        values[nameof(Draft)] = Draft;
        values[nameof(PendingAttachments)] = PendingAttachments;
        values[nameof(ComposerId)] = ComposerId;
        values[nameof(Temporary)] = Temporary;
        values[nameof(CollectTrace)] = CollectTrace;
        values[nameof(IsStreaming)] = IsStreaming;
        values[nameof(IsStopping)] = IsStopping;
        values[nameof(SendPending)] = SendPending;
        values[nameof(ErrorLabel)] = ErrorLabel;
        values[nameof(IsSignInRequiredError)] = IsSignInRequiredError;
        values[nameof(IsBalanceTooLow)] = IsBalanceTooLow;
        values[nameof(ReceiptMessageId)] = ReceiptMessageId;
        values[nameof(Receipt)] = Receipt;
        values[nameof(EarlierRounds)] = EarlierRounds;
        values[nameof(ReceiptLoading)] = ReceiptLoading;
        values[nameof(CanSend)] = CanSend;
        values[nameof(CanToggleTemporary)] = CanToggleTemporary;
        values[nameof(CanToggleCollectTrace)] = CanToggleCollectTrace;
        values[nameof(ActiveModelId)] = ActiveModelId;
        values[nameof(ActiveModelDisplayName)] = ActiveModelDisplayName;
        values[nameof(ActiveTier)] = ActiveTier;
        values[nameof(LatestAssistantMessage)] = LatestAssistantMessage;
        values[nameof(ToolList)] = ToolList;
        values[nameof(ActiveEnabledTools)] = ActiveEnabledTools;
        values[nameof(ActiveRunningToolCalls)] = ActiveRunningToolCalls;
        values[nameof(ActivePendingApprovals)] = ActivePendingApprovals;
        values[nameof(ResolvingToolCallIds)] = ResolvingToolCallIds;
        return values;
    }

    /// <summary>Takes down the running tool lines and approval cards of every stream <paramref name="ended"/> matches.</summary>
    private void ClearToolState(Func<string, bool> ended)
    {
        _runningToolCalls.RemoveAll(c => ended(c.StreamId));
        foreach (string threadId in _pendingApprovalsByThread.Keys.ToList())
        {
            List<ChatToolApprovalRequest> list = _pendingApprovalsByThread[threadId];
            list.RemoveAll(a => ended(a.StreamId));
            if (list.Count == 0)
            {
                _pendingApprovalsByThread.Remove(threadId);
            }
        }
    }

    private void RemovePendingApproval(string callId)
    {
        foreach (string threadId in _pendingApprovalsByThread.Keys.ToList())
        {
            List<ChatToolApprovalRequest> list = _pendingApprovalsByThread[threadId];
            list.RemoveAll(a => a.CallId == callId);
            if (list.Count == 0)
            {
                _pendingApprovalsByThread.Remove(threadId);
            }
        }
    }

    /// <summary>Raises <see cref="PropertyChanged"/> once for every published value that changed since the last call.</summary>
    private void Publish()
    {
        Dictionary<string, object?> now = Snapshot();
        Dictionary<string, object?> before = _published;
        _published = now;
        PropertyChangedEventHandler? handler = PropertyChanged;
        if (handler is null)
        {
            return;
        }

        foreach (string name in Published)
        {
            if (!Same(before[name], now[name]))
            {
                handler(this, new PropertyChangedEventArgs(name));
            }
        }
    }

    private static bool Same(object? a, object? b)
    {
        if (a is IEnumerable ea and not string && b is IEnumerable eb and not string)
        {
            return ea.Cast<object?>().SequenceEqual(eb.Cast<object?>());
        }

        return Equals(a, b);
    }
}
