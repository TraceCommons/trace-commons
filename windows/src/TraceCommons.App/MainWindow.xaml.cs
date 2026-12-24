using System;
using System.Collections.Generic;
using System.Collections.Specialized;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.UI;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using TraceCommons.App.Controls;
using TraceCommons.App.ViewModels;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// The main window. Owns the <see cref="DaemonHost"/> for the app's lifetime
/// and hands it to the view model.
///
/// The window, not <see cref="App"/>, owns the daemon so that a daemon which
/// fails to start leaves a window standing that can say so. An app that exits
/// at launch because another instance holds the lock tells the contributor
/// nothing.
/// </summary>
public sealed partial class MainWindow : Window
{
    private readonly DaemonHost _host;

    /// <summary>
    /// The notification-area presence, and the only thing in this app that
    /// may interrupt. The Chat app has none (spec section 2).
    /// </summary>
    private readonly TrayIcon _tray = new(create: CurrentAppRole.Value == AppRole.Gateway);

    /// <summary>
    /// The model-calls wording, read once. The tray entry is rebuilt on every
    /// settings change and the payload does not change under a running
    /// process, so re-reading it across the ABI each time would be a call per
    /// daemon event for a constant.
    /// </summary>
    private readonly PrivateInferenceCopy? _privateInferenceCopy = PrivateInferenceSurface.Copy();

    /// <summary>
    /// The interruption budget. See <see cref="DigestCadence"/> for why the
    /// shell gates this a second time when the daemon already does.
    /// </summary>
    private readonly DigestCadence _digestCadence = new();

    private readonly SemaphoreSlim _trayRefreshGate = new(1, 1);
    private IReadOnlyList<QueueEntry> _trayPending = Array.Empty<QueueEntry>();
    private IReadOnlyList<ProjectSetting> _trayProjects = Array.Empty<ProjectSetting>();
    private HistoryRollup _trayRollup = new();

    /// <summary>
    /// Which queue entry each currently realized SESSION row shows, keyed by
    /// the realized element itself.
    ///
    /// Reads the INNER ItemsRepeater's own ElementPrepared / ElementClearing,
    /// not the outer ListView's per-project realization -- see the doc
    /// comment on the queue ListView in MainWindow.xaml for why that
    /// distinction matters now. Before the inner list virtualized
    /// (ItemsControl, replaced by #354), "every entry under a realized
    /// project" WAS every entry actually on screen, because ItemsControl
    /// realized a project's rows in full the moment the project scrolled
    /// into view. Now a project with hundreds of sessions windows its own
    /// rows independently, and tracking at the outer, per-project level
    /// would report most of a large project as visible -- safe (visibility
    /// only ever affects build order, never membership), but close to
    /// useless as a priority signal for exactly the case this effort exists
    /// to fix. Tracking each ItemsRepeater's own realized elements instead
    /// keeps the reported set to what is actually windowed into view, plus
    /// only WinUI's own small look ahead buffer around it.
    /// </summary>
    private readonly Dictionary<UIElement, string> _visibleEntryIdsByElement = new();

    /// <summary>
    /// The queue ListView's own scroll surface, found once its template is
    /// realized. WinUI does not expose a ListView's ScrollViewer directly;
    /// <see cref="FindDescendant{T}"/> is the standard visual-tree walk for
    /// it. The inner ItemsRepeater has no ScrollViewer of its own -- it
    /// virtualizes against whichever ancestor ScrollViewer's effective
    /// viewport reaches it, which is this one -- so this remains the right
    /// surface to watch for a scroll settling even though the per-row
    /// realization signal below now comes from the inner control.
    /// </summary>

    /// <summary>
    /// Coalesces every visibility-worthy signal -- a row realizing or being
    /// recycled away, a scroll settling -- into one recompute a short
    /// interval after the last one, so a burst of either produces exactly
    /// one <c>preview_visible</c> call rather than one per signal.
    /// </summary>
    private readonly DispatcherQueueTimer _visibilityDebounceTimer;

    private FirstRunWindow? _onboarding;
    private SessionRootsWindow? _sessionRoots;
    private FirstRunWindow? _automaticOnboarding;
    private readonly PendingInviteActivation _redirectedInvite = new();
    private bool _activationDaemonAvailable;
    private bool _activationReady;
    private bool _closed;

    // Layout passes, frames and queued work can land after the close, where
    // reading Content throws and ends the process.
    private readonly WindowRootLatch<XamlRoot> _rootLatch;

    private XamlRoot? OpenRoot => _rootLatch.WhileOpen();

    private bool _quitConfirmed;

    /// <summary>
    /// Whether the quit confirmation is already on screen.
    /// </summary>
    /// <remarks>
    /// A second close request while the dialog is up would try to open a
    /// second <c>ContentDialog</c>, which throws. The close button is a
    /// system caption button and stays live behind a dialog, so this is a
    /// click away rather than a theoretical race.
    /// </remarks>
    private bool _quitDialogOpen;

    public MainWindow()
    {
        InitializeComponent();
        _rootLatch = new WindowRootLatch<XamlRoot>(() => Content?.XamlRoot);
        FollowAppearance();

        // DispatcherQueue.GetForCurrentThread() on the UI thread is the queue
        // every event hop targets.
        _host = new DaemonHost(Microsoft.UI.Dispatching.DispatcherQueue.GetForCurrentThread());
        // reengage_due is declared only while the tray can show it: the
        // daemon stamps its caps only while a renderer is declared.
        _host.AcceptedEvents = ReengageNotice.AcceptedEvents(_tray.IsPresent);
        ViewModel = new MainViewModel(_host, new AppUpdater(_host));
        ViewModel.PropertyChanged += (_, change) =>
        {
            if (change.PropertyName == nameof(MainViewModel.ShowingInsights) && !ViewModel.ShowingInsights)
                (InsightsPane.Content as InsightsView)?.Deactivate();
            if (change.PropertyName == nameof(MainViewModel.ShowingMissionDrafts) && !ViewModel.ShowingMissionDrafts)
                (MissionDraftsPane.Content as MissionDraftsView)?.Deactivate();
            // The Private AI tab reads and follows the ledger only while shown (W19).
            if (change.PropertyName is null or "" or nameof(MainViewModel.ShowingPrivateInference)
                && PrivateInferencePane.Content is PrivateInferenceView privateAI)
            {
                if (ViewModel.ShowingPrivateInference) privateAI.ActivateMacSections();
                else privateAI.DeactivateMacSections();
            }
        };

        // Found once the template is realized, not here: the ScrollViewer
        // inside a ListView's default template does not exist before Loaded.

        // The tray reflects daemon state and never drives it: it re-reads
        // status on the same events the queue does rather than being told
        // what to show by the view model, so the two cannot drift.
        _host.QueueChanged += OnTrayWorthyChange;
        _host.StatusChanged += OnTrayWorthyChange;
        _host.DigestDue += OnDigestDue;
        _host.ReengageDue += OnReengageDue;

        // The daemon's feature flags, read as the Mac reads them: at start,
        // on its change event (and after a lag or resync), and after a wake.
        // Insights shows Skills while insights_skills is on.
        _flags = new FeatureFlagGate(ReadsNoFlags() ? null : (method, parameters) => _host.CallAsync(method, parameters));
        _flags.Changed += OnFeatureFlagsChanged;
        _host.Started += () => { _flags.Reset(); _ = _flags.RefreshAsync(); };
#if DEBUG
        // A sample's host never starts: read the extra's flags once.
        if (_host.IsSample && !ReadsNoFlags())
        {
            _ = _flags.RefreshAsync();
        }
#endif
        _host.FeatureFlagsChanged += () => _ = _flags.RefreshAsync();
        WindowMinimumSize.Resumed += () => _host.Dispatcher.TryEnqueue(() => _ = _flags.RefreshAfterWakeAsync());
#if DEBUG
        _flags.Changed += TraceFeatureFlags;
        WindowMinimumSize.Resumed += () => TraceFeatureFlagsLine("wake");
#endif
        WindowClocks.Changed += running =>
        {
            if (InsightsPane.Content is InsightsView insights) insights.ViewModel.SetClocksRunning(running);
        };
        _tray.OpenRequested += OnTrayOpenRequested;
        _tray.BalloonClicked += OnTrayBalloonClicked;
        _tray.ReviewRequested += OnTrayReviewRequested;
        _tray.SettingsRequested += OnTraySettingsRequested;
        _tray.AboutRequested += OnTrayAboutRequested;
        _tray.PrivateInferenceRequested += OnTrayPrivateInferenceRequested;
        _tray.PrivateInferenceStopRequested += OnTrayPrivateInferenceStopRequested;
        _tray.PauseRequested += OnTrayPauseRequested;
        _tray.ResumeRequested += OnTrayResumeRequested;
        _tray.QuitRequested += OnTrayQuitRequested;
        _tray.Readded += () => _ = RefreshTrayAsync();
        InitializeHome();

        AppWindow.Closing += OnAppWindowClosing;
        Closed += OnClosed;
        Activated += OnFirstActivated;

        // One read, three surfaces. The window forwards whatever the daemon
        // last said about the listener to the destination page and to the
        // tray, so the rail badge, the page and the tray glyph cannot come to
        // disagree about the same fact.
        ViewModel.PrivateInferenceSettingsChanged += OnPrivateInferenceSettingsChanged;

        _visibilityDebounceTimer = _host.Dispatcher.CreateTimer();
        _visibilityDebounceTimer.Interval = TimeSpan.FromMilliseconds(200);
        _visibilityDebounceTimer.IsRepeating = false;
        _visibilityDebounceTimer.Tick += (_, _) => RecomputeVisiblePreviews();

        // The Monitor window's shell: toolbar row, tabs, panes, notices,
        // keyboard map and clocks (MainWindow.Shell.cs).
        InitializeShell();

        // Gateway Chat's routing (MainWindow.Chat.cs).
        InitializeChat();

        // Last, once every handler on the host's events is in place.
        StartDaemonAtLaunch();
    }

    /// <summary>
    /// The daemon's feature flags (<see cref="FeatureFlagGate"/>). Every flag
    /// reads off until a snapshot of this build arrives.
    /// </summary>
    private readonly FeatureFlagGate _flags;

#if DEBUG
    /// <summary>
    /// Debug builds only, and only when <c>TC_DEBUG_FEATURE_FLAGS_LOG</c>
    /// names a file: one line per snapshot the window holds, for checking the
    /// reader against a real daemon on a Windows box. Nothing on screen.
    /// </summary>
    private void TraceFeatureFlags()
    {
        FeatureFlagSnapshot? s = _flags.Current;
        TraceFeatureFlagsLine(s is null
            ? "none"
            : $"instance={s.InstanceId} generation={s.Generation} source={s.Source} "
              + $"{FeatureFlagGate.InsightsSkills}={_flags.IsEnabled(FeatureFlagGate.InsightsSkills)} "
              + $"unknown_flag={_flags.IsEnabled("no_such_flag")} flags=[{string.Join(",", System.Linq.Enumerable.Select(s.Flags, f => f.Key + ":" + f.Value.Enabled))}]");
    }

    /// <summary>One line in the Debug flags log, when <c>TC_DEBUG_FEATURE_FLAGS_LOG</c> names a file.</summary>
    private void TraceFeatureFlagsLine(string line)
    {
        string? path = Environment.GetEnvironmentVariable("TC_DEBUG_FEATURE_FLAGS_LOG");
        if (string.IsNullOrEmpty(path)) return;
        try
        {
            System.IO.File.AppendAllText(path, $"{DateTime.UtcNow:O} host_generation={_host.ConnectionGeneration} {line}\n");
        }
        catch (Exception)
        {
        }
    }
#endif

    /// <summary>A sample window asks no daemon for flags: every flag is off, as on the Mac.</summary>
    private bool ReadsNoFlags()
    {
#if DEBUG
        // A sample reads no flags, unless its extra records a snapshot
        // (skillsHome: Insights > Skills).
        return _host.IsSample && SampleDaemon.FromEnvironment()?.AnswersFlags != true;
#else
        return false;
#endif
    }

    /// <summary>
    /// Hide to a reachable tray; otherwise keep running hidden
    /// (<see cref="CloseBehavior"/>).
    /// </summary>
    private async void OnAppWindowClosing(
        Microsoft.UI.Windowing.AppWindow sender,
        Microsoft.UI.Windowing.AppWindowClosingEventArgs args)
    {
        var outcome = CloseBehavior.OnWindowClose(_quitConfirmed, _tray.IsPresent, _quitDialogOpen, ChatVisible);
        if (outcome == CloseRequestOutcome.Quit)
        {
            return;
        }

        // Already away and waiting for Chat, so nobody pressed this window's
        // close: the system wants the app gone, which does not wait.
        if (Quitting.Waiting)
        {
            _quitConfirmed = true;
            return;
        }

        // Nothing live to stop: let this close go through as it is, rather
        // than cancelling it and closing again from inside this handler.
        if (outcome == CloseRequestOutcome.AskToQuit && !ViewModel.PrivateInferenceQuitStops && !ChatUsesOurCore)
        {
            _quitConfirmed = true;
            return;
        }

        // Cancel synchronously before awaiting any confirmation. The Monitor
        // owns the daemon and the tray: otherwise it is hidden, never closed.
        args.Cancel = true;
        switch (outcome)
        {
            case CloseRequestOutcome.AskToQuit:
                await ConfirmQuitAsync();
                break;
            case CloseRequestOutcome.HideToTray:
            case CloseRequestOutcome.KeepRunningHidden:
            case CloseRequestOutcome.CloseThisWindowOnly:
                // AppWindow.Hide raises no visibility change: the clocks are told.
                SetHiddenToTray(true);
                AppWindow.Hide();
                if (outcome == CloseRequestOutcome.CloseThisWindowOnly)
                {
                    // Chat visible: Chat takes the keyboard (MonitorWindowView.swift:1306-1358).
                    ReturnFocusToChat();
                }

                break;
        }
    }

    private async Task ConfirmQuitAsync()
    {
        // Queued from the tray, so it can run after the window has closed,
        // where reading its content would throw.
        if (_quitDialogOpen || _closed)
        {
            return;
        }

        // Asked once: a quit already waiting for Chat goes on.
        if (Quitting.Active)
        {
            return;
        }

        // Ask only when quitting would stop something live, in one sentence
        // from the core (quit_copy.rs, via tc_quit_reason_prompt_json).
        // Anything else quits at once (owner, 2026-11-12). A prompt that
        // cannot be read while something is live refuses the quit: a quit
        // that was never confirmed is not read as a yes.
        QuitDecision decision = QuitPrompt.Decide(
            stopsCompute: false,
            stopsPrivateAI: ViewModel.PrivateInferenceQuitStops,
            out QuitPrompt? prompt);
        if (decision == QuitDecision.QuitNow)
        {
            // Reached from the tray, outside any Closing handler; the
            // window's own close never gets here with nothing live.
            await FinishQuitAsync();
            return;
        }

        if (prompt is null)
        {
            return;
        }

        if (OpenRoot is not XamlRoot quitRoot)
        {
            return;
        }

        BringForward();
        var dialog = new Microsoft.UI.Xaml.Controls.ContentDialog
        {
            XamlRoot = quitRoot,
            Title = prompt.Title,
            Content = prompt.Body,
            PrimaryButtonText = prompt.Confirm,
            CloseButtonText = prompt.Cancel,
            DefaultButton = Microsoft.UI.Xaml.Controls.ContentDialogButton.Close,
        };

        Microsoft.UI.Xaml.Controls.ContentDialogResult result;

        _quitDialogOpen = true;
        try
        {
            // WinUI allows one ContentDialog per XamlRoot, and this window now
            // has three other callers into it -- WithdrawDialog, from
            // History; GoPublicDialog, from Settings; and, since this task,
            // the "Ignore project" confirmation from this same window's own
            // queue header. Going through DialogGuard is what actually
            // prevents the crash: it serializes every ShowAsync in the app
            // behind one semaphore, so a dialog opened while this one (or any
            // other) is already up now WAITS its turn instead of throwing.
            // _quitDialogOpen above is a narrower, same-class guard kept for
            // its own reason -- see below -- not the thing preventing the
            // cross-class race.
            //
            // DialogGuard swallows a ShowAsync failure itself and answers
            // None rather than throwing, so the catch below is defense in
            // depth for anything else in this block (Gate.WaitAsync, in
            // principle) rather than the primary safeguard it used to be.
            result = await DialogGuard.ShowOnceAsync(dialog);
        }
        catch (Exception)
        {
            // The window-close path canceled synchronously; the tray path
            // has not attempted to close. Any failure refuses the quit.
            //
            // The window then refuses to close without saying so, and that
            // is right rather than merely tolerable. This runs precisely
            // BECAUSE a dialog is already up, so at the moment of failure the
            // explanation is already on screen and is the thing the
            // contributor has to deal with. Clicking the owner window while a
            // modal is open doing nothing is the platform's own convention,
            // not a missing message.
            //
            // Recorded because both obvious places to add one are wrong, and
            // that is not obvious. MainViewModel.Notice renders inside the
            // QUEUE pane, and this catch can in principle be reached from any
            // of History, Settings, or this window's own queue header -- so
            // the pane carrying the message would not reliably be the pane on
            // screen. The health banner is above all three panes and would be
            // seen, but it is single-writer over the daemon's own health
            // label, and every sentence in it states what happened to the
            // data; a transient UI collision is neither, and an unrecognised
            // label there renders "Contributions are on hold.", which would
            // be false in the direction that makes people quit.
            return;
        }
        finally
        {
            _quitDialogOpen = false;
        }

        // ContentDialogResult.None -- DialogGuard's answer when it could not
        // show the dialog at all -- falls through to the same place a
        // deliberate Cancel does: neither equals Primary, so quit is not
        // confirmed. A dialog that never appeared must not be read as a yes.

        if (result == Microsoft.UI.Xaml.Controls.ContentDialogResult.Primary)
        {
            await FinishQuitAsync();
        }
    }

    public MainViewModel ViewModel { get; }

    /// <summary>
    /// Opens Home while the daemon starts in the background.
    /// The contribution screens keep the existing source declaration and
    /// enrollment gates: a daemon refused for undeclared sources is asked
    /// for them when one of those screens opens.
    /// </summary>
    private void OnFirstActivated(object sender, WindowActivatedEventArgs args)
    {
        Activated -= OnFirstActivated;
#if DEBUG
        // A recorded sample opens on the contribution panes, as it always has
        // (the captures' opening tab, win-capture-samples.ps1); its Insights
        // opens from the tab, over the sample service (CreateInsightsModel).
        if (_host.IsSample)
        {
            OpenSampleLanding();
            return;
        }
#endif
        // A tray action may already have selected a destination.
        if (!ViewModel.HasSelectedPane) OpenTab(MonitorTab.Home);
        // A device never set up opens first run on its own, over the current pane;
        // one that has finished it keeps the quiet landing.
        if (global::TraceCommons.Interop.FirstRun.FirstRunOnLaunch.Wanted(OnboardingState.Default().AnyComplete()))
        {
            _ = OpenFirstRunOnFirstLaunchAsync();
        }
    }

    /// <summary>
    /// Runs the contribution startup's gates without changing panes: a daemon
    /// refused for undeclared sources opens first run, a started daemon that is
    /// not set up opens it too.
    /// </summary>
    private async Task OpenFirstRunOnFirstLaunchAsync()
    {
        try
        {
            // The core, not the wrapper: this start is automatic and a failed one
            // must not move the person to a blank Traces pane.
            await StartContributionsCoreAsync();
        }
        catch (Exception exception)
        {
            // Never a second failure at launch; recorded for the next look.
            CrashGuard.Log.Record("first-launch", exception);
        }
    }

    private Task<bool>? _launchDaemonStart;

    /// <summary>
    /// The Mac starts its daemon at launch and reads its feature flags then
    /// (AppModel.swift:1782, :2085), whichever screen is open and whether or
    /// not a window ever shows, so this starts one from the constructor:
    /// a launch whose window is never activated (to the tray, at login)
    /// still reads the flags, on the host's Started. Insights needs no
    /// daemon, but the flags it gates Skills on come from it. Quietly: a
    /// refusal leaves no daemon and every flag off, as on the Mac, and
    /// nothing on screen; the contribution start still asks for the sources
    /// and reports its own failure. The watcher starts at launch too, as on
    /// the Mac. A recorded sample starts from its landing instead.
    /// </summary>
    private void StartDaemonAtLaunch()
    {
#if DEBUG
        if (_host.IsSample)
        {
            return;
        }
#endif
        _launchDaemonStart = LaunchDaemonStart.StartQuietlyAsync(() => _host.StartAsync());
    }

#if DEBUG
    private async void OpenSampleLanding()
    {
        if (await StartContributionsAsync()) ViewModel.ShowQueue();
    }
#endif

    private bool _contributionStartupAttempted;
    private readonly SingleFlight<bool> _contributionStartup = new();

    /// <summary>
    /// The contribution startup, one at a time. A caller that arrives while it
    /// runs (a click on Queue, History, Settings or Private AI during the first
    /// launch's startup, which includes a network update check) joins it and
    /// gets its result; a flag that answered "false" to it dropped the click.
    /// </summary>
    private Task<bool> StartContributionsCoreAsync() => _contributionStartup.Run(RunContributionStartupAsync);

    /// <summary>
    /// The contribution startup for a person's click: the start, and when it
    /// failed for a reason other than undeclared roots, Queue is shown so its
    /// header says why. (The automatic start at first launch uses
    /// <see cref="StartContributionsCoreAsync"/> and never moves the person off
    /// the pane they are on.)
    /// </summary>
    private async Task<bool> StartContributionsAsync()
    {
        bool started = await StartContributionsCoreAsync();
        if (!started && !ViewModel.NeedsSessionRoots && !_closed)
        {
            // A start failure that is not "session roots undeclared" -- for
            // example ViewModel.StatusText's "another instance may already be
            // running" -- must still reach the contributor: Queue's status row
            // shows that message, so a click from any pane navigates there
            // instead of doing nothing.
            ViewModel.ShowQueue();
        }

        return started;
    }

    private async Task<bool> RunContributionStartupAsync()
    {
        if (!_contributionStartupAttempted)
        {
            await ViewModel.InitializeAsync();
            _contributionStartupAttempted = _host.IsRunning || ViewModel.NeedsSessionRoots;
            if (_closed) return false;
            _activationReady = ViewModel.NeedsSessionRoots;
            OfferNextRedirectedInvite();
            if (_host.IsRunning) await ContinueStartupAsync();
        }
        if (ViewModel.NeedsSessionRoots)
        {
            await ShowSessionRootsAsync();
            return false;
        }
        return !_closed && _host.IsRunning;
    }

    /// <summary>
    /// The startup work that requires a running daemon.
    /// </summary>
    private async Task ContinueStartupAsync()
    {
        await RefreshNotifyOffersAsync();

        await RefreshTrayAsync();
        RefreshHomeIfShown();
        await ShowOnboardingIfNeededAsync();
        OfferNextRedirectedInvite();

        // After the startup, and not waited for. The update check is a network
        // round trip through the deployment service: nothing about it may stand
        // between a contributor and the sessions they opened the app to review,
        // and a click that joins this startup (SingleFlight) must not wait on it.
        // Observed, so a failure is logged and never reaches the UI.
        _ = Observed.Run(ViewModel.CheckForUpdateAsync(), "update-check");
    }

    /// <summary>
    /// No session roots yet. On a device never set up, the first run asks,
    /// on its Tools step, and starts the daemon there, as the Mac's does
    /// (W7); the startup this window could not finish resumes once it has.
    /// A device set up before keeps the roots window.
    /// </summary>
    /// <remarks>
    /// A window rather than a page: until this is answered there is no
    /// daemon, so the queue behind it has nothing to show. Discovery runs on
    /// a background thread: it counts session files recursively, which is a
    /// visible hang on the UI thread.
    /// </remarks>
    private async Task ShowSessionRootsAsync()
    {
        OnboardingState onboarding = OnboardingState.Default();
        if (!onboarding.AnyComplete())
        {
            OpenOnboarding(onboarding, automatic: true).Activate();
            return;
        }

        // Set up before, roots since withdrawn: only the roots are asked.
        IReadOnlyList<SourceCandidate> candidates = await Task
            .Run(SourceDiscovery.ProbeThisMachine)
            .ConfigureAwait(true);

        var roots = new SessionRootsWindow(_host, candidates);
        roots.Declared += OnSessionRootsDeclared;
        _sessionRoots = roots;
        roots.Closed += (_, _) =>
        {
            if (ReferenceEquals(_sessionRoots, roots)) _sessionRoots = null;
        };
        roots.Activate();
    }

    /// <summary>
    /// First run saved the folder answer to a core this window was already on
    /// (one the Chat app runs), so no start said it was declared. The core is
    /// asked: once it has the folders, this window stops waiting for them.
    /// </summary>
    private async void OnFirstRunSourcesSaved()
    {
        if (ViewModel.NeedsSessionRoots
            && await LaunchDaemonStart.StartQuietlyAsync(() => _host.StartAsync())
            && !_closed && ViewModel.NeedsSessionRoots)
        {
            OnSessionRootsDeclared();
        }
    }

    private async void OnSessionRootsDeclared()
    {
        // async void because this is an event handler; nothing may escape it.
        try
        {
            // The daemon is up now, so the queue window needs the first snapshot
            // it could not load, and then the startup it did not finish.
            _activationReady = false;
            ViewModel.SessionRootsDeclared();
            await ViewModel.RefreshAsync();
            await ContinueStartupAsync();
        }
        catch (Exception exception)
        {
            CrashGuard.Log.Record("roots-declared", exception);
        }
    }

    /// <summary>
    /// Re-reads the daemon projections the complete tray needs and hands over
    /// one reduced, path-free menu model.
    /// </summary>
    /// <remarks>
    /// The status remains authoritative for icon state and decisions owed.
    /// The other calls only fill the menu's per-project, week, and armed
    /// readouts. A failed ancillary read keeps its previous value rather than
    /// replacing a real contribution count with zero.
    /// </remarks>
    private async Task RefreshTrayAsync()
    {
        if (!_tray.IsPresent)
        {
            return;
        }

        await _trayRefreshGate.WaitAsync().ConfigureAwait(true);

        try
        {
            Task<DaemonResponse> statusTask = _host.CallAsync(DaemonProtocol.Methods.Status);
            Task<DaemonResponse> pendingTask = _host.CallAsync(DaemonProtocol.Methods.ListPending);
            Task<DaemonResponse> rollupTask = _host.CallAsync(DaemonProtocol.Methods.HistoryRollup);
            Task<DaemonResponse> projectsTask = _host.CallAsync(DaemonProtocol.Methods.ListProjects);

            // The NEAR AI balance, for credit arriving live (W12): read with
            // the tray's other reads, so an arrival is noticed whichever page
            // is on screen (AppModel.recordBalanceStatus).
            Task<DaemonResponse> balanceTask = _host.CallAsync(DaemonProtocol.Methods.NearAiBalance);

            ObserveBalanceWhenRead(balanceTask);

            await Task.WhenAll(statusTask, pendingTask, rollupTask, projectsTask)
                .ConfigureAwait(true);

            if (statusTask.Result.ResultAs<DaemonStatus>() is not DaemonStatus status)
            {
                // A status that could not be read draws the unavailable
                // strip, never the last one (MenuPanelStatus.condition).
                (Strip down, StripMarkWords? none) = TrayStrip.FromStatus(null);
                _tray.ShowStrip(down, none);
                return;
            }

            if (pendingTask.Result.ResultAs<PendingList>() is { } pending)
            {
                _trayPending = pending.Pending;
            }

            if (rollupTask.Result.ResultAs<HistoryRollup>() is { } rollup)
            {
                _trayRollup = rollup;
            }

            if (projectsTask.Result.ResultAs<ProjectSettingsPayload>() is { } projects)
            {
                _trayProjects = projects.Projects;
            }

            TrayMenuModel menu = TrayMenuModel.Compute(
                status,
                _trayPending,
                _trayRollup,
                _trayProjects);
            (Strip strip, StripMarkWords? words) = TrayStrip.FromStatus(status);
            // The header and tooltip read health by the same rule as the
            // icon (TrayStrip.Unhealthy, the Mac's model.health).
            _tray.Update(menu, !TrayStrip.Unhealthy(status), strip, words);
            FeedHome(status, _trayRollup, _trayPending);

            // Settled Trace credit arriving live (BalanceArrival.Tracker,
            // AppModel.swift:2168): even when not signed in to NEAR AI.
            NoteCreditScope(status.AccountScope);
            if (rollupTask.Result.ResultAs<HistoryRollup>() is { } settled)
            {
                ObserveCreditFinal(settled.CreditFinal);
            }
        }
        finally
        {
            _trayRefreshGate.Release();
        }
    }

    private async void OnTrayWorthyChange()
    {
        // CLI setup may finish while the first-run window is already open.
        // Explicit health/invite flows remain under the contributor's control.
        if (_automaticOnboarding is { } onboarding)
        {
            var response = await _host.CallAsync(DaemonProtocol.Methods.Status).ConfigureAwait(true);
            if (ReferenceEquals(_automaticOnboarding, onboarding)
                && OnboardingState.HasSharedCompletion(response.ResultAs<DaemonStatus>()))
            {
                _automaticOnboarding = null;
                onboarding.Close();
            }
        }
        await RefreshTrayAsync();
    }

    /// <summary>
    /// The configured digest.
    /// </summary>
    /// <remarks>
    /// <para>
    /// Two gates stand between a <c>digest_due</c> event and an interruption,
    /// and both must pass: the daemon's, which is the shared policy every
    /// shell obeys, and <see cref="DigestCadence"/>, which is this process's
    /// own backstop. Neither can cause a notification; each can only suppress
    /// one. Empty events and duplicate deliveries do not create extra digests.
    /// </para>
    /// <para>
    /// Project labels come from the queue the window already holds, which the
    /// daemon has already reduced from paths to labels. No path, and no line
    /// of transcript, reaches a notification.
    /// </para>
    /// </remarks>
    private void OnDigestDue(DigestFacts facts)
    {
        if (!_digestCadence.TryClaim(facts.PendingCount, facts.ContributedCount, DateTimeOffset.UtcNow))
        {
            return;
        }

        // Two sentences, either of which may be absent: what is waiting for
        // you, and what went without you. Separate lines because they are
        // about different things and a contributor acts on only one of them.
        var lines = new List<string>();

        if (facts.PendingCount > 0)
        {
            var labels = new List<string>();
            foreach (QueueEntryViewModel entry in ViewModel.Pending)
            {
                if (entry.ProjectLabel.Length > 0 && !labels.Contains(entry.ProjectLabel))
                {
                    labels.Add(entry.ProjectLabel);
                }
            }

            labels.Sort(StringComparer.Ordinal);
            lines.Add(DigestText.Body(facts.PendingCount, labels));
        }

        // The contributed labels come off the frame, not off ViewModel.Pending:
        // an armed project's traces were never in that list.
        // The core's own sentence when the daemon sent one (its credit wording
        // and rounding are the core's alone); a daemon that predates the
        // field gets the older pending-only sentence built here.
        if ((facts.Contribution ?? DigestText.ContributionLine(
                facts.ContributedCount,
                facts.ContributedProjects,
                facts.CreditPending)) is { } contributed)
        {
            lines.Add(contributed);
        }

        if (lines.Count > 0 && _tray.ShowDigest(string.Join("\n", lines)))
        {
            // The balloon on screen is the digest now; a click on it only
            // raises the window.
            _balloonClick = null;
        }
    }

    /// <summary>
    /// What a click on the balloon now on screen does: a re-engagement
    /// notice's default action, or null (the digest, or nothing shown),
    /// which only raises the window.
    /// </summary>
    private NudgeClick? _balloonClick;

    /// <summary>
    /// A re-engagement notification (W17-D2; <c>Notifier.postReengage</c>):
    /// the daemon's title and body, unchanged. The daemon has already decided
    /// it is due, under the kind's switch, the master switch and its caps, so
    /// nothing here gates it again.
    /// </summary>
    private void OnReengageDue(ReengageNotice notice)
    {
        if (_tray.ShowNotice(notice.Title, notice.Body))
        {
            _balloonClick = notice.Click;
        }
    }

    /// <summary>
    /// A click on the balloon: a re-engagement notice's default action (its
    /// request, then its place), as the Mac's notification click does; for
    /// the digest, or a notice without one, the window is raised.
    /// </summary>
    private void OnTrayBalloonClicked()
    {
        _host.Dispatcher.TryEnqueue(async () =>
        {
            NudgeClick? click = _balloonClick;
            _balloonClick = null;
            if (click is null)
            {
                OpenApp(null);
                return;
            }

            if (click.Request is { } request)
            {
                // Best effort, as on the Mac: a refused stamp still opens the place.
                await _host.CallAsync(request.Method, request.ParamsJson);
            }

            switch (click.Destination)
            {
                case NudgeDestination.History:
                    if (await StartContributionsAsync())
                    {
                        HistoryPane.Content ??= NewHistoryView();
                        ViewModel.ShowHistory();
                    }

                    break;
                case NudgeDestination.PrivateAI:
                    ShowPrivateInferencePane();
                    break;
                default:
                    // Traces. This window has no idle-only filter, so the
                    // idle kind opens the whole queue.
                    ViewModel.ShowQueue();
                    break;
            }

            BringForward();
        });
    }

    /// <summary>
    /// Brings the window forward from the tray or from a digest.
    /// </summary>
    /// <remarks>
    /// Raising a window is the entire vocabulary of every surface outside it.
    /// Nothing reachable from the tray or from a notification approves,
    /// dismisses or sends anything -- the read gate is the only route to an
    /// approval, and it lives behind the preview sheet.
    /// </remarks>
    private void OnTrayOpenRequested()
    {
        // Marshalled onto the UI thread: the tray's window procedure runs on
        // whichever thread pumped its message, which is not this one.
        _host.Dispatcher.TryEnqueue(() => OpenApp(null));
    }

    private void OnTrayReviewRequested()
    {
        _host.Dispatcher.TryEnqueue(() =>
        {
            ViewModel.ShowQueue();
            BringForward();
        });
    }

    private void OnTraySettingsRequested()
    {
        _host.Dispatcher.TryEnqueue(ShowSettingsWindow);
    }

    private void OnTrayPauseRequested(PauseDuration duration)
    {
        _host.Dispatcher.TryEnqueue(async () => await ViewModel.PauseAsync(duration));
    }

    private void OnTrayResumeRequested()
    {
        _host.Dispatcher.TryEnqueue(async () => await ViewModel.ResumeAsync());
    }

    /// <summary>Whether the tray icon made it into the notification area, so a launch may stay in it.</summary>
    internal bool TrayPresent => _tray.IsPresent;

    /// <summary>
    /// A launch at login (<see cref="AutostartCommand.IsLoginLaunch"/>): the
    /// window stays hidden and the tray holds the app, as the Mac's login
    /// item opens nothing. The daemon and its flags start as the first
    /// showing would start them; that showing, from the tray or a second
    /// launch, joins the start already made.
    /// </summary>
    internal async Task StartInTrayAsync()
    {
        SetHiddenToTray(true);
        bool started = await LaunchDaemonStart.StartQuietlyAsync(() => _host.StartAsync());
        if (_closed)
        {
            return;
        }

        bool setupComplete = false;
        if (started)
        {
            DaemonResponse status = await _host.CallAsync(DaemonProtocol.Methods.Status).ConfigureAwait(true);
            setupComplete = !status.IsError && OnboardingState.Default().IsSetupComplete(status.ResultAs<DaemonStatus>());
        }

        if (Leaving)
        {
            return;
        }

        if (AutostartCommand.OpensAfterQuietStart(started, setupComplete))
        {
            OpenApp(null);
            return;
        }

        // The tray is the whole app now: it shows the daemon's state at
        // once rather than waiting for the next status event.
        await RefreshTrayAsync();
    }

    internal void BringForward()
    {
        // The Chat app never shows this window: Chat opens instead, and with
        // no Chat to draw the app quits rather than run with no window.
        if (IsChatApp)
        {
            if (!ShowChat())
            {
                try
                {
                    // Thrown for its stack frame (CrashLog keys a fault by its top frame).
                    throw new InvalidOperationException();
                }
                catch (InvalidOperationException exception)
                {
                    CrashGuard.Log.Record("chat-app-no-window", exception);
                }

                QuitChatApp();
            }

            return;
        }

        AppWindow.Show();
        SetHiddenToTray(false);
        Activate();
    }

    internal void ReceiveActivation(string? invite)
    {
        if (_closed) return;
        CancelQuitWait();
        // Invites are the Gateway's (Chat drops the tracecommons protocol):
        // a second launch of Chat opens Chat.
        if (IsChatApp)
        {
            OpenApp(null);
            return;
        }

        if (invite is null)
        {
            // A second launch is the generic open, as the Mac's Dock reopen is.
            OpenApp(null);
        }
        else
        {
            BringForward();
        }

        _redirectedInvite.Receive(invite);
        OfferNextRedirectedInvite();
    }

    private void OfferNextRedirectedInvite()
    {
        if (_closed)
        {
            return;
        }
        var decision = _redirectedInvite.Take(_activationReady, ViewModel.NeedsSessionRoots,
            _activationDaemonAvailable, _onboarding is not null);
        if (decision.Notice is string notice)
        {
            // Notices live on the queue pane, including a link opened from Settings.
            ViewModel.ShowQueue();
            ViewModel.ShowNotice(notice);
        }
        if (decision.Invite is not string invite)
        {
            return;
        }
        var onboarding = OpenOnboarding(OnboardingState.Default());
        onboarding.OfferInvite(invite);
        onboarding.Activate();
    }

    private FirstRunWindow OpenOnboarding(OnboardingState state, bool automatic = false)
    {
        if (_onboarding is not null)
        {
            if (!automatic) _automaticOnboarding = null;
            return _onboarding;
        }
        var onboarding = new FirstRunWindow(_host, state);
        onboarding.DaemonStarted += OnSessionRootsDeclared;
        onboarding.SourcesSaved += OnFirstRunSourcesSaved;
        // Start turned Train coding models on: the offer waits for the
        // hand-off to this window (AppModel.swift:5049-5058).
        onboarding.ConsentScopesConfirmed += OnFirstRunConsentScopesConfirmed;
        // A refused grant finished on Ask: the first run's last line, said
        // on the queue pane once its window has gone (AppModel.firstRunNotice).
        onboarding.Finished += line =>
        {
            if (line is not null)
            {
                DispatcherQueue.TryEnqueue(() =>
                {
                    ViewModel.ShowQueue();
                    ViewModel.ShowNotice(line);
                });
            }
        };
        _onboarding = onboarding;
        _automaticOnboarding = automatic ? onboarding : null;
        onboarding.Closed += async (_, _) =>
        {
            // Closed because the app is quitting: nothing of this window's is
            // left to offer or to redirect to.
            if (_closed) return;
            await onboarding.CloseCompletion;
            if (ReferenceEquals(_onboarding, onboarding)) _onboarding = null;
            if (ReferenceEquals(_automaticOnboarding, onboarding)) _automaticOnboarding = null;
            ShowFirstRunTrainingOffer();
            DispatcherQueue.TryEnqueue(OfferNextRedirectedInvite);
        };
        return onboarding;
    }

    internal void OnTrayQuitRequested()
    {
        // ConfirmQuitAsync brings the window forward only when it asks.
        _host.Dispatcher.TryEnqueue(async () =>
        {
            try
            {
                await ConfirmQuitAsync();
            }
            catch (Exception exception)
            {
                CrashGuard.Log.Record("tray-quit", exception);
            }
        });
    }

    /// <summary>
    /// Opens onboarding when this device has not finished it.
    /// </summary>
    /// <remarks>
    /// The gate is deliberately NOT status.logged_in. enroll succeeds on the
    /// Connect screen and flips logged_in there, three screens before
    /// consent is chosen, so resuming on it would drop a contributor who
    /// quit mid flow into this window carrying enroll's floor only scope
    /// default: silently narrower consent than the one they were in the
    /// middle of choosing. OnboardingState records the end of the flow, per
    /// tenant. The daemon can also attest that CLI setup finished for the
    /// current enrollment; that proof is used without persisting a GUI marker.
    ///
    /// Both halves of the question are the daemon's to answer, so this runs
    /// after the first status read rather than in the constructor.
    /// </remarks>
    private async Task ShowOnboardingIfNeededAsync()
    {
#if DEBUG
        // Recorded samples: first run would read and write this machine's
        // own onboarding state, and every call it makes is refused anyway.
        if (_host.IsSample)
        {
            // Screenshots of one step (FirstRunPreview): opened on a daemon
            // that refuses everything, never this machine's state.
            if (global::TraceCommons.Interop.FirstRun.FirstRunPreview.StepFrom(Environment.GetEnvironmentVariable(global::TraceCommons.Interop.FirstRun.FirstRunPreview.EnvironmentVariable)) is global::TraceCommons.Interop.FirstRun.FirstRunStep step)
            {
                var preview = new FirstRunWindow(_host, OnboardingState.Default(), step);
                preview.Activate();
            }
            return;
        }
#endif

        var state = OnboardingState.Default();

        DaemonResponse status = await _host
            .CallAsync(DaemonProtocol.Methods.Status)
            .ConfigureAwait(true);

        // No daemon means this process could neither run the core nor
        // attach to the one holding the state directory's lock. A second
        // copy launched while the app is running (exactly what clicking an
        // invite link does, since the scheme handler starts a new process)
        // now attaches to that core over its pipe, so this is reached only
        // when that attach failed too.
        //
        // Onboarding must NOT open here. Every call it made would fail, and
        // enroll failing shows the one fixed sentence the invite path has:
        // "This invite link is no longer valid." That sentence would be a
        // lie. The invite is fine; this copy of the app simply cannot reach
        // a daemon. Blaming the contributor's invite for our own state is
        // worse than saying nothing, so this says the true thing instead.
        if (status.IsError)
        {
            _activationDaemonAvailable = false;
            _activationReady = true;
            ViewModel.ReportAlreadyRunning(App.PendingInvite is not null);
            OfferNextRedirectedInvite();
            return;
        }

        _activationReady = true;
        _activationDaemonAvailable = true;
        if (state.IsSetupComplete(status.ResultAs<DaemonStatus>()))
        {
            return;
        }

        var onboarding = OpenOnboarding(state, automatic: App.PendingInvite is null);
        if (App.PendingInvite is string invite)
        {
            onboarding.OfferInvite(invite);
        }

        onboarding.Activate();
    }

    private async void OnRefreshClick(object sender, RoutedEventArgs e)
    {
        await ViewModel.RefreshAsync();
    }

    private async void OnPauseForHour(object sender, RoutedEventArgs e)
    {
        await ViewModel.PauseAsync(PauseDuration.OneHour);
    }

    private async void OnPauseUntilTomorrow(object sender, RoutedEventArgs e)
    {
        await ViewModel.PauseAsync(PauseDuration.TomorrowMorning);
    }

    private async void OnPauseUntilResumed(object sender, RoutedEventArgs e)
    {
        await ViewModel.PauseAsync(PauseDuration.UntilResumed);
    }

    private async void OnResumeWatching(object sender, RoutedEventArgs e)
    {
        await ViewModel.ResumeAsync();
    }

    private void OnShowQueue(object sender, RoutedEventArgs e) => OpenTab(MonitorTab.Traces);

    /// <summary>
    /// Switches to History, creating the view the first time and keeping it
    /// thereafter.
    /// </summary>
    /// <remarks>
    /// Kept rather than rebuilt because the pane holds what a withdrawal
    /// actually did, per submission. <c>list_history</c> reports a record's
    /// status and never the tier a withdrawal resolved to, so a rebuilt pane
    /// would replace "this trace had already been included in a published
    /// export" with a bare chip -- the contract's first withdrawal rule,
    /// broken by a nav click rather than by any copy change.
    ///
    /// Created lazily rather than in the constructor because it makes three
    /// IPC calls as soon as it loads, and a contributor who never opens
    /// History should not pay for them at launch.
    /// </remarks>
    private void OnShowHistory(object sender, RoutedEventArgs e)
    {
        ViewModel.ShowHistory();
        _ = Observed.Run(PrepareHistoryAsync(), "history-startup");
    }

    private async Task PrepareHistoryAsync()
    {
        await StartContributionsCoreAsync();
        if (!_closed && _host.IsRunning && ViewModel.ShowingHistory)
        {
            HistoryPane.Content ??= NewHistoryView();
        }
    }

    /// <summary>
    /// The health banner's action, for the two conditions that have one.
    /// </summary>
    /// <remarks>
    /// <c>not-logged-in</c> is answered by the Connect step.
    ///
    /// Onboarding is opened directly rather than through
    /// <see cref="ShowOnboardingIfNeededAsync"/>: that method's job is to
    /// decide whether to interrupt someone at launch, and its "already
    /// complete, do nothing" answer is the right one there and the wrong one
    /// here. A contributor who has just clicked the banner's only button has
    /// asked for the screen, and returning them silently to the queue would
    /// make it the dead button this banner must never have.
    /// </remarks>
    /// <summary>
    /// "Not now" against the arming offer.
    /// </summary>
    /// <remarks>
    /// The daemon silences the offer for thirty days and remembers that
    /// across relaunches and across shells; this is not a local dismissal.
    /// The card is cleared here as well so it does not linger for a round
    /// trip, and the daemon's next answer will agree.
    /// </remarks>
    /// <summary>
    /// Declines the offer to answer model calls on this computer.
    /// </summary>
    /// <remarks>
    /// The daemon remembers the answer -- across relaunches and across shells
    /// -- so this is not a local dismissal. Declining writes the marker
    /// ALONE; writing the switch as false would make a refusal
    /// indistinguishable from a change.
    /// </remarks>
    private async void OnDeclinePrivateInference(object sender, RoutedEventArgs e)
    {
        await AnswerPrivateInferenceOfferAsync(accepted: false);
    }

    /// <summary>
    /// Accepts it. No confirmation sheet: this card IS the confirmation, and
    /// it already names what turning the switch on exposes.
    /// </summary>
    private async void OnAcceptPrivateInference(object sender, RoutedEventArgs e)
    {
        await AnswerPrivateInferenceOfferAsync(accepted: true);
    }

    /// <summary>
    /// Writes one answer and renders from the daemon's echo.
    /// </summary>
    /// <remarks>
    /// Never optimistic. An answer the daemon refused is not an answer, and
    /// the card staying up is the honest outcome: the next refresh asks the
    /// shared table again with what the daemon really holds.
    /// </remarks>
    private async Task AnswerPrivateInferenceOfferAsync(bool accepted)
    {
        try
        {
            DaemonResponse response = await _host
                .CallAsync(
                    DaemonProtocol.Methods.SetSettings,
                    PrivateInferenceSurface.SerializeOfferAnswer(accepted))
                .ConfigureAwait(true);
            var settings = response.ResultAs<DaemonSettingsSnapshot>();
            if (PrivateInferenceSurface.WriteConfirmed(accepted ? true : (bool?)null, settings))
            {
                ViewModel.SetPrivateInference(settings);
                ViewModel.ClearPrivateInferenceWriteFailure();
            }
            else
                ViewModel.ReportPrivateInferenceWriteFailure();
        }
        catch
        {
            // A transport failure must not escape an async-void click handler
            // and close the app. Keep the last confirmed answer; a later
            // settings refresh can confirm whether the write reached disk.
            System.Diagnostics.Trace.TraceWarning(nameof(AnswerPrivateInferenceOfferAsync));
            ViewModel.ReportPrivateInferenceWriteFailure();
        }
    }

    /// <summary>
    /// "Not now" against the arming offer. The daemon silences the offer for
    /// thirty days; the card leaves on its yes only (<see cref="ArmingOfferFlow"/>).
    /// </summary>
    private async void OnDeclineArming(object sender, RoutedEventArgs e) =>
        await ViewModel.Arming.DeclineAsync();

    /// <summary>
    /// Arms the offered project. No confirmation sheet: this card IS the
    /// confirmation (owner, 2026-11-11). Locked from the press, a check on the
    /// daemon's yes, and the card leaves after the hold; a refusal keeps it
    /// with the core's line (<see cref="ArmingOfferFlow"/>).
    /// </summary>
    private async void OnAcceptArming(object sender, RoutedEventArgs e) =>
        await ViewModel.Arming.AcceptAsync();

    /// <summary>
    /// The button on the legacy invite migration notice.
    /// </summary>
    private async void OnAcknowledgeLegacyMigration(object sender, RoutedEventArgs e)
    {
        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.AcknowledgeLegacyMigrationAsync();

        if (sender is Control again)
        {
            again.IsEnabled = true;
        }
    }

    /// <summary>
    /// The button on a void notice. Tag first, DataContext second, as for a
    /// queue row: which notice a click acknowledges must never be ambiguous.
    /// </summary>
    private async void OnAcknowledgeGrantVoid(object sender, RoutedEventArgs e)
    {
        GrantVoidCard? card = sender is FrameworkElement element
            ? element.Tag as GrantVoidCard ?? element.DataContext as GrantVoidCard
            : null;
        if (card is null)
        {
            return;
        }

        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.AcknowledgeGrantVoidAsync(card);
    }

    /// <summary>
    /// "Turn back on" on a void notice, resolved the same Tag-first way.
    /// </summary>
    private async void OnRearmGrantVoid(object sender, RoutedEventArgs e)
    {
        GrantVoidCard? card = sender is FrameworkElement element
            ? element.Tag as GrantVoidCard ?? element.DataContext as GrantVoidCard
            : null;
        if (card is null)
        {
            return;
        }

        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.RearmGrantVoidAsync(card);

        if (sender is Control again)
        {
            again.IsEnabled = true;
        }
    }

    /// <summary>
    /// The acknowledge button on a rewording notice, resolved Tag first as
    /// for a void notice.
    /// </summary>
    private async void OnAcknowledgeArmingRewording(object sender, RoutedEventArgs e)
    {
        ArmingRewordingCard? card = sender is FrameworkElement element
            ? element.Tag as ArmingRewordingCard ?? element.DataContext as ArmingRewordingCard
            : null;
        if (card is null)
        {
            return;
        }

        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.AcknowledgeArmingRewordingAsync(card);
    }

    /// <summary>"Ask" on a rewording notice.</summary>
    private async void OnAskFirstArmingRewording(object sender, RoutedEventArgs e)
    {
        ArmingRewordingCard? card = sender is FrameworkElement element
            ? element.Tag as ArmingRewordingCard ?? element.DataContext as ArmingRewordingCard
            : null;
        if (card is null || !card.CanAskFirst)
        {
            return;
        }

        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.AskFirstAsync(card.AskFirstProjectId!, card.Notice.AskFirstFailed);

        if (sender is Control again)
        {
            again.IsEnabled = true;
        }
    }

    /// <summary>"Ask" on one folder of the held notice.</summary>
    private async void OnAskFirstHeldProject(object sender, RoutedEventArgs e)
    {
        GateHeldProjectNotice? project = sender is FrameworkElement element
            ? element.Tag as GateHeldProjectNotice ?? element.DataContext as GateHeldProjectNotice
            : null;
        if (project is null || !project.CanAskFirst)
        {
            return;
        }

        if (sender is Control control)
        {
            control.IsEnabled = false;
        }

        await ViewModel.AskFirstAsync(project.ProjectId!, project.AskFirstFailed);

        if (sender is Control again)
        {
            again.IsEnabled = true;
        }
    }

    private void OnHealthAction(object sender, RoutedEventArgs e)
    {
        var target = ViewModel.HealthDestination;
        if (target == HealthNavigationTarget.Waiting)
        {
            ViewModel.ShowQueue();
            return;
        }
        if (target == HealthNavigationTarget.None)
        {
            return;
        }
        // Raising a live flow must not reset an invite or consent decision.
        bool alreadyOpen = _onboarding is not null;
        var onboarding = OpenOnboarding(OnboardingState.Default());
        if (!alreadyOpen && target == HealthNavigationTarget.Connect)
        {
            onboarding.GetStarted();
        }

        onboarding.Activate();
    }

    /// <summary>
    /// Switches to Settings, creating the view the first time and keeping it
    /// thereafter.
    /// </summary>
    /// <remarks>
    /// Kept rather than rebuilt for the same reason History is, and for one
    /// more: the handle and bio boxes hold what the contributor has typed and
    /// not yet saved, and a rebuilt pane would discard that edit without
    /// saying so. It also carries the sentence reporting what the last claim
    /// or withdrawal did -- the only report of an outward-facing act this
    /// window gives -- and a nav click is not a reason to take it away.
    ///
    /// Created lazily rather than in the constructor because it reads the
    /// profile as soon as it loads, and a contributor who never opens
    /// Settings should not pay for that at launch.
    /// </remarks>
    private void OnShowInsights(object sender, RoutedEventArgs e) => _ = Observed.Run(ShowInsightsPaneAsync(), "insights-pane");

    private async void OnShowMissionDrafts(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.MissionsShown)
            return;
#if DEBUG
        // Mission drafts read the local store too; recorded samples never do.
        if (_host.IsSample)
            return;
#endif
        if (MissionDraftsPane.Content is not MissionDraftsView)
            MissionDraftsPane.Content = new MissionDraftsView(WinRT.Interop.WindowNative.GetWindowHandle(this));
        ViewModel.ShowMissionDrafts();
        await ((MissionDraftsView)MissionDraftsPane.Content).ActivateAsync();
    }

    /// <summary>The flags changed: Insights adds or removes its Skills tab (InsightsView.swift:306-308).</summary>
    private void OnFeatureFlagsChanged()
    {
        if (InsightsPane.Content is InsightsView insights) insights.SetSkillsEnabled(_flags.IsEnabled(FeatureFlagGate.InsightsSkills));
    }

    private async Task ShowInsightsPaneAsync()
    {
        if (InsightsPane.Content is not InsightsView)
        {
            var page = new InsightsView(WinRT.Interop.WindowNative.GetWindowHandle(this), InsightsModel);
            page.ContributionSetupRequested += async (_, _) =>
            {
                if (await StartContributionsAsync()) ViewModel.ShowQueue();
            };
            page.SkillsSettingsRequested += (_, _) => ShowSettingsWindow();
            InsightsPane.Content = page;
            page.ViewModel.SetClocksRunning(WindowClocks.Running);
            page.SetSkillsEnabled(_flags.IsEnabled(FeatureFlagGate.InsightsSkills));
        }
        ViewModel.ShowInsights();
        // Overview's credit tile is Home's (InsightsView.swift:177-182): hand
        // Insights what Home last read, then read Home's figures again.
        ShowInsightsCreditTile();
        _ = Observed.Run(RefreshHomeAsync(), "home-refresh");
        await ((InsightsView)InsightsPane.Content).ActivateAsync();
    }

    /// <summary>
    /// Insights' state. A recorded sample never reads this machine's own
    /// sessions (as on Linux, #2161): its service refuses every request
    /// (<see cref="SampleInsights"/>) and Benchmarks draws the Mac's sample
    /// (<c>InsightsSample</c>). Otherwise the local store and the daemon's
    /// <c>insights_benchmarks</c>.
    /// </summary>
    private InsightsViewModel? _insightsModel;

    private InsightsViewModel InsightsModel => _insightsModel ??= CreateInsightsModel();

    private InsightsViewModel CreateInsightsModel()
    {
#if DEBUG
        if (_host.IsSample)
        {
            // The Mac's sample week (feed T) on Overview and Breakdown, as its
            // sample windows draw it (InsightsSampleModels, InsightsSample.swift:208-232).
            // Skills answers from the sample too, on the sample's own instant
            // when it has one (the skillsHome extra: Home's stories and bars).
            return new InsightsViewModel(new SampleInsights(), word => new InsightsBenchmarksModel(InsightsSample.Benchmarks, word),
                copy =>
                {
                    InsightsSkillsModel skills = InsightsSkillsModel.ForDaemon((method, parameters) => _host.CallAsync(method, parameters), copy);
                    if (SampleDaemon.FromEnvironment()?.PinnedNow is { } pinned)
                    {
                        skills.Now = () => pinned;
                    }

                    return skills;
                },
                weekReader: InsightsViewModel.SampleWeekReader,
                subscriptions: CreateSubscriptionUsageModel());
        }
#endif
        // Feed T through the daemon's insights_week, as the Mac reads it (W20-D1).
        return new InsightsViewModel(null, word => new InsightsBenchmarksModel((method, parameters) => _host.CallAsync(method, parameters), word),
            copy => InsightsSkillsModel.ForDaemon((method, parameters) => _host.CallAsync(method, parameters), copy),
            iso => _host.CallAsync(InsightsCounterWeek.Method,
                InsightsCounterWeek.Parameters(iso, (int)TimeZoneInfo.Local.GetUtcOffset(DateTime.UtcNow).TotalSeconds)),
            // The summary card's Hide: the daemon's insights_recap_card_enabled off (InsightsView.swift:88-91).
            () => new InsightsRecapSwitch((method, parameters) => _host.CallAsync(method, parameters)).SetAsync(false),
            subscriptions: CreateSubscriptionUsageModel());
    }

    // Each surface owns its observation so closing the rail cannot stop Overview's polling.
    private SubscriptionUsageModel CreateSubscriptionUsageModel()
    {
#if DEBUG
        if (_host.IsSample)
        {
            return new SubscriptionUsageModel(InsightsViewModel.SampleSubscriptionsReader);
        }
#endif
        return new SubscriptionUsageModel(
            SubscriptionUsageClient.Reader((method, parameters) => _host.CallAsync(method, parameters)),
            SubscriptionUsageClient.Writer((method, parameters) => _host.CallAsync(method, parameters)));
    }

    private async void OnShowSettings(object sender, RoutedEventArgs e)
    {
        if (!await StartContributionsAsync()) return;
        ShowSettingsPane();
    }

    /// <summary>Settings is its own window (spec W2-D2 (a)).</summary>
    private void ShowSettingsPane() => ShowSettingsWindow();

    /// <summary>
    /// Switches to the model-calls destination, creating the page the first
    /// time and keeping it thereafter.
    /// </summary>
    /// <remarks>
    /// Kept rather than rebuilt for the reason History and Settings are: it
    /// holds the daemon's last report about the listener, and a rebuilt page
    /// would replace the sentence naming a refusal with a blank until the
    /// next read landed -- which is the shape that reads as "nothing is
    /// wrong".
    ///
    /// Created lazily because it makes an IPC call as soon as it loads.
    /// </remarks>
    private async Task PreparePrivateInferenceTabAsync()
    {
        await StartContributionsCoreAsync();
        if (!_closed && _host.IsRunning && ViewModel.ShowingPrivateInference)
        {
            ShowPrivateInferencePane();
        }
    }

    private PrivateInferenceView EnsurePrivateInferencePage()
    {
        if (PrivateInferencePane.Content is PrivateInferenceView existing)
        {
            return existing;
        }

        var page = new PrivateInferenceView(_host, SpendOrganizations);
        page.OpenSettingsRequested += (_, _) => ShowPrivateAISettings();
        page.ChooseSpendOrganizationRequested += (_, _) => ShowSpendOrganizationSettings();
        PrivateInferencePane.Content = page;
        return page;
    }

    private void ShowPrivateInferencePane()
    {
        PrivateInferenceView page = EnsurePrivateInferencePage();
        ViewModel.ShowPrivateInference();
        page.ActivateMacSections();
    }

    /// <summary>
    /// Stops answering from the keyboard, or opens the destination.
    /// </summary>
    /// <remarks>
    /// Asymmetric, and it asks <see cref="PrivateInferenceTrayEntry.ActionFor"/>
    /// rather than deciding here -- the same table the tray row asks.
    ///
    /// This chord fires with nothing on screen. Turning answering OFF only
    /// reduces what this computer will answer, so it may act. Turning it ON
    /// opens a listener to everything running on this machine, charged to the
    /// contributor's accounts, and that must not happen with
    /// <c>offer_exposure</c> unread. Showing the page in the same breath as
    /// the write puts the sentence on screen simultaneously with the change,
    /// not before it, which is not consent.
    ///
    /// It also SETS rather than inverts. An inverted press against a stale
    /// cached position is an enable.
    /// </remarks>
    private async void OnTogglePrivateInferenceAccelerator(
        KeyboardAccelerator sender,
        KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        ShowPrivateInferencePane();
        if (PrivateInferencePane.Content is PrivateInferenceView page
            && PrivateInferenceTrayEntry.ActionFor(page.IsAnswering)
                == PrivateInferenceTrayAction.StopAnswering)
        {
            await page.TurnOffAsync();
        }
    }

    private void OnTrayPrivateInferenceRequested()
    {
        _host.Dispatcher.TryEnqueue(() =>
        {
            ShowPrivateInferencePane();
            BringForward();
        });
    }

    /// <summary>
    /// The tray's one write: stop answering model calls.
    /// </summary>
    /// <remarks>
    /// <para>
    /// Off and not a flip. The tray cannot ask for the other direction -- see
    /// <see cref="TrayIcon.PrivateInferenceStopRequested"/> -- and this
    /// handler must not be the place that quietly restores it, so it writes
    /// the value rather than inverting whatever it finds. A flip here would
    /// turn a stale menu into an enable nobody asked for.
    /// </para>
    /// <para>
    /// The page is created and shown, not merely written to. Everything else
    /// the tray can do either opens a window or is reversible without a
    /// sentence; this one changes what this machine answers, and the only
    /// place the daemon's answer to it is rendered is the page.
    /// </para>
    /// </remarks>
    private void OnTrayPrivateInferenceStopRequested()
    {
        _host.Dispatcher.TryEnqueue(async () =>
        {
            ShowPrivateInferencePane();
            BringForward();
            if (PrivateInferencePane.Content is PrivateInferenceView page)
            {
                await page.TurnOffAsync();
            }
        });
    }

    /// <summary>
    /// Hands one settings read to the page and to the tray.
    /// </summary>
    private void OnPrivateInferenceSettingsChanged(DaemonSettingsSnapshot? settings)
    {
        if (PrivateInferencePane.Content is PrivateInferenceView page)
        {
            page.Fill(settings);
        }

        _tray.UpdatePrivateInference(PrivateInferenceTrayEntry.For(
            _privateInferenceCopy,
            PrivateInferenceState.From(settings?.PrivateInferenceReport),
            settings?.PrivateInferenceOn ?? false));
    }

    /// <summary>
    /// Opens the preview sheet for a row.
    /// </summary>
    /// <remarks>
    /// This is the route to approving something after reading it. Submit
    /// (<see cref="OnSubmitEntry"/>) is the other one now: the daemon builds
    /// and pins an envelope inside <c>approve</c> itself for anything
    /// unpreviewed, so a row submit no longer sends bytes nobody was shown.
    /// See docs/superpowers/specs/2026-08-20-one-click-submit-design.md.
    /// </remarks>
    private void OnLookInside(object sender, RoutedEventArgs e) => OpenPreview(EntryOf(sender));

    /// <summary>
    /// A tap anywhere on the card body: the same thing "Look inside" does.
    /// </summary>
    /// <remarks>
    /// <para>
    /// A second route to "Look inside", never a replacement for it. That
    /// button is the card's one accented control and "Submit" is secondary:
    /// one-click submit added AVAILABILITY, and accent styling is a
    /// RECOMMENDATION, which is to read first. What this adds is that the
    /// obvious gesture on a card does the obvious thing.
    /// </para>
    /// <para>
    /// The three footer buttons handle their own pointer input, so a WinUI
    /// Button does not raise Tapped on an ancestor. That is checked rather
    /// than assumed: routed events bubble, and being wrong about which ones
    /// stop here would silently turn "Not this one" into "Look inside" on the
    /// one screen where what a click means must never be ambiguous.
    /// </para>
    /// </remarks>
    private void OnCardTapped(object sender, TappedRoutedEventArgs e)
    {
        if (e.OriginalSource is DependencyObject source && IsInsideButton(source))
        {
            return;
        }

        OpenPreview(EntryOf(sender));
        e.Handled = true;
    }

    /// <summary>
    /// Whether <paramref name="source"/> is a button, or sits inside one.
    /// </summary>
    /// <remarks>
    /// Walks the visual tree rather than testing the element itself, because
    /// what raises the event is whichever piece of a button's template was
    /// under the pointer, never the button.
    /// </remarks>
    private static bool IsInsideButton(DependencyObject source)
    {
        for (DependencyObject? node = source; node is not null; node = VisualTreeHelper.GetParent(node))
        {
            if (node is ButtonBase)
            {
                return true;
            }
        }

        return false;
    }

    private void OpenPreview(QueueEntryViewModel? entry)
    {
        if (entry is null)
        {
            return;
        }

        var sheet = new PreviewWindow(_host, entry, ViewModel.LiveEntry);
        sheet.PlaceNear(AppWindow);
        sheet.Decided += OnSheetDecided;

        // The sheet's gate reads the LIVE entry, but the properties it feeds
        // are pull-bound: without a nudge the footer keeps drawing what it
        // last read, and a session downgraded while the sheet is open would go
        // on offering Contribute for as long as the sheet stayed up.
        //
        // Pending is cleared and refilled on every refresh, so its
        // CollectionChanged is the queue's own signal that the rows have been
        // replaced. Unsubscribed on close: a sheet that has gone must not keep
        // the window alive through an event handler.
        void OnQueueChanged(object? _, NotifyCollectionChangedEventArgs __) =>
            sheet.QueueChanged();

        ViewModel.Pending.CollectionChanged += OnQueueChanged;
        sheet.Closed += (_, _) =>
        {
            ViewModel.Pending.CollectionChanged -= OnQueueChanged;
            _previews.Remove(sheet);
        };
        _previews.Add(sheet);

        sheet.Activate();
    }

    /// <summary>
    /// "Not this one" from the row: skips this session only.
    /// </summary>
    /// <remarks>
    /// Dismissing without a preview is deliberate and is not the inverse of
    /// the read gate. Declining to send something is safe in the direction
    /// that matters -- nothing leaves the machine -- so requiring a contributor
    /// to read a transcript before refusing it would only push them towards
    /// approving to make the row go away.
    /// </remarks>
    private async void OnNotThisOne(object sender, RoutedEventArgs e)
    {
        if (EntryOf(sender) is QueueEntryViewModel entry)
        {
            await ViewModel.DismissAsync(entry);
        }
    }

    /// <summary>
    /// "Submit" from the row: one click, no preview.
    /// </summary>
    /// <remarks>
    /// Every decision about what the daemon's response means -- the toast
    /// wording, whether Undo is offered -- is made in
    /// <see cref="MainViewModel.SubmitEntryAsync"/> and the interop assembly
    /// it calls into; this handler only routes the click to the entry it
    /// came from, the same pattern <see cref="OnNotThisOne"/> follows.
    /// </remarks>
    /// <summary>An inspector trace card's Submit: the tree's, asked again at the press.</summary>
    private void OnSubmitEntry(object sender, RoutedEventArgs e)
    {
        if (EntryOf(sender) is QueueEntryViewModel entry)
        {
            ((ITracesTreeHost)this).SubmitTrace(entry);
        }
    }

    /// <summary>Ignore, asked first, from a Traces tree folder's menu.</summary>
    private async Task ConfirmIgnoreAsync(QueueGroupViewModel group)
    {
        var dialog = new ContentDialog
        {
            XamlRoot = Content.XamlRoot,
            Title = ProjectIgnoreCopy.ConfirmationTitle(group.ProjectLabel),
            Content = ProjectIgnoreCopy.ConfirmationBody(group.ProjectLabel, group.PendingCount),
            PrimaryButtonText = ProjectIgnoreCopy.ButtonLabel,
            CloseButtonText = "Cancel",

            // Keeping the project offered is what Enter and Escape both do.
            // This purges every one of its waiting sessions server-side; it
            // does not get to be the thing a stray keypress commits.
            DefaultButton = ContentDialogButton.Close,
        };

        // Three outcomes, not two. Primary is a yes; Close (and Escape) is a
        // no and needs nothing said, because the person who cancelled knows
        // they cancelled. None means the dialog never appeared -- see
        // DialogGuard -- and folding that into the cancel branch leaves a
        // contributor who pressed a button with no dialog, no change, and no
        // word about either. The quit path can fold them, because there the
        // safe reading is "do not quit" and the window is still there to
        // press again; here the only feedback surface is Notice.
        ContentDialogResult outcome = await DialogGuard.ShowOnceAsync(dialog);
        if (outcome == ContentDialogResult.None)
        {
            ViewModel.ShowNotice("That couldn't be asked just now. Nothing has changed.");
            return;
        }

        if (outcome != ContentDialogResult.Primary)
        {
            return;
        }

        await ViewModel.IgnoreProjectAsync(
            group.ProjectId,
            group.ProjectLabel,
            group.PendingCount);
    }

    /// <summary>
    /// Which queue row a click came from.
    /// </summary>
    /// <remarks>
    /// Tag first, DataContext second. Both are set by the row template, and
    /// the pair is deliberate rather than defensive habit: the entry a click
    /// refers to is the one thing on this card that must never be ambiguous,
    /// because acting on the wrong row means previewing one session and
    /// refusing another.
    /// </remarks>
    private static QueueEntryViewModel? EntryOf(object sender) =>
        sender is FrameworkElement element
            ? element.Tag as QueueEntryViewModel ?? element.DataContext as QueueEntryViewModel
            : null;

    /// <summary>Back to the folder list.</summary>
    private void OnCloseFolder(object sender, RoutedEventArgs e) => ViewModel.CloseFolder();

    /// <summary>
    /// The detail pane's scroll, watched for the same settle the folder
    /// list's is.
    /// </summary>
    /// <remarks>
    /// Declared in the markup rather than found by walking a template, which
    /// is what the folder list's ListView once needed a template walk for:
    /// this ScrollViewer is an element of the page, so it can say who handles
    /// its own event. It matters because the session rows live here now, so
    /// this is the scroller whose settling changes what is on screen.
    /// </remarks>
    private void OnQueueDetailScrolled(object sender, ScrollViewerViewChangedEventArgs e) =>
        OnQueueScrollViewChanged(sender, e);

    /// <summary>
    /// One signal a settle may have happened. <c>IsIntermediate</c> is true
    /// for every frame of an active scroll or manipulation and false for the
    /// final event once it stops, which is the scroll-settled signal the
    /// design spec asks <c>preview_visible</c> to follow -- but this still
    /// routes through the debounce timer rather than recomputing inline,
    /// because a fling can still produce several "final" events in quick
    /// succession as inertia settles in stages.
    /// </summary>
    private void OnQueueScrollViewChanged(object? sender, ScrollViewerViewChangedEventArgs e)
    {
        if (e.IsIntermediate)
        {
            return;
        }

        ScheduleVisibilityRecompute();
    }

    /// <summary>
    /// Records that a session row has been realized (freshly created, or
    /// recycled and rebound to a different entry) by ITS OWN project's
    /// ItemsRepeater.
    /// </summary>
    /// <remarks>
    /// This fires once per project's ItemsRepeater instance, for whichever
    /// rows that instance currently has windowed into view -- not once for
    /// every entry in that project, which is exactly the distinction that
    /// makes this the right signal now that the inner list virtualizes
    /// (see the doc comment on the queue ListView in MainWindow.xaml).
    /// <paramref name="args"/>'s index is read against the SAME
    /// ItemsRepeater's own <c>ItemsSourceView</c> rather than the element's
    /// <c>DataContext</c>, so this does not depend on whatever WinUI does or
    /// does not set on a compiled x:Bind template's root element.
    /// </remarks>
    private void OnSessionElementPrepared(ItemsRepeater sender, ItemsRepeaterElementPreparedEventArgs args)
    {
        if (sender.ItemsSourceView?.GetAt(args.Index) is QueueEntryViewModel entry)
        {
            _visibleEntryIdsByElement[args.Element] = entry.EntryId;
        }

        ScheduleVisibilityRecompute();
    }

    /// <summary>
    /// The mirror of <see cref="OnSessionElementPrepared"/>: a row is being
    /// recycled away, whether because it scrolled out of its own project's
    /// window or because its project's ItemsRepeater is being torn down
    /// with the rest of the outer container. Removing by element identity
    /// keeps <see cref="_visibleEntryIdsByElement"/> correct regardless of
    /// which reason applies.
    /// </summary>
    private void OnSessionElementClearing(ItemsRepeater sender, ItemsRepeaterElementClearingEventArgs args)
    {
        _visibleEntryIdsByElement.Remove(args.Element);
        ScheduleVisibilityRecompute();
    }

    private void ScheduleVisibilityRecompute()
    {
        _visibilityDebounceTimer.Stop();
        _visibilityDebounceTimer.Start();
    }

    /// <summary>
    /// Tells the view model which entries are on screen right now, from
    /// whichever session rows are currently realized across every project's
    /// ItemsRepeater.
    /// </summary>
    /// <remarks>
    /// Still not a pixel-precise viewport test: a realized row carries
    /// WinUI's own small look-ahead buffer above and below the actual
    /// visible area, so the reported set can be a little wider than what a
    /// contributor's eye actually sees. That remains the safe direction --
    /// the design spec is explicit that visibility decides preview build
    /// ORDER and never membership -- but it is now a SMALL superset bounded
    /// by that look-ahead buffer, typically low tens of rows, rather than
    /// one that could include an entire large project's queue. That bound
    /// is the point of reading the inner ItemsRepeater's realization
    /// instead of the outer ListView's: see the doc comment on
    /// <see cref="_visibleEntryIdsByElement"/>.
    /// </remarks>
    private void RecomputeVisiblePreviews()
    {
        _ = ViewModel.SetVisiblePreviewsAsync(new List<string>(_visibleEntryIdsByElement.Values));
    }

    /// <summary>
    /// Walks the visual tree for the first descendant of type
    /// <typeparamref name="T"/>. WinUI does not expose a ListView's own
    /// ScrollViewer as a named property; this is the standard way to reach
    /// it once the control's template has been applied.
    /// </summary>
    private static T? FindDescendant<T>(DependencyObject root)
        where T : DependencyObject
    {
        int count = VisualTreeHelper.GetChildrenCount(root);
        for (int i = 0; i < count; i++)
        {
            DependencyObject child = VisualTreeHelper.GetChild(root, i);
            if (child is T typed)
            {
                return typed;
            }

            if (FindDescendant<T>(child) is T found)
            {
                return found;
            }
        }

        return null;
    }

    private async void OnSheetDecided(QueueEntryViewModel entry, PreviewDecision decision)
    {
        await ViewModel.OnDecidedAsync(entry, decision);
    }

    private async void OnUndo(object sender, RoutedEventArgs e)
    {
        await ViewModel.UndoAsync();
    }

    private void OnLetItSend(object sender, RoutedEventArgs e) => ViewModel.DismissUndo();

    /// <summary>
    /// Hands the update to Windows. Fire-and-forget in the same sense
    /// OnClosed is: the click handler cannot be awaited, and on the success
    /// path this process is terminated part-way through the call anyway.
    /// </summary>
    private async void OnApplyUpdateClick(object sender, RoutedEventArgs e)
    {
        await ViewModel.ApplyUpdateAsync();
    }

    /// <summary>
    /// The longest the orderly shutdown may take: compute's 15 s, then the
    /// core's drain (3 s), unsubscribe (2 s), stop (2 s) and free (1 s), with
    /// room to spare.
    /// </summary>
    private static readonly TimeSpan ShutdownDeadline = TimeSpan.FromSeconds(30);

    private static System.Threading.Timer? _shutdownDeadline;

    /// <summary>
    /// Ends the process if the orderly shutdown has not by
    /// <see cref="ShutdownDeadline"/>. Once this window is closed the process
    /// drops every activation (<see cref="ReceiveActivation"/>) yet still
    /// holds the single-instance key, so a shutdown that never finishes
    /// leaves an app no launch can open. Seen once with Chat on Windows
    /// (2026-12-18): no windows, never exited, every launch swallowed.
    /// </summary>
    private static void StartShutdownDeadline()
    {
        _shutdownDeadline ??= new System.Threading.Timer(_ =>
        {
            try
            {
                // Thrown for its stack frame (CrashLog keys a fault by its top frame).
                throw new TimeoutException();
            }
            catch (TimeoutException exception)
            {
                CrashGuard.Log.Record("shutdown-overran", exception);
            }

            Environment.Exit(0);
        }, null, ShutdownDeadline, System.Threading.Timeout.InfiniteTimeSpan);
    }

    /// <summary>
    /// Tears the daemon down on close.
    ///
    /// Fire-and-forget is unavoidable here -- Closed is not awaitable -- but
    /// the work it starts is bounded: DaemonHost.DisposeAsync waits on the
    /// ABI's own drain and unsubscribe timeouts and then leaks rather than
    /// blocking forever, so this cannot wedge process exit.
    /// </summary>
    private async void OnClosed(object sender, WindowEventArgs args)
    {
        _closed = true;
        _rootLatch.MarkClosed();
        Quitting.Cancel();
        StartShutdownDeadline();
        _clockGate.SetClosed();
        StopMoveTicks();
        _settingsWindow?.Close();
        StopCredit();
        CloseToolWindows();
        CloseChatWindow();
        _aboutWindow?.Close();
        // First run and the roots window are this window's: leaving them open
        // would leave them running against a daemon host that is disposed below.
        _onboarding?.Close();
        _sessionRoots?.Close();
        // A pending quit only hides these windows. Close them before the
        // host goes away. Each Closed handler removes its own sheet.
        foreach (Window preview in _previews.ToArray())
        {
            preview.Close();
        }

        (InsightsPane.Content as InsightsView)?.Dispose();
        (MissionDraftsPane.Content as MissionDraftsView)?.Dispose();
        _activationReady = false;
        _redirectedInvite.Clear();
        // Before the daemon teardown, and synchronously: an icon left in the
        // notification area after the process exits is a ghost the shell only
        // reaps when someone hovers over it, and it would claim a watcher
        // that is no longer running.
        _tray.Dispose();

        // No compute worker outlives the app (#2219 review, defect 3).
        try
        {
            await Controls.SettingsView.ShutdownComputeAsync();
            await _host.DisposeAsync();
        }
        finally
        {
            // The Chat app runs OnExplicitShutdown (App.LaunchChatApp): it
            // ends here, after the handover signals and the core are down.
            if (IsChatApp)
            {
                Application.Current.Exit();
            }
        }
    }
}
