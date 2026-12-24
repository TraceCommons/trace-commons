using System;
using System.ComponentModel;
using System.Linq;
using System.Threading.Tasks;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using TraceCommons.App.Look;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.Graphics;

namespace TraceCommons.App.Chat;

/// <summary>
/// The Gateway Chat window (ChatWindowView.swift; scene
/// TraceCommonsAppMain.swift:188-205): a collapsible 256 sidebar, the paneGap,
/// the main Chat pane (top bar, status banner, transcript or empty state,
/// composer) and the trailing 340 attestation receipt drawer. 1160 by 760,
/// at least 760 by 560. Built in code, as the edge rail is.
/// </summary>
/// <remarks>
/// The main window holds it by reference and never finds it by title
/// (checklist M1). The store outlives the window; every subscription the
/// window takes is dropped when it closes, and leaving a temporary chat
/// deletes it, as the Mac's onDisappear does (ChatWindowView.swift:175).
/// </remarks>
public sealed class ChatWindow : Window
{
    private readonly ChatStore _store;
    private readonly ChatWords _words;
    private readonly IChatHost _host;
    private readonly ChatFunding _funding;
    private readonly SpendOrganizationModel _spending;
    private readonly ChatViewContext _context;
    private readonly Grid _root = new();
    private readonly ChatSidebar _sidebar;
    private readonly ChatTopBar _topBar;
    private readonly ChatComposer _composer;
    private readonly ChatReceiptDrawer _drawer;
    private readonly Border _banner = new();
    private readonly Border _body = new();
    private Border _mainPane = new();
    private ChatTranscript? _thread;
    private string? _threadId;
    private bool _sidebarShown;
    private bool _drawerShown;
    private bool _placed;
    private bool _closed;
    private bool _loaded;
    private bool _offeredSignIn;

    /// <summary>Whether this window already weighed the one-time Gateway offer.</summary>
    private bool _offeredGateway;

    private (bool Running, bool Starting) _attachment;

    public ChatWindow(ChatStore store, ChatWords words, IChatHost host, ChatFunding funding, SpendOrganizationModel spending)
    {
        _store = store;
        _words = words;
        _host = host;
        _funding = funding;
        _spending = spending;
        Title = WindowTitles.Chat;
        WindowClocks.Watch(this);
        _context = new ChatViewContext(store, words, host, this);

        _sidebar = new ChatSidebar(_context);
        _topBar = new ChatTopBar(_context);
        _composer = new ChatComposer(_context);
        _drawer = new ChatReceiptDrawer(_context);

        BuildLayout();
        Content = _root;
        WindowAppearance.Follow(this, _root);

        // Escape closes the receipt drawer (AttestationReceiptDrawer.swift:140
        // .onExitCommand); otherwise it passes on.
        var escape = new KeyboardAccelerator { Key = Windows.System.VirtualKey.Escape };
        escape.Invoked += (_, args) =>
        {
            args.Handled = _store.ReceiptMessageId is not null;
            if (args.Handled)
            {
                CloseReceipt();
            }
        };
        _root.KeyboardAccelerators.Add(escape);

        _store.PropertyChanged += OnStoreChanged;
        _host.SnapshotChanged += OnHostChanged;
        _spending.PropertyChanged += OnSpendingChanged;
        _funding.Changed += _composer.Refresh;
        _offeredSignIn = _host.Snapshot.OffersNearAiSignIn;
        ThemeBrushes.RedrawOnChange(_root, RedrawAll);

        Closed += OnClosed;

        // Coming back to Chat, from Settings' chat tools card above all,
        // reads the tool groups again, so a folder or key added there makes
        // its group ready here (the Mac reads them as the menu appears).
        Activated += (_, args) =>
        {
            if (!_closed && args.WindowActivationState != WindowActivationState.Deactivated)
            {
                _ = _store.LoadToolsAsync();
            }
        };
        _root.Loaded += (_, _) =>
        {
            if (_root.XamlRoot is not null)
            {
                _root.XamlRoot.Changed += (_, _) => ApplyMinimumSize();

                // The one-time offer to add the Gateway, on the Chat app's
                // first open on a PC with none (ChatWindowView.swift
                // .onAppear, GatewayOffer.shouldOffer).
                if (!_offeredGateway)
                {
                    _offeredGateway = true;
                    ChatGatewayOffer.OfferOnce(_root.XamlRoot, () => _sidebar.Refresh());
                }
            }
        };

        // The sidebar's place is remembered (@AppStorage("chat.showsSidebar"),
        // ChatWindowView.swift:18) in the shell's preferences.
        _sidebarShown = Preferences.SidebarShown;
        _sidebar.Root.Visibility = ChatLook.Shown(_sidebarShown);
        _drawerShown = _store.ReceiptMessageId is not null;
        _drawer.Root.Visibility = ChatLook.Shown(_drawerShown);
        UpdateFunding();
        RedrawAll();
    }

    /// <summary>The window's root, where the routing lane hangs the window's accelerators.</summary>
    public FrameworkElement Root => _root;

    public string AddFundsLabel => _funding.Label;

    internal Task AddFundsAsync() => _funding.AddFundsAsync();

    private void OnSpendingChanged(object? sender, PropertyChangedEventArgs args) => UpdateFunding();

    private void UpdateFunding()
    {
        if (!_closed)
        {
            _ = Observed.Run(_funding.UpdateAsync(_store.ErrorLabel, _host.Snapshot,
                _spending.Credential.Busy || _spending.Switching), "chat-funding");
        }
    }

    /// <summary>The window has not closed.</summary>
    public bool IsOpen => !_closed;

    /// <summary>
    /// Shows the window; the first time at 1160 by 760 client, held to the
    /// work area of the monitor <paramref name="owner"/> is on (else the
    /// primary), centred, at that monitor's scale, before it is first shown
    /// (checklist M3).
    /// </summary>
    public void ShowNear(AppWindow? owner)
    {
        if (_closed)
        {
            return;
        }

        EnsureAttached();
        if (!_placed)
        {
            _placed = true;
            DisplayArea display = owner is not null
                ? DisplayArea.GetFromWindowId(owner.Id, DisplayAreaFallback.Nearest)
                : DisplayArea.Primary;
            RectInt32 work = display.WorkArea;
            // The owner's scale, as Settings does (SettingsWindow.xaml.cs:63):
            // this window is not on that monitor yet.
            double scale = MonitorScale.For(owner ?? AppWindow);
            int width = Math.Min(work.Width, MonitorPaneLayout.ToPhysical(GlassTokens.Size.ChatWindowWidth, scale));
            int height = Math.Min(work.Height, MonitorPaneLayout.ToPhysical(GlassTokens.Size.ChatWindowHeight, scale));
            AppWindow.ResizeClient(new SizeInt32(width, height));
            SizeInt32 outer = AppWindow.Size;
            int x = work.X + Math.Max(0, (work.Width - outer.Width) / 2);
            int y = work.Y + Math.Max(0, (work.Height - outer.Height) / 2);
            AppWindow.Move(new PointInt32(x, y));
            ApplyMinimumSize();
        }

        AppWindow.Show();
        Activate();

        // Focus the first control, never the bare input site (Settings'
        // W25 rule, SettingsWindow.xaml.cs:79-81).
        ToolWindows.FocusFirst(_root, FocusState.Programmatic, () => !_closed && AppWindow.IsVisible);
    }

    /// <summary>Opens a saved chat (a routed <c>.chat(threadId)</c>, ChatWindowView.swift:321-325).</summary>
    public Task OpenThreadAsync(string threadId)
    {
        if (string.IsNullOrEmpty(threadId) || _closed)
        {
            return Task.CompletedTask;
        }

        EnsureAttached();
        return _store.OpenThreadAsync(threadId);
    }

    /// <summary>Starts a new chat (a routed new-chat request, ChatWindowView.swift:179-181).</summary>
    public Task StartNewChatAsync()
    {
        if (_closed)
        {
            return Task.CompletedTask;
        }

        EnsureAttached();
        return _store.StartNewChatAsync();
    }

    // ---- Layout -------------------------------------------------------------

    private void BuildLayout()
    {
        _root.Background = ThemeBrushes.Get("TcGlassSceneBrush");
        _root.MinWidth = GlassTokens.Size.ChatWindowMinWidth;
        _root.MinHeight = GlassTokens.Size.ChatWindowMinHeight;
        _root.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _root.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        _root.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        // HStack(spacing: paneGap) (ChatWindowView.swift:82): the gap is the
        // side pane's own margin, so a hidden pane leaves none.
        _sidebar.Root.Margin = new Thickness(0, 0, GlassTokens.Space.PaneGap, 0);
        _root.Children.Add(_sidebar.Root);

        var main = new Grid();
        main.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        main.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        main.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        main.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        main.Children.Add(_topBar.Root);
        _banner.Padding = new Thickness(GlassTokens.Space.S8, GlassTokens.Space.S4, GlassTokens.Space.S8, 0);
        Grid.SetRow(_banner, 1);
        main.Children.Add(_banner);
        Grid.SetRow(_body, 2);
        main.Children.Add(_body);
        Grid.SetRow(_composer.Root, 3);
        main.Children.Add(_composer.Root);
        _mainPane = ChatLook.Pane(main, new Thickness(0));
        Grid.SetColumn(_mainPane, 1);
        _root.Children.Add(_mainPane);

        _drawer.Root.Margin = new Thickness(GlassTokens.Space.PaneGap, 0, 0, 0);
        Grid.SetColumn(_drawer.Root, 2);
        _root.Children.Add(_drawer.Root);
    }

    // ---- State --------------------------------------------------------------

    /// <summary>
    /// A store change redraws only the region that shows it (checklist O2):
    /// typing and streaming never rebuild the sidebar, and a sidebar search
    /// never rebuilds the transcript.
    /// </summary>
    private void OnStoreChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (_closed)
        {
            return;
        }

        if (e.PropertyName == nameof(ChatStore.ErrorLabel))
        {
            UpdateFunding();
        }

        switch (e.PropertyName)
        {
            case nameof(ChatStore.Threads):
            case nameof(ChatStore.VisibleSections):
            case nameof(ChatStore.ThreadsPhase):
            case nameof(ChatStore.SearchQuery):
                _sidebar.Refresh();
                break;
            case nameof(ChatStore.ActiveThreadId):
            case nameof(ChatStore.ActiveThread):
                _sidebar.Refresh();
                _topBar.Refresh();
                _composer.Refresh();
                RefreshBody();
                break;
            case nameof(ChatStore.Messages):
            case nameof(ChatStore.Versions):
            case nameof(ChatStore.CanSelectVersion):
            case nameof(ChatStore.WaitingForVersion):
            case nameof(ChatStore.ActiveRunningToolCalls):
            case nameof(ChatStore.ActivePendingApprovals):
            case nameof(ChatStore.ResolvingToolCallIds):
                // Every streamed delta: only the transcript's changed rows,
                // the receipt fallback, and the pill when it changes (O2, O3).
                RefreshBody();
                _drawer.Refresh();
                break;
            case nameof(ChatStore.LatestAssistantMessage):
                _topBar.RefreshPill();
                break;
            case nameof(ChatStore.IsStreaming):
                RefreshBody();
                _topBar.Refresh();
                _composer.Refresh();
                break;
            case nameof(ChatStore.ReceiptMessageId):
                RefreshDrawer();
                _topBar.Refresh();
                RefreshBody();
                break;
            case nameof(ChatStore.Receipt):
            case nameof(ChatStore.EarlierRounds):
            case nameof(ChatStore.ReceiptLoading):
                _drawer.Refresh();
                break;
            case nameof(ChatStore.Catalog):
            case nameof(ChatStore.SelectedModelId):
            case nameof(ChatStore.DefaultModelId):
            case nameof(ChatStore.ModelsPhase):
            case nameof(ChatStore.ActiveModelId):
            case nameof(ChatStore.ActiveModelDisplayName):
            case nameof(ChatStore.ActiveTier):
            case nameof(ChatStore.Temporary):
            case nameof(ChatStore.CanToggleTemporary):
                _topBar.Refresh();
                _composer.Refresh();
                if (_thread is null)
                {
                    RefreshBody();
                }

                break;
            case nameof(ChatStore.Draft):
            case nameof(ChatStore.CanSend):
                _composer.RefreshDraft();
                break;
            case nameof(ChatStore.PendingAttachments):
            case nameof(ChatStore.ComposerId):
            case nameof(ChatStore.CollectTrace):
            case nameof(ChatStore.CanToggleCollectTrace):
            case nameof(ChatStore.IsStopping):
            case nameof(ChatStore.SendPending):
            case nameof(ChatStore.ErrorLabel):
            case nameof(ChatStore.IsSignInRequiredError):
            case nameof(ChatStore.IsBalanceTooLow):
            case nameof(ChatStore.ToolList):
            case nameof(ChatStore.ActiveEnabledTools):
                _composer.Refresh();
                break;
            default:
                // Phase, Awaiting, IsCoreDown: the core's state reaches every part.
                RedrawAll();
                break;
        }
    }

    private void OnHostChanged()
    {
        if (_closed)
        {
            return;
        }

        // A balance that stops offering sign-in clears a sign-in-required
        // error (ChatComposerView.swift:105-109).
        bool offers = _host.Snapshot.OffersNearAiSignIn;
        if (_offeredSignIn && !offers && _store.IsSignInRequiredError)
        {
            _store.ClearSignInRequiredError();
        }

        _offeredSignIn = offers;
        UpdateFunding();
        ChatHostSnapshot snapshot = _host.Snapshot;
        if (_loaded && (snapshot.CoreAvailable, !snapshot.CoreAvailable && snapshot.StartupRefusedLine is null) != _attachment)
        {
            AttachToCore();
        }

        RedrawAll();
    }

    private void RedrawAll()
    {
        if (_closed)
        {
            return;
        }

        _root.Background = ThemeBrushes.Get("TcGlassSceneBrush");
        _mainPane.Background = ThemeBrushes.Get("TcGlassPaneBrush");
        _sidebar.Refresh();
        _topBar.Refresh();
        RefreshBanner();
        RefreshBody();
        _composer.Refresh();
        RefreshDrawer();
    }

    /// <summary>
    /// StartupRefusedBanner, else the core-down banner
    /// (ChatWindowView.swift:263-274), padded s8 across and s4 above, drawn
    /// as GlassNotice(tone: .outside) (Containers.swift:753-812): the
    /// warning triangle at 13 in the outside colour, s4 from the title
    /// (label semibold, primary) over the detail (label, secondary), padded
    /// s5, on the outside colour at 0.14, the quiet card radius.
    /// </summary>
    private void RefreshBanner()
    {
        ChatBanner? banner = ChatPresentation.Banner(_host.Snapshot, _store.IsCoreDown);
        if (banner is null)
        {
            _banner.Child = null;
            _banner.Visibility = Visibility.Collapsed;
            return;
        }

        var words = new StackPanel { Spacing = GlassTokens.Space.S2 };
        if (banner.Title.Length > 0)
        {
            words.Children.Add(ChatLook.Text(banner.Title, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600, wrap: true));
        }

        if (!string.IsNullOrEmpty(banner.Detail))
        {
            words.Children.Add(ChatLook.Text(banner.Detail!, GlassTokens.Type.Label, "TcInkSecondaryBrush", weight: 400, wrap: true));
        }

        var row = new Grid { ColumnSpacing = GlassTokens.Space.S4, Padding = new Thickness(GlassTokens.Space.S5) };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        FontIcon icon = ChatLook.Glyph("exclamationmark.triangle.fill", 13, "TcGlassStatusOutsideBrush");
        icon.VerticalAlignment = VerticalAlignment.Top;
        icon.Margin = new Thickness(0, 1, 0, 0);
        row.Children.Add(icon);
        Grid.SetColumn(words, 1);
        row.Children.Add(words);
        var fill = new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.CardQuiet),
            Background = ThemeBrushes.Get("TcGlassStatusOutsideBrush"),
            Opacity = 0.14,
        };
        _banner.Child = new Grid { Children = { fill, row } };
        _banner.Visibility = Visibility.Visible;
    }

    /// <summary>
    /// The spinner while the core loads with nothing to show, the empty
    /// state for a new chat, else the transcript, a fresh one per chat
    /// (ChatWindowView.swift:221-251, <c>.id(store.activeThread?.id)</c>).
    /// </summary>
    private void RefreshBody()
    {
        bool empty = _store.Messages.Count == 0 && _store.ActiveThread is null;
        if (_context.IsCoreLoading && empty)
        {
            _thread = null;
            _threadId = null;
            _body.Child = ChatLook.Awaiting();
            return;
        }

        if (empty)
        {
            _thread = null;
            _threadId = null;
            _body.Child = new ChatEmptyState(_context).Root;
            return;
        }

        string? id = _store.ActiveThread?.Id;
        if (_thread is null || _threadId != id)
        {
            _thread = new ChatTranscript(_context);
            _threadId = id;
            _body.Child = _thread.Root;
        }

        _thread.Refresh(
            _store.Messages,
            _store.IsStreaming,
            _store.ReceiptMessageId,
            _store.ActiveRunningToolCalls,
            _store.ActivePendingApprovals,
            _store.Versions);
    }

    private void RefreshDrawer()
    {
        bool open = _store.ReceiptMessageId is not null;
        _drawer.Refresh();
        if (open != _drawerShown)
        {
            _drawerShown = open;
            ChatMotion.ShowSide(_drawer.Root, open, GlassTokens.Size.ChatReceiptDrawerWidth);
        }
    }

    // ---- Actions ------------------------------------------------------------

    /// <summary>Collapses or expands the sidebar on the standard token (ChatWindowView.swift:278-286).</summary>
    internal void SetSidebarShown(bool shown)
    {
        if (shown == _sidebarShown)
        {
            return;
        }

        _sidebarShown = shown;
        Preferences.SidebarShown = shown;
        ChatMotion.ShowSide(_sidebar.Root, shown, -GlassTokens.Size.ChatSidebarWidth);
        _topBar.Refresh();
    }

    internal bool SidebarShown => _sidebarShown;

    private static IChatPreferences Preferences => ShellPreferences.Shared;

    /// <summary>The top bar's proof pill: closes an open drawer, else opens the latest reply's (ChatWindowView.swift:288-295).</summary>
    internal void InspectLatest()
    {
        if (_store.ReceiptMessageId is not null)
        {
            CloseReceipt();
            return;
        }

        if (_store.LatestAssistantMessage is { } latest)
        {
            _ = _store.InspectReceiptAsync(latest.Id);
        }
    }

    internal void CloseReceipt() => _store.CloseReceipt();

    internal async void RequestDelete(ChatThreadSummary thread)
    {
        if (_root.XamlRoot is not { } root)
        {
            return;
        }

        if (await ChatDialogs.ConfirmDeleteAsync(root, _words, thread) && !_closed)
        {
            await _store.DeleteAsync(thread.Id);
        }
    }

    internal async void RequestRename(ChatThreadSummary thread)
    {
        if (_root.XamlRoot is not { } root)
        {
            return;
        }

        string? title = await ChatDialogs.RenameAsync(root, _words, thread);
        if (title is not null && !_closed)
        {
            await _store.RenameAsync(thread.Id, title);
        }
    }

    internal IntPtr Handle => WinRT.Interop.WindowNative.GetWindowHandle(this);

    // ---- Lifetime -----------------------------------------------------------

    /// <summary>
    /// The window attaches the store to the core and loads it once, before
    /// anything is shown or routed to it, as the Mac's window task does
    /// (ChatWindowView.swift:182-190: <c>store.attach(client, awaiting:)</c>,
    /// then <c>run</c>); a later change in whether the core runs attaches
    /// again (<c>.task(id: Attachment(model))</c>). Starting is awaiting;
    /// neither running nor starting is down. Attaching drops earlier
    /// replies, so it must come before a routed open, never after.
    /// </summary>
    private void EnsureAttached()
    {
        if (_loaded)
        {
            return;
        }

        _loaded = true;
        AttachToCore();
    }

    private void AttachToCore()
    {
        ChatHostSnapshot snapshot = _host.Snapshot;
        bool starting = !snapshot.CoreAvailable && snapshot.StartupRefusedLine is null;
        _attachment = (snapshot.CoreAvailable, starting);
        _store.Attach(awaiting: starting, coreDown: !snapshot.CoreAvailable && !starting);
        if (snapshot.CoreAvailable)
        {
            _ = _store.LoadAsync();
        }
    }

    private void OnClosed(object sender, WindowEventArgs args)
    {
        _closed = true;
        _store.PropertyChanged -= OnStoreChanged;
        _host.SnapshotChanged -= OnHostChanged;
        _spending.PropertyChanged -= OnSpendingChanged;
        _funding.Changed -= _composer.Refresh;
        _funding.Hide();
        _sidebar.Detach();
        _composer.Detach();
        _ = _store.DiscardTemporaryChatOnCloseAsync();
    }

    /// <summary>
    /// 760 by 560 client at the window's scale, through WM_GETMINMAXINFO,
    /// plus the frame (MainWindow.Shell.cs:1011-1027): Windows App SDK 1.6's
    /// presenter has no minimum size of its own.
    /// </summary>
    private void ApplyMinimumSize()
    {
        if (_closed)
        {
            return;
        }

        double scale = MonitorScale.For(AppWindow);
        int extraWidth = AppWindow.Size.Width - AppWindow.ClientSize.Width;
        int extraHeight = AppWindow.Size.Height - AppWindow.ClientSize.Height;
        WindowMinimumSize.Set(
            Handle,
            MonitorPaneLayout.ToPhysical(GlassTokens.Size.ChatWindowMinWidth, scale) + extraWidth,
            MonitorPaneLayout.ToPhysical(GlassTokens.Size.ChatWindowMinHeight, scale) + extraHeight);
    }
}

/// <summary>
/// What every part of the Chat window reads: the store, the core's words,
/// the host's facts and actions, and the window's own actions. The host
/// conditions are the Mac's, computed once here so each part draws the same
/// answer (ChatWindowView.swift:53-60, ChatComposerView.swift:21-44).
/// </summary>
internal sealed class ChatViewContext
{
    public ChatViewContext(ChatStore store, ChatWords words, IChatHost host, ChatWindow window)
    {
        Store = store;
        Words = words;
        Host = host;
        Window = window;
    }

    public ChatStore Store { get; }
    public ChatWords Words { get; }
    public IChatHost Host { get; }
    public ChatWindow Window { get; }

    public ChatHostSnapshot Snapshot => Host.Snapshot;

    /// <summary>
    /// <c>isCoreLoading</c> (ChatWindowView.swift:52-54): the app is starting
    /// (not running and not refused) or the store is waiting for the core.
    /// </summary>
    public bool IsCoreLoading => ChatPresentation.CoreLoading(Snapshot, Store.Awaiting);

    /// <summary>
    /// <c>isCoreUnavailable</c> (ChatWindowView.swift:56-59): the start was
    /// refused, the core is loading, or it is down.
    /// </summary>
    public bool IsCoreUnavailable => ChatPresentation.CoreUnavailable(Snapshot, Store.Awaiting, Store.IsCoreDown);

    /// <summary><c>isInputDisabled</c> (ChatComposerView.swift:32-34).</summary>
    public bool IsInputDisabled => ChatPresentation.InputDisabled(IsCoreUnavailable, Store.ErrorLabel, Snapshot.OffersNearAiSignIn);

    /// <summary><c>canSend</c> (ChatComposerView.swift:36-40): the store's rule, held by the host's.</summary>
    public bool CanSend => !Store.WaitingForVersion && ChatPresentation.CanSend(IsInputDisabled, Store.IsStreaming, Store.Draft, Store.PendingAttachments.Count);

    /// <summary>A proof's word, the Monitor's (<c>InferenceWords.proof</c>).</summary>
    public string ProofWord(TraceCommons.Interop.ProofLabel proof) =>
        TraceCommons.Interop.InferenceLedger.ProofWord(TraceCommons.Interop.InferenceLedger.Wire(proof), Host.MonitorWord);

    /// <summary>The core's unknown word (<c>ChatWords.unknownValue</c>).</summary>
    public string Unknown => Words.Word("unknown_value");
}
