using System;
using System.Diagnostics;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Input;
using TraceCommons.App.Chat;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.System;

namespace TraceCommons.App;

/// <summary>
/// Gateway Chat's routing: the Chat window's lifetime, the generic open that
/// goes to Chat (the tray, the tray flyout), Chat's
/// keys, the "Return to Chat" button on the Monitor, split view, the close
/// rules between the two main windows, Chat's events and their declaration,
/// and the edge rail's Chat peek.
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

    /// <summary>The edge rail's Chat list, made with the first rail that asks for it.</summary>
    private EdgeRailChatList RailChatList => _railChatList ??= new EdgeRailChatList((method, json) => _host.CallAsync(method, json), _chatClock);

    /// <summary>Wires Chat to the host; from the constructor, after the shell.</summary>
    private void InitializeChat()
    {
        _host.ChatEventReceived += OnChatEvent;
        _host.StatusChanged += OnChatFactsMayHaveChanged;
        _host.QueueChanged += OnChatFactsMayHaveChanged;
        AutomationProperties.SetName(ReturnToChatButton, ChatCopy.Word("return_to_chat_accessibility"));
        ReturnToChatButton.Content = ChatCopy.Word("return_to_chat");
        ReturnToChatButton.Visibility = Visibility.Visible;
    }

    /// <summary>
    /// The foreground launch (<c>OpenAtLaunchAsync</c>): no window opens until
    /// the core's status has answered, at most <see cref="ChatRouting.CoreAnswerDeadline"/>.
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

        if (Leaving)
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

        if (window == LaunchWindow.Chat && (OpensInChatApp(null) || ShowChat()))
        {
            return;
        }

        // The Monitor; its first activation opens first run when it is wanted (OnFirstActivated).
        BringForward();
    }

    /// <summary>
    /// The Chat app's launch (<c>NearAIChatShell</c>, whose window is up at
    /// launch): Chat at once, no hold, and this window never shown.
    /// </summary>
    internal void OpenChatAppAtLaunch()
    {
        // Never on screen: the Monitor's clocks stay idle, as at a tray start.
        SetHiddenToTray(true);
        OpenApp(null);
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
        return new LaunchFacts(startup, _chatStatusRead, requiresOnboarding);
    }

    /// <summary><c>AppModel.Startup</c> as this window knows it.</summary>
    private ChatStartup ChatStartupNow =>
        _host.IsRunning ? ChatStartup.Running
        : _host.StartRefused ? ChatStartup.Refused
        : ViewModel.NeedsSessionRoots ? ChatStartup.NeedsRoots
        : ChatStartup.Starting;

    /// <summary>
    /// The generic open (<c>OpenMonitor.request</c>, TraceCommonsAppMain.swift):
    /// routes through <see cref="ChatRouting.Opening"/> and records the
    /// destination for the window that shows it.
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

        _chatNavigation.Record(destination);
        // The Chat app opens its one window at once: it shows the core's
        // state itself, and nothing it opens depends on onboarding.
        if (!IsChatApp && ChatRouting.HoldsForCore(destination, OnboardingKnown(ChatStartupNow)))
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
        if (Leaving)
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
                ChatRouting.WindowAfterHold(startup, _chatStatusRead, requiresOnboarding, destination), null)
            : ChatRouting.Opening(destination, startup, requiresOnboarding, onboardingKnown, CurrentAppRole.Value);
        if (opening.Settings is not null)
        {
            ShowSettingsWindow();
            return;
        }

        switch (opening.Window)
        {
            case LaunchWindow.Chat:
                if (OpensInChatApp(destination))
                {
                    break;
                }

                if (!ShowChat())
                {
                    // In the Chat app this quits (BringForward): it has no Monitor to fall back to.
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

    /// <summary>Whether this process is the Chat app (<see cref="CurrentAppRole"/>).</summary>
    private static bool IsChatApp => CurrentAppRole.Value == AppRole.Chat;

    /// <summary>
    /// The Gateway with the Chat app installed (spec section 7; the Mac's
    /// Gateway, which has no Chat window, <c>NearAISuite.gatewayHasChat</c>):
    /// a Chat place opens the Chat app (<c>openInChatApp</c>), and a generic
    /// open opens the Monitor, as the Mac's does once Chat is not primary
    /// (<c>LaunchRouting.chatPrimary</c>). False when this is the Chat app or
    /// Chat is not installed: this window's own Chat opens.
    /// </summary>
    private bool OpensInChatApp(AppDestination? destination)
    {
        // This window's own Chat, already open, stays the one Chat: one core
        // never has two chat windows.
        if (IsChatApp || _chatWindow is { IsOpen: true } || !SiblingApp.IsInstalled(AppRoles.ChatPackageName))
        {
            return false;
        }

        if (destination is AppDestination.Chat)
        {
            _ = Observed.Run(OpenChatAppAsync(destination.ChatThreadId), "open-chat-app");
        }
        else
        {
            BringForward();
        }

        return true;
    }

    private NamedPipeServerStream? _chatOffer;
    private int _chatLaunch;
    private int _chatReceipt;

    /// <summary>Open the sibling, falling back to this window's own Chat on a refused launch.</summary>
    private async Task OpenChatAppAsync(string? threadId)
    {
        int launch = ++_chatLaunch;
        long account = _host.Account.Current;
        var request = ChatHandoff.For(threadId, _newChatSeen != _chatNavigation.NewChatRequests);
        // A later click supersedes an unanswered offer, including one left
        // waiting for an older Chat that does not know about the pipe.
        _chatOffer?.Dispose();
        using var deadline = new CancellationTokenSource(ChatHandoffPipe.Lifetime);
        using var pipe = _chatOffer = request is null || Program.IsSampleLaunch
            ? null
            : ChatHandoffPipe.Offer(_host.ConfigDir);
        bool opened = await SiblingApp.LaunchAsync(AppRoles.ChatPackageName).ConfigureAwait(true);
        if (_closed || launch != _chatLaunch)
        {
            return;
        }

        if (!opened)
        {
            if (!ShowChat())
            {
                BringForward();
            }

            return;
        }

        _chatNavigation.PendingChatThreadId = null;
        _newChatSeen = _chatNavigation.NewChatRequests;
        if (request is not null && pipe is not null && await ChatAccountScopeAsync() is { } scope
            && !deadline.IsCancellationRequested && !_closed && launch == _chatLaunch && _host.Account.IsCurrent(account))
        {
            await ChatHandoffPipe.AnswerAsync(pipe, request, scope, SiblingApp.IsEntry, deadline.Token).ConfigureAwait(true);
        }
    }

    private async Task<string?> ChatAccountScopeAsync()
    {
        DaemonResponse status = await _host.CallAsync(DaemonProtocol.Methods.Status);
        return !status.IsError && status.ResultAs<DaemonStatus>()?.AccountScope is { Length: > 0 } scope ? scope : null;
    }

    /// <summary>
    /// Both cold and redirected launches open Chat normally. Only a pending,
    /// verified Gateway request can then navigate, never activation arguments.
    /// Wait for the cold core to attach and list this account's saved chats.
    /// </summary>
    internal async Task ReceiveChatHandoffAsync()
    {
        if (_closed || !IsChatApp || Program.IsSampleLaunch || !PackageIdentity.IsPackaged()
            || _chatStore is not { } store || _chatWindow is not { } window)
        {
            return;
        }

        Guid composer = store.ComposerId;
        long account = _host.Account.Current;
        Guid challenge = Guid.NewGuid();
        using var deadline = new CancellationTokenSource(ChatHandoffPipe.Lifetime);
        byte[]? answer = await ChatHandoffPipe.ReadAsync(_host.ConfigDir, challenge, SiblingApp.IsEntry, deadline.Token).ConfigureAwait(true);
        if (answer is null)
        {
            return;
        }

        int receipt = ++_chatReceipt;
        while (!deadline.IsCancellationRequested && !_closed && receipt == _chatReceipt && store.ThreadsPhase == ChatPhase.Awaiting)
        {
            await Task.Delay(50).ConfigureAwait(true);
        }

        long connection = _host.ConnectionGeneration;
        bool Current() => !_closed && window.IsOpen && !deadline.IsCancellationRequested && receipt == _chatReceipt
            && _host.ConnectionGeneration == connection && _host.Account.IsCurrent(account)
            && store.ThreadsPhase == ChatPhase.Loaded && ChatHandoff.CanApply(store, composer);

        if (!Current())
        {
            return;
        }

        string? scope = await ChatAccountScopeAsync();
        if (!Current() || ChatHandoff.Resolve(challenge, answer, scope, store.Threads) is not { } route)
        {
            return;
        }

        await (route.ThreadId is string id ? store.OpenSavedThreadAsync(id, Current) : window.StartNewChatAsync()).ConfigureAwait(true);
    }

    /// <summary>
    /// The Chat app's quit: closing its last Chat window, or its Quit
    /// button, closes this hidden window, whose <see cref="OnClosed"/> runs
    /// the orderly shutdown (the handover signals, then the core). Never
    /// the Gateway's confirmation: that dialog sits on the Monitor.
    /// </summary>
    private void QuitChatApp()
    {
        if (_closed)
        {
            return;
        }

        _quitConfirmed = true;
        Close();
    }

    /// <summary>
    /// The Chat app's NEAR AI sign-in: the Private AI tab's own sign-in
    /// (<see cref="SignInFromHomeAsync"/>), begun on its page without showing
    /// the Monitor, then Chat's facts read again.
    /// </summary>
    private async Task SignInFromChatAppAsync()
    {
        // One ceremony at a time: the buttons are disabled while it runs
        // (SigningIn), and a click that still lands is dropped.
        if (_chatSignInRunning)
        {
            return;
        }

        SetChatSignInRunning(true);
        try
        {
            Controls.PrivateInferenceView page = EnsurePrivateInferencePage();
            await page.ViewModel.ContinueCredentialAsync(await page.ViewModel.StartCredentialAsync());
        }
        finally
        {
            SetChatSignInRunning(false);
            // Success or not, Chat reads the account again: its own footer
            // and composer say where the sign-in ended.
            if (!_closed)
            {
                await RefreshChatFactsAsync();
            }
        }
    }

    private bool _chatSignInRunning;
    private bool _chatAddFundsRunning;

    private void SetChatSignInRunning(bool running)
    {
        _chatSignInRunning = running;
        _chatSnapshot = null;
        _chatHost?.Changed();
    }

    /// <summary>
    /// Re-check the organization and connection the notice was drawn for.
    /// A fresh, unbound read here could open a different account.
    /// </summary>
    private async Task AddFundsFromChatAppAsync()
    {
        if (_chatAddFundsRunning || _chatWindow is not { } window)
        {
            return;
        }

        _chatAddFundsRunning = true;
        try
        {
            await window.AddFundsAsync();
        }
        finally
        {
            _chatAddFundsRunning = false;
            // A funding read that found no destination opens nothing: the
            // balance read again is what Chat shows either way.
            if (!_closed)
            {
                await RefreshChatFactsAsync();
            }
        }
    }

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
            var funding = new ChatFunding(new NearAiFunding(
                PrivateInferenceSurface.Copy(),
                parameters => _host.CallAsync(NearAiFunding.Method, parameters),
                () => _host.IsRunning,
                async uri => await Windows.System.Launcher.LaunchUriAsync(uri),
                () => _host.ConnectionGeneration));
            var window = new ChatWindow(_chatStore, _chatWords, _chatHost, funding, SpendOrganizations);
            _host.Account.Changed += funding.Hide;
            window.AppWindow.Closing += OnChatWindowClosing;
            window.Closed += (_, _) =>
            {
                _host.Account.Changed -= funding.Hide;
                if (ReferenceEquals(_chatWindow, window))
                {
                    _chatWindow = null;
                    _chatStore = null;
                    // The Chat app quits with its window (spec section 2),
                    // now: the orderly shutdown in OnClosed ends the process
                    // (the Chat app runs OnExplicitShutdown, App.LaunchChatApp).
                    if (IsChatApp)
                    {
                        QuitChatApp();
                    }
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
    /// Chat's close (<see cref="CloseBehavior"/>): with the Monitor visible or
    /// a tray, only Chat goes and the app stays; with no tray it keeps running
    /// hidden.
    /// </summary>
    private async void OnChatWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        // The Chat app: the window closes, and its Closed quits the app.
        if (IsChatApp)
        {
            return;
        }

        CloseRequestOutcome outcome = CloseBehavior.OnWindowClose(_quitConfirmed, _tray.IsPresent, _quitDialogOpen, MonitorVisible);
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

    /// <summary>The Monitor's "Return to Chat" (MonitorWindowView.swift): opens or focuses Chat.</summary>
    private void OnReturnToChat(object sender, RoutedEventArgs e)
    {
        OpenApp(new AppDestination.Chat(null));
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
        if (IsChatApp)
        {
            // The Chat app's menu keeps New chat alone of these
            // (ChatAppCommands, SuiteApps.swift): the Monitor's tabs,
            // Settings and Private AI are the Gateway's.
            root.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
            return;
        }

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
        return new ChatHostSnapshot(
            CoreAvailable: running,
            StartupRefusedLine: _host.StartRefused ? ViewModel.StatusText : null,
            CoreDownLine: !running ? NonEmpty(HealthCopy.CoreDownTitle()) : null,
            RequiresOnboarding: ViewModel.NeedsSessionRoots || _chatStatus?.SetupComplete == false,
            Paused: _chatStatus?.Paused ?? false,
            DecisionsLoading: running && !_chatStatusRead,
            DecisionsOwed: _chatStatus?.DecisionsOwed,
            BalanceLine: _chatBalance.RemainingNanos is null ? null : NearAiBalanceSurface.Amount(_chatBalance.RemainingNanos, _chatBalance.Scale),
            OffersNearAiSignIn: HomeFacts.BalanceOffersSignIn(_chatBalance.State),
            SigningIn: _chatSignInRunning,
            PrivateAiStatusLine: _tray.PrivateAILine,
            PrivateAiDot: ViewModel.PrivateInferenceDot)
        {
            RequestFailedWord = MonitorShellCopy.Top("request_failed"),
            CoreDownDetail = running ? null : NonEmpty(HealthCopy.CoreDownDetail()),
            UnknownWord = MonitorShellCopy.Top("unknown"),
        };
    }

    private static string? NonEmpty(string text) => text.Length > 0 ? text : null;

    private void CloseChatWindow()
    {
        _chatOffer?.Dispose();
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
            // The Chat app shows nothing of the Gateway (its top bar and
            // sidebar draw no Monitor places).
            if (IsChatApp)
            {
                return;
            }

            _owner.BringForward();
            if (tab is MonitorTab t)
            {
                _owner.OpenTab(t);
            }
        }

        /// <summary>
        /// Settings at Private AI (ChatWindowView.swift:313-316). The Chat
        /// app has no Settings window: the Gateway's is not shown there.
        /// </summary>
        public void OpenSettings()
        {
            if (IsChatApp)
            {
                return;
            }

            _owner.ShowPrivateAISettings();
        }

        /// <summary>
        /// The tray's Quit path (<see cref="OnTrayQuitRequested"/>),
        /// confirmation and all; the Chat app quits at once.
        /// </summary>
        public void Quit()
        {
            if (IsChatApp)
            {
                _owner.QuitChatApp();
                return;
            }

            _owner.OnTrayQuitRequested();
        }

        public void OpenLedger() => OpenMonitor(MonitorTab.Inference);

        /// <summary>
        /// Sign-in lives on the Private AI tab in this shell; Chat opens it
        /// there (Not ported, listed). The Chat app asks for sign-in only
        /// and has no Monitor: it begins the same sign-in in place.
        /// </summary>
        public void StartNearAiSignIn()
        {
            if (IsChatApp)
            {
                _ = Observed.Run(_owner.SignInFromChatAppAsync(), "chat-app-sign-in");
                return;
            }

            OpenMonitor(MonitorTab.Inference);
        }

        /// <summary>
        /// Funding lives on the Private AI tab in this shell; Chat opens it
        /// there (Not ported, listed). The Chat app begins it in place.
        /// </summary>
        public void AddFunds()
        {
            if (IsChatApp)
            {
                _ = Observed.Run(_owner.AddFundsFromChatAppAsync(), "chat-app-add-funds");
                return;
            }

            OpenMonitor(MonitorTab.Inference);
        }
    }
}
