using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Globalization;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.App;

using Microsoft.UI.Dispatching;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.ViewModels;

/// <summary>
/// The main window's state: the pending queue, a status line, and the refresh
/// path that keeps them current.
///
/// Every member here is UI-thread-affine. <see cref="DaemonHost"/> guarantees
/// that by hopping before it raises anything, so nothing in this class needs
/// its own synchronization.
/// </summary>
public sealed class MainViewModel : INotifyPropertyChanged
{
    /// <summary>
    /// The undo bar's body, from the Linux shell word for word.
    ///
    /// It promises exactly two things and no more: the send happens on the
    /// watcher's next sweep, and undo works until that sweep starts. Neither
    /// sentence claims this window can see the send land, because it cannot.
    /// </summary>
    public const string UndoBody =
        "Approved traces will send automatically. You can undo until uploading starts.";

    /// <summary>
    /// What is said when the daemon granted no hold. There is nothing to
    /// undo, so nothing offers to.
    /// </summary>
    public const string ApprovedNoUndo = "Approved. It goes out on the next pass.";

    private readonly DaemonHost _host;
    private readonly AppUpdater? _updater;
    private readonly CoalescingRefresh _refreshGate = new();
    private readonly SemaphoreSlim _watchingChangeGate = new(1, 1);
    private readonly DispatcherQueueTimer _undoTick;
    private string _statusText = "Starting…";
    private int? _decisionsOwed;
    private string _updateStatusText = string.Empty;
    private bool _isBusy;
    private bool _isPaused;
    private bool _isUpdateBannerVisible;
    private bool _isUpdateApplyEnabled;
    private bool _needsSessionRoots;

    private string _notice = string.Empty;
    private ApprovalHold? _undoHold;

    /// <summary>
    /// Which entries Undo would recall. One id for a row's submit or a
    /// preview approval; the project's approved ids -- computed by
    /// <see cref="ApprovalHold.ApprovedEntryIds"/> -- for a project-group
    /// submit, because <c>cancel</c> only ever takes one <c>entry_id</c> at a
    /// time and a batch approval has no batch recall.
    /// </summary>
    private IReadOnlyList<string> _undoEntryIds = Array.Empty<string>();

    /// <summary>When the approval the undo covers was made: a demand key, so a
    /// second approval of the same session opens the inspector again.</summary>
    private DateTimeOffset? _undoApprovedAt;

    /// <summary>The folder whose Submit all is in flight, for inspector demand.</summary>
    private string? _submittingFolder;

    /// <summary>Whether this window's clocks may run: false while it is hidden
    /// to the tray or minimised (<see cref="SetClocksRunning"/>).</summary>
    private bool _clocksRunning = true;

    /// <summary>
    /// The toast line behind the current undo bar, from
    /// <see cref="ApprovalHold.Toast"/>. It says exactly what happened, so
    /// there is nothing left for the headline to invent.
    /// </summary>
    private string _undoNoticeLine = string.Empty;
    private MainPane _pane = MainPane.Queue;
    private QueueLocation _queueLocation = QueueLocation.Root;
    private IReadOnlyList<ProjectQueueGroup> _groups = Array.Empty<ProjectQueueGroup>();
    private QueueGroupViewModel? _openFolder;
    private HealthCopy? _health;
    private HealthNavigationTarget _healthNavigation;
    private HealthCopy? _witness;
    private GateHeldNotice? _gateHeld;
    private HistoryRollup _rollup = new();

    /// <summary>
    /// Decides when an on-screen set is worth telling the daemon about --
    /// see <see cref="SetVisiblePreviewsAsync"/> -- and dedupes so a settle
    /// that reports the same set already sent produces no call at all.
    /// </summary>
    private readonly PreviewVisibilityTracker _visibilityTracker = new();

    /// <summary>
    /// The current rows, keyed by entry id, so a <c>preview_ready</c> event
    /// can find the card it belongs to without a linear scan of
    /// <see cref="Pending"/>. Rebuilt alongside <see cref="Pending"/> by
    /// <see cref="ReplacePending"/>.
    /// </summary>
    private Dictionary<string, QueueEntryViewModel> _rowsByEntryId = new(StringComparer.Ordinal);

    /// <summary>
    /// How many sessions each project would actually send, as the daemon
    /// counted them, keyed by project id. Missing key means the daemon sent
    /// no count for that project.
    /// </summary>
    /// <remarks>
    /// Kept across a failed <c>list_projects</c> rather than cleared: an
    /// empty map makes every group offer its whole count, so a daemon that
    /// could not answer would silently restore the over-offer this exists to
    /// remove. A read that failed has not told us the counts changed --
    /// matching how this class treats every other error frame.
    /// </remarks>
    private Dictionary<string, int> _contributableByProject = new(StringComparer.Ordinal);

    /// <summary>
    /// The entry ids <see cref="Pending"/> carried before the most recent
    /// <see cref="ReplacePending"/>, so it can tell which ones dropped out of
    /// the queue for good -- dismissed, submitted, expired, or superseded --
    /// and cancel their scheduled previews.
    /// </summary>
    private IReadOnlyList<string> _previousEntryIds = Array.Empty<string>();

    /// <summary>
    /// <paramref name="updater"/> is optional so the view model stays
    /// constructible without package identity. An unpackaged developer build
    /// then simply never shows the banner, rather than throwing at launch.
    /// </summary>
    public MainViewModel(DaemonHost host, AppUpdater? updater = null)
    {
        _host = host ?? throw new ArgumentNullException(nameof(host));
        _updater = updater;
        _host.QueueChanged += OnQueueChanged;
        _host.StatusChanged += OnStatusChanged;
        _host.Lagged += OnLagged;
        _host.PreviewReady += OnPreviewReady;

        // The offer to move a legacy invite identity. Sign-in first: the
        // move runs the NEAR AI browser sign-in itself when the daemon has no
        // session, through the same daemon calls Private AI uses. Status is
        // re-read after it settles, so the daemon decides whether the offer
        // is still made and whether the notice takes over.
        var login = new NearAiLoginStep(
            (method, payload) => _host.CallAsync(method, payload),
            async uri => await Windows.System.Launcher.LaunchUriAsync(uri));
        var move = new LegacyMigrationMove((method, payload) => _host.CallAsync(method, payload), login);
        move.Settled += () => _ = RefreshAsync();
        LegacyOffer = new LegacyMigrationOfferViewModel(move);

        // One tick per second, only while an undo is live. It moves the
        // remaining count and retires the bar when the daemon's hold runs
        // out; it does not rebuild the bar, so a pointer already resting on
        // Undo does not have the button pulled out from under it.
        // The arming offer's two answers, settled against the press that sent
        // them (AppModel.swift:2219-2258). The card leaves only on a confirmed
        // reply; the refresh re-reads the projects and the offer.
        Arming = new ArmingOfferFlow(
            (method, payload) => _host.CallAsync(method, payload),
            () => RefreshAsync(),
            span => Task.Delay(span),
            () => MonitorWords.ProjectModeFailed);
        Arming.Changed += RaiseArming;
        _host.Account.BoundaryCrossed += Arming.AccountBoundary;

        _undoTick = _host.Dispatcher.CreateTimer();
        _undoTick.Interval = TimeSpan.FromSeconds(1);
        _undoTick.Tick += (_, _) => OnUndoTick();
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    /// <summary>The daemon host, for the map pane's own reads (TracesMapView).</summary>
    internal DaemonHost Host => _host;

    /// <summary>The pending queue, newest state as the daemon reports it.</summary>
    public ObservableCollection<QueueEntryViewModel> Pending { get; } = new();

    /// <summary>
    /// One card per grant the daemon voided and no shell has shown yet.
    /// Rebuilt from every status read: a card another shell already
    /// acknowledged must go, not linger saying something stopped.
    /// </summary>
    public ObservableCollection<GrantVoidCard> GrantVoidCards { get; } = new();

    /// <summary>
    /// The notice after a legacy invite identity moved to a NEAR AI account,
    /// in the Rust's words, or null when there is nothing to show. Re-read on
    /// every status read, so a notice another shell acknowledged goes.
    /// </summary>
    public LegacyMigrationNotice? LegacyMigration { get; private set; }

    /// <summary>
    /// The offer to move a legacy invite identity to a NEAR AI account, shared
    /// by the notices card and the Settings section.
    /// </summary>
    public LegacyMigrationOfferViewModel LegacyOffer { get; }

    public bool HasLegacyMigrationNotice => LegacyMigration is not null;

    public string LegacyMigrationTitle => LegacyMigration?.Title ?? string.Empty;

    public string LegacyMigrationBody => LegacyMigration?.Body ?? string.Empty;

    public string LegacyMigrationFolders => LegacyMigration?.Folders ?? string.Empty;

    public string LegacyMigrationAcknowledge => LegacyMigration?.Acknowledge ?? string.Empty;

    /// <summary>
    /// One card per armed folder whose arming wording no longer claims a
    /// model scrubs it, not yet shown by any shell (K5). Rebuilt from every
    /// status read, as the void cards are.
    /// </summary>
    public ObservableCollection<ArmingRewordingCard> ArmingRewordingCards { get; } = new();

    /// <summary>Whether the automatic-contribution gate is holding armed folders.</summary>
    public bool HasGateHeldBanner => _gateHeld is not null;

    /// <summary>The held notice, in the Rust's words, or null when nothing is held.</summary>
    public GateHeldNotice? GateHeld => _gateHeld;

    /// <summary>
    /// This entry as the queue describes it NOW, or null if it has left the
    /// queue.
    /// </summary>
    /// <remarks>
    /// For an open preview sheet, whose own copy stops being true the moment
    /// the queue refreshes: <see cref="ReplacePending"/> clears and refills
    /// rather than diffing, so every row object is replaced and the sheet
    /// keeps one nobody updates. A submit-time failure writes its reason back
    /// into the row, so a session can be downgraded while its sheet is on
    /// screen. See <c>PreviewSheetViewModel.LiveEntry</c>.
    ///
    /// <para>
    /// Null when the entry is gone, and the sheet then falls back to its
    /// pinned copy rather than to a guess -- an entry that has left the queue
    /// is not evidence that it became ineligible.
    /// </para>
    /// </remarks>
    public QueueEntryViewModel? LiveEntry(string entryId) =>
        _rowsByEntryId.TryGetValue(entryId, out QueueEntryViewModel? row) ? row : null;

    /// <summary>
    /// The same queue, grouped by project. Rebuilt alongside <see cref="Pending"/>
    /// by <see cref="ReplacePending"/> from <see cref="QueueGrouping.ByProject"/> --
    /// the grouping rule itself (bucket key, order, whether "Submit all"
    /// shows) lives entirely in <c>TraceCommons.Interop</c> and is tested
    /// there; this collection only carries that decision to the queue view.
    /// </summary>
    public ObservableCollection<QueueGroupViewModel> Groups { get; } = new();

    /// <summary>
    /// The sessions inside the folder currently open, or empty at the root.
    /// </summary>
    /// <remarks>
    /// Its own collection rather than a nested binding into
    /// <see cref="Groups"/>, so the detail pane has exactly one thing to bind
    /// to and cannot end up rendering a folder that is no longer in
    /// <see cref="Groups"/> at all. Refilled by
    /// <see cref="SetQueueLocation"/>, which is the only thing that changes
    /// the location.
    /// </remarks>
    public ObservableCollection<QueueEntryViewModel> OpenFolderEntries { get; } = new();

    /// <summary>
    /// The sessions a witness certificate is held for, gathered above the
    /// folders they are scattered across.
    /// </summary>
    /// <remarks>
    /// Membership is the row's own answer and takes no reading: which rows
    /// are in the list is the same question for both audiences, and only the
    /// words differ. A filter that accepted the reading could one day depend
    /// on it, and then an invited and an uninvited contributor would be
    /// looking at different sessions rather than the same ones described
    /// differently.
    /// </remarks>
    public ObservableCollection<QueueEntryViewModel> CertificateHeld { get; } = new();

    /// <summary>
    /// <c>admission_evidence_required</c> as the daemon last answered it,
    /// held VERBATIM and never negated.
    /// </summary>
    /// <remarks>
    /// True for a contributor who signed up through NEAR and therefore has
    /// no invite, which selects the candidate reading. False until the first
    /// settings read, the reading that claims less: a section that has not
    /// been told yet must not assert attestation.
    /// </remarks>
    private bool _evidenceAdmitted;

    /// <summary>The section heading, in this contributor's reading.</summary>
    public string CertificateHeldTitle =>
        CertificateSurface.ListTitle(_evidenceAdmitted) ?? string.Empty;

    /// <summary>The row sentence, in the same reading.</summary>
    public string CertificateHeldLine =>
        CertificateSurface.RowLine(_evidenceAdmitted) ?? string.Empty;

    /// <summary>
    /// What the section says with nothing in it. Never blank.
    /// </summary>
    /// <remarks>
    /// A filtered section that renders as nothing when nothing matches cannot
    /// be told apart from one that failed to load, and System.Text.Json
    /// defaults a missing <c>holds_certificate</c> to false on every row,
    /// which produces exactly that.
    /// </remarks>
    public string CertificateHeldEmptyText =>
        _privateInferenceCopy?.CertificateListEmpty ?? string.Empty;

    /// <summary>Whether to draw the empty sentence rather than the rows.</summary>
    public bool CertificateHeldIsEmpty => CertificateHeld.Count == 0;

    /// <summary>
    /// The inverse, for the row sentence's visibility. x:Bind cannot negate,
    /// so the pair is spelled here rather than in the markup.
    /// </summary>
    public bool CertificateHeldIsNotEmpty => !CertificateHeldIsEmpty;

    /// <summary>
    /// Whether the queue is showing the folder list rather than one folder's
    /// sessions.
    /// </summary>
    public bool IsAtQueueRoot => _queueLocation is not QueueLocation.Project;

    /// <summary>The inverse of <see cref="IsAtQueueRoot"/>, for the detail pane.</summary>
    public bool IsInQueueFolder => !IsAtQueueRoot;

    /// <summary>The open folder's label, or empty at the root.</summary>
    public string OpenFolderLabel => _openFolder?.ProjectLabel ?? string.Empty;

    /// <summary>The open folder's display path, or empty when it has none.</summary>
    public string OpenFolderPath => _openFolder?.ProjectPath ?? string.Empty;

    /// <summary>Whether the detail heading has a path to draw beneath its label.</summary>
    public bool HasOpenFolderPath => OpenFolderPath.Length > 0;

    /// <summary>The open folder's id, which "Submit all" from the detail sends.</summary>
    public string OpenFolderProjectId => _openFolder?.ProjectId ?? string.Empty;

    /// <summary>Opens one folder's sessions.</summary>
    public void OpenFolder(string projectId)
    {
        ArgumentNullException.ThrowIfNull(projectId);
        SetQueueLocation(new QueueLocation.Project(projectId));
    }

    /// <summary>Returns to the folder list.</summary>
    public void CloseFolder() => SetQueueLocation(QueueLocation.Root);

    /// <summary>
    /// Moves the queue to <paramref name="location"/>, after checking it is
    /// somewhere that still exists.
    /// </summary>
    /// <remarks>
    /// Every path that changes either the location or the queue's contents
    /// goes through here, including <see cref="ReplacePending"/>. That is
    /// what makes a folder emptying underneath the contributor -- their own
    /// "Submit all", or an upload finishing in the background -- return them
    /// to the list rather than leaving them on an empty pane with a back
    /// button and no explanation. <see cref="QueueNavigation.Resolve"/> makes
    /// that decision and is tested in TraceCommons.Interop.
    /// </remarks>
    private void SetQueueLocation(QueueLocation location)
    {
        _queueLocation = QueueNavigation.Resolve(location, _groups);
        _openFolder = _queueLocation is QueueLocation.Project project
            ? Groups.FirstOrDefault(group =>
                string.Equals(group.ProjectId, project.ProjectId, StringComparison.Ordinal))
            : null;

        OpenFolderEntries.Clear();
        if (_openFolder is not null)
        {
            foreach (QueueEntryViewModel row in _openFolder.Entries)
            {
                OpenFolderEntries.Add(row);
            }
        }

        Raise(nameof(IsAtQueueRoot));
        Raise(nameof(IsInQueueFolder));
        Raise(nameof(OpenFolderLabel));
        Raise(nameof(OpenFolderPath));
        Raise(nameof(HasOpenFolderPath));
        Raise(nameof(OpenFolderProjectId));
    }

    /// <summary>
    /// The rail's shield state for the queue.
    /// </summary>
    /// <remarks>
    /// <b>Beside the numeric count, never instead of it.</b> The request was
    /// to swap the count for an icon; at 149 waiting sessions the count is the
    /// signal a contributor actually reads, and an icon meaning "some" is a
    /// downgrade exactly at the scale that produced the feedback. The decision
    /// itself is <see cref="QueueShield.For"/>'s, in TraceCommons.Interop,
    /// where it is tested.
    /// </remarks>
    public QueueShieldState ShieldState => QueueShield.For(
        Pending.Count,
        Pending.Count(row => row.MatchedNothing),
        Pending.Count(row => row.WasTrimmed));

    /// <summary>Nothing waiting.</summary>
    public bool ShieldIsClear => ShieldState == QueueShieldState.Clear;

    /// <summary>Decisions owed, and nothing about them wants a second look.</summary>
    public bool ShieldIsWaiting => ShieldState == QueueShieldState.Waiting;

    /// <summary>Something waiting matched nothing, or was trimmed to fit.</summary>
    public bool ShieldIsAttention => ShieldState == QueueShieldState.Attention;

    /// <summary>
    /// The rail's numeric badge: how many decisions are owed.
    /// </summary>
    /// <remarks>
    /// Read only from status.decisions_owed. An older daemon leaves the
    /// count unavailable; pending rows and queue occupancy cannot replace it.
    /// </remarks>
    public string QueueCountText => TrayModel.DecisionCountText(_decisionsOwed);

    public string? QueueCountToolTip => TrayModel.DecisionCountToolTip(_decisionsOwed);

    /// <summary>
    /// The Traces tab's text equivalent for its badge: the core's
    /// decisions-owed sentence (MonitorWindowView.swift:604-606).
    /// </summary>
    public string TracesTabDescription => MonitorWords.TracesDescription(_decisionsOwed);

    /// <summary>Whether there is a badge to draw at all.</summary>
    public bool HasQueueCount => QueueCountText.Length > 0;

    /// <summary>
    /// Re-reads every rail signal. Called when the queue changes and when a
    /// preview lands, because a preview is what tells the shield that a
    /// session matched nothing.
    /// </summary>
    private void RaiseShield()
    {
        Raise(nameof(ShieldState));
        Raise(nameof(ShieldIsClear));
        Raise(nameof(ShieldIsWaiting));
        Raise(nameof(ShieldIsAttention));
        Raise(nameof(QueueCountText));
        Raise(nameof(QueueCountToolTip));
        Raise(nameof(TracesTabDescription));
        Raise(nameof(HasQueueCount));
    }

    /// <summary>
    /// Which of the rail's destinations is showing.
    /// </summary>
    /// <remarks>
    /// One field and a derived boolean per destination, rather than one
    /// boolean per destination kept in step by hand. Every pane binds its
    /// Visibility to one of these directly -- which is why they stay booleans
    /// and the enum stays private -- and with four of them the invariant that
    /// exactly one is true is worth having the compiler hold rather than the
    /// setters. The queue is what opens, because the queue is what has
    /// something waiting on the contributor.
    /// </remarks>
    private enum MainPane
    {
        Queue,
        History,
        PrivateInference,
        Insights,
        MissionDrafts,
        Home,
        Missions,
    }

    public bool ShowingQueue => _pane == MainPane.Queue;

    public bool ShowingHistory => _pane == MainPane.History;

    public bool ShowingPrivateInference => _pane == MainPane.PrivateInference;

    public bool ShowingInsights => _pane == MainPane.Insights;

    public bool ShowingMissionDrafts => _missionsShown && _pane == MainPane.MissionDrafts;

    /// <summary>
    /// Home's commons catalogue page (W23), apart from Mission drafts as on
    /// the Mac (HomeViews.swift:87-98), and hidden with them.
    /// </summary>
    public bool ShowingMissions => _missionsShown && _pane == MainPane.Missions;

    private bool _missionsShown;

    /// <summary>
    /// The daemon's missions switch, off until get_settings says true. Hides
    /// the Mission drafts rail row; the pane and its code stay.
    /// </summary>
    public bool MissionsShown => _missionsShown;

    public void ShowInsights() => SetPane(MainPane.Insights);

    public void ShowMissionDrafts()
    {
        if (!_missionsShown)
        {
            return;
        }

        SetPane(MainPane.MissionDrafts);
    }

    public void ShowMissions()
    {
        if (!_missionsShown)
        {
            return;
        }

        SetPane(MainPane.Missions);
    }

    /// <summary>
    /// Home's overview: the Monitor window's first tab. Settings is its own
    /// window now, not a pane (spec W2-D2 (a)).
    /// </summary>
    public bool ShowingHome => _pane == MainPane.Home;

    public void ShowHome() => SetPane(MainPane.Home);

    public void ShowQueue() => SetPane(MainPane.Queue);

    public void ShowHistory() => SetPane(MainPane.History);

    public void ShowPrivateInference() => SetPane(MainPane.PrivateInference);

    public bool HasSelectedPane { get; private set; }

    private void SetPane(MainPane pane)
    {
        HasSelectedPane = true;
        if (_pane == pane)
        {
            return;
        }

        _pane = pane;

        // All four are raised on every change rather than only the two that
        // moved: the rail's selection bars and the panes both bind to these,
        // and a destination left un-raised is a rail row that stays lit for a
        // pane that is no longer on screen.
        Raise(nameof(ShowingQueue));
        Raise(nameof(ShowingHistory));
        Raise(nameof(ShowingPrivateInference));
        Raise(nameof(ShowingHome));
        Raise(nameof(ShowingInsights));
        Raise(nameof(ShowingMissionDrafts));
        Raise(nameof(ShowingMissions));
    }

    // --- The health banner -------------------------------------------------
    //
    // Rendered from status.health.last_error_label and nothing else.
    //
    // The daemon owns the precedence order between conditions
    // (daemon::health::precedence: not-logged-in outranks the near-AI notice,
    // which outranks the self-test failure, and so on), and it sends exactly
    // one already-resolved label. A client that reconstructed that order would
    // eventually disagree with the daemon, and therefore with the tray, about
    // what is wrong -- so this stores whichever label arrived and hands it
    // straight to HealthCopy without ranking, merging or synthesising one. The
    // Linux shell's render_health carries the same note for the same reason.

    /// <summary>Whether anything is holding contributions up.</summary>
    public bool HasHealthBanner => _health is not null;

    public string HealthTitle => _health?.Title ?? string.Empty;

    public string HealthDetail => _health?.Detail ?? string.Empty;

    // --- The arming offer --------------------------------------------------
    //
    // The offer to stop being asked about one project, drawn above the cards
    // it is about. The daemon decides whether there is anything to ask
    // (ProjectPolicy::arming_suggestion) and both answers go back to it, so
    // "Not now" is remembered across relaunches and across shells rather than
    // being a dismissal this window forgets. This holds whichever offer
    // arrived and renders it; it never decides one for itself.

    /// <summary>The offer's card and its answers (<see cref="ArmingOfferFlow"/>).</summary>
    public ArmingOfferFlow Arming { get; }

    private ArmingOffer? _armingCopyFor;
    private ProjectArmingCopy? _armingCopy;

    /// <summary>
    /// The core's words for the offer on screen, decoded once per offer
    /// (<c>tc_arming_offer_copy_json</c>). Null draws no card: arming is not
    /// offered in words this shell wrote (ProjectArmingCopy.swift:13-15).
    /// </summary>
    private ProjectArmingCopy? ArmingCopy
    {
        get
        {
            if (!Equals(_armingCopyFor, Arming.DrawnOffer))
            {
                _armingCopyFor = Arming.DrawnOffer;
                _armingCopy = Arming.DrawnOffer is { } offer ? ProjectArmingCopy.For(offer) : null;
            }

            return _armingCopy;
        }
    }

    /// <summary>Whether there is a project worth offering to arm, in the core's words.</summary>
    public bool HasArmingOffer => Arming.Offer is not null && ArmingCopy is not null;

    /// <summary>The evidence line, stated above the question.</summary>
    public string ArmingOfferEvidence => ArmingCopy?.Evidence ?? string.Empty;

    public string ArmingOfferQuestion => ArmingCopy?.Question ?? string.Empty;

    /// <summary>What arming does, the card's details (ArmingOfferPopover, MonitorNotices.swift:891-892).</summary>
    public string ArmingOfferBody => ArmingCopy?.Body ?? string.Empty;

    public string ArmingOfferConfirm => ArmingCopy?.Confirm ?? string.Empty;

    public string ArmingOfferDecline => ArmingCopy?.Decline ?? string.Empty;

    /// <summary>Enable is pressed once (ArmingOfferMotion.swift:30-33).</summary>
    public bool ArmingOfferEnableEnabled => !Arming.EnableLocked && !Arming.Leaving;

    public bool ArmingOfferDeclineEnabled => !Arming.DeclineLocked && !Arming.Leaving;

    /// <summary>The core's line after a refused Enable; empty otherwise.</summary>
    public string ArmingOfferRefusal => Arming.Refusal;

    public bool HasArmingOfferRefusal => Arming.Refusal.Length > 0;

    /// <summary>
    /// The offered project's opaque id, for the inspector's demand key.
    /// Empty when there is no offer.
    /// </summary>
    public string ArmingOfferProjectId => Arming.Offer?.ProjectId ?? string.Empty;

    /// <summary>
    /// Stores whichever offer the daemon last reported, or clears it. The
    /// card someone pressed stays until its own exit (offerAfterRefresh).
    /// </summary>
    public void SetArmingOffer(ArmingOffer? offer) => Arming.OnRefreshed(offer);

    private void RaiseArming()
    {
        Raise(nameof(HasArmingOffer));
        Raise(nameof(ArmingOfferEvidence));
        Raise(nameof(ArmingOfferQuestion));
        Raise(nameof(ArmingOfferBody));
        Raise(nameof(ArmingOfferConfirm));
        Raise(nameof(ArmingOfferDecline));
        Raise(nameof(ArmingOfferEnableEnabled));
        Raise(nameof(ArmingOfferDeclineEnabled));
        Raise(nameof(ArmingOfferRefusal));
        Raise(nameof(HasArmingOfferRefusal));
        Raise(nameof(ArmingOfferProjectId));
    }

    // --- The offer to answer model calls on this computer -------------------
    //
    // Drawn on the screen this window opens on, and not only in Settings.
    // Settings is where the switch LIVES; Settings alone is the failure this
    // offer exists to fix, because nobody who did not already know about it
    // went there.
    //
    // Every sentence comes from the Rust. Whether to ask does too: three
    // shells each deciding when to interrupt somebody is three chances to
    // re-ask a contributor who already said no.

    private readonly PrivateInferenceCopy? _privateInferenceCopy = PrivateInferenceSurface.Copy();
    private bool _privateInferenceAnswered;
    private bool _privateInferenceOn;

    /// <summary>
    /// Whether a get_settings answer has landed at all.
    ///
    /// Both booleans above default to false, and false plus false is exactly
    /// the shape that means "ask" -- so without this the offer renders from
    /// window construction, before the first read, and goes on rendering
    /// against a daemon this window cannot reach, to a contributor who may
    /// have declined months ago.
    /// </summary>
    private bool _privateInferenceKnown;
    private PrivateInferenceState _privateInferenceState = new(string.Empty, null);

    /// <summary>
    /// Whether the offer belongs in front of the contributor right now. False
    /// while the words are missing: an offer without its exposure paragraph
    /// is worse than no offer.
    /// </summary>
    public bool HasPrivateInferenceOffer =>
        _privateInferenceCopy is not null
        && PrivateInferenceSurface.ShouldOffer(
            _privateInferenceKnown,
            _privateInferenceAnswered,
            _privateInferenceOn);

    public string PrivateInferenceOfferTitle => _privateInferenceCopy?.OfferTitle ?? string.Empty;

    public string PrivateInferenceOfferWhat => _privateInferenceCopy?.OfferWhat ?? string.Empty;

    /// <summary>What turning it on exposes. The reason this offer exists.</summary>
    public string PrivateInferenceOfferExposure =>
        _privateInferenceCopy?.OfferExposure ?? string.Empty;

    public string PrivateInferenceOfferNoRepoint =>
        _privateInferenceCopy?.OfferNoRepoint ?? string.Empty;

    public string PrivateInferenceOfferAskedOnce =>
        _privateInferenceCopy?.OfferAskedOnce ?? string.Empty;

    public string PrivateInferenceOfferAccept => _privateInferenceCopy?.OfferAccept ?? string.Empty;

    public string PrivateInferenceOfferDecline =>
        _privateInferenceCopy?.OfferDecline ?? string.Empty;

    /// <summary>
    /// The rail label. The Rust's word, never this shell's: it is the one
    /// word a contributor navigates by, and a shell that spelled it itself
    /// would go on spelling the old one after a rename.
    /// </summary>
    public string PrivateInferenceDestination =>
        _privateInferenceCopy?.Destination ?? string.Empty;

    /// <summary>
    /// Whether the rail badge may be lit.
    ///
    /// The reported state, and only the reported state. Reading the switch
    /// here is the fail-open this surface exists to prevent: the switch says
    /// what was asked for, and a contributor who turned it on over a port
    /// that was already taken has it on with nothing answering.
    /// </summary>
    public bool PrivateInferenceIsWorking =>
        PrivateInferenceSurface.Tone(_privateInferenceState).ReadsAsWorking();

    /// <summary>
    /// Something on this machine wants attention before a call can get
    /// through, or the listener was asked for and refused. Distinct from the
    /// working badge and from nothing at all, because those are three
    /// different facts.
    /// </summary>
    /// <summary>
    /// The Private AI tab's dot: the Mac's four states through the core's
    /// menu table (<see cref="PrivateAIDot"/>), no dot without a state label.
    /// </summary>
    public DotStatus PrivateInferenceDot => PrivateAIDot.Of(_privateInferenceState);

    /// <summary>
    /// The dot's text equivalent: the core's sentence for the same state
    /// (MonitorWindowView.swift:859-862); empty where there is no dot.
    /// </summary>
    public string PrivateInferenceDotDescription =>
        string.IsNullOrEmpty(_privateInferenceState.Label) || _privateInferenceCopy is null
            ? string.Empty
            : PrivateInferenceSurface.StateLine(_privateInferenceState, _privateInferenceCopy);

    public bool PrivateInferenceNeedsAttention =>
        PrivateInferenceSurface.Tone(_privateInferenceState)
            is PrivateInferenceTone.Attention or PrivateInferenceTone.Refused;

    /// <summary>
    /// Raised whenever the daemon reports the switch or the listener.
    ///
    /// The window forwards it to the destination page and to the tray, so
    /// all three surfaces are drawn from one read rather than from three
    /// that can disagree.
    /// </summary>
    public event Action<DaemonSettingsSnapshot?>? PrivateInferenceSettingsChanged;

    /// <summary>Whether the switch is on.</summary>
    public bool PrivateInferenceOn => _privateInferenceOn;

    public void ReportPrivateInferenceWriteFailure() =>
        Notice = _privateInferenceCopy?.WriteUnconfirmed ?? string.Empty;

    public void ClearPrivateInferenceWriteFailure()
    {
        if (Notice == _privateInferenceCopy?.WriteUnconfirmed) Notice = string.Empty;
    }

    /// <summary>Whether quitting would stop Private AI answering model calls.</summary>
    public bool PrivateInferenceQuitStops =>
        PrivateInferenceSurface.QuitStops(_privateInferenceOn, _privateInferenceState);

    /// <summary>
    /// Takes what the daemon last reported about the switch and the answer.
    /// Both facts live in the daemon rather than in this window, so a
    /// contributor who answered in another shell has answered.
    /// </summary>
    public void SetPrivateInference(DaemonSettingsSnapshot? settings)
    {
        bool answered = settings?.PrivateInferenceAnswered ?? _privateInferenceAnswered;
        bool on = settings?.PrivateInferenceOn ?? _privateInferenceOn;

        // Recorded BEFORE the values-coincide return below, and deliberately
        // so. The first answer from an ordinary daemon -- switch off,
        // question never put -- carries exactly the values these fields
        // already hold, so a return that ran first would throw away the one
        // fact that lets the offer render at all.
        bool learned = settings is not null && !_privateInferenceKnown;
        if (settings is not null)
        {
            _privateInferenceKnown = true;
            // The certificate section's reading, from the same settings read.
            // Passed through, never negated.
            _evidenceAdmitted = settings.AdmissionEvidenceRequired == true;
            bool missionsShown = settings.MissionsShown;
            if (missionsShown != _missionsShown)
            {
                _missionsShown = missionsShown;
                Raise(nameof(MissionsShown));
                Raise(nameof(ShowingMissionDrafts));
                Raise(nameof(ShowingMissions));
                if (!missionsShown && _pane is MainPane.MissionDrafts or MainPane.Missions)
                {
                    // A mission page falls back to Home's overview
                    // (MonitorNavigation.swift:17-20).
                    SetPane(MainPane.Home);
                }
            }

            Raise(nameof(CertificateHeldTitle));
            Raise(nameof(CertificateHeldLine));
            _privateInferenceState = PrivateInferenceState.From(settings.PrivateInferenceReport);
            Raise(nameof(PrivateInferenceQuitStops));
            Raise(nameof(PrivateInferenceIsWorking));
            Raise(nameof(PrivateInferenceNeedsAttention));
            Raise(nameof(PrivateInferenceDot));
            Raise(nameof(PrivateInferenceDotDescription));
            PrivateInferenceSettingsChanged?.Invoke(settings);
        }

        if (answered == _privateInferenceAnswered && on == _privateInferenceOn)
        {
            if (learned)
            {
                Raise(nameof(HasPrivateInferenceOffer));
            }

            return;
        }

        _privateInferenceAnswered = answered;
        _privateInferenceOn = on;
        Raise(nameof(HasPrivateInferenceOffer));
        Raise(nameof(PrivateInferenceOn));
        Raise(nameof(PrivateInferenceQuitStops));
    }

    // Approved sessions held because the privacy witness is busy. Drawn from
    // status.witness_capacity rather than the health label, which a higher
    // label can mask; see SetWitnessCapacity.

    /// <summary>Whether approved sessions are waiting on the privacy witness.</summary>
    public bool HasWitnessBanner => _witness is not null;

    public string WitnessTitle => _witness?.Title ?? string.Empty;

    public string WitnessDetail => _witness?.Detail ?? string.Empty;

    /// <summary>
    /// Whether this condition has an action worth offering.
    /// </summary>
    /// <remarks>
    /// Only two labels get one. The rest clear on their own, and a button that
    /// cannot change the condition it sits beside teaches a contributor that
    /// the buttons in this app do nothing -- a lesson they would then apply to
    /// Undo, which is the one control here that must be believed.
    /// </remarks>
    public bool HasHealthAction => _health?.ActionLabel is not null;

    public string HealthActionLabel => _health?.ActionLabel ?? string.Empty;

    public HealthNavigationTarget HealthDestination => _healthNavigation;

    // --- The week band -----------------------------------------------------
    //
    // Backed by history_rollup: counters the daemon already holds, and the
    // same read History makes. The queue asks for it in its own refresh rather
    // than taking it from the History screen, so the band is filled whether or
    // not History has ever been opened -- History's view is built lazily on
    // first nav and would otherwise leave this blank until someone clicked it.
    // App::refresh in the Linux shell makes the same call for the same reason.

    public string ThisWeekLabel => WeekBandCopy.ThisWeek;

    public string ContributedLabel => WeekBandCopy.Contributed;

    public string HeldLabel => WeekBandCopy.Held;

    public string InTheCommonsLabel => WeekBandCopy.InTheCommons;

    // Formatted to strings here rather than bound as ints, for the reason
    // HistoryViewModel records: x:Bind is strongly typed and performs no
    // implicit ToString for TextBlock.Text, so an int bound straight to a
    // figure is a compile error on Windows and nowhere else.
    // The core's Contributed figure (accepted plus waiting to be scored),
    // the one every shell shows under this word; `Submitted` alone is only
    // the waiting part of it. A dash from a daemon that did not send it.
    public string ContributedCountText =>
        _rollup.Week.Contributed is { } contributed ? HistoryCopy.CountFigure(contributed) : "\u2014";

    public string HeldCountText => HistoryCopy.CountFigure(_rollup.Week.Quarantined);

    /// <summary>
    /// In the commons: all time, not this week.
    /// </summary>
    /// <remarks>
    /// This one figure is deliberately not a weekly slice. "In the commons" is
    /// a standing total, and slicing it by week would read as the commons
    /// shrinking every Monday -- untrue, and discouraging in exactly the place
    /// a contributor looks for evidence that their work went somewhere. The
    /// Linux shell takes all_time here and says the same thing.
    /// </remarks>
    public string InTheCommonsCountText => HistoryCopy.CountFigure(_rollup.AllTime.Accepted);

    /// <summary>
    /// A short, human-readable status line. Fixed labels only -- everything
    /// the daemon hands us is already a label rather than a path or a token,
    /// and nothing here should be the first place that stops being true.
    /// </summary>
    public string StatusText
    {
        get => _statusText;
        private set
        {
            if (Set(ref _statusText, value))
            {
                Raise(nameof(HasStatusText));
            }
        }
    }

    public bool HasStatusText => StatusText.Length > 0;

    public bool IsBusy
    {
        get => _isBusy;
        private set
        {
            if (_isBusy == value)
            {
                return;
            }

            _isBusy = value;
            Raise(nameof(IsBusy));

            // Raised explicitly rather than bound through a value converter in
            // XAML. One inverted bool does not justify a converter class, and a
            // converter would also have to be registered in App.xaml resources
            // to be reachable from a DataTemplate.
            Raise(nameof(IsNotBusy));
        }
    }

    /// <summary>The inverse of <see cref="IsBusy"/>, for enabling controls.</summary>
    public bool IsNotBusy => !_isBusy;

    /// <summary>Whether the daemon has stopped discovering and sending.</summary>
    public bool IsPaused => _isPaused;

    /// <summary>The inverse used by the Waiting header's mutually exclusive controls.</summary>
    public bool IsWatching => !_isPaused;

    /// <summary>True when there is nothing pending, for an empty-state view.</summary>
    public bool IsEmpty => Pending.Count == 0;
    private readonly FirstContributionCopy? _firstContributionCopy = WitnessSurface.Copy()?.Onboarding;
    public bool ShowFirstContribution => _rollup.TotalContributed == 0 && _firstContributionCopy is not null;
    public string FirstContributionHeading => _firstContributionCopy?.Heading ?? string.Empty;
    public string FirstContributionStart => _firstContributionCopy?.Start ?? string.Empty;
    public string FirstContributionReview => _firstContributionCopy?.Review ?? string.Empty;
    public string FirstContributionFollowUp => _firstContributionCopy?.FollowUp ?? string.Empty;
    public string FirstContributionAgentSetup => _firstContributionCopy?.AgentSetup ?? string.Empty;


    /// <summary>
    /// Whether the update banner is on screen. Only ever true for a
    /// confirmed offer -- see <c>UpdateProtocol.ShouldOfferUpdate</c>.
    /// </summary>
    /// <summary>
    /// When this app's own update check (at launch or Settings' Check Now)
    /// last got an answer; Settings > Updates draws its last-check line
    /// from it.
    /// </summary>
    public UpdateCheckClock UpdateChecks { get; } = new();

    public bool IsUpdateBannerVisible
    {
        get => _isUpdateBannerVisible;
        private set => Set(ref _isUpdateBannerVisible, value);
    }

    /// <summary>
    /// Whether the banner's action button is live. Goes false for the
    /// duration of an apply so a second click cannot start a second
    /// handoff.
    /// </summary>
    public bool IsUpdateApplyEnabled
    {
        get => _isUpdateApplyEnabled;
        private set => Set(ref _isUpdateApplyEnabled, value);
    }

    /// <summary>
    /// The banner's message. Fixed labels only, from
    /// <c>UpdateProtocol</c> -- nothing the deployment service or the daemon
    /// said reaches this string.
    /// </summary>
    public string UpdateStatusText
    {
        get => _updateStatusText;
        private set => Set(ref _updateStatusText, value);
    }

    /// <summary>
    /// A one-line result of the last decision, for the cases with no undo to
    /// offer: an approval the daemon held for no time at all, or one it
    /// refused. Always a fixed sentence.
    /// </summary>
    public string Notice
    {
        get => _notice;
        private set
        {
            if (Set(ref _notice, value))
            {
                Raise(nameof(HasNotice));
            }
        }
    }

    public bool HasNotice => _notice.Length > 0;

    /// <summary>
    /// Lets the window put a line here for something it handled itself and
    /// this model never saw -- today, a confirmation dialog that could not be
    /// shown at all. The setter stays private: every other notice is written
    /// by the call that earned it, and a view that can overwrite that at will
    /// is how a refusal ends up displayed under a success.
    /// </summary>
    internal void ShowNotice(string line) => Notice = line;

    /// <summary>The notice's X: the line goes, nothing else changes.</summary>
    internal void ClearNotice() => Notice = string.Empty;

    /// <summary>
    /// Whether an approval can still be recalled.
    ///
    /// The five-second undo the shared spec asks for is trivially cheap and it
    /// converts a misclick from permanent into a non-event. It is counted
    /// against the DAEMON'S hold deadline rather than a timer invented here:
    /// a bar outliving the hold would offer a recall that cannot work, and one
    /// retiring early would take away a recall that still would.
    /// </summary>
    public bool HasUndo => _undoHold is not null;

    /// <summary>The entries the undo card would recall; its stack id holds them (MonitorNotices.swift:655).</summary>
    public IReadOnlyList<string> UndoEntryIds => _undoEntryIds;

    /// <summary>
    /// The submit toast: what was sent, what scrubbing did, what was flagged,
    /// what was not sent -- <see cref="ApprovalHold.Toast"/>'s line, verbatim.
    /// </summary>
    public string UndoHeadline => _undoNoticeLine;

    /// <summary>"Undo (4)" -- the spec's countdown, on the daemon's clock.</summary>
    public string UndoButtonText =>
        _undoHold is null
            ? "Undo"
            : string.Format(
                CultureInfo.CurrentCulture,
                "Undo ({0})",
                _undoHold.RemainingSeconds(DateTimeOffset.UtcNow));

    /// <summary>
    /// The other half of the pair. Not "Dismiss": what this button does is let
    /// the send happen, and it should say so.
    /// </summary>
    public const string LetItSend = "Dismiss";

    /// <summary>
    /// Records what the preview sheet decided.
    /// </summary>
    /// <remarks>
    /// The sheet performs the decision -- it is the only surface that may,
    /// because it is the only one behind the read gate -- and hands the result
    /// here so recovery lands on the screen the contributor is looking at
    /// rather than behind a sheet that has already closed.
    /// </remarks>
    public async Task OnDecidedAsync(QueueEntryViewModel entry, PreviewDecision decision)
    {
        ArgumentNullException.ThrowIfNull(entry);
        ArgumentNullException.ThrowIfNull(decision);

        switch (decision.Outcome)
        {
            case PreviewOutcome.Approved when decision.Hold is { } hold
                                              && hold.IsLive(DateTimeOffset.UtcNow):
                _undoHold = hold;
                _undoApprovedAt = DateTimeOffset.UtcNow;
                _undoEntryIds = new[] { entry.EntryId };
                _undoNoticeLine = hold.Toast.Line;
                Notice = string.Empty;
                RaiseUndo();
                if (_clocksRunning) _undoTick.Start();
                break;

            case PreviewOutcome.Approved:
                // No hold, or one that had already expired by the time the
                // response arrived. Saying so is the honest option; a button
                // that would be refused is not.
                ClearUndo();
                Notice = decision.Hold?.Toast.Line
                    ?? PreviewDecision.ApprovalUnconfirmedMessage;
                break;

            case PreviewOutcome.Failed:
                Notice = decision.Message ?? string.Empty;
                break;

            case PreviewOutcome.Dismissed:
                Notice = string.Empty;
                break;
        }

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// "Not this one" from a queue row: refuses this session and leaves the
    /// project being offered.
    /// </summary>
    /// <remarks>
    /// Reachable without a preview on purpose. Declining is safe in the
    /// direction that matters -- nothing leaves the machine -- and making a
    /// contributor read a transcript before they may refuse it would push them
    /// towards approving just to clear the row.
    /// </remarks>
    public async Task DismissAsync(QueueEntryViewModel entry)
    {
        ArgumentNullException.ThrowIfNull(entry);

        DaemonResponse response = await _host
            .CallAsync(
                DaemonProtocol.Methods.Dismiss,
                JsonSerializer.Serialize(
                    new Dictionary<string, string> { ["entry_id"] = entry.EntryId }))
            .ConfigureAwait(true);

        Notice = response.IsError
            ? "That couldn't be skipped just now. Nothing has been sent."
            : string.Empty;

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// "Submit" on a queue row: one click, no preview. Approves this entry
    /// alone and renders the daemon's counts as a toast, exactly as approving
    /// from behind a preview does -- the only difference is which surface
    /// asked, and <see cref="ApprovalHold"/> is what both paths decode the
    /// response through.
    /// </summary>
    public async Task SubmitEntryAsync(QueueEntryViewModel entry)
    {
        ArgumentNullException.ThrowIfNull(entry);

        // Re-checked AT THE PRESS, against the LIVE row rather than the one
        // this click carried.
        //
        // Draw time decides what is offered; the press decides what is sent,
        // and only the second is load-bearing. The button's Tag holds the row
        // object as it was when the card was drawn, and ReplacePending
        // rebuilds every row on refresh -- so a session downgraded between the
        // last render and this click arrives here still claiming it can be
        // contributed. Asking the queue closes that window; the pinned copy
        // only narrows it.
        //
        // Refuses and refreshes rather than sending: the refresh redraws the
        // row without its control and with the sentence saying why, which is
        // the honest outcome and not a silent no-op.
        if (LiveEntry(entry.EntryId) is { } live && !live.CanContribute)
        {
            await RefreshAsync().ConfigureAwait(true);
            return;
        }

        // An entry the queue no longer knows about falls back to what the
        // click carried, for the reason the preview sheet does: gone from the
        // queue is not evidence that it became ineligible.
        if (LiveEntry(entry.EntryId) is null && !entry.CanContribute)
        {
            await RefreshAsync().ConfigureAwait(true);
            return;
        }

        DaemonResponse response = await _host
            .CallAsync(DaemonProtocol.Methods.Approve, SubmitParams.ForEntry(entry.EntryId))
            .ConfigureAwait(true);

        ApplySubmitOutcome(response, new[] { entry.EntryId });

        await _refreshGate.RunAsync(RefreshSnapshotAsync, waitForRefresh: true).ConfigureAwait(true);
    }

    /// <summary>
    /// "Submit" on a project group: one <c>approve</c> call for every pending
    /// entry in <paramref name="projectId"/>.
    /// </summary>
    /// <remarks>
    /// <paramref name="projectId"/> must be the id an <c>entry_value</c>
    /// publishes as <c>project_id</c> -- never <see cref="QueueEntryViewModel.ProjectLabel"/>,
    /// which is a display string the daemon does not treat as an identifier.
    /// An unrecognised id is refused as <c>bad_params</c>, which
    /// <see cref="ApplySubmitOutcome"/> reports as a refusal rather than as a
    /// toast claiming nothing was sent -- there is no result to render one
    /// from.
    ///
    /// The candidate entry ids are read from <see cref="Pending"/> BEFORE the
    /// call, not after: <c>approve</c> can move entries out of the pending
    /// state by the time it returns, and Undo needs to know which of today's
    /// ids to recall, not tomorrow's.
    ///
    /// <paramref name="outcome"/> is the contributor's verdict, and it is
    /// <c>null</c> for the plain one-click "Submit all" -- that button never
    /// asked the question, so its call must omit the key entirely rather than
    /// send an empty one. A value supplied here applies to every entry this
    /// approval covers, which is what the "Submit all as..." menu beside the
    /// button is for. See <see cref="Verdict"/>.
    /// </remarks>
    public async Task SubmitProjectAsync(string projectId, string? outcome = null)
    {
        if (string.IsNullOrWhiteSpace(projectId))
        {
            return;
        }

        IReadOnlyList<string> candidateEntryIds = Pending
            .Where(entry => entry.ProjectId == projectId)
            .Select(entry => entry.EntryId)
            .ToList();

        _submittingFolder = projectId;
        Raise(nameof(Demand));
        DaemonResponse response;
        try
        {
            response = await _host
                .CallAsync(
                    DaemonProtocol.Methods.Approve,
                    SubmitParams.ForProject(projectId, outcome))
                .ConfigureAwait(true);
        }
        finally
        {
            _submittingFolder = null;
            Raise(nameof(Demand));
        }

        ApplySubmitOutcome(response, candidateEntryIds);

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// "Ignore project" from a project's group header: turns the project's
    /// mode to <c>ignore</c>, which the daemon answers by purging that
    /// project's own waiting sessions server-side (Task 2).
    /// </summary>
    /// <remarks>
    /// The confirmation dialog has already been shown and accepted by the
    /// time this runs -- this method only makes the call and refreshes.
    /// <see cref="RefreshAsync"/> is what actually removes the purged cards
    /// from <see cref="Groups"/>; this project's mode does not stop it being
    /// re-offered client-side, so a queue reload is not optional here the way
    /// it is after a submit.
    /// </remarks>
    public async Task IgnoreProjectAsync(string projectId, string projectLabel, int promised)
    {
        if (string.IsNullOrWhiteSpace(projectId))
        {
            return;
        }

        string payload = JsonSerializer.Serialize(
            new Dictionary<string, string>
            {
                ["project_id"] = projectId,
                ["mode"] = "ignore",
            });

        DaemonResponse response = await _host
            .CallAsync(DaemonProtocol.Methods.SetProjectMode, payload)
            .ConfigureAwait(true);

        if (response.IsError)
        {
            Notice = "That project setting couldn't be changed.";
        }
        else
        {
            // The confirmation had to name a count before this call, off a
            // queue that keeps moving; `purged` is what the daemon actually
            // did and is the authority. A daemon older than the field sends
            // none, which reads as 0 here -- so it is only reconciled when it
            // is present, since silence is not a disagreement.
            Notice = ReadPurged(response) is int purged
                ? ProjectIgnoreCopy.Reconciliation(projectLabel, promised, purged) ?? string.Empty
                : string.Empty;
        }

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// <c>set_project_mode</c>'s <c>purged</c>, or null when the daemon did
    /// not send one.
    /// </summary>
    private static int? ReadPurged(DaemonResponse response)
    {
        if (response.Result is not JsonElement result
            || result.ValueKind != JsonValueKind.Object
            || !result.TryGetProperty("purged", out JsonElement purged)
            || !purged.TryGetInt32(out int value))
        {
            return null;
        }
        return value;
    }

    /// <summary>
    /// The shared tail of both one-click submit paths: render the toast, and
    /// arm Undo over exactly the entries this call actually approved.
    /// </summary>
    private void ApplySubmitOutcome(DaemonResponse response, IReadOnlyList<string> candidateEntryIds)
    {
        ApprovalHold? hold = ApprovalHold.Parse(response);
        if (hold is null)
        {
            // An explicit refusal and an unreadable answer are different:
            // the latter cannot establish whether approval took effect.
            Notice = response.IsError
                ? "That couldn't be sent just now. Nothing has been sent."
                : PreviewDecision.ApprovalUnconfirmedMessage;
            return;
        }

        // What a group approve left behind, appended to the toast the shared
        // crate already wrote. Absent for a single-entry approve and for an
        // invited contributor, and empty for a present zero -- so nothing
        // here branches on the count.
        string withheld = hold.ExcludedIneligible is { } excluded
            ? ContributionEligibilitySurface.WithheldLine(excluded) ?? string.Empty
            : string.Empty;

        Notice = withheld.Length > 0
            ? string.Format(
                CultureInfo.CurrentCulture, "{0} {1}", hold.Toast.Line, withheld)
            : hold.Toast.Line;

        // Only a confirmed approval supersedes the previous Undo.
        if (hold.Approved == 0)
        {
            return;
        }

        if (hold.IsLive(DateTimeOffset.UtcNow))
        {
            _undoHold = hold;
            _undoApprovedAt = DateTimeOffset.UtcNow;
            _undoEntryIds = hold.ApprovedEntryIds(candidateEntryIds);
            _undoNoticeLine = hold.Toast.Line;
            RaiseUndo();
            if (_clocksRunning) _undoTick.Start();
        }
        else
        {
            ClearUndo();
        }
    }

    /// <summary>
    /// Pauses through the daemon, which persists timed deadlines across app
    /// restarts. Nothing already waiting is discarded.
    /// </summary>
    public async Task PauseAsync(PauseDuration duration)
    {
        if (!await _watchingChangeGate.WaitAsync(0).ConfigureAwait(true))
        {
            return;
        }

        try
        {
            DaemonResponse response = await _host
                .CallAsync(
                    DaemonProtocol.Methods.Pause,
                    PauseRequest.Serialize(duration, DateTimeOffset.UtcNow))
                .ConfigureAwait(true);

            Notice = response.IsError
                ? "Watching couldn't be paused just now. Nothing already waiting was changed."
                : string.Empty;

            await RefreshAsync().ConfigureAwait(true);
        }
        finally
        {
            _watchingChangeGate.Release();
        }
    }

    /// <summary>Resumes discovery and the normal upload sweep.</summary>
    public async Task ResumeAsync()
    {
        if (!await _watchingChangeGate.WaitAsync(0).ConfigureAwait(true))
        {
            return;
        }

        try
        {
            DaemonResponse response = await _host
                .CallAsync(DaemonProtocol.Methods.Resume)
                .ConfigureAwait(true);

            Notice = response.IsError
                ? "Watching couldn't be resumed just now."
                : string.Empty;

            await RefreshAsync().ConfigureAwait(true);
        }
        finally
        {
            _watchingChangeGate.Release();
        }
    }

    /// <summary>
    /// Recalls an approval, backed by the daemon's <c>cancel</c>.
    /// </summary>
    /// <remarks>
    /// A refusal here is reported rather than swallowed: <c>cancel</c> refuses
    /// anything an upload pass has already claimed, and someone who pressed
    /// Undo is owed the truth about whether it worked.
    /// </remarks>
    public async Task UndoAsync()
    {
        if (_undoHold is null || _undoEntryIds.Count == 0)
        {
            return;
        }

        IReadOnlyList<string> entryIds = _undoEntryIds;
        ClearUndo();

        // cancel takes exactly one entry_id: a project-group submit approved
        // several entries in one approve call, but there is no batch cancel
        // to recall them with, so each is recalled in turn.
        //
        // The spec's Undo copy is written for exactly one recall and gives
        // no third sentence for "some of them" -- inventing one here would
        // be exactly the drift the toast contract exists to prevent, so a
        // partial recall is reported the same as a total refusal: honest
        // about what it does NOT promise (a full undo), and silent about a
        // number the spec never asked this button to say out loud. Only
        // "every one of them came back" gets the success sentence.
        bool allCancelled = true;
        foreach (string entryId in entryIds)
        {
            DaemonResponse response = await _host
                .CallAsync(DaemonProtocol.Methods.Cancel, SubmitParams.ForEntry(entryId))
                .ConfigureAwait(true);

            if (response.IsError)
            {
                allCancelled = false;
            }
        }

        Notice = allCancelled
            ? "Undone. It stays on this computer."
            : "Too late to undo: it has already gone out.";

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// Retires the undo bar without cancelling. The hold simply runs out on
    /// its own, which is what the contributor asked for by pressing this.
    /// </summary>
    public void DismissUndo()
    {
        ClearUndo();
        if (!HasNotice)
        {
            Notice = ApprovedNoUndo;
        }
    }

    private void OnUndoTick()
    {
        if (_undoHold is null)
        {
            _undoTick.Stop();
            return;
        }

        if (!_undoHold.IsLive(DateTimeOffset.UtcNow))
        {
            ClearUndo();
            return;
        }

        Raise(nameof(UndoButtonText));
    }

    private void ClearUndo()
    {
        _undoTick.Stop();
        _undoHold = null;
        _undoApprovedAt = null;
        _undoEntryIds = Array.Empty<string>();
        _undoNoticeLine = string.Empty;
        RaiseUndo();
    }

    /// <summary>
    /// What in this window asks for the inspector now
    /// (<see cref="TraceCommons.Interop.Shell.InspectorDemand"/>): the
    /// approval held open for undoing and when it was made, and the folder
    /// whose Submit all is in flight. Contributed, kept and folder-undo have
    /// no source in this shell until the Traces tree (W3).
    /// </summary>
    public TraceCommons.Interop.Shell.DemandSources Demand => new(
        ApprovalUndo: _undoHold is null ? null : _undoEntryIds,
        ApprovedAt: _undoHold is null ? null : _undoApprovedAt,
        SubmittingFolder: _submittingFolder);

    /// <summary>
    /// Stops or restarts this window's own clock, the undo countdown, while
    /// the window is hidden to the tray or minimised. The hold is the
    /// daemon's deadline, so restarting re-reads it at once rather than
    /// resuming a count.
    /// </summary>
    public void SetClocksRunning(bool running)
    {
        if (_clocksRunning == running)
        {
            return;
        }

        _clocksRunning = running;
        if (!running)
        {
            _undoTick.Stop();
            return;
        }

        if (_undoHold is not null)
        {
            OnUndoTick();
            if (_undoHold is not null)
            {
                _undoTick.Start();
            }
        }
    }

    private void RaiseUndo()
    {
        Raise(nameof(Demand));
        Raise(nameof(HasUndo));
        Raise(nameof(UndoHeadline));
        Raise(nameof(UndoButtonText));
    }

    /// <summary>The line for a daemon that did not start: its refusal, or a state directory or core library that could not be used.</summary>
    private static string StartFailedLine() =>
        $"Could not start. Another {MonitorWords.AppName} instance may already be running.";

    /// <summary>
    /// Starts the daemon and loads the first queue snapshot.
    ///
    /// A start failure is shown rather than thrown: the overwhelmingly likely
    /// cause is another instance already holding the state directory's lock,
    /// which is a thing to tell the contributor plainly, not a crash.
    ///
    /// One failure is not a fault at all. A daemon refused because the session
    /// sources are undeclared is waiting for an answer nobody has been asked
    /// for yet, so it sets <see cref="NeedsSessionRoots"/> and the caller
    /// shows the roots screen. Reporting that as "another instance may already
    /// be running" would be telling the contributor something false about
    /// their own machine, and leaving them with nothing to do about it.
    /// </summary>
    public async Task InitializeAsync()
    {
        try
        {
            await _host.StartAsync().ConfigureAwait(true);
            NeedsSessionRoots = false;
        }
        catch (TcException exception) when (exception.IsRootsNotDeclared)
        {
            NeedsSessionRoots = true;
            StatusText = MonitorWords.AppName + " is not watching anything yet.";
            return;
        }
        catch (TcException)
        {
            // Deliberately not interpolating the exception message. It is a
            // fixed ABI label, but the UI string is more useful for saying
            // what to do about it.
            StatusText = StartFailedLine();
            return;
        }
        catch (Exception exception)
        {
            // Not the daemon's own refusal: the state directory could not be
            // made (IOException, UnauthorizedAccessException) or the core
            // library could not be loaded (DllNotFoundException,
            // EntryPointNotFoundException, BadImageFormatException). These
            // reach here from async void click handlers, where an escaped
            // exception ends the process. Same line, the one the person can
            // act on; the type goes to the crash log, never its message.
            CrashGuard.Log.Record("daemon-start", exception);
            StatusText = ShellFailureCopy.DaemonStartFailed ?? StartFailedLine();
            return;
        }

        await RefreshAsync().ConfigureAwait(true);
    }

    internal void SessionRootsDeclared() => NeedsSessionRoots = false;

    /// <summary>
    /// Whether the last start was refused because the contributor has not yet
    /// said which session folders to watch.
    /// </summary>
    public bool NeedsSessionRoots
    {
        get => _needsSessionRoots;
        private set
        {
            if (_needsSessionRoots != value)
            {
                _needsSessionRoots = value;
                Raise(nameof(NeedsSessionRoots));
            }
        }
    }

    /// <summary>
    /// Refetches the queue and the status line.
    ///
    /// Events during a snapshot request one follow-up snapshot: status may
    /// already have been read when a later event arrives. Collection writes
    /// remain serialized and bursts are coalesced rather than discarded.
    /// </summary>
    public Task RefreshAsync() => _refreshGate.RunAsync(RefreshSnapshotAsync);

    private async Task RefreshSnapshotAsync()
    {
        try
        {
            IsBusy = true;

            IReadOnlyList<QueueEntry> pending = await _host.ListPendingAsync().ConfigureAwait(true);

            // Before ReplacePending, because the groups it builds need these
            // counts to know what a "Submit all" would actually send. The
            // daemon applies the same filter inside a group approve; asking
            // it here is what lets the button say so BEFORE the press rather
            // than reporting it afterwards.
            DaemonResponse projects = await _host
                .CallAsync(DaemonProtocol.Methods.ListProjects)
                .ConfigureAwait(true);
            if (!projects.IsError
                && projects.ResultAs<ProjectSettingsPayload>() is { } projectRows)
            {
                var contributable = new Dictionary<string, int>(StringComparer.Ordinal);
                foreach (ProjectSetting row in projectRows.Projects)
                {
                    // Only a count the daemon actually sent. An absent one is
                    // left out of the map entirely, so the group falls back to
                    // offering everything -- which is the right answer for an
                    // invited contributor and the wrong one to reach by
                    // reading a missing key as zero.
                    if (row.ContributableCount is { } value)
                    {
                        contributable[row.ProjectId] = value;
                    }
                }

                _contributableByProject = contributable;
            }

            ReplacePending(pending);

            // Asked alongside the queue because it is drawn on the queue
            // screen, and the daemon's answer changes on exactly the events
            // that change the queue -- an upload landing is what moves a
            // project past the threshold. An error frame leaves the previous
            // offer alone rather than clearing it: a daemon that could not
            // answer has not withdrawn the question.
            DaemonResponse suggestion = await _host
                .CallAsync(DaemonProtocol.Methods.ArmingSuggestion)
                .ConfigureAwait(true);
            if (!suggestion.IsError && suggestion.Result is { } offerBody)
            {
                SetArmingOffer(ArmingOffer.Parse(offerBody));
            }

            // The offer is about two daemon settings and both its answers are
            // daemon settings, so it is read from the daemon on every refresh
            // rather than latched at launch. A window-local latch would
            // re-ask on the next launch, which is the nagging the marker
            // exists to prevent. An error frame leaves the previous answer
            // alone: a daemon that could not answer has not un-answered
            // anything.
            DaemonResponse settings = await _host
                .CallAsync(DaemonProtocol.Methods.GetSettings)
                .ConfigureAwait(true);
            if (!settings.IsError)
            {
                SetPrivateInference(settings.ResultAs<DaemonSettingsSnapshot>());
            }

            DaemonResponse status = await _host
                .CallAsync(DaemonProtocol.Methods.Status)
                .ConfigureAwait(true);

            _decisionsOwed = status.IsError ? null : status.ResultAs<DaemonStatus>()?.DecisionsOwed;
            RaiseShield();

            // The Traces badge already shows the waiting count.
            StatusText = status.IsError ? "Status unavailable" : string.Empty;

            // The banner comes out of the status read this method already
            // makes. An error frame leaves the previous banner rather than
            // clearing it: a daemon that could not answer has not told us the
            // condition is over, and clearing on silence would retract a
            // "nothing is being sent" the contributor is entitled to keep
            // seeing until something says otherwise.
            if (!status.IsError && status.ResultAs<DaemonStatus>() is { } parsedStatus)
            {
                // A status naming another account is a boundary: replies to
                // consent presses made before it are not applied (L2).
                if (_host.Account.Observe(parsedStatus.AccountScope))
                {
                    Arming.AccountBoundary();
                }

                SetPaused(parsedStatus.Paused);
                // The witness banner first: SetHealth steps the bare
                // witness-saturated line aside for it, so it has to see this
                // pass's capacity rather than the previous pass's.
                SetWitnessCapacity(parsedStatus.WitnessCapacity);
                // And the held notice, which SetHealth steps the bare
                // automatic-contribution-held line aside for.
                SetGateHeld(SwitchOnNotices.Held(parsedStatus.AutomaticContributionHeld));
                SetHealth(parsedStatus.Health?.LastErrorLabel);
                SetGrantVoids(GrantVoidNotices.Cards(parsedStatus.GrantVoids));
                SetLegacyMigration(LegacyMigrationNotices.Notice(parsedStatus.LegacyInviteMigration));
                LegacyOffer.SetStatus(parsedStatus.LegacyInviteMigration, parsedStatus.TenantId);
                SetArmingRewordings(SwitchOnNotices.RewordingCards(parsedStatus.ArmingRewordings));
            }

            DaemonResponse rollup = await _host
                .CallAsync(DaemonProtocol.Methods.HistoryRollup)
                .ConfigureAwait(true);

            // A rollup that cannot be read keeps the previous figures rather
            // than zeroing them, matching HistoryViewModel: zeros drawn from a
            // failed read are a confident claim about someone's contributions
            // that nothing actually made.
            if (rollup.ResultAs<HistoryRollup>() is { } parsed)
            {
                _rollup = parsed;
                Raise(nameof(ShowFirstContribution));
                Raise(nameof(ContributedCountText));
                Raise(nameof(HeldCountText));
                Raise(nameof(InTheCommonsCountText));
            }
        }
        finally
        {
            IsBusy = false;
        }
    }

    /// <summary>
    /// Asks the deployment service whether the feed offers something newer,
    /// and raises the banner if it does.
    ///
    /// Never surfaces a failed check. Windows checks the feed on its own
    /// schedule regardless of what this call returns, so a check that could
    /// not complete costs a contributor nothing and telling them about it
    /// buys nothing either.
    /// </summary>
    public async Task CheckForUpdateAsync()
    {
        if (_updater is null)
        {
            return;
        }

        // One check at a time: Check Now is off while one is out (W17 review F3).
        if (!UpdateChecks.TryBegin())
        {
            return;
        }

        // CheckAsync turns every failure into an answer, so the check always ends.
        TcUpdateAvailability availability = await _updater.CheckAsync().ConfigureAwait(true);
        UpdateChecks.Record(availability, DateTimeOffset.UtcNow);
        if (!UpdateProtocol.ShouldOfferUpdate(availability))
        {
            IsUpdateBannerVisible = false;
            return;
        }

        UpdateStatusText = UpdateProtocol.DescribeAvailability(availability);
        IsUpdateApplyEnabled = true;
        IsUpdateBannerVisible = true;
    }

    /// <summary>
    /// Drains, tears the daemon down, and hands the update to Windows.
    ///
    /// The order is the whole point. Quiesce first, because App Installer
    /// terminates this process and a half-uploaded trace must never be the
    /// cost of an update. Then dispose the host, so the C ABI's ordered
    /// teardown runs while there is still a process to run it in. Only then
    /// hand off -- and on the success path control does not return from that
    /// call, because the process is gone.
    /// </summary>
    public async Task ApplyUpdateAsync()
    {
        if (_updater is null)
        {
            return;
        }

        IsUpdateApplyEnabled = false;
        UpdateStatusText = "Finishing any upload in progress…";

        QuiesceOutcome quiesce = await _updater.QuiesceAsync().ConfigureAwait(true);
        if (!quiesce.CanUpdate)
        {
            UpdateStatusText = UpdateProtocol.DescribeRefusal(quiesce.Outcome);
            return;
        }

        UpdateStatusText = "Installing the update…";
        await _host.DisposeAsync().ConfigureAwait(true);

        bool handedOff = await _updater.ApplyAsync().ConfigureAwait(true);
        if (!handedOff)
        {
            UpdateStatusText =
                "The update could not be installed. Windows will try again on its own schedule.";
        }
    }

    /// <summary>
    /// Says that another copy of the app owns the daemon, and what to do
    /// about it.
    /// </summary>
    /// <remarks>
    /// Split into two sentences by whether an invite was on the command
    /// line, because the two situations need different next actions. Someone
    /// who double-clicked the app just needs to find the window they already
    /// have. Someone who clicked an invite link in mail is holding something
    /// they were trying to use, and needs to be told where to use it --
    /// otherwise the link looks broken and the invite looks dead, which is
    /// the impression this whole path exists to avoid giving.
    /// </remarks>
    public void ReportAlreadyRunning(bool withInvite)
    {
        StatusText = withInvite
            ? MonitorWords.AppName + " is already running. Open that window and paste your invite there."
            : MonitorWords.AppName + " is already running. Use the window that is already open.";
    }

    /// <summary>
    /// Takes the daemon's single health label and re-renders the banner.
    /// </summary>
    /// <remarks>
    /// Compared by value before raising, so a status event that repeats an
    /// unchanged condition does not rebuild the banner underneath a pointer
    /// already resting on its action button -- the same care the undo bar's
    /// tick takes, and for the same reason.
    /// </remarks>
    private void SetHealth(string? label)
    {
        HealthCopy? next = (_witness is not null && label == "witness-saturated")
            || (_gateHeld is not null && label == SwitchOnNotices.GateHeldLabel)
            ? null
            : HealthCopy.ForLabel(label);
        _healthNavigation = next is null ? HealthNavigationTarget.None : HealthNavigation.ForLabel(label);
        if (Equals(_health, next))
        {
            return;
        }

        _health = next;
        Raise(nameof(HasHealthBanner));
        Raise(nameof(HealthTitle));
        Raise(nameof(HealthDetail));
        Raise(nameof(HasHealthAction));
        Raise(nameof(HealthActionLabel));
    }

    private void SetGrantVoids(IReadOnlyList<GrantVoidCard> cards)
    {
        GrantVoidCards.Clear();
        foreach (GrantVoidCard card in cards)
        {
            GrantVoidCards.Add(card);
        }
    }

    private void SetLegacyMigration(LegacyMigrationNotice? notice)
    {
        if (Equals(LegacyMigration, notice))
        {
            return;
        }

        LegacyMigration = notice;
        Raise(nameof(LegacyMigration));
        Raise(nameof(HasLegacyMigrationNotice));
        Raise(nameof(LegacyMigrationTitle));
        Raise(nameof(LegacyMigrationBody));
        Raise(nameof(LegacyMigrationFolders));
        Raise(nameof(LegacyMigrationAcknowledge));
    }

    /// <summary>
    /// The button on the legacy invite migration notice: records that it was
    /// shown, then re-reads status so the daemon decides it is gone.
    /// </summary>
    public async Task AcknowledgeLegacyMigrationAsync()
    {
        await _host
            .CallAsync(DaemonProtocol.Methods.AcknowledgeLegacyInviteMigration, "{}")
            .ConfigureAwait(true);

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// The button on one void notice: records that this notice was shown,
    /// then re-reads status so the daemon's own list decides what stays.
    /// </summary>
    public async Task AcknowledgeGrantVoidAsync(GrantVoidCard card)
    {
        ArgumentNullException.ThrowIfNull(card);
        if (card.Id is not { } id)
        {
            return;
        }

        await _host
            .CallAsync(
                DaemonProtocol.Methods.AcknowledgeGrantVoids,
                JsonSerializer.Serialize(
                    new Dictionary<string, ulong[]> { ["ids"] = new[] { id } }))
            .ConfigureAwait(true);

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// "Turn back on" on a project's void notice: the Settings arming call,
    /// unchanged. The daemon clears the notice when it arms the project; a
    /// refusal changes nothing, and the notice stays with the core's
    /// refusal line shown.
    /// </summary>
    private void SetArmingRewordings(IReadOnlyList<ArmingRewordingCard> cards)
    {
        ArmingRewordingCards.Clear();
        foreach (ArmingRewordingCard card in cards)
        {
            ArmingRewordingCards.Add(card);
        }
    }

    /// <summary>
    /// Takes the held notice and re-renders its banner. Compared by value
    /// before raising, as the other banners are.
    /// </summary>
    private void SetGateHeld(GateHeldNotice? next)
    {
        if (Equals(_gateHeld, next)
            || (_gateHeld is not null && next is not null
                && _gateHeld.Title == next.Title && _gateHeld.Body == next.Body
                && _gateHeld.Release == next.Release && _gateHeld.AskFirst == next.AskFirst
                && _gateHeld.Reasons.SequenceEqual(next.Reasons)
                && _gateHeld.Projects.SequenceEqual(next.Projects)))
        {
            return;
        }

        _gateHeld = next;
        Raise(nameof(HasGateHeldBanner));
        Raise(nameof(GateHeld));
    }

    /// <summary>
    /// The button on one rewording notice: records that this notice was
    /// shown, then re-reads status so the daemon's own list decides what
    /// stays.
    /// </summary>
    public async Task AcknowledgeArmingRewordingAsync(ArmingRewordingCard card)
    {
        ArgumentNullException.ThrowIfNull(card);
        if (card.Id is not { } id)
        {
            return;
        }

        await _host
            .CallAsync(
                DaemonProtocol.Methods.AcknowledgeArmingRewordings,
                JsonSerializer.Serialize(
                    new Dictionary<string, ulong[]> { ["ids"] = new[] { id } }))
            .ConfigureAwait(true);

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// "Ask" on a rewording or held-folder notice: the Settings
    /// call, unchanged, which also answers a rewording notice. A refusal
    /// changes nothing, and <paramref name="failed"/>, the core's refusal
    /// line, is shown.
    /// </summary>
    public async Task AskFirstAsync(string projectId, string? failed)
    {
        ArgumentNullException.ThrowIfNull(projectId);
        DaemonResponse response = await _host
            .CallAsync(DaemonProtocol.Methods.SetProjectMode, SwitchOnNotices.AskFirstParams(projectId))
            .ConfigureAwait(true);

        Notice = response.IsError ? failed ?? string.Empty : string.Empty;

        await RefreshAsync().ConfigureAwait(true);
    }

    public async Task RearmGrantVoidAsync(GrantVoidCard card)
    {
        ArgumentNullException.ThrowIfNull(card);
        if (GrantVoidNotices.RearmParams(card) is not { } payload)
        {
            return;
        }

        DaemonResponse response = await _host
            .CallAsync(DaemonProtocol.Methods.SetProjectMode, payload)
            .ConfigureAwait(true);

        Notice = response.IsError ? card.Notice.RearmFailed ?? string.Empty : string.Empty;

        await RefreshAsync().ConfigureAwait(true);
    }

    /// <summary>
    /// Takes status.witness_capacity and re-renders the witness banner, in the
    /// Rust's words. Independent of SetHealth, whose one label a higher one
    /// can mask.
    /// Compared by value before raising.
    /// </summary>
    private void SetWitnessCapacity(WitnessCapacity? capacity)
    {
        HealthCopy? next = HealthCopy.ForWitnessCapacity(
            capacity,
            WitnessCapacitySurface.Notice(capacity));
        if (Equals(_witness, next))
        {
            return;
        }

        _witness = next;
        Raise(nameof(HasWitnessBanner));
        Raise(nameof(WitnessTitle));
        Raise(nameof(WitnessDetail));
    }

    private void SetPaused(bool paused)
    {
        if (_isPaused == paused)
        {
            return;
        }

        _isPaused = paused;
        Raise(nameof(IsPaused));
        Raise(nameof(IsWatching));
    }

    /// <summary>
    /// Rewrites the collection in place.
    ///
    /// Clear-and-refill rather than a diff: the queue is small, the daemon is
    /// the sole authority on its contents, and a diff would introduce an
    /// opportunity for the local view to disagree with the daemon -- which is
    /// the exact class of bug a full refetch on every event exists to avoid.
    /// </summary>
    private void ReplacePending(IReadOnlyList<QueueEntry> entries)
    {
        // EVERYTHING IS BUILT AND PUBLISHED BEFORE ONE OBSERVABLE COLLECTION
        // IS TOUCHED, and the order is the whole point of this arrangement.
        //
        // Pending is an ObservableCollection, and MainWindow.OpenPreview
        // subscribes an open preview sheet to its CollectionChanged so the
        // sheet re-reads its gate when the queue is replaced. The sheet's
        // QueueChanged raises five properties that all resolve through
        // LiveEntry, which reads the _rowsByEntryId FIELD.
        //
        // So the sheet's only notification arrives from Clear and from Add,
        // and nothing raises a collection change after the refill. Publish
        // the field last and the sheet is notified ONLY while the map still
        // holds the previous snapshot, every time -- a deterministic
        // ordering, not a race.
        //
        // Whether a contributor could SEE that is a separate question and an
        // open one: it turns on whether x:Bind pulls synchronously on
        // PropertyChanged (the sheet would render one snapshot behind until
        // the next refresh) or defers the read to the dispatcher queue (it
        // would land after this method returns, and there would be no visible
        // defect at all). That cannot be settled from source, and is not the
        // reason to hold the order -- the resolution being fed the snapshot
        // it exists to replace is.
        //
        // Nothing incorrect is ever SENT either way: ContributeAsync
        // re-tests the gate at the press, long after this returns, so the
        // press reads the fresh map and refuses. The worst case is a control
        // that looks armed and disarms when pressed.
        //
        // Nothing below the publication line may be moved above it, and
        // nothing above it may be made observable.
        var rowsByEntryId = new Dictionary<string, QueueEntryViewModel>(StringComparer.Ordinal);
        var currentIds = new List<string>(entries.Count);
        var rows = new List<QueueEntryViewModel>(entries.Count);
        foreach (QueueEntry entry in entries)
        {
            var row = new QueueEntryViewModel(entry);
            rows.Add(row);
            rowsByEntryId[entry.EntryId] = row;
            currentIds.Add(entry.EntryId);
        }

        // The grouping rule itself -- bucket key, group order, whether
        // Submit all shows -- is QueueGrouping.ByProject's, tested in
        // TraceCommons.Interop.Tests. This only reassembles which rows go
        // under each group, using QueueGrouping.KeyOf so membership is
        // computed by the exact same rule the groups were bucketed with.
        IReadOnlyList<ProjectQueueGroup> groups =
            QueueGrouping.ByProject(entries, _contributableByProject);
        var groupRows = new List<QueueGroupViewModel>(groups.Count);
        foreach (ProjectQueueGroup group in groups)
        {
            var groupEntries = new ObservableCollection<QueueEntryViewModel>();
            foreach (QueueEntry entry in entries)
            {
                if (QueueGrouping.KeyOf(entry) == group.ProjectId)
                {
                    groupEntries.Add(rowsByEntryId[entry.EntryId]);
                }
            }

            groupRows.Add(new QueueGroupViewModel(group, groupEntries));
        }

        // An id present before this call and absent now left the queue for
        // good -- dismissed, submitted, expired, or superseded, all alike
        // from here -- and its scheduled preview is cancelled. This is the
        // queue's own membership diff, not a scroll signal: visibility
        // (SetVisiblePreviewsAsync) is a completely separate axis that only
        // ever affects build ORDER for ids still in this set.
        //
        // Computed here, against the field, because publishing currentIds is
        // what makes the previous set unreadable.
        IReadOnlyList<string> removed = PreviewCancellation.EntriesRemoved(_previousEntryIds, currentIds);

        // The publication line.
        _rowsByEntryId = rowsByEntryId;
        _previousEntryIds = currentIds;
        _groups = groups;

        Pending.Clear();
        foreach (QueueEntryViewModel row in rows)
        {
            Pending.Add(row);
        }

        // The certificate-held section, filtered from the same rows. No
        // reading is applied here: which rows belong is one question for both
        // audiences, and only the words differ.
        CertificateHeld.Clear();
        foreach (QueueEntryViewModel row in rows)
        {
            if (row.HoldsCertificate)
            {
                CertificateHeld.Add(row);
            }
        }
        Raise(nameof(CertificateHeldIsEmpty));
        Raise(nameof(CertificateHeldIsNotEmpty));

        Groups.Clear();
        foreach (QueueGroupViewModel group in groupRows)
        {
            Groups.Add(group);
        }

        // Re-resolved on every snapshot, not only when the contributor
        // navigates. A folder can be emptied by their own "Submit all" or by
        // an upload finishing in the background, and this is what returns
        // them to the list when it is. It reads _groups and Groups, both
        // published above.
        SetQueueLocation(_queueLocation);

        Raise(nameof(IsEmpty));
        RaiseShield();

        // Every row above is drawn already, with no preview yet -- Preview
        // is null on a freshly built QueueEntryViewModel, which reads as
        // pending. What follows only SCHEDULES the work; nothing here blocks
        // the draw on a daemon round trip.
        foreach (string entryId in removed)
        {
            _ = _host.CallAsync(DaemonProtocol.Methods.PreviewCancel, SubmitParams.ForEntry(entryId));
        }

        // Every row just built asks for its own preview, once each, and none
        // of these calls is awaited here: preview_request is documented as
        // free to repeat -- a cache hit answers inline, a still-building one
        // is a no-op re-enqueue -- so asking again on every refresh is the
        // intended usage, not waste.
        foreach (QueueEntryViewModel row in rowsByEntryId.Values)
        {
            _ = RequestPreviewAsync(row);
        }
    }

    /// <summary>
    /// Asks the daemon's bounded scheduler for one card's preview. Answered
    /// either inline (a cache hit) or later by <see cref="OnPreviewReady"/>;
    /// either way this never blocks the card that is already on screen.
    /// </summary>
    private async Task RequestPreviewAsync(QueueEntryViewModel row)
    {
        DaemonResponse response = await _host
            .CallAsync(DaemonProtocol.Methods.PreviewRequest, SubmitParams.ForEntry(row.EntryId))
            .ConfigureAwait(true);

        if (response.IsError || response.Result is not { } result)
        {
            return;
        }

        if (PreviewCardOutcome.Parse(result) is { } outcome && outcome.EntryId == row.EntryId)
        {
            row.Preview = outcome;
            RaiseShield();
        }
    }

    /// <summary>
    /// Fills in the card a scheduled build finished for, if it is still one
    /// of today's rows. A response for a row that has since been rebuilt (a
    /// refresh replaced every <see cref="QueueEntryViewModel"/> wholesale) or
    /// dropped from the queue simply finds nothing in
    /// <see cref="_rowsByEntryId"/> and is discarded -- there is no card left
    /// for it to fill.
    /// </summary>
    private void OnPreviewReady(PreviewCardOutcome outcome)
    {
        if (_rowsByEntryId.TryGetValue(outcome.EntryId, out QueueEntryViewModel? row))
        {
            row.Preview = outcome;
            RaiseShield();
        }
    }

    /// <summary>
    /// Tells the daemon which entries are on screen right now, debounced by
    /// <see cref="_visibilityTracker"/> so a settle that reports an unchanged
    /// set produces no call at all. The caller -- <c>MainWindow</c> -- owns
    /// figuring out what "on screen" means against its own nested,
    /// virtualizing containers; this only owns not spamming the daemon with
    /// the answer.
    /// </summary>
    public Task SetVisiblePreviewsAsync(IReadOnlyList<string> visibleEntryIds)
    {
        string? paramsJson = _visibilityTracker.OnSettled(visibleEntryIds);
        return paramsJson is null
            ? Task.CompletedTask
            : _host.CallAsync(DaemonProtocol.Methods.PreviewVisible, paramsJson);
    }

    private async void OnQueueChanged()
    {
        // async void because this is an event handler, which is the one place
        // it is correct. Exceptions are contained by RefreshAsync's own
        // handling of error frames; nothing it calls throws on a daemon error.
        // CoalescingRefresh does rethrow a refresh that failed, though, and an
        // exception out of an async void ends the process: caught here.
        try
        {
            await RefreshAsync().ConfigureAwait(true);
        }
        catch (Exception exception)
        {
            CrashGuard.Log.Record("queue-changed", exception);
        }
    }

    private async void OnStatusChanged()
    {
        try
        {
            await RefreshAsync().ConfigureAwait(true);
        }
        catch (Exception exception)
        {
            CrashGuard.Log.Record("status-changed", exception);
        }
    }

    private void OnLagged(int skipped)
    {
        // Surfaced rather than swallowed. A lag means the app missed events;
        // the refetch that follows corrects the data, but the contributor
        // deserves to know the view briefly was not live.
        StatusText = skipped > 0
            ? $"Reconnecting… ({skipped} updates missed)"
            : "Reconnecting…";
    }

    /// <summary>
    /// Assigns and notifies, reporting whether anything changed so a setter
    /// can raise the properties derived from it without re-notifying on a
    /// no-op write.
    /// </summary>
    private bool Set<T>(ref T field, T value, [CallerMemberName] string? name = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return false;
        }

        field = value;
        Raise(name);
        return true;
    }

    private void Raise(string? name) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));
}
