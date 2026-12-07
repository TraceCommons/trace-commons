using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Threading.Tasks;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Input;
using TraceCommons.App.Chat;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.Graphics;
using Windows.System;

namespace TraceCommons.App;

/// <summary>
/// Gateway Chat's routing, behind <c>chat_main_experience</c> (owner,
/// 2026-12-06): the Chat window's lifetime, the generic open that goes to
/// Chat while the flag is on (the tray, the tray flyout, the edge rail's app
/// tile), Chat's keys, the "Return to Chat" button on the Monitor, split
/// view, the close rules between the two main windows, Chat's events and
/// their declaration, and the edge rail's Chat peek list. Mac truth:
/// TraceCommonsAppMain.swift (OpenMonitor handler, commands),
/// MonitorNavigation.swift (<c>LaunchRouting</c>), MonitorWindowView.swift
/// (return button, close focus), ChatWindowView.swift (split view) at
/// d7b011e83. With the flag off the routing is the routing from before
/// Chat, with two exceptions that apply whatever the flag (owner,
/// 2026-12-06): a foreground launch holds up to
/// <see cref="ChatRouting.CoreAnswerDeadline"/> for the core before any
/// window opens (<see cref="OpenAtLaunchAsync"/>). Closing is the
/// pre-Chat rule with the flag off; with it on, closing the last window
/// never quits and Chat's sidebar and the rail's peek header carry Quit
/// (owner, 2026-12-07, <see cref="CloseBehavior"/>).
/// </summary>
public sealed partial class MainWindow
{
    private readonly ChatNavigation _chatNavigation = new();
    private ChatWindow? _chatWindow;
    private ChatStore? _chatStore;
    private ChatWords? _chatWords;
    private ChatHostBridge? _chatHost;
    private EdgeRailChatList? _railChatList;
    private readonly IChatClock _chatClock = new SystemChatClock();
    private int _newChatSeen;
    private bool _chatFlagApplied;

    // The foreground launch's hold (OpenAtLaunchAsync), and a request made during it.
    private bool _launchHolding;
    private AppDestination? _launchRequest;

    // The status facts the Chat sidebar draws, read only while Chat is open.
    private DaemonStatus? _chatStatus;
    private bool _chatStatusRead;
    private NearAiBalance _chatBalance = NearAiBalance.Unreported;
    private bool _chatFactsReading;
    private ChatHostSnapshot? _chatSnapshot;
    private bool _openHeld;
    private AppDestination? _heldDestination;

    /// <summary>Whether Gateway Chat is the main window: the flag, failing closed until a snapshot of this build says so.</summary>
    private bool ChatOn => _flags.IsChatMainExperienceEnabled;

    /// <summary>The edge rail's Chat list, made with the first rail that asks for it.</summary>
    private EdgeRailChatList RailChatList => _railChatList ??= new EdgeRailChatList((method, json) => _host.CallAsync(method, json), _chatClock);

    /// <summary>Wires Chat to the host and the flags; from the constructor, after the shell.</summary>
    private void InitializeChat()
    {
        _host.ChatEventReceived += OnChatEvent;
        _host.StatusChanged += OnChatFactsMayHaveChanged;
        _host.QueueChanged += OnChatFactsMayHaveChanged;
        _host.Started += ApplyChatFlag;
        _flags.Changed += ApplyChatFlag;
        AutomationProperties.SetName(ReturnToChatButton, ChatCopy.Word("return_to_chat_accessibility"));
        ReturnToChatButton.Content = ChatCopy.Word("return_to_chat");
        ApplyChatFlag();
    }

    /// <summary>
    /// The flag's consequences, again on every change (plan 4.3, "flag turns
    /// off mid-session", AppModel+FeatureFlags.swift:17-24): the opt-in
    /// events are declared or withdrawn, the return button and the rail's
    /// peek follow, and an open Chat window stays open.
    /// </summary>
    private void ApplyChatFlag()
    {
        if (_closed)
        {
            return;
        }

        bool on = ChatOn;
        _chatSnapshot = null;
        _host.SetChatEventsAccepted(on);
        ReturnToChatButton.Visibility = on ? Visibility.Visible : Visibility.Collapsed;
        if (_chatFlagApplied != on)
        {
            _chatFlagApplied = on;
            _rail?.ChatFlagChanged();
        }
    }

    /// <summary>
    /// The foreground launch (owner, 2026-12-06: hold like the Mac,
    /// <c>openAtLaunch</c> and <c>holdForCore</c>, TraceCommonsAppMain.swift:732-817).
    /// No window opens until the core's status and the feature flags have
    /// said, at most <see cref="ChatRouting.CoreAnswerDeadline"/>; then
    /// <see cref="ChatRouting.HoldLaunchAsync"/> chooses: Chat with the flag
    /// on, the Monitor with it off, for a refused core or at the deadline,
    /// and first run (over the Monitor, as Windows' first run always is) when
    /// onboarding is required. The Monitor never shows only to give way to
    /// Chat. A request made during the hold (the tray, a second launch)
    /// opens its own destination instead, as the Mac's held request does.
    /// </summary>
    internal async Task OpenAtLaunchAsync()
    {
        _launchHolding = true;
        // Not on screen yet: the Monitor's clocks stay idle, as at a tray start.
        SetHiddenToTray(true);
        var sinceLaunch = Stopwatch.StartNew();
        LaunchWindow window;
        try
        {
            window = await ChatRouting.HoldLaunchAsync(LaunchFactsNow, () => sinceLaunch.Elapsed, LaunchTickAsync).ConfigureAwait(true);
        }
        finally
        {
            _launchHolding = false;
        }

        if (_closed)
        {
            return;
        }

        if (_launchRequest is { } request)
        {
            _launchRequest = null;
            OpenApp(request);
            return;
        }

        // A window something else opened during the hold (an invite's
        // Connect, the rail's tab tile) stands, as the Mac's openAtLaunch
        // opens nothing over a titled window already up.
        if (MonitorVisible || ChatVisible)
        {
            return;
        }

        if (window == LaunchWindow.Chat && ShowChat())
        {
            return;
        }

        // The Monitor; its first activation opens first run when it is wanted (OnFirstActivated).
        BringForward();
    }

    /// <summary>One wait of the launch's hold: the status, alone, is asked for once the daemon runs.</summary>
    private async Task LaunchTickAsync()
    {
        if (_host.IsRunning && !_chatStatusRead && !_chatFactsReading && !_launchStatusReading)
        {
            _ = ReadLaunchStatusAsync();
        }

        await Task.Delay(50).ConfigureAwait(true);
    }

    private bool _launchStatusReading;

    /// <summary>The status the hold waits for; Chat's own facts (the balance too) are read when Chat opens.</summary>
    private async Task ReadLaunchStatusAsync()
    {
        _launchStatusReading = true;
        try
        {
            DaemonResponse status = await _host.CallAsync(DaemonProtocol.Methods.Status);
            _chatStatus = status.IsError ? null : status.ResultAs<DaemonStatus>();
            _chatStatusRead = true;
        }
        finally
        {
            _launchStatusReading = false;
        }
    }

    /// <summary>
    /// The launch's facts now. Onboarding is required when the core says the
    /// setup is not complete (<c>requiresOnboarding</c>), the session folders
    /// are missing, first run is already open, or this device has never
    /// finished it (Windows' own first-launch rule, <c>FirstRunOnLaunch</c>).
    /// </summary>
    private LaunchFacts LaunchFactsNow()
    {
        ChatStartup startup = ChatStartupNow;
        bool requiresOnboarding = startup == ChatStartup.NeedsRoots
            || _onboarding is not null
            || _chatStatus?.SetupComplete == false
            || global::TraceCommons.Interop.FirstRun.FirstRunOnLaunch.Wanted(OnboardingState.Default().AnyComplete());
        return new LaunchFacts(startup, _chatStatusRead, requiresOnboarding, ChatRouting.LaunchChatPrimary(startup, _flags.Settled, ChatOn));
    }

    /// <summary><c>AppModel.Startup</c> as this window knows it.</summary>
    private ChatStartup ChatStartupNow =>
        _host.IsRunning ? ChatStartup.Running
        : _host.StartRefused ? ChatStartup.Refused
        : ViewModel.NeedsSessionRoots ? ChatStartup.NeedsRoots
        : ChatStartup.Starting;

    /// <summary>
    /// The generic open (<c>OpenMonitor.request</c>, TraceCommonsAppMain.swift:839-864):
    /// with the flag off, the Monitor as before; with it on, the window
    /// <see cref="ChatRouting.Opening"/> chooses, the destination recorded
    /// for the window that shows it.
    /// </summary>
    internal void OpenApp(AppDestination? destination)
    {
        if (_closed)
        {
            return;
        }

        if (_launchHolding)
        {
            // The launch's hold answers it: a destination opens when the hold
            // ends; a plain open is the launch's own window.
            if (destination is not null)
            {
                _launchRequest = destination;
            }

            return;
        }

        if (!ChatOn)
        {
            BringForward();
            if (destination is AppDestination.Monitor monitor)
            {
                OpenTab(TabFor(monitor.Destination));
            }
            else if (destination is AppDestination.Settings)
            {
                ShowSettingsWindow();
            }

            return;
        }

        _chatNavigation.Record(destination);
        if (ChatRouting.HoldsForCore(destination, OnboardingKnown(ChatStartupNow)))
        {
            // A request made before the core has said waits for it
            // (TraceCommonsAppMain.swift:840-848, holdForCore), so a person
            // who still needs first run never sees Chat open and give way.
            _heldDestination = destination;
            if (!_openHeld)
            {
                _openHeld = true;
                _ = HoldForCoreAsync();
            }

            return;
        }

        OpenAppNow(destination, held: false);
    }

    private bool OnboardingKnown(ChatStartup startup) =>
        startup != ChatStartup.Starting && (startup != ChatStartup.Running || _chatStatusRead);

    /// <summary>
    /// Waits for the core to say, at most <see cref="ChatRouting.CoreAnswerDeadline"/>
    /// (<c>holdForCore</c>), then opens the window <see cref="ChatRouting.WindowAfterHold"/>
    /// chooses. A later request replaces the held destination; the wait is one.
    /// </summary>
    private async Task HoldForCoreAsync()
    {
        DateTime until = DateTime.UtcNow + ChatRouting.CoreAnswerDeadline;
        while (!_closed && !OnboardingKnown(ChatStartupNow) && DateTime.UtcNow < until)
        {
            if (_host.IsRunning && !_chatStatusRead && !_chatFactsReading)
            {
                _ = RefreshChatFactsAsync();
            }

            await Task.Delay(50).ConfigureAwait(true);
        }

        AppDestination? destination = _heldDestination;
        _heldDestination = null;
        _openHeld = false;
        if (_closed)
        {
            return;
        }

        OpenAppNow(destination, held: true);
    }

    private void OpenAppNow(AppDestination? destination, bool held)
    {
        ChatStartup startup = ChatStartupNow;
        bool onboardingKnown = OnboardingKnown(startup);
        bool requiresOnboarding = startup == ChatStartup.NeedsRoots || _onboarding is not null || _chatStatus?.SetupComplete == false;
        // A held request opens the window the core's answer chooses
        // (windowAfterHold); a Settings request is never held.
        ChatOpening opening = held
            ? new ChatOpening(
                ChatRouting.WindowAfterHold(startup, _chatStatusRead, requiresOnboarding, destination, chatPrimary: true), null)
            : ChatRouting.Opening(destination, startup, requiresOnboarding, onboardingKnown, chatPrimary: true);
        if (opening.Settings is not null)
        {
            ShowSettingsWindow();
            return;
        }

        switch (opening.Window)
        {
            case LaunchWindow.Chat:
                if (!ShowChat())
                {
                    BringForward();
                }

                break;
            case LaunchWindow.FirstRun:
                // Windows' first run sits over the Monitor, as it always has.
                BringForward();
                _onboarding?.Activate();
                break;
            default:
                BringForward();
                if (_chatNavigation.TakePending() is AppDestination.Monitor pending
                    && ChatRouting.MonitorConsumes(pending, requiresOnboarding, onboardingKnown))
                {
                    OpenTab(TabFor(pending.Destination));
                }

                break;
        }
    }

    private static MonitorTab TabFor(MonitorDestination destination) => destination switch
    {
        MonitorDestination.Inference => MonitorTab.Inference,
        MonitorDestination.Traces or MonitorDestination.History => MonitorTab.Traces,
        MonitorDestination.Insights => MonitorTab.Insights,
        _ => MonitorTab.Home,
    };

    /// <summary>
    /// Opens or focuses Chat, then hands it what was asked for: a thread
    /// (<c>consumePendingChatThread</c>, ChatWindowView.swift:320-324) or a
    /// new chat (<c>newChatRequests</c>, :179). False when the core's chat
    /// words did not decode: nothing is drawn with empty words.
    /// </summary>
    private bool ShowChat()
    {
        if (_chatWindow is null)
        {
            _chatWords ??= ChatWords.Load();
            if (_chatWords is null)
            {
                return false;
            }

            _chatHost ??= new ChatHostBridge(this);
            _chatStore = new ChatStore(
                (method, json) => _host.CallAsync(method, json), _prefs, _chatClock, ChatAttachmentReader.Read);
            var window = new ChatWindow(_chatStore, _chatWords, _chatHost);
            window.AppWindow.Closing += OnChatWindowClosing;
            window.Closed += (_, _) =>
            {
                if (ReferenceEquals(_chatWindow, window))
                {
                    _chatWindow = null;
                    _chatStore = null;
                }
            };
            RegisterChatAccelerators(window.Root);
            _chatWindow = window;
            window.ShowNear(AppWindow.IsVisible ? AppWindow : null);
            _ = RefreshChatFactsAsync();
        }
        else
        {
            _chatWindow.AppWindow.Show();
            if (_chatWindow.AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
            {
                presenter.Restore();
            }

            _chatWindow.Activate();
        }

        if (_chatNavigation.NewChatRequests != _newChatSeen)
        {
            _newChatSeen = _chatNavigation.NewChatRequests;
            _ = _chatWindow.StartNewChatAsync();
        }
        else if (_chatNavigation.PendingChatThreadId is { Length: > 0 } threadId)
        {
            _chatNavigation.PendingChatThreadId = null;
            _ = _chatWindow.OpenThreadAsync(threadId);
        }

        return true;
    }

    /// <summary>Whether Chat is on screen (open and not hidden).</summary>
    private bool ChatVisible => _chatWindow is { IsOpen: true } chat && chat.AppWindow.IsVisible;

    /// <summary>Whether the Monitor is on screen.</summary>
    private bool MonitorVisible => !_closed && !_hiddenToTray && AppWindow.IsVisible;

    /// <summary>
    /// Chat's close (<see cref="CloseBehavior"/>, owner 2026-12-06/07): with
    /// the Monitor visible, a tray, or the flag on, only Chat goes and the
    /// app, its tray and the daemon stay (with the flag on and no tray it
    /// keeps running hidden). A Chat left open after the flag turned off is,
    /// as the last window with no tray, the Monitor's close: the quit
    /// confirmation.
    /// </summary>
    private async void OnChatWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        CloseRequestOutcome outcome = CloseBehavior.OnWindowClose(_quitConfirmed, _tray.IsPresent, _quitDialogOpen, MonitorVisible, ChatOn);
        switch (outcome)
        {
            case CloseRequestOutcome.KeepConfirmationVisible:
                args.Cancel = true;
                return;
            case CloseRequestOutcome.AskToQuit:
                args.Cancel = true;
                await ConfirmQuitAsync();
                return;
            default:
                return;
        }
    }

    /// <summary>
    /// The Monitor closed while Chat is visible: Chat takes the keyboard on
    /// the next turn (<c>MonitorCloseFocusProbe</c>,
    /// MonitorWindowView.swift:1306-1358). Never reopens a closed Chat.
    /// </summary>
    private void ReturnFocusToChat()
    {
        DispatcherQueue.TryEnqueue(() =>
        {
            if (_closed || !ChatVisible || _chatWindow is not { } chat)
            {
                return;
            }

            // The Mac's probe acts only while the app is active, and only
            // when Chat is the frontmost visible window left (:1305-1358): a
            // minimised Chat is not restored, and a Settings, first-run or
            // tool window in front keeps the keyboard.
            if (chat.AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized })
            {
                return;
            }

            IntPtr chatHandle = Microsoft.UI.Win32Interop.GetWindowFromWindowId(chat.AppWindow.Id);
            if (!AppIsForeground() || ForegroundIsAnotherAppWindow(chatHandle))
            {
                return;
            }

            chat.Activate();
        });
    }

    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);

    /// <summary>Whether the foreground window belongs to this process (the app is active).</summary>
    private static bool AppIsForeground()
    {
        IntPtr foreground = GetForegroundWindow();
        return foreground != IntPtr.Zero
            && GetWindowThreadProcessId(foreground, out uint pid) != 0
            && pid == (uint)Environment.ProcessId;
    }

    /// <summary>Whether this app's foreground window is some window other than Chat: it keeps the focus.</summary>
    private static bool ForegroundIsAnotherAppWindow(IntPtr chatHandle)
    {
        IntPtr foreground = GetForegroundWindow();
        return foreground != IntPtr.Zero && foreground != chatHandle && IsInThisProcessAndVisible(foreground);
    }

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hwnd);

    private static bool IsInThisProcessAndVisible(IntPtr hwnd) =>
        IsWindowVisible(hwnd)
        && GetWindowThreadProcessId(hwnd, out uint pid) != 0
        && pid == (uint)Environment.ProcessId;

    /// <summary>The Monitor's "Return to Chat" (MonitorWindowView.swift:322-324): opens or focuses Chat.</summary>
    private void OnReturnToChat(object sender, RoutedEventArgs e)
    {
        if (ChatOn)
        {
            OpenApp(new AppDestination.Chat(null));
        }
    }

    /// <summary>Ctrl+N: a new chat, then Chat (TraceCommonsAppMain.swift:398-404).</summary>
    private void RequestNewChat()
    {
        _chatNavigation.RequestNewChat();
        OpenApp(new AppDestination.Chat(null));
    }

    /// <summary>
    /// Chat's keys, the Mac's menu commands (TraceCommonsAppMain.swift:358-410):
    /// Ctrl+N new chat, Ctrl+0 Chat, Ctrl+1..4 the Monitor's tabs in the
    /// person's order, Ctrl+comma Settings, Ctrl+Shift+M Private AI. Escape
    /// is the window's own (the receipt drawer).
    /// </summary>
    private void RegisterChatAccelerators(UIElement root)
    {
        void Add(VirtualKey key, VirtualKeyModifiers modifiers, Action action)
        {
            var accelerator = new KeyboardAccelerator { Key = key, Modifiers = modifiers };
            accelerator.Invoked += (_, args) =>
            {
                args.Handled = true;
                action();
            };
            root.KeyboardAccelerators.Add(accelerator);
        }

        Add(VirtualKey.N, VirtualKeyModifiers.Control, RequestNewChat);
        Add(VirtualKey.Number0, VirtualKeyModifiers.Control, () => OpenApp(new AppDestination.Chat(null)));
        VirtualKey[] digits = { VirtualKey.Number1, VirtualKey.Number2, VirtualKey.Number3, VirtualKey.Number4 };
        for (int i = 0; i < digits.Length; i++)
        {
            int digit = i + 1;
            Add(digits[i], VirtualKeyModifiers.Control, () =>
            {
                if (MonitorNavigation.TabForDigit(digit, _tabOrder) is MonitorTab tab)
                {
                    BringForward();
                    OpenTab(tab);
                }
            });
        }

        Add((VirtualKey)0xBC, VirtualKeyModifiers.Control, ShowSettingsWindow);
        var privateAI = new KeyboardAccelerator { Key = VirtualKey.M, Modifiers = VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift };
        privateAI.Invoked += OnTogglePrivateInferenceAccelerator;
        root.KeyboardAccelerators.Add(privateAI);
        root.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
    }

    /// <summary>Chat's events go to the open window's store, and to the rail's list only while its Chat peek is open (checklist P1).</summary>
    private void OnChatEvent(ChatEvent chatEvent)
    {
        _chatStore?.HandleEvent(chatEvent);
        if (_rail?.ChatPeekLive == true)
        {
            _railChatList?.HandleEvent(chatEvent);
        }
    }

    // ---- The host facts --------------------------------------------------------

    private void OnChatFactsMayHaveChanged()
    {
        _chatSnapshot = null;
        if (ChatVisible)
        {
            _ = RefreshChatFactsAsync();
        }
    }

    /// <summary>
    /// Reads <c>status</c> and <c>near_ai_balance</c> (both read elsewhere in
    /// this app already) for the Chat sidebar's launcher and footer, one read
    /// at a time, and only while Chat is open.
    /// </summary>
    private async Task RefreshChatFactsAsync()
    {
        if (_chatFactsReading)
        {
            return;
        }

        _chatFactsReading = true;
        try
        {
            DaemonResponse status = await _host.CallAsync(DaemonProtocol.Methods.Status);
            _chatStatus = status.IsError ? null : status.ResultAs<DaemonStatus>();
            _chatStatusRead = true;
            DaemonResponse balance = await _host.CallAsync(DaemonProtocol.Methods.NearAiBalance, NearAiBalanceSurface.ReadParams(false));
            _chatBalance = balance.IsError || balance.Result is not JsonElement result
                ? NearAiBalance.Unreported
                : NearAiBalanceSurface.Parse(result.GetRawText());
        }
        finally
        {
            _chatFactsReading = false;
        }

        _chatSnapshot = null;
        _chatHost?.Changed();
    }

    /// <summary>
    /// What the Chat window reads from the app (<see cref="IChatHost"/>),
    /// each fact from the read this app already makes for it. Built once and
    /// kept (<c>_chatSnapshot</c>) until a fact changes: the window reads it
    /// on every keystroke and streamed delta, and building it calls the core
    /// for its copy tables.
    /// </summary>
    private ChatHostSnapshot ChatSnapshot()
    {
        bool running = _host.IsRunning;
        string? login = _chatStatus?.AccountLogin;
        string? destination = PrivateInferenceSurface.Copy()?.Destination;
        return new ChatHostSnapshot(
            CoreAvailable: running,
            StartupRefusedLine: _host.StartRefused ? ViewModel.StatusText : null,
            CoreDownLine: !running ? NonEmpty(HealthCopy.CoreDownTitle()) : null,
            RequiresOnboarding: ViewModel.NeedsSessionRoots || _chatStatus?.SetupComplete == false,
            Paused: _chatStatus?.Paused ?? false,
            DecisionsLoading: running && !_chatStatusRead,
            DecisionsOwed: _chatStatus?.DecisionsOwed,
            AccountLine: !string.IsNullOrEmpty(login) ? login : !string.IsNullOrEmpty(destination) ? destination : null,
            BalanceLine: _chatBalance.RemainingNanos is null ? null : NearAiBalanceSurface.Amount(_chatBalance.RemainingNanos, _chatBalance.Scale),
            OffersNearAiSignIn: HomeFacts.BalanceOffersSignIn(_chatBalance.State),
            SigningIn: false,
            PrivateAiStatusLine: _tray.PrivateAILine,
            PrivateAiDot: ViewModel.PrivateInferenceDot)
        {
            RequestFailedWord = MonitorShellCopy.Top("request_failed"),
            CoreDownDetail = running ? null : NonEmpty(HealthCopy.CoreDownDetail()),
            UnknownWord = MonitorShellCopy.Top("unknown"),
        };
    }

    private static string? NonEmpty(string text) => text.Length > 0 ? text : null;

    // ---- Split view --------------------------------------------------------------

    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hwnd, out NativeRect rect);

    [DllImport("dwmapi.dll")]
    private static extern int DwmGetWindowAttribute(IntPtr hwnd, int attribute, out NativeRect value, int size);

    private const int DwmwaExtendedFrameBounds = 9;

    [StructLayout(LayoutKind.Sequential)]
    private struct NativeRect
    {
        public int Left, Top, Right, Bottom;
    }

    /// <summary>The frame DWM draws for a window (<c>DWMWA_EXTENDED_FRAME_BOUNDS</c>), in screen pixels.</summary>
    private static PixelRect? DrawnOf(AppWindow window)
    {
        IntPtr hwnd = Microsoft.UI.Win32Interop.GetWindowFromWindowId(window.Id);
        return DwmGetWindowAttribute(hwnd, DwmwaExtendedFrameBounds, out NativeRect drawn, Marshal.SizeOf<NativeRect>()) == 0
            ? new PixelRect(drawn.Left, drawn.Top, drawn.Right - drawn.Left, drawn.Bottom - drawn.Top)
            : null;
    }

    /// <summary>The invisible resize borders around a window, from its outer and DWM-drawn rectangles.</summary>
    private static FrameInsets InsetsOf(AppWindow window)
    {
        IntPtr hwnd = Microsoft.UI.Win32Interop.GetWindowFromWindowId(window.Id);
        if (!GetWindowRect(hwnd, out NativeRect outer)
            || DwmGetWindowAttribute(hwnd, DwmwaExtendedFrameBounds, out NativeRect drawn, Marshal.SizeOf<NativeRect>()) != 0)
        {
            return FrameInsets.None;
        }

        return FrameInsets.Between(
            new PixelRect(outer.Left, outer.Top, outer.Right - outer.Left, outer.Bottom - outer.Top),
            new PixelRect(drawn.Left, drawn.Top, drawn.Right - drawn.Left, drawn.Bottom - drawn.Top));
    }

    /// <summary>
    /// Split view (<c>tileWithMonitor</c>, ChatWindowView.swift:327-344): the
    /// Monitor opens on Home, then, on the next turn, Chat takes the left
    /// half of its own screen's work area and the Monitor the right, a pane
    /// gap apart, at once. Each window is restored first, padded by its
    /// invisible borders, and placed again after a turn in case moving it to
    /// a screen of another DPI resized it.
    /// </summary>
    /// <remarks>
    /// Both windows take exact halves even below their minimums, as the Mac's
    /// setFrame does (owner, 2026-12-07): each window's minimum is relaxed to
    /// its tiled width while the tile holds, and restored once it ends
    /// (<see cref="EndSplitView"/>). The Monitor reads the daemon only once
    /// shown, so a demand that opens the inspector lands after the tile; while
    /// the tile holds, that pane move stays within the Monitor's half instead
    /// of growing the window over Chat (box, 2026-12-07: tiled at 955 px, then
    /// 1258 px against the right edge).
    /// </remarks>
    private void TileWithMonitor()
    {
        if (_chatWindow is not { } chat)
        {
            return;
        }

        OpenTab(MonitorTab.Home);
        BringForward();
        DispatcherQueue.TryEnqueue(() => TileWindows(chat, again: true));
    }

    /// <summary>Where the last tile left Chat and the Monitor, as drawn; null once split view is left.</summary>
    private (ChatWindow Chat, IntPtr ChatHandle, PixelRect? ChatFrame, PixelRect? MonitorFrame)? _tile;

    /// <summary>True while the tile itself moves the windows, so their changes do not end it.</summary>
    private bool _tiling;

    /// <summary>The windows whose changes are watched for the end of split view.</summary>
    private ChatWindow? _tileWatchedChat;
    private bool _tileWatchedMonitor;

    /// <summary>
    /// Whether split view still holds (<see cref="SplitViewGeometry.Holds"/>):
    /// Chat is the tiled window, both are shown, and both are drawn exactly
    /// where the tile left them. Otherwise it ends here.
    /// </summary>
    private bool SplitViewHolds()
    {
        if (_tile is { } tile && ReferenceEquals(tile.Chat, _chatWindow)
            && SplitViewGeometry.Holds(
                ChatVisible, MonitorVisible, tile.ChatFrame, DrawnOf(tile.Chat.AppWindow), tile.MonitorFrame, DrawnOf(AppWindow)))
        {
            return true;
        }

        EndSplitView();
        return false;
    }

    /// <summary>
    /// Split view is over: each window's normal minimum applies again from its
    /// next resize. Neither window is resized now, so nothing jumps.
    /// </summary>
    private void EndSplitView()
    {
        if (_tile is not { } tile)
        {
            return;
        }

        _tile = null;
        WindowMinimumSize.Untile(tile.ChatHandle);
        WindowMinimumSize.Untile(WinRT.Interop.WindowNative.GetWindowHandle(this));
    }

    /// <summary>
    /// A move, resize, presenter or visibility change by anyone but the tile
    /// ends split view (a drag by the person ends it earlier, at
    /// <see cref="WindowMinimumSize.SizeMoveStarted"/>).
    /// </summary>
    private void OnTiledWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (_tiling || _tile is null)
        {
            return;
        }

        if (args.DidPositionChange || args.DidSizeChange || args.DidPresenterChange || args.DidVisibilityChange)
        {
            _ = SplitViewHolds();
        }
    }

    private void WatchTiledWindows(ChatWindow chat)
    {
        if (!ReferenceEquals(_tileWatchedChat, chat))
        {
            _tileWatchedChat = chat;
            chat.AppWindow.Changed += OnTiledWindowChanged;
            chat.Closed += (_, _) =>
            {
                if (_tile is { } tile && ReferenceEquals(tile.Chat, chat))
                {
                    EndSplitView();
                }
            };
        }

        if (!_tileWatchedMonitor)
        {
            _tileWatchedMonitor = true;
            AppWindow.Changed += OnTiledWindowChanged;
            WindowMinimumSize.SizeMoveStarted += hwnd =>
            {
                if (_tile is { } tile
                    && (hwnd == tile.ChatHandle || hwnd == WinRT.Interop.WindowNative.GetWindowHandle(this)))
                {
                    EndSplitView();
                }
            };
        }
    }

    private void TileWindows(ChatWindow chat, bool again)
    {
        if (_closed || !ReferenceEquals(chat, _chatWindow))
        {
            return;
        }

        WatchTiledWindows(chat);
        _tiling = true;
        try
        {
            // A pane move under way ends first: its later frames would undo the tile.
            FinishMove();
            foreach (AppWindow window in new[] { chat.AppWindow, AppWindow })
            {
                if (window.Presenter is OverlappedPresenter { State: not OverlappedPresenterState.Restored } presenter)
                {
                    presenter.Restore();
                }
            }

            DisplayArea area = DisplayArea.GetFromWindowId(chat.AppWindow.Id, DisplayAreaFallback.Nearest);
            RectInt32 work = area.WorkArea;
            double scale = MonitorScale.For(chat.AppWindow);
            (PixelRect left, PixelRect right) = SplitViewGeometry.Halves(new PixelRect(work.X, work.Y, work.Width, work.Height), scale);
            PlaceVisible(chat.AppWindow, left);
            PlaceVisible(AppWindow, right);
            _tile = (chat, Microsoft.UI.Win32Interop.GetWindowFromWindowId(chat.AppWindow.Id), DrawnOf(chat.AppWindow), DrawnOf(AppWindow));
        }
        finally
        {
            _tiling = false;
        }

        if (again)
        {
            DispatcherQueue.TryEnqueue(() => TileWindows(chat, again: false));
        }
    }

    /// <summary>
    /// Places <paramref name="window"/> so it draws <paramref name="visible"/>,
    /// its minimum first relaxed to that width (split view holds).
    /// </summary>
    private static void PlaceVisible(AppWindow window, PixelRect visible)
    {
        PixelRect outer = InsetsOf(window).Outer(visible);
        WindowMinimumSize.Tile(Microsoft.UI.Win32Interop.GetWindowFromWindowId(window.Id), outer.Width);
        window.MoveAndResize(new RectInt32(outer.X, outer.Y, outer.Width, outer.Height));
    }

    private void CloseChatWindow()
    {
        EndSplitView();
        ChatWindow? chat = _chatWindow;
        _chatWindow = null;
        _chatStore = null;
        chat?.Close();
    }

    /// <summary>The host's side of the Chat window, over this window.</summary>
    private sealed class ChatHostBridge : IChatHost
    {
        private readonly MainWindow _owner;
        private readonly System.Collections.Generic.IReadOnlyDictionary<string, string> _insights = LocalInsights.CoreCopy();

        public ChatHostBridge(MainWindow owner) => _owner = owner;

        public ChatHostSnapshot Snapshot => _owner._chatSnapshot ??= _owner.ChatSnapshot();

        public event Action? SnapshotChanged;

        public void Changed() => SnapshotChanged?.Invoke();

        public Func<string, string> ManagedText => ManagedWords.Text;

        public Func<string, string> InsightsWord => key => _insights.TryGetValue(key, out string? word) ? word : string.Empty;

        public Func<string, string> MonitorWord => MonitorShellCopy.Top;

        public void OpenMonitor(MonitorTab? tab)
        {
            _owner.BringForward();
            if (tab is MonitorTab t)
            {
                _owner.OpenTab(t);
            }
        }

        /// <summary>Settings at Private AI (ChatWindowView.swift:313-316).</summary>
        public void OpenSettings() => _owner.ShowPrivateAISettings();

        /// <summary>The tray's Quit path (<see cref="OnTrayQuitRequested"/>), confirmation and all.</summary>
        public void Quit() => _owner.OnTrayQuitRequested();

        public void OpenLedger() => OpenMonitor(MonitorTab.Inference);

        /// <summary>
        /// The Mac sets <c>pendingManagedLaunch</c> and opens Private AI; this
        /// shell's Private AI tab has no launch request to set from outside,
        /// so the tab opens and the tool is started there (Not ported, listed).
        /// </summary>
        public void LaunchTool(string slug) => OpenMonitor(MonitorTab.Inference);

        /// <summary>Sign-in lives on the Private AI tab in this shell; Chat opens it there (Not ported, listed).</summary>
        public void StartNearAiSignIn() => OpenMonitor(MonitorTab.Inference);

        /// <summary>Funding lives on the Private AI tab in this shell; Chat opens it there (Not ported, listed).</summary>
        public void AddFunds() => OpenMonitor(MonitorTab.Inference);

        public void SplitView() => _owner.TileWithMonitor();
    }
}
