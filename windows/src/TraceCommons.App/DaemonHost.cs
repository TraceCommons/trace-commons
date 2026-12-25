using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.ExceptionServices;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.UI.Dispatching;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using CoreHandover = TraceCommons.Interop.Shell.CoreHandover;
using CoreLink = TraceCommons.Interop.Shell.CoreLink;
using HandoverAction = TraceCommons.Interop.Shell.HandoverAction;
using HandoverInput = TraceCommons.Interop.Shell.HandoverInput;
using HandoverSignal = TraceCommons.Interop.Shell.HandoverSignal;

namespace TraceCommons.App;

/// <summary>
/// Owns the daemon's lifetime for the app and is the single seam between the
/// C ABI and anything with a UI thread.
///
/// The division of labour, mirroring <c>DaemonHost.swift</c>: everything below
/// this class is thread-agnostic and knows nothing about WinUI; everything
/// above it only ever runs on the UI thread. This class is where the hop
/// happens, and it is the only place a <see cref="DispatcherQueue"/> and a
/// <see cref="TcDaemon"/> are both in scope.
/// </summary>
public sealed class DaemonHost : IAsyncDisposable
{
    private readonly DispatcherQueue _dispatcher;
    private readonly string _configDir;
    private readonly TraceCommons.Interop.Shell.AppRole _role = CurrentAppRole.Value;
    private TcDaemon? _daemon;
    private TcSubscription? _subscription;

#if DEBUG
    // Recorded sample data in place of a daemon when TRACE_COMMONS_SAMPLE is
    // set (see SampleDaemon). Debug builds only: chosen here, before anything
    // touches the state directory, and never started, attached or locked.
    private readonly SampleDaemon? _sample = SampleDaemon.FromEnvironment();

    /// <summary>Whether this launch reads recorded samples instead of a daemon.</summary>
    public bool IsSample => _sample is not null;

    /// <summary>Whether this sample also answers the tested-skill flow (the skillLearning and skillInstalled extras).</summary>
    public bool SampleAnswersSkillLearning => _sample?.ExtraName is SampleDaemon.SkillLearningExtra or SampleDaemon.SkillInstalledExtra;
#endif

    /// <summary>
    /// Where the shell keeps its own small marks (a closed card): the app's
    /// local data, or the throwaway directory in a sample launch, so a sample
    /// run writes nothing outside it.
    /// </summary>
    public string ShellStateDirectory
    {
        get
        {
#if DEBUG
            if (_sample is not null)
            {
                return SampleDaemon.ThrowawayConfigDir();
            }
#endif
            return Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TraceCommons");
        }
    }

    /// <summary>
    /// Raised on the UI thread when the queue may have changed. Carries no
    /// payload deliberately: the event frame's own data is a delta, and the
    /// app refetches rather than patching, so there is nothing worth passing.
    /// </summary>
    public event Action? QueueChanged;

    /// <summary>
    /// The account consent writes are settled against, shared by every
    /// window this host serves (checklist L2): a status read naming another
    /// account, or an unenroll in Settings, voids presses made before it in
    /// the main window too.
    /// </summary>
    public AccountGeneration Account { get; } = new();

    /// <summary>Raised on the UI thread when daemon status may have changed.</summary>
    public event Action? StatusChanged;

    /// <summary>
    /// <c>feature_flags_changed</c>: the window reads the snapshot again
    /// (<see cref="FeatureFlagGate"/>). Declared on the subscription, since
    /// the daemon sends it only to a subscriber that accepts it.
    /// </summary>
    public event Action? FeatureFlagsChanged;

    /// <summary>A daemon started and is subscribed; raised on the UI thread. Never in a sample window.</summary>
    public event Action? Started;

    /// <summary>Raised when a start is refused (<see cref="StartRefused"/>).</summary>
    public event Action? Refused;

    /// <summary>
    /// A model call was recorded (<c>inference_call_added</c>). The Private AI
    /// tab re-reads its ledger on it, as the Mac's InferenceStore does.
    /// </summary>
    public event Action? InferenceCallAdded;

    /// <summary>
    /// Raised on the UI thread when the daemon says a digest is due, carrying
    /// the pending count it decided on.
    /// </summary>
    /// <remarks>
    /// <para>
    /// The daemon owns the decision, because the batching policy is shared by
    /// every application that attaches to it: <c>daemon/notify.rs</c> refuses
    /// on an empty queue and otherwise fires once per
    /// <c>digest_interval_secs</c>, persisting the stamp so the spacing
    /// survives a restart. This event is delivery, not policy, and the shell
    /// must not invent a timer of its own to supplement it.
    /// </para>
    /// <para>
    /// The daemon's own <c>text</c> field is deliberately ignored by the
    /// subscriber. It phrases the digest for a shell-less daemon; the shared
    /// spec's wording for an application is what
    /// <c>TraceCommons.Interop.DigestText</c> produces, and all three shells
    /// use that.
    /// </para>
    /// </remarks>
    /// <summary>
    /// A digest is due. Carries both halves: what is waiting for review, and
    /// what was contributed without being asked about since the last one. It
    /// used to carry the pending count alone, which meant a contributor whose
    /// projects were all armed -- nothing ever queued -- was never notified.
    /// </summary>
    public event Action<DigestFacts>? DigestDue;

    /// <summary>
    /// Raised on the UI thread when the ABI reported dropped events. The view
    /// model treats this as "your local picture is stale, refetch everything",
    /// which is the only correct response to an unknown number of missed
    /// deltas.
    /// </summary>
    public event Action<int>? Lagged;

    /// <summary>
    /// Raised on the UI thread for a <c>reengage_due</c> this build can post
    /// (<see cref="ReengageNotice"/>). Delivered only while
    /// <see cref="AcceptedEvents"/> declares it.
    /// </summary>
    public event Action<ReengageNotice>? ReengageDue;

    /// <summary>
    /// The opt-in events this app renders, declared when the subscription is
    /// made (<c>tc_subscribe_with_accepts</c>). Set before the daemon starts:
    /// <c>reengage_due</c> only while the tray can show a notification
    /// (<see cref="ReengageNotice.AcceptedEvents"/>).
    /// </summary>
    public IReadOnlyList<string> AcceptedEvents { get; set; } = Array.Empty<string>();

    /// <summary>
    /// Gateway Chat's events (<see cref="ChatMethods.OptInEvents"/>, and
    /// <c>snapshot</c>, <c>lagged</c> and <c>resync_required</c> as
    /// <see cref="ChatEvent.Resync"/>), raised on the UI thread. The five
    /// opt-in events are always declared on the daemon subscription.
    /// </summary>
    public event Action<ChatEvent>? ChatEventReceived;

    /// <summary>Everything this app declares now: feature changes always, <see cref="AcceptedEvents"/>, and Chat's opt-in events.</summary>
    private IReadOnlyList<string> CurrentAccepts() =>
        new[] { DaemonProtocol.Events.FeatureFlagsChanged }
            .Concat(AcceptedEvents)
            .Concat(ChatMethods.OptInEvents)
            .ToArray();

    /// <summary>
    /// Raised on the UI thread when the daemon's preview scheduler finishes
    /// and delivers one card's result -- the only way a card queued or
    /// running when it was requested ever gets filled in, since a build that
    /// was not answered from cache publishes no other signal.
    /// </summary>
    public event Action<PreviewCardOutcome>? PreviewReady;

    public DaemonHost(DispatcherQueue dispatcher, string? configDir = null)
    {
        _dispatcher = dispatcher ?? throw new ArgumentNullException(nameof(dispatcher));
        _configDir = configDir ?? DefaultConfigDir();
#if DEBUG
        // The reads that take a directory rather than a handle (the witness
        // card) see an empty, never-created one, not the contributor's own.
        if (_sample is not null)
        {
            _configDir = SampleDaemon.ThrowawayConfigDir();
        }
#endif
    }

    /// <summary>
    /// The per-user state directory, matching where the contributor CLI keeps
    /// its own. Under %LOCALAPPDATA% on Windows; the fallback keeps this class
    /// constructible in a non-Windows test host.
    /// <para>
    /// The CLI's half of this agreement is <c>platform_default_dir</c> in
    /// <c>crates/trace-commons-contributor/src/config.rs</c>, which special-cases
    /// Windows for the same reason: <c>dirs::config_dir()</c> is roaming AppData,
    /// which roaming profiles copy between machines, and this directory holds a
    /// machine-bound device key. The two disagreed until then -- enrolling in one
    /// left the other reporting no enrollment on the same machine -- so changing
    /// this path means changing that one.
    /// </para>
    /// </summary>
    public static string DefaultConfigDir()
    {
        string root = Environment.GetFolderPath(
            Environment.SpecialFolder.LocalApplicationData,
            Environment.SpecialFolderOption.DoNotVerify);

        if (string.IsNullOrEmpty(root))
        {
            root = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                ".config");
        }

        return Path.Combine(root, "trace-commons");
    }

    /// <summary>
    /// The state directory this host's daemon runs against.
    /// </summary>
    /// <remarks>
    /// Exposed for the settings screen's witness card, whose ABI calls read
    /// the config file directly and take no handle. It must be THIS host's
    /// directory rather than <see cref="DefaultConfigDir"/>: a host built with
    /// an override -- which is how the app is driven under test -- would
    /// otherwise have the card reading and writing the developer's real
    /// configuration.
    /// </remarks>
    public string ConfigDir => _configDir;

    /// <summary>Whether a daemon is currently running in this process.</summary>
#if DEBUG
    public bool IsRunning => _daemon is not null || _sample is not null;
#else
    public bool IsRunning => _daemon is not null;
#endif

    /// <summary>
    /// The last start was refused for a cause other than undeclared session
    /// folders (most often another instance holding the state directory);
    /// cleared once a start succeeds. Settings draws the core's down title
    /// for it rather than the onboarding notice (<c>MonitorGate.down</c>).
    /// </summary>
    public bool StartRefused { get; private set; }

    /// <summary>Changes whenever the running daemon connection is replaced or stopped.</summary>
    public long ConnectionGeneration { get; private set; }

    /// <summary>
    /// The UI thread's queue, for the one caller that needs a timer on it.
    ///
    /// Exposed rather than duplicated: the undo bar counts down against the
    /// daemon's own hold deadline, and a second dispatcher obtained elsewhere
    /// would be the same queue reached by a route that no longer says so.
    /// </summary>
    public DispatcherQueue Dispatcher => _dispatcher;

    /// <summary>
    /// Starts the daemon and subscribes to its events.
    ///
    /// Runs the start on a background thread: tc_daemon_start builds a runtime
    /// and performs the first filesystem scan, and blocking the UI thread on
    /// that is a visible hang on a large session history.
    /// </summary>
    /// <param name="settingsJson">
    /// Settings applied and persisted BEFORE the watcher's first tick, or null
    /// to use whatever is already persisted.
    ///
    /// This is how the roots screen's answer reaches the daemon. The refusal
    /// is evaluated after these settings are applied, so a declaration passed
    /// here clears the refusal that the persisted file alone would have
    /// earned -- which is the difference between a contributor who just
    /// answered and one who has to restart the app to be believed.
    /// </param>
    /// <exception cref="TcException">
    /// The daemon could not start -- because the session sources are
    /// undeclared (<see cref="TcException.IsRootsNotDeclared"/>, which the
    /// caller should route to the roots screen rather than report as a
    /// fault), or because no core could be run or reached. Another instance
    /// of this app, the other NEAR AI app, or the contributor CLI's daemon
    /// holding the lock for this state directory is NOT a failure: the host
    /// attaches to that core over its pipe, retrying while it is still
    /// starting, and throws only when that attach fails too.
    /// </exception>
    public async Task StartAsync(
        string? settingsJson = null,
        CancellationToken cancellationToken = default)
    {
#if DEBUG
        if (_sample is not null)
        {
            return;
        }
#endif

        // Nothing starts once the host is disposed: the window that closed has
        // already torn the daemon down, and a start would leak a new one.
        if (_disposed)
        {
            throw new ObjectDisposedException(nameof(DaemonHost));
        }

        // One start at a time. The window starts the daemon quietly at
        // launch (LaunchDaemonStart); a contribution start pressed while that
        // runs joins it rather than racing it for the state directory's lock,
        // and the roots screen's answer starts again if that one refused.
        await _startGate.RunAsync(() => StartDaemonAsync(settingsJson, cancellationToken), () => _daemon is not null, retryAfterFailure: settingsJson is not null)
            .ConfigureAwait(true);

        // The Gateway on a core another app runs (controller ruling R7): its
        // answer to the roots screen goes over the attached handle, and while
        // that core has no declarations this start is still the roots refusal,
        // so the caller shows the roots screen.
        await SettleAttachedRootsAsync(settingsJson, cancellationToken).ConfigureAwait(true);
    }

    /// <summary>Whether this app is attached to a core another process runs.</summary>
    public bool IsAttached => _daemon?.IsAttached == true;

    /// <summary>Whether this app runs the core in process.</summary>
    public bool HostsCore => _daemon is { IsAttached: false };

    /// <summary>Whether the Chat app is open on this state directory (<see cref="CoreHandoverSignals.ChatRunning"/>).</summary>
    public bool ChatRunning => _signals?.ChatRunning == true;

    /// <summary>
    /// The Gateway's view of whether the core it is on has both session
    /// declarations: true once its own start succeeded (the C ABI refuses
    /// otherwise), and while attached, what that core's <c>get_settings</c>
    /// says (<see cref="CoreHandover.RootsDeclaredFrom"/>). The Gateway asks
    /// for the core only while this is true.
    /// </summary>
    public bool RootsDeclared { get; private set; }

    /// <summary>
    /// For the Gateway: when attached, writes <paramref name="settingsJson"/>
    /// with <c>set_settings</c> over the attached handle (a start attached to
    /// another app's core drops it, as the Mac's does), then reads whether
    /// the core now has both declarations, and throws the roots refusal while
    /// it has not.
    /// </summary>
    private async Task SettleAttachedRootsAsync(string? settingsJson, CancellationToken cancellationToken)
    {
        if (_role != TraceCommons.Interop.Shell.AppRole.Gateway || _daemon is not TcDaemon daemon)
        {
            return;
        }

        if (!daemon.IsAttached)
        {
            RootsDeclared = true;
            return;
        }

        if (settingsJson is not null)
        {
            DaemonResponse written = await CallAsync(DaemonProtocol.Methods.SetSettings, settingsJson, cancellationToken)
                .ConfigureAwait(true);
            if (written.IsError)
            {
                throw new TcException("set_settings over the attached core failed", TcException.DaemonStartFailedLabel);
            }
        }

        DaemonResponse settings = await CallAsync(DaemonProtocol.Methods.GetSettings, cancellationToken: cancellationToken)
            .ConfigureAwait(true);
        RootsDeclared = CoreHandover.RootsDeclaredFrom(settings);
        if (!RootsDeclared)
        {
            throw new TcException("attached core has no session declarations", TcException.RootsNotDeclaredLabel);
        }
    }

    private readonly DaemonStartGate _startGate = new();

    private volatile bool _disposed;

    private async Task StartDaemonAsync(
        string? settingsJson,
        CancellationToken cancellationToken,
        TimeSpan? hostFirst = null,
        TimeSpan? attachFirst = null)
    {
        Directory.CreateDirectory(_configDir);

        // Nothing is watched that the contributor did not name. With no
        // settings passed, the Gateway's daemon reads what is persisted and
        // refuses to start when that does not declare both sources -- it does
        // NOT fall back to the real ~/.claude and ~/.codex. That fallback is
        // what this client used to get, and it meant a contributor's whole
        // session history was scanned on the strength of never having been
        // asked. Chat starts chat-only: it watches nothing it was not told to,
        // so it never needs the roots question.
        //
        // When another process holds the state directory's lock (the other
        // app, or the CLI's daemon), the core this app wants is already up:
        // attach to it over the pipe rather than refusing (spec section 3).
        TraceCommons.Interop.Shell.AppRole role = _role;
        string configDir = _configDir;
        // The Gateway taking a released core runs it here as soon as the
        // stopping core lets go of the lock; until then that core still
        // answers, and attaching to it would leave this app on a core that
        // then goes (CoreHandover.swift step 4, DaemonStartup.Preference.hostFirst).
        //
        // An app whose host went away attaches first, for a while, when the
        // Gateway may run the core (DaemonStartup.Preference.attachFirst).
        TcDaemon? daemon = hostFirst is TimeSpan wait && role == TraceCommons.Interop.Shell.AppRole.Gateway
            ? await HostFirstAsync(configDir, settingsJson, wait, cancellationToken).ConfigureAwait(true)
            : attachFirst is TimeSpan attachWait
                ? await AttachFirstAsync(configDir, attachWait, cancellationToken).ConfigureAwait(true)
                : null;
        TcException? startFailure = null;
        string? startLabel = null;
        string? attachLabel = null;
        int attempt = 0;
        while (daemon is null)
        {
            daemon = null;
            startFailure = null;
            startLabel = null;
            attachLabel = null;
            try
            {
                daemon = await Task
                    .Run(
                        () => role == TraceCommons.Interop.Shell.AppRole.Chat
                            ? TcDaemon.StartChatOnly(configDir)
                            : new TcDaemon(configDir, settingsJson),
                        cancellationToken)
                    .ConfigureAwait(true);
            }
            catch (TcException exception)
            {
                startFailure = exception;
                startLabel = exception.Label ?? TcException.DaemonStartFailedLabel;
            }

            if (startLabel == TcException.AlreadyRunningLabel)
            {
                try
                {
                    daemon = await Task
                        .Run(() => TcDaemon.Attach(configDir), cancellationToken)
                        .ConfigureAwait(true);
                }
                catch (TcException exception)
                {
                    attachLabel = exception.Label ?? TcException.DaemonStartFailedLabel;
                }
            }

            // The lock's holder may not be listening yet (it takes the lock
            // before it binds the pipe) or any more (a core being handed over
            // still holds the lock): wait briefly and try both again, hosting
            // the core if the lock came free (DaemonStartup.swift:77-88).
            if (!TraceCommons.Interop.Shell.CoreStart.ShouldRetry(startLabel, attachLabel, attempt))
            {
                break;
            }

            attempt++;
            await Task.Delay(TraceCommons.Interop.Shell.CoreStart.RetryDelayMilliseconds, cancellationToken)
                .ConfigureAwait(true);
        }

        // The host was disposed while the start ran: nothing may keep the
        // core it made (or the connection it opened).
        if (_disposed && daemon is not null)
        {
            TcDaemon late = daemon;
            await Task.Run(() => late.Shutdown()).ConfigureAwait(true);
            return;
        }

        switch (TraceCommons.Interop.Shell.CoreStart.After(role, startLabel, attachLabel))
        {
            case TraceCommons.Interop.Shell.CoreStartStep.NeedsRoots:
                // Not a refusal: the caller routes it to the roots screen.
                // Rethrown with its original stack.
                ExceptionDispatchInfo.Capture(startFailure!).Throw();
                break;
            case TraceCommons.Interop.Shell.CoreStartStep.Refused:
                StartRefused = true;
                Refused?.Invoke();
                // The caller tells roots from every other refusal by this
                // label; a roots label here (Chat, which never asks for
                // roots) must read as a plain refusal.
                if (startFailure is { IsRootsNotDeclared: false })
                {
                    ExceptionDispatchInfo.Capture(startFailure).Throw();
                }

                throw new TcException("core start refused", TcException.DaemonStartFailedLabel);
        }

        StartRefused = false;
        _hostGone = false;
        _goneRun = 0;
        _daemon = daemon!;
        ConnectionGeneration++;
        // feature_flags_changed and Chat opt-in events always, as the Mac does;
        // reengage_due only while the tray can show it (AcceptedEvents). An
        // attached core's events arrive over the pipe through the same
        // subscription.
        _subscription = daemon!.Subscribe(OnDaemonEvent, CurrentAccepts());
        Started?.Invoke();
    }

    /// <summary>
    /// Runs the core in this process, trying again every
    /// <see cref="CoreHandover.HostFirstRetry"/> while another still holds the
    /// lock, for up to <paramref name="wait"/>; null when it did not, and the
    /// usual start-then-attach follows (DaemonStartup.swift:138-146).
    /// </summary>
    private static async Task<TcDaemon?> HostFirstAsync(
        string configDir, string? settingsJson, TimeSpan wait, CancellationToken cancellationToken)
    {
        Stopwatch clock = Stopwatch.StartNew();
        while (true)
        {
            string? label;
            try
            {
                return await Task
                    .Run(() => new TcDaemon(configDir, settingsJson), cancellationToken)
                    .ConfigureAwait(true);
            }
            catch (TcException exception)
            {
                label = exception.Label ?? TcException.DaemonStartFailedLabel;
            }

            if (!CoreHandover.ShouldRetryHost(label, clock.Elapsed, wait))
            {
                return null;
            }

            await Task.Delay(CoreHandover.HostFirstRetry, cancellationToken).ConfigureAwait(true);
        }
    }

    /// <summary>
    /// Attaches to the core another app runs, trying every
    /// <see cref="CoreHandover.HostFirstRetry"/> for up to
    /// <paramref name="wait"/>; null when none answered, and the usual
    /// start-then-attach follows (the <c>attach</c> closure,
    /// DaemonStartup.swift:92-98).
    /// </summary>
    private static async Task<TcDaemon?> AttachFirstAsync(string configDir, TimeSpan wait, CancellationToken cancellationToken)
    {
        Stopwatch clock = Stopwatch.StartNew();
        while (true)
        {
            try
            {
                return await Task.Run(() => TcDaemon.Attach(configDir), cancellationToken).ConfigureAwait(true);
            }
            catch (TcException)
            {
            }

            if (clock.Elapsed >= wait)
            {
                return null;
            }

            await Task.Delay(CoreHandover.HostFirstRetry, cancellationToken).ConfigureAwait(true);
        }
    }

    /// <summary>
    /// Calls a daemon method off the UI thread and returns the parsed
    /// response.
    ///
    /// Every call is dispatched to the thread pool. tc_call is synchronous and
    /// its duration is the daemon's, not ours; the counted gate inside
    /// <see cref="TcDaemon"/> is what makes running several concurrently safe.
    /// </summary>
    public async Task<DaemonResponse> CallAsync(
        string method,
        string paramsJson = "{}",
        CancellationToken cancellationToken = default)
    {
#if DEBUG
        if (_sample is SampleDaemon sample)
        {
            string recorded = await Task
                .Run(() => sample.Call(method, paramsJson), cancellationToken)
                .ConfigureAwait(true);
            return DaemonResponse.Parse(recorded);
        }
#endif

        TcDaemon? daemon = _daemon;
        if (daemon is null)
        {
            return DaemonResponse.Parse(
                "{\"error\":{\"code\":\"unavailable\",\"message\":\"daemon-not-started\"}}");
        }

        string raw = await Task
            .Run(() => daemon.Call(method, paramsJson), cancellationToken)
            .ConfigureAwait(true);

        return DaemonResponse.Parse(raw);
    }

    /// <summary>Fetches the pending queue, or an empty list on error.</summary>
    public async Task<IReadOnlyList<QueueEntry>> ListPendingAsync(
        CancellationToken cancellationToken = default)
    {
        DaemonResponse response = await CallAsync(
                DaemonProtocol.Methods.ListPending,
                cancellationToken: cancellationToken)
            .ConfigureAwait(true);

        return response.ResultAs<PendingList>()?.Pending ?? (IReadOnlyList<QueueEntry>)Array.Empty<QueueEntry>();
    }

    /// <summary>
    /// Opens the in-process preview for an entry, off the UI thread.
    ///
    /// Off-thread because <c>tc_preview_open</c> reads the session file and
    /// runs the whole redaction pass synchronously: on a 169 KB trace that is
    /// a visible freeze if it happens on the UI thread, and this is the one
    /// screen where a freeze reads as the app struggling with the very bytes
    /// it is about to send.
    ///
    /// The returned preview is the caller's to dispose. It holds native memory
    /// and every borrowed pointer it handed out dies with it.
    /// </summary>
    /// <exception cref="TcException">
    /// The entry is unknown, or the daemon handle is already gone.
    /// </exception>
    public async Task<TcPreview> OpenPreviewAsync(
        string entryId,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(entryId);

#if DEBUG
        // No transcript is recorded, and none is made up: refused, as an
        // unrecorded method is.
        if (_sample is not null)
        {
            throw new TcException(SampleDaemon.UnrecordedLabel);
        }
#endif

        TcDaemon daemon = _daemon
            ?? throw new TcException("daemon-not-started");

        return await Task.Run(() => daemon.OpenPreview(entryId), cancellationToken)
            .ConfigureAwait(true);
    }

    /// <summary>
    /// Counts a needle in an entry's PRE-redaction session text, or null when
    /// the count could not be made.
    /// </summary>
    /// <remarks>
    /// Off the UI thread for the same reason
    /// <see cref="OpenPreviewAsync"/> is: the daemon re-reads the session file
    /// to answer, and the search tab must not freeze on a large one.
    ///
    /// Null when the daemon is not running, which reaches the sheet as "could
    /// not check" rather than as "not there" -- see
    /// <see cref="OriginalSearchOutcome.Classify"/>. A search that cannot be
    /// made must never render as a clean result, and that includes this
    /// branch.
    /// </remarks>
    public async Task<int?> SearchOriginalAsync(
        string entryId,
        string needle,
        CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(entryId);
        ArgumentNullException.ThrowIfNull(needle);

        if (_daemon is not TcDaemon daemon)
        {
            return null;
        }

        return await Task.Run(() => daemon.SearchOriginal(entryId, needle), cancellationToken)
            .ConfigureAwait(true);
    }

    /// <summary>
    /// The turn index over the body an open preview showed
    /// (<c>tc_preview_turns_json</c>), off the UI thread: the JSON, or null
    /// when it could not be made (no daemon, a sample launch, or a refusal
    /// such as <c>preview-body-changed</c>). The sheet says the core's
    /// request-failed line for null, as the Mac does (PreviewSheet.swift:506-508).
    /// </summary>
    public async Task<string?> PreviewTurnsAsync(string entryId, string bodyDigest)
    {
        ArgumentNullException.ThrowIfNull(entryId);
        ArgumentNullException.ThrowIfNull(bodyDigest);

        if (_daemon is not TcDaemon daemon)
        {
            return null;
        }

        (string? json, _) = await Task.Run(() => daemon.PreviewTurns(entryId, bodyDigest)).ConfigureAwait(true);
        return json;
    }

    /// <summary>
    /// How the Missions page's catalogue read ends, and the catalogue when it
    /// came back. The Mac's live client has no source for the page's shape
    /// and answers <c>notAvailableYet</c> without asking the daemon
    /// (LiveDaemonClient.swift:439-440), which counts as not served
    /// (DaemonDataModels.swift:153-158), so a live launch draws a dash named
    /// with the core's word for unknown (HomeStore.swift:215-217,
    /// MissionsViews.swift:58-64), never a failure line. A sample launch gets
    /// the Mac's hand-written provisional catalogue, or unreachable in
    /// <c>coreDown</c> (SampleDaemonClient.swift:576-581).
    /// </summary>
    public (MissionRead Read, string? Json) MissionCatalogue()
    {
#if DEBUG
        if (_sample is SampleDaemon sample)
        {
            return MissionSamples.Read(sample.Set);
        }
#endif
        return (MissionRead.NotServed, null);
    }

    /// <summary>
    /// The subscription callback. Runs on a RUST BACKGROUND THREAD, so it does
    /// the minimum possible work and hops to the UI thread for everything
    /// else. Nothing here may touch observable state directly.
    /// </summary>
    private void OnDaemonEvent(string json)
    {
        DaemonEvent? evt = DaemonEvent.Parse(json);
        if (evt is null)
        {
            return;
        }

        // TryEnqueue rather than an assert: during shutdown the dispatcher can
        // already be gone, and an event arriving then is expected -- the ABI
        // explicitly permits a callback after tc_daemon_stop returns.
        // Chat's frames, parsed off the UI thread like the rest; null for
        // every other event. snapshot, lagged and resync_required come back
        // as Resync, as the Mac maps them (DaemonDataClient.swift:609).
        ChatEvent? chat = ChatEvent.Parse(evt);

        _dispatcher.TryEnqueue(() =>
        {
            if (chat is not null)
            {
                ChatEventReceived?.Invoke(chat);
            }

            switch (evt.Event)
            {
                case DaemonProtocol.Events.QueueChanged:
                case DaemonProtocol.Events.Snapshot:
                    QueueChanged?.Invoke();
                    break;

                case DaemonProtocol.Events.StatusChanged:
                    StatusChanged?.Invoke();
                    break;

                case DaemonProtocol.Events.FeatureFlagsChanged:
                    FeatureFlagsChanged?.Invoke();
                    break;

                case "inference_call_added":
                    InferenceCallAdded?.Invoke();
                    break;

                case DaemonProtocol.Events.DigestDue:
                    DigestDue?.Invoke(new DigestFacts(
                        evt.PendingCount,
                        evt.ContributedCount,
                        evt.ContributedProjects,
                        evt.CreditPending,
                        evt.Contribution));
                    break;

                case DaemonProtocol.Events.ReengageDue:
                    if (ReengageNotice.From(evt) is { } notice)
                    {
                        ReengageDue?.Invoke(notice);
                    }

                    break;

                case DaemonProtocol.Events.Lagged:
                    // An unknown number of deltas was missed, so the local
                    // picture is unreliable. Both handlers fire: the correct
                    // response is a full refetch of everything, not a targeted
                    // patch.
                    Lagged?.Invoke(evt.SkippedCount);
                    QueueChanged?.Invoke();
                    StatusChanged?.Invoke();
                    FeatureFlagsChanged?.Invoke();
                    break;

                case DaemonProtocol.Events.ResyncRequired:
                    QueueChanged?.Invoke();
                    StatusChanged?.Invoke();
                    FeatureFlagsChanged?.Invoke();
                    break;

                case DaemonProtocol.Events.PreviewReady:
                    if (evt.PreviewOutcome is { } outcome)
                    {
                        PreviewReady?.Invoke(outcome);
                    }

                    break;
            }
        });
    }

    // The core handover (CoreHandover). UI thread only, except where noted.
    private CoreHandover? _handover;
    private CoreHandoverSignals? _signals;
    private DispatcherQueueTimer? _handoverTimer;
    private readonly Stopwatch _handoverClock = new();
    private readonly Queue<HandoverSignal> _pendingSignals = new();
    private bool _handoverBusy;
    private bool _hostGone;
    private int _goneRun;
    private bool _probing;
    private TimeSpan _nextHostProbe;

    /// <summary>A <c>resync_required</c> frame, fed to <see cref="OnDaemonEvent"/> after the core changes under the screens.</summary>
    private const string ResyncFrame = "{\"event\":\"" + DaemonProtocol.Events.ResyncRequired + "\"}";

    /// <summary>How often the handover steps on a timer. Its timings are coarser (CoreHandover.AskEvery).</summary>
    private static readonly TimeSpan HandoverTick = TimeSpan.FromMilliseconds(500);

    /// <summary>
    /// Follows the other NEAR AI app for the shared core: the Gateway takes it
    /// from Chat, and an app whose host went away starts its own
    /// (<see cref="CoreHandover"/>; <c>NearAISuite.followCoreHost</c> on
    /// macOS). Once, on the UI thread, at launch. Never in a sample launch.
    /// </summary>
    public void FollowCoreHost()
    {
#if DEBUG
        if (_sample is not null)
        {
            return;
        }
#endif
        if (_handover is not null || _disposed)
        {
            return;
        }

        CoreHandoverSignals signals;
        try
        {
            signals = new CoreHandoverSignals(_role, _configDir);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or WaitHandleCannotBeOpenedException)
        {
            // No handover: each app keeps the start-then-attach it has.
            CrashGuard.Log.Record("core-handover", exception);
            return;
        }

        _signals = signals;
        _handover = new CoreHandover(_role);
        // Raised on the signals' waiting thread: hop, then step.
        signals.Received += signal => _dispatcher.TryEnqueue(() =>
        {
            _pendingSignals.Enqueue(signal);
            _ = Observed.Run(HandoverTickAsync(), "core-handover");
        });
        _handoverClock.Start();
        _handoverTimer = _dispatcher.CreateTimer();
        _handoverTimer.Interval = HandoverTick;
        _handoverTimer.Tick += (_, _) => _ = Observed.Run(HandoverTickAsync(), "core-handover");
        _handoverTimer.Start();
    }

    private CoreLink Link => _daemon switch
    {
        null => CoreLink.None,
        { IsAttached: true } => CoreLink.Attached,
        _ => CoreLink.Hosting,
    };

    /// <summary>
    /// One pass: a step per signal that arrived, then a timer step. One pass
    /// at a time, each action finished before the next step, so the state
    /// machine never sees a core change half-way.
    /// </summary>
    private async Task HandoverTickAsync()
    {
        if (_handoverBusy || _disposed || _handover is not CoreHandover handover || _signals is not CoreHandoverSignals signals)
        {
            return;
        }

        _handoverBusy = true;
        try
        {
            while (_pendingSignals.Count > 0 && !_disposed)
            {
                await StepHandoverAsync(handover, signals, _pendingSignals.Dequeue()).ConfigureAwait(true);
            }

            if (!_disposed)
            {
                await StepHandoverAsync(handover, signals, null).ConfigureAwait(true);
            }
        }
        finally
        {
            _handoverBusy = false;
        }
    }

    private async Task StepHandoverAsync(CoreHandover handover, CoreHandoverSignals signals, HandoverSignal? signal)
    {
        // An attached app reads the core's settings every CheckEvery: a closed
        // pipe is the host gone (Windows has no sibling-quit notification, and
        // the attached subscription sends nothing when the pipe closes), and
        // the Gateway learns whether the core has both declarations. Off this
        // pass: an attached call can wait up to 60 s on a busy core.
        if (signal is null && Link == CoreLink.Attached && !_hostGone && !_probing
            && _handoverClock.Elapsed >= _nextHostProbe)
        {
            _nextHostProbe = _handoverClock.Elapsed + CoreHandover.CheckEvery;
            _ = Observed.Run(ProbeHostAsync(), "core-handover-probe");
        }

        bool? ready = null;
        if (Link == CoreLink.Hosting && handover.ShouldAskReady(_handoverClock.Elapsed))
        {
            ready = CoreHandover.ReadyFrom(await CallAsync(CoreHandover.ReadyMethod).ConfigureAwait(true));
        }

        CoreLink link = Link;
        HandoverAction action = handover.Step(new HandoverInput(
            link,
            RootsDeclared,
            signals.GatewayRunning,
            ready,
            signal,
            _hostGone && link == CoreLink.Attached,
            _handoverClock.Elapsed));

        switch (action)
        {
            case HandoverAction.PostWanted:
                signals.Post(HandoverSignal.CoreWanted);
                break;

            case HandoverAction.StopCoreAndPostReleased:
                // A Hosted left from before says nothing about this release.
                signals.Reset(HandoverSignal.CoreHosted);
                if (await TearDownAsync().ConfigureAwait(true) == TcDaemon.ShutdownOutcome.Freed)
                {
                    // The 20 s wait for Hosted starts here, after the stop and
                    // before the post, so the Gateway's answer cannot come
                    // first (CoreHandover.swift:143-148).
                    handover.ReleasePosted(_handoverClock.Elapsed);
                    signals.Post(HandoverSignal.CoreReleased);
                }
                else
                {
                    // Teardown left the core running: nothing to hand over.
                    // The start below may attach to that leaked core, still in
                    // this process; the Mac's restartCore(.either) after a
                    // stop that was not .freed has the same shape.
                    await RestartSharedAsync(null).ConfigureAwait(true);
                }

                break;

            case HandoverAction.StartCoreAndPostHosted:
                await TearDownAsync().ConfigureAwait(true);
                await RestartSharedAsync(CoreHandover.WaitForRelease).ConfigureAwait(true);
                if (HostsCore)
                {
                    signals.Post(HandoverSignal.CoreHosted);
                }

                break;

            case HandoverAction.Reattach:
                await RestartSharedAsync(null).ConfigureAwait(true);
                break;

            case HandoverAction.StartOwnCore:
                TimeSpan? attachFirst = CoreHandover.AttachFirstWait(_role, signals.GatewayRunning);
                await TearDownAsync().ConfigureAwait(true);
                await RestartSharedAsync(null, attachFirst).ConfigureAwait(true);
                break;
        }
    }

    /// <summary>
    /// One probe of the attached core, on the UI thread around an off-thread
    /// call. An answer for a connection replaced meanwhile is dropped. The
    /// host is gone only after <see cref="CoreHandover.HostGoneConfirmations"/>
    /// gone answers in a row: a timed-out call says the same as a closed pipe.
    /// </summary>
    private async Task ProbeHostAsync()
    {
        long generation = ConnectionGeneration;
        _probing = true;
        try
        {
            DaemonResponse settings = await CallAsync(DaemonProtocol.Methods.GetSettings).ConfigureAwait(true);
            if (generation != ConnectionGeneration || !IsAttached)
            {
                return;
            }

            _goneRun = CoreHandover.NextGoneRun(_goneRun, settings.Error);
            _hostGone = _goneRun >= CoreHandover.HostGoneConfirmations;
            if (!settings.IsError && _role == TraceCommons.Interop.Shell.AppRole.Gateway)
            {
                RootsDeclared = CoreHandover.RootsDeclaredFrom(settings);
            }
        }
        finally
        {
            _probing = false;
        }
    }

    /// <summary>
    /// Lets go of the core: stops it when hosted here, closes the connection
    /// when attached. The screens see no daemon until the next start.
    /// </summary>
    private async Task<TcDaemon.ShutdownOutcome> TearDownAsync()
    {
        TcDaemon? daemon = _daemon;
        TcSubscription? subscription = _subscription;
        _daemon = null;
        _subscription = null;
        _hostGone = false;
        _goneRun = 0;
        ConnectionGeneration++;
        if (daemon is null)
        {
            return TcDaemon.ShutdownOutcome.Freed;
        }

        return await Task.Run(() => daemon.Shutdown(subscription)).ConfigureAwait(true);
    }

    /// <summary>
    /// Starts again on the shared core after a handover step: the usual
    /// start-then-attach, or host-first for the Gateway taking a released
    /// core. A refusal is the start's own (<see cref="Refused"/>); the
    /// screens re-read everything once a core is up.
    /// </summary>
    private async Task RestartSharedAsync(TimeSpan? hostFirst, TimeSpan? attachFirst = null)
    {
        if (_disposed)
        {
            return;
        }

        try
        {
            await _startGate.RunAsync(() => StartDaemonAsync(null, CancellationToken.None, hostFirst, attachFirst), () => _daemon is not null)
                .ConfigureAwait(true);
            await SettleAttachedRootsAsync(null, CancellationToken.None).ConfigureAwait(true);
        }
        catch (TcException)
        {
            // Labelled refusals: Refused was raised, or the Gateway is on a
            // core without declarations and stays attached without asking.
        }

        if (_daemon is not null)
        {
            OnDaemonEvent(ResyncFrame);
        }
    }

    /// <summary>
    /// Ordered teardown, off the UI thread.
    ///
    /// Off-thread for two reasons the ABI states directly: teardown blocks
    /// until in-flight calls drain and until the unsubscribe barrier is
    /// confirmed, and tc_unsubscribe must run on a plain thread. A UI thread
    /// pumping a message loop is a poor place for either.
    /// </summary>
    public async ValueTask DisposeAsync()
    {
        _disposed = true;
        _handoverTimer?.Stop();
        _handoverTimer = null;
        _signals?.Dispose();
        _signals = null;
        TcDaemon? daemon = _daemon;
        TcSubscription? subscription = _subscription;
        _daemon = null;
        ConnectionGeneration++;
        _subscription = null;

        if (daemon is null)
        {
            return;
        }

        await Task.Run(() =>
        {
            // A Leaked outcome is a deliberate, safe result, not a failure to
            // handle: the handle stays alive precisely because something might
            // still touch it. The process is exiting either way.
            daemon.Shutdown(subscription);
        }).ConfigureAwait(false);
    }
}
