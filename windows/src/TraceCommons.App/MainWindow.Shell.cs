using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Composition;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using NoticeRule = TraceCommons.Interop.Shell.NoticeClose;
using TraceCommons.App.Controls;
using TraceCommons.App.ViewModels;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;
using Windows.Graphics;
using VirtualKey = Windows.System.VirtualKey;
using VirtualKeyModifiers = Windows.System.VirtualKeyModifiers;
using Windows.UI.ViewManagement;
using TraceCommons.App.Look;

namespace TraceCommons.App;

/// <summary>
/// The Monitor window's shell: the toolbar row in the title bar, the tabs,
/// the breadcrumb, the panes and their growth at the screen edge, inspector
/// demand, the notice stack, the keyboard map and the clocks. Every decision
/// is one of the pure rules in <c>TraceCommons.Interop.Shell</c>, tested
/// against the Mac; this file only applies them to the window.
/// </summary>
public sealed partial class MainWindow
{
    /// <summary>What is on screen in the main pane.</summary>
    private MonitorLocation _at = MonitorLocation.Default;

    /// <summary>The person's tab order (Home always first). Kept for the run:
    /// this shell has no preference store yet.</summary>
    private string _tabOrder = string.Empty;

    /// <summary>The person's pane choices, before availability.</summary>
    private bool _wantsInspector;

    /// <summary>The panes the window is laid out for, after availability.</summary>
    private PaneVisibility _presented = new(false, false);

    /// <summary>A pane move under way, if any (the Mac's <c>transition</c>).</summary>
    private PaneTransition? _transition;

    /// <summary>The main pane's kept width beside the map.</summary>
    private double _keptMain = MonitorPaneLayout.MainWidth;

    private double _keptMap = MonitorPaneLayout.DefaultMapWidth;
    private (double StartMain, double CurrentMain)? _mapDividerDrag;
    private DispatcherQueueTimer? _paneWidthSave;
    private int _lastWindowWidth;
    private bool _placingWindow;

    /// <summary>The pane move under way, driven once a frame (<see cref="OnMoveFrame"/>).</summary>
    private PaneMoveRun? _moveRun;

    private readonly Stopwatch _moveClock = new();

    private bool _moveTicking;

    /// <summary>A move finished while minimised: its frame, set when the window is restored.</summary>
    private LayoutRect? _pendingFrame;

    private readonly InspectorDemandTracker _demand = new();

    private readonly WindowClockGate _clockGate = new();

    /// <summary>Cards closed with their X until the window opens again
    /// (shown from the tray: the Mac's window state is new each time it opens).</summary>
    private readonly HashSet<string> _closedNotices = new(StringComparer.Ordinal);

    /// <summary>Every card this stack has held since it was last empty, so one
    /// revealed by a close fades in place and one that has just arrived slides in.</summary>
    private IReadOnlySet<string> _seenNotices = new HashSet<string>(StringComparer.Ordinal);

    private NoticeKind? _frontNotice;

    /// <summary>The front card's element.</summary>
    private FrameworkElement? _frontCard;

    /// <summary>The card that left the front and is fading where it is, if any.</summary>
    private FrameworkElement? _outgoingCard;

    /// <summary>Whether the window is hidden to the tray.</summary>
    private bool _hiddenToTray;

    private readonly List<(MonitorTab Tab, ToggleButton Button, Rectangle Rule)> _tabs = new();

    private SettingsWindow? _settingsWindow;
    private SettingsView? _settingsView;

    private readonly UISettings _uiSettings = new();

    private bool _seeded;

    /// <summary>Whether the window was minimised at its last change.</summary>
    private bool _minimised;

    private void InitializeShell()
    {
        Title = WindowTitles.Main;

        // The wake message is heard from the start, not from the first
        // showing: a window that starts in the tray at login may never be
        // shown, and would otherwise never ask for its flags after a wake.
        WindowMinimumSize.Watch(WinRT.Interop.WindowNative.GetWindowHandle(this));

        // Keep the system caption buttons and reserve the draggable region
        // for the space before the toolbar controls. WinUI tracks that
        // region as the row moves, so the controls receive pointer input.
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(TitleBarDragArea);
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
        AppWindow.TitleBar.ButtonBackgroundColor = Colors.Transparent;
        AppWindow.TitleBar.ButtonInactiveBackgroundColor = Colors.Transparent;

        TitleMark.Data = NearMarkGeometry.Build();

        string channel = MonitorWords.ChannelLabel;
        ChannelTag.Text = channel;
        ChannelTag.Visibility = channel.Length == 0 ? Visibility.Collapsed : Visibility.Visible;

        AutomationProperties.SetName(TabStrip, MonitorWords.TabsLabel);
        // The Mac's round Settings button is named with settings_title
        // (MonitorWindowView.swift:963).
        AutomationProperties.SetName(SettingsGear, MonitorWords.SettingsTitle);
        ToolTipService.SetToolTip(SettingsGear, MonitorWords.SettingsTitle);
        TracesHistoryButton.Content = MonitorWords.CrumbTitle(new Crumb(CrumbWord.History, MonitorTab.Traces, false));
        HomeOpenTraces.Content = MonitorShellCopy.Top("open_traces");
        HomeOpenMissionDrafts.Content = MonitorWords.CrumbTitle(new Crumb(CrumbWord.Missions, MonitorTab.Home, false));
        ApplyMissionCatalogueEntry();

        BuildTabs();
        ApplyTabDescriptions();
        RegisterAccelerators();
        ApplyWindowMaterial();

        (_keptMain, _keptMap) = _prefs.MonitorPaneWidths;
        MapDivider.Dragged += OnMapDividerDragged;
        MapDivider.DragEnded += OnMapDividerDragEnded;

        AppTitleBar.SizeChanged += (_, _) => UpdateTitleBarInsets();
        AppTitleBar.Loaded += (_, _) => UpdateTitleBarInsets();
        AppWindow.Changed += OnAppWindowChanged;
        _clockGate.Changed += OnClocksChanged;
        WindowClocks.FollowFocus(this);
        InitArmingMotion();

        ViewModel.PropertyChanged += OnShellViewModelChanged;
        ViewModel.LegacyOffer.PropertyChanged += (_, _) => RefreshNotices();
        ViewModel.GrantVoidCards.CollectionChanged += (_, _) => RefreshNotices();
        ViewModel.ArmingRewordingCards.CollectionChanged += (_, _) => RefreshNotices();
        Activated += OnShellFirstActivated;

        InitializeMap();
        RefreshLocation();
    }

    // ---- Tabs, breadcrumb and location ------------------------------------

    /// <summary>
    /// Puts the tabs in the person's order, Home first, and gives each its
    /// title and accessible name: the tab's own title, whole, from the core,
    /// never its accelerator or a tooltip (checklist E1).
    /// </summary>
    private void BuildTabs()
    {
        var all = new Dictionary<MonitorTab, (ToggleButton Button, TextBlock Label, Rectangle Rule)>
        {
            [MonitorTab.Home] = (TabHome, TabHomeLabel, TabHomeRule),
            [MonitorTab.Inference] = (TabInference, TabInferenceLabel, TabInferenceRule),
            [MonitorTab.Traces] = (TabTraces, TabTracesLabel, TabTracesRule),
            [MonitorTab.Insights] = (TabInsights, TabInsightsLabel, TabInsightsRule),
        };
        TabStrip.Children.Clear();
        _tabs.Clear();
        foreach (MonitorTab tab in MonitorNavigation.Ordered(_tabOrder))
        {
            (ToggleButton button, TextBlock label, Rectangle rule) = all[tab];
            string title = MonitorWords.TabTitle(tab);
            label.Text = title;
            AutomationProperties.SetName(button, title);
            TabStrip.Children.Add(button);
            _tabs.Add((tab, button, rule));
        }

        TabHome.Click += (_, _) => OpenTab(MonitorTab.Home);
        TabInference.Click += (_, _) => OpenTab(MonitorTab.Inference);
        TabTraces.Click += (_, _) => OpenTab(MonitorTab.Traces);
        TabInsights.Click += (_, _) => OpenTab(MonitorTab.Insights);
    }

    /// <summary>
    /// The Private AI dot in the Mac's four states and each badged tab's text
    /// equivalent, the core's sentence (MonitorWindowView.swift:985-991:
    /// the Private AI state line, the decisions-owed sentence).
    /// </summary>
    private void ApplyTabDescriptions()
    {
        DotStatus dot = ViewModel.PrivateInferenceDot;
        InferenceDotOn.Visibility = dot == DotStatus.On ? Visibility.Visible : Visibility.Collapsed;
        InferenceDotAsk.Visibility = dot == DotStatus.Ask ? Visibility.Visible : Visibility.Collapsed;
        InferenceDotOutside.Visibility = dot == DotStatus.Outside ? Visibility.Visible : Visibility.Collapsed;
        InferenceDotOff.Visibility = dot == DotStatus.Off ? Visibility.Visible : Visibility.Collapsed;
        AutomationProperties.SetHelpText(TabInference, ViewModel.PrivateInferenceDotDescription);
        AutomationProperties.SetHelpText(TabTraces, ViewModel.TracesTabDescription);
    }

    /// <summary>Ctrl+1..4 by position, Ctrl+comma, Ctrl+Shift+M (spec W2-D5 (a)).</summary>
    private void RegisterAccelerators()
    {
        WindowRoot.KeyboardAccelerators.Clear();
        VirtualKey[] digits = { VirtualKey.Number1, VirtualKey.Number2, VirtualKey.Number3, VirtualKey.Number4 };
        for (int i = 0; i < digits.Length; i++)
        {
            int digit = i + 1;
            var accelerator = new KeyboardAccelerator { Key = digits[i], Modifiers = VirtualKeyModifiers.Control };
            accelerator.Invoked += (_, args) =>
            {
                args.Handled = true;
                if (MonitorNavigation.TabForDigit(digit, _tabOrder) is MonitorTab tab)
                {
                    OpenTab(tab);
                }
            };
            WindowRoot.KeyboardAccelerators.Add(accelerator);
        }

        // VK_OEM_COMMA (0xBC): Settings, as Cmd-comma on the Mac
        // (TraceCommonsAppMain.swift:435).
        var settings = new KeyboardAccelerator { Key = (VirtualKey)0xBC, Modifiers = VirtualKeyModifiers.Control };
        settings.Invoked += (_, args) =>
        {
            args.Handled = true;
            OnShowSettings(SettingsGear, new RoutedEventArgs());
        };
        WindowRoot.KeyboardAccelerators.Add(settings);

        var privateAI = new KeyboardAccelerator { Key = VirtualKey.M, Modifiers = VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift };
        privateAI.Invoked += OnTogglePrivateInferenceAccelerator;
        WindowRoot.KeyboardAccelerators.Add(privateAI);

        // Ctrl+N (new chat) and Ctrl+0 (Chat), only while
        // chat_main_experience is on (TraceCommonsAppMain.swift:398-410); off,
        // the keys are left unhandled, as before Chat.
        var newChat = new KeyboardAccelerator { Key = VirtualKey.N, Modifiers = VirtualKeyModifiers.Control };
        newChat.Invoked += (_, args) =>
        {
            if (ChatOn)
            {
                args.Handled = true;
                RequestNewChat();
            }
        };
        WindowRoot.KeyboardAccelerators.Add(newChat);
        var focusChat = new KeyboardAccelerator { Key = VirtualKey.Number0, Modifiers = VirtualKeyModifiers.Control };
        focusChat.Invoked += (_, args) =>
        {
            if (ChatOn)
            {
                args.Handled = true;
                OpenApp(new AppDestination.Chat(null));
            }
        };
        WindowRoot.KeyboardAccelerators.Add(focusChat);

        // Escape goes back as the breadcrumb does, on the pages where the Mac
        // binds it (MonitorNavigation.EscapeBack). Anywhere else it is left
        // unhandled, so an open list or dialog still closes on it.
        var escape = new KeyboardAccelerator { Key = VirtualKey.Escape };
        escape.Invoked += (_, args) =>
        {
            if (MonitorNavigation.EscapeBack(_at, ViewModel.MissionsShown) is Crumb crumb)
            {
                args.Handled = true;
                GoBack(crumb);
            }
        };
        WindowRoot.KeyboardAccelerators.Add(escape);

        // Return undoes the last approval while its card offers the undo:
        // the Mac's one Return binding (MonitorKeys.ReturnUndoes). A focused
        // button, split button, field, list or the Traces tree keeps its own
        // Return (a SplitButton is a ContentControl, not a ButtonBase).
        var undo = new KeyboardAccelerator { Key = VirtualKey.Enter };
        undo.Invoked += async (_, args) =>
        {
            bool undoOffered = ViewModel.HasUndo && UndoCard.Visibility == Visibility.Visible;
            object? focused = WindowRoot.XamlRoot is XamlRoot root ? FocusManager.GetFocusedElement(root) : null;
            bool focusTakesReturn = focused is ButtonBase or SplitButton or TextBox or PasswordBox or AutoSuggestBox or RichEditBox
                or Selector or SelectorItem or ToggleSwitch or TracesTreeView;
            if (MonitorKeys.ReturnUndoes(undoOffered, focusTakesReturn))
            {
                args.Handled = true;
                await ViewModel.UndoAsync();
            }
        };
        WindowRoot.KeyboardAccelerators.Add(undo);

        // The accelerators belong to the window, not to any control: no
        // tooltip announces them, and no control's name is derived from one.
        WindowRoot.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
    }

    /// <summary>Opens a tab at its first page, through the existing routes.</summary>
    private void OpenTab(MonitorTab tab)
    {
        switch (tab)
        {
            case MonitorTab.Home:
                ViewModel.ShowHome();
                break;
            case MonitorTab.Inference:
                ViewModel.ShowPrivateInference();
                _ = Observed.Run(PreparePrivateInferenceTabAsync(), "private-inference-startup");
                break;
            case MonitorTab.Traces:
                ViewModel.ShowQueue();
                _ = Observed.Run(StartContributionsCoreAsync(), "traces-startup");
                break;
            case MonitorTab.Insights:
                _ = Observed.Run(ShowInsightsPaneAsync(), "insights-pane");
                break;
        }

        // A click on the tab already shown leaves its page; the Mac's tab
        // keeps its page too. The checked state is the window's, not the
        // button's own toggle.
        RefreshLocation();
    }

    /// <summary>The location the view model's pane is.</summary>
    private MonitorLocation LocationFromViewModel()
    {
        if (ViewModel.ShowingMissionDrafts)
        {
            return _at with { Tab = MonitorTab.Home, HomePage = HomePage.MissionDrafts };
        }

        if (ViewModel.ShowingMissions)
        {
            return _at with { Tab = MonitorTab.Home, HomePage = HomePage.Missions };
        }

        if (ViewModel.ShowingHome)
        {
            return _at with { Tab = MonitorTab.Home, HomePage = HomePage.Overview };
        }

        if (ViewModel.ShowingPrivateInference)
        {
            return _at with { Tab = MonitorTab.Inference };
        }

        if (ViewModel.ShowingHistory)
        {
            return _at with { Tab = MonitorTab.Traces, TracesPage = TracesPage.History };
        }

        if (ViewModel.ShowingInsights)
        {
            return _at with { Tab = MonitorTab.Insights };
        }

        return _at with { Tab = MonitorTab.Traces, TracesPage = TracesPage.Tree };
    }

    private void RefreshLocation()
    {
        _at = LocationFromViewModel();
        foreach ((MonitorTab tab, ToggleButton button, Rectangle rule) in _tabs)
        {
            bool shown = tab == _at.Tab;
            button.IsChecked = shown;
            // The ember (MainWindow.Look.cs) marks the tab shown, and glides.
            rule.Visibility = Visibility.Collapsed;
        }

        MoveTabEmber();

        RenderBreadcrumb();
        RefreshNotices();
        FollowTabOnMap(_at.Tab);
        RefreshMapTransfers();
        ApplyPaneAvailability();
    }

    private void RenderBreadcrumb()
    {
        Breadcrumb.Children.Clear();
        IReadOnlyList<Crumb>? crumbs = MonitorNavigation.Breadcrumb(_at, ViewModel.MissionsShown);
        if (crumbs is null)
        {
            Breadcrumb.Visibility = Visibility.Collapsed;
            return;
        }

        for (int i = 0; i < crumbs.Count; i++)
        {
            Crumb crumb = crumbs[i];
            string word = MonitorWords.CrumbTitle(crumb);
            if (i > 0)
            {
                // The chevron between crumbs is a glyph, not a word.
                Breadcrumb.Children.Add(new FontIcon
                {
                    Glyph = "",
                    FontSize = 10,
                    VerticalAlignment = VerticalAlignment.Center,
                    Foreground = ThemeBrushes.Get("TcInkSecondaryBrush"),
                    IsTabStop = false,
                });
            }

            if (crumb.GoesBack)
            {
                var back = new HyperlinkButton { Content = word, Padding = new Thickness(0) };
                AutomationProperties.SetName(back, word);
                back.Click += (_, _) => GoBack(crumb);
                Breadcrumb.Children.Add(back);
            }
            else
            {
                Breadcrumb.Children.Add(new TextBlock
                {
                    Text = word,
                    VerticalAlignment = VerticalAlignment.Center,
                    Style = (Style)Application.Current.Resources["TcTitleCardTextStyle"],
                });
            }
        }

        Breadcrumb.Visibility = Visibility.Visible;
    }

    private void GoBack(Crumb crumb)
    {
        MonitorLocation to = MonitorNavigation.Back(_at, crumb);
        if (to.Tab == MonitorTab.Home)
        {
            ViewModel.ShowHome();
        }
        else
        {
            ViewModel.ShowQueue();
        }
    }

    private void OnShellViewModelChanged(object? sender, PropertyChangedEventArgs e)
    {
        switch (e.PropertyName)
        {
            case nameof(MainViewModel.ShowingQueue):
            case nameof(MainViewModel.ShowingHistory):
            case nameof(MainViewModel.ShowingPrivateInference):
            case nameof(MainViewModel.ShowingInsights):
            case nameof(MainViewModel.ShowingMissionDrafts):
            case nameof(MainViewModel.ShowingMissions):
            case nameof(MainViewModel.ShowingHome):
            case nameof(MainViewModel.MissionsShown):
                RefreshLocation();
                ApplyMissionCatalogueEntry();
                break;
            case nameof(MainViewModel.Demand):
            case nameof(MainViewModel.HasPrivateInferenceOffer):
            case nameof(MainViewModel.HasArmingOffer):
                RefreshNotices();
                ApplyDemand();
                break;
            case nameof(MainViewModel.IsInQueueFolder):
                ApplyPaneAvailability();
                ApplyInspectorContent();
                break;
            case nameof(MainViewModel.PrivateInferenceDot):
            case nameof(MainViewModel.PrivateInferenceDotDescription):
            case nameof(MainViewModel.TracesTabDescription):
                ApplyTabDescriptions();
                break;
            case null:
                ApplyTabDescriptions();
                RefreshNotices();
                break;
            case nameof(MainViewModel.HasUndo):
            case nameof(MainViewModel.HasNotice):
            case nameof(MainViewModel.HasHealthBanner):
            case nameof(MainViewModel.HasWitnessBanner):
            case nameof(MainViewModel.HasGateHeldBanner):
            case nameof(MainViewModel.HasLegacyMigrationNotice):
            case nameof(MainViewModel.IsUpdateBannerVisible):
            case nameof(MainViewModel.ShowFirstContribution):
                RefreshNotices();
                break;
        }
    }

    // ---- Inspector demand -------------------------------------------------

    /// <summary>
    /// Opens the inspector when something new asks for it; never closes it
    /// (MonitorShell.swift:43-66).
    /// </summary>
    private void ApplyDemand()
    {
        string? arming = ViewModel.HasArmingOffer ? ViewModel.ArmingOfferProjectId : null;
        IReadOnlySet<string> keys = InspectorDemand.WindowKeys(
            ViewModel.Demand with { Review = _treeReview }, _at, ViewModel.HasPrivateInferenceOffer, arming);
        if (_demand.Update(keys) && !_wantsInspector)
        {
            _wantsInspector = true;
            ApplyPaneAvailability();
        }
    }

    /// <summary>
    /// The folder's sessions are the inspector's in this slice, so opening a
    /// folder opens the inspector: a closed one would show nothing for the
    /// click (the Mac's map-folder click does the same; its tree shows a
    /// folder's sessions in place, which W3 brings).
    /// </summary>
    private void OpenInspectorForFolder()
    {
        if (!_wantsInspector)
        {
            _wantsInspector = true;
            ApplyPaneAvailability();
        }
    }

    private void OnInspectorToggleClick(object sender, RoutedEventArgs e)
    {
        _wantsInspector = PaneToggles.Wanted(PaneToggle.Inspector, _presented, _transition?.To);
        ApplyPaneAvailability();
    }

    // ---- Panes and the window's growth ------------------------------------

    /// <summary>
    /// What the panes should be on this tab: the person's choice where the
    /// inspector is available, and the map on every tab while it is wanted
    /// (MonitorWindowView.swift:182, :303).
    /// </summary>
    private void ApplyPaneAvailability()
    {
        if (_closed)
        {
            return;
        }

        bool available = MonitorNavigation.InspectorAvailable(_at.Tab, _at.HomePage);
        InspectorToggle.IsEnabled = available;
        var wanted = new PaneVisibility(_wantsMap, _wantsInspector && available);
        ApplyMapToggle(wanted.Map);
        ApplyGraph();
        InspectorToggle.IsChecked = wanted.Inspector;
        string toggleName = MonitorWords.Toggle(PaneToggle.Inspector, wanted.Inspector);
        AutomationProperties.SetName(InspectorToggle, toggleName);
        ToolTipService.SetToolTip(InspectorToggle, toggleName);
        MovePanes(wanted);
    }

    /// <summary>
    /// The window's monitor scale, from Win32 (<see cref="MonitorScale"/>):
    /// XamlRoot.RasterizationScale reads 1.0 until the first layout, so at 125
    /// percent the first launch was sized as if at 100 (test box, 2026-11-19:
    /// 745 by 615 physical pixels at 120 DPI).
    /// </summary>
    private double Scale => MonitorScale.For(AppWindow);

    /// <summary>
    /// The width the panes are laid out in, from the window, never from
    /// PaneRow: the row is arranged from the columns LayoutPanes sets, so once
    /// they were wider than the window the row kept that width and the main
    /// pane stayed clipped after the inspector closed.
    /// </summary>
    private double ClientWidth => MonitorPaneLayout.ClientWidth(AppWindow.ClientSize.Width, Scale);

    private bool IsMaximized =>
        AppWindow.Presenter is OverlappedPresenter presenter && presenter.State == OverlappedPresenterState.Maximized;

    /// <summary>
    /// Moves to <paramref name="next"/>: grows or shrinks the window by the
    /// pane that opened or closed and slides it left at the work area's edge,
    /// on the standard curve unless animations are off or the main pane is
    /// squeezed (ThreePane.swift:519-566, MonitorWindowGrowth).
    /// </summary>
    private void MovePanes(PaneVisibility next)
    {
        if (_closed)
        {
            return;
        }

        PaneVisibility old = _transition?.To ?? _presented;
        if (old == next)
        {
            return;
        }

        // A later move takes over from wherever the window is now
        // (ThreePane.swift:557-562).
        MapDivider.CancelDrag();
        StopMoveTicks();
        _moveRun = null;
        if (SplitViewHolds())
        {
            // Split view holds (MainWindow.Chat.cs): the panes change within
            // the Monitor's half, which keeps its relaxed minimum, and the
            // window does not grow over Chat.
            _transition = null;
            _presented = next;
            ApplyMinimumSize();
            LayoutPanes();
            return;
        }

        if (IsMaximized || ClientWidth <= 0)
        {
            _transition = null;
            _presented = next;
            LayoutPanes();
            return;
        }

        double clientWidth = ClientWidth;
        var outer = new LayoutRect(AppWindow.Position.X, AppWindow.Position.Y, AppWindow.Size.Width, AppWindow.Size.Height);
        RectInt32 work = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        var workArea = new LayoutRect(work.X, work.Y, work.Width, work.Height);
        PaneMove move = MonitorWindowGrowth.Plan(
            outer, clientWidth, workArea, Scale, old, next, _keptMain, _keptMap,
            _uiSettings.AnimationsEnabled && _clockGate.MayTick);
        _keptMain = move.Main;

        if (!move.Animates)
        {
            _transition = null;
            _presented = next;
            ApplyMinimumSize();
            MoveAndResize(move.Frame);
            LayoutPanes();
            return;
        }

        _transition = new PaneTransition(old, next, MonitorPaneLayout.For(clientWidth, old.Map, old.Inspector, _keptMain).Map, _keptMain);
        ApplyMinimumSize();
        LayoutPanes();
        _moveRun = new PaneMoveRun(outer, move.Frame, old, next);
        ApplyMoveFrame(_moveRun.At(0));
        _moveClock.Restart();
        StartMoveTicks();
    }

    /// <summary>
    /// The move's clock: once a display frame (CompositionTarget.Rendering),
    /// the rate the Mac's NSAnimationContext and SwiftUI run the window's
    /// frame and the panes' crossfade at, not a fixed-interval timer.
    /// </summary>
    private void StartMoveTicks()
    {
        if (!_moveTicking)
        {
            _moveTicking = true;
            CompositionTarget.Rendering += OnMoveFrame;
        }
    }

    private void StopMoveTicks()
    {
        if (_moveTicking)
        {
            _moveTicking = false;
            CompositionTarget.Rendering -= OnMoveFrame;
        }
    }

    private readonly FocusFramePace<XamlRoot> _moveFramePace = new(WindowClocks.Windows);

    private void OnMoveFrame(object? sender, object e)
    {
        // The window's frame rule (FocusFrameRule): at most 15 a second while unfocused.
        if (_moveFramePace.Skips(OpenRoot, GlassClock.Now))
        {
            return;
        }

        if (_moveRun is not PaneMoveRun run)
        {
            StopMoveTicks();
            return;
        }

        PaneMoveFrame frame = run.At(_moveClock.Elapsed.TotalSeconds);
        ApplyMoveFrame(frame);
        if (frame.Done)
        {
            CompleteMove(run);
        }
    }

    /// <summary>One frame: the window's frame and the panes' opacity on the same curve.</summary>
    private void ApplyMoveFrame(PaneMoveFrame frame)
    {
        if (_minimised)
        {
            _pendingFrame = frame.Frame;
        }
        else
        {
            MoveAndResize(frame.Frame);
        }

        MapPane.Opacity = frame.MapOpacity;
        InspectorPane.Opacity = frame.InspectorOpacity;
    }

    private void CompleteMove(PaneMoveRun run)
    {
        StopMoveTicks();
        _moveRun = null;
        _transition = null;
        _presented = run.Next;
        ApplyMinimumSize();
        LayoutPanes();
    }

    /// <summary>
    /// A move cut short by hiding or minimising the window ends at its end
    /// state (checklist P1): its last frame, the panes it was moving to.
    /// </summary>
    private void FinishMove()
    {
        if (_moveRun is PaneMoveRun run)
        {
            ApplyMoveFrame(run.End);
            CompleteMove(run);
        }
    }

    private void MoveAndResize(LayoutRect frame)
    {
        // Changed can run inside MoveAndResize or arrive later. Keep the
        // width Windows applied so neither delivery saves the placed frame.
        _placingWindow = true;
        try
        {
            AppWindow.MoveAndResize(new RectInt32((int)frame.X, (int)frame.Y, (int)frame.Width, (int)frame.Height));
            _lastWindowWidth = AppWindow.Size.Width;
        }
        finally
        {
            _placingWindow = false;
        }
    }

    /// <summary>Sets the columns from the Mac's arithmetic at the row's width.</summary>
    private void LayoutPanes()
    {
        if (_closed)
        {
            return;
        }

        double width = ClientWidth;
        MonitorPaneLayout layout = _transition is PaneTransition transition
            ? MonitorPaneLayout.For(width, transition)
            : MonitorPaneLayout.For(width, _presented.Map, _presented.Inspector, _mapDividerDrag?.CurrentMain ?? _keptMain);
        MainColumn.Width = new GridLength(layout.Main);
        MapGapColumn.Width = new GridLength(layout.Map is null ? 0 : layout.MapGap);
        MapColumn.Width = new GridLength(layout.Map ?? 0);
        InspectorGapColumn.Width = new GridLength(layout.Inspector is null ? 0 : MonitorPaneLayout.PaneGap);
        InspectorColumn.Width = new GridLength(layout.Inspector ?? 0);
        MapPane.Visibility = layout.Map is null ? Visibility.Collapsed : Visibility.Visible;
        MapDivider.Visibility = _transition is null && layout.Map is > 0 ? Visibility.Visible : Visibility.Collapsed;
        MapDivider.Width = layout.MapGap + Math.Min(layout.Map ?? 0, MonitorPaneLayout.DividerReach);
        if (_map is not null)
        {
            _map.PaneShown = layout.Map is not null;
        }
        InspectorPane.Visibility = layout.Inspector is null ? Visibility.Collapsed : Visibility.Visible;
        if (_moveRun is null)
        {
            // Between moves every pane shown is whole; during one, the move's
            // frame sets the opacity (ApplyMoveFrame).
            MapPane.Opacity = 1;
            InspectorPane.Opacity = 1;
        }
    }

    private void OnPaneRowSizeChanged(object sender, SizeChangedEventArgs e) => LayoutPanes();

    private void OnMapDividerDragged(double dx)
    {
        double width = ClientWidth;
        double start = _mapDividerDrag?.StartMain
            ?? MonitorPaneLayout.For(width, true, _presented.Inspector, _keptMain).Main;
        double current = MonitorPaneLayout.DraggedMain(start, dx, width, _presented.Inspector);
        _mapDividerDrag = (start, current);
        LayoutPanes();
    }

    private void OnMapDividerDragEnded(bool commit)
    {
        if (_mapDividerDrag is not { } drag)
        {
            return;
        }

        _mapDividerDrag = null;
        if (commit)
        {
            _keptMain = drag.CurrentMain;
            MonitorPaneLayout layout = MonitorPaneLayout.For(ClientWidth, true, _presented.Inspector, _keptMain);
            if (layout.Map is double map && map >= MonitorPaneLayout.MapMinWidth)
            {
                _keptMap = map;
            }

            _paneWidthSave?.Stop();
            _prefs.KeepMonitorPaneWidths(_keptMain, _keptMap);
        }

        LayoutPanes();
    }

    /// <summary>Remember the resized map as on macOS, saving once the window stops moving.</summary>
    private void RememberMapWidth()
    {
        int width = AppWindow.Size.Width;
        if (_placingWindow || width == _lastWindowWidth)
        {
            return;
        }

        _lastWindowWidth = width;
        if (!_seeded || _transition is not null || _mapDividerDrag is not null || !_presented.Map || IsMaximized || _minimised)
        {
            return;
        }

        MonitorPaneLayout layout = MonitorPaneLayout.For(ClientWidth, true, _presented.Inspector, _keptMain);
        if (layout.Map is not double map || map < MonitorPaneLayout.MapMinWidth || Math.Abs(map - _keptMap) < 1)
        {
            return;
        }

        _keptMap = map;
        if (_paneWidthSave is null)
        {
            _paneWidthSave = DispatcherQueue.CreateTimer();
            _paneWidthSave.Interval = TimeSpan.FromMilliseconds(250);
            _paneWidthSave.IsRepeating = false;
            _paneWidthSave.Tick += (_, _) => SaveMapWidth();
        }

        _paneWidthSave.Stop();
        _paneWidthSave.Start();
    }

    private void SaveMapWidth()
    {
        _paneWidthSave?.Stop();
        _prefs.KeepMonitorPaneWidths(_prefs.MonitorPaneWidths.Main, _keptMap);
    }

    /// <summary>
    /// The first time the window is shown: the panes its work area has room
    /// for (ThreePane.swift:208-210, MonitorWindowView.swift:835-842), never
    /// closing the inspector over something it must show, and the window
    /// sized to them on its own monitor.
    /// </summary>
    private void OnShellFirstActivated(object sender, WindowActivatedEventArgs args)
    {
        Activated -= OnShellFirstActivated;
        if (_seeded)
        {
            return;
        }

        _seeded = true;
        RectInt32 work = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea;
        double scale = Scale;
        PaneVisibility seed = MonitorPaneLayout.FirstLaunch(work.Width / scale);
        _wantsMap = seed.Map;
        _wantsInspector = seed.Inspector || InspectorDemand.OpensOnAppear(InspectorDemand.Keys(ViewModel.Demand));

        bool inspector = _wantsInspector && MonitorNavigation.InspectorAvailable(_at.Tab, _at.HomePage);
        double width = MonitorPaneLayout.WindowWidth(
            showsMap: _wantsMap, showsInspector: inspector, mapWidth: _keptMap,
            main: _wantsMap ? _keptMain : MonitorPaneLayout.MainWidth);
        double frameExtra = AppWindow.Size.Width - AppWindow.ClientSize.Width;
        double height = MonitorPaneLayout.WindowHeight * scale + (AppWindow.Size.Height - AppWindow.ClientSize.Height);
        var outer = new LayoutRect(AppWindow.Position.X, AppWindow.Position.Y, AppWindow.Size.Width, AppWindow.Size.Height);
        LayoutRect frame = MonitorPaneLayout.FirstFrame(
            outer, MonitorPaneLayout.ToPhysical(width, scale) + frameExtra, height, new LayoutRect(work.X, work.Y, work.Width, work.Height));
        if (!IsMaximized)
        {
            MoveAndResize(frame);
        }

        _presented = new PaneVisibility(_wantsMap, inspector);
        ApplyMinimumSize();
        LayoutPanes();
        ApplyDemand();
    }

    // ---- Title bar insets --------------------------------------------------

    /// <summary>
    /// Reserves the caption buttons' room, converting the system insets
    /// from physical pixels to XAML units.
    /// </summary>
    private void UpdateTitleBarInsets()
    {
        if (_closed || OpenRoot is null)
        {
            return;
        }

        // While a minimised window is restored the title bar reports a
        // negative inset and the scale can be unusable: the last good widths
        // are kept rather than moving the toolbar under the
        // caption buttons (TitleBarRegions.InsetDips).
        double scale = Scale;
        if (!TitleBarRegions.IsUsableScale(scale))
        {
            return;
        }

        RightInsetColumn.Width = new GridLength(TitleBarRegions.InsetDips(AppWindow.TitleBar.RightInset, scale, RightInsetColumn.Width.Value));
        LeftInsetColumn.Width = new GridLength(TitleBarRegions.InsetDips(AppWindow.TitleBar.LeftInset, scale, LeftInsetColumn.Width.Value));

    }

    // ---- Clocks ------------------------------------------------------------

    private void OnAppWindowChanged(AppWindow sender, AppWindowChangedEventArgs args)
    {
        if (!args.DidPresenterChange && !args.DidSizeChange)
        {
            return;
        }

        bool wasMinimised = _minimised;
        _minimised = sender.Presenter is OverlappedPresenter presenter
            && presenter.State == OverlappedPresenterState.Minimized;
        _clockGate.SetMinimised(_minimised);
        if (!args.DidSizeChange)
        {
            return;
        }

        // The title bar and the panes follow the window's size. PaneRow's own
        // SizeChanged does not fire once its fixed columns are wider than the
        // window, and the caption inset is transient inside the restore.
        switch (TitleBarRegions.WhenToRead(wasMinimised, _minimised))
        {
            case TitleBarRead.Now:
                UpdateTitleBarInsets();
                LayoutPanes();
                RememberMapWidth();
                break;
            case TitleBarRead.AfterDispatch:
                DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
                {
                    if (_closed)
                    {
                        return;
                    }

                    if (_pendingFrame is LayoutRect pending && !_minimised)
                    {
                        _pendingFrame = null;
                        if (!IsMaximized)
                        {
                            MoveAndResize(pending);
                        }
                    }

                    UpdateTitleBarInsets();
                    LayoutPanes();
                    RememberMapWidth();
                });
                break;
        }
    }

    /// <summary>
    /// Stops the window's own clocks while it cannot be seen: the undo
    /// countdown, the visibility debounce, a pane move under way and the
    /// managed-sessions poll (through <see cref="WindowClocks"/>). <c>AppWindow.Hide</c> raises no
    /// visibility change, so hiding to the tray reports itself to the gate.
    /// </summary>
    private void OnClocksChanged(bool mayTick)
    {
        ViewModel.SetClocksRunning(mayTick);
        WindowClocks.Set(mayTick, OpenRoot);
        if (!mayTick)
        {
            MapDivider.CancelDrag();
            if (_paneWidthSave?.IsRunning == true)
            {
                SaveMapWidth();
            }

            _visibilityDebounceTimer.Stop();
            FinishMove();
            FinishNoticeMotion();
        }
    }

    /// <summary>
    /// Hiding to the tray stops the clocks; showing the window again is the
    /// Mac's window opening again, so the cards closed for now come back
    /// (the Mac keeps <c>closed</c> in the window's own state).
    /// </summary>
    private void SetHiddenToTray(bool hidden)
    {
        bool reopened = _hiddenToTray && !hidden;
        _hiddenToTray = hidden;
        if (hidden)
        {
            // AppWindow.Hide raises no visibility change: split view ends here.
            EndSplitView();
        }

        _clockGate.SetHiddenToTray(hidden);
        if (reopened)
        {
            _closedNotices.Clear();
            RefreshNotices();
        }
    }

    // ---- The minimum window ------------------------------------------------

    /// <summary>
    /// The narrowest window for the panes shown (ThreePane.swift:143-146,
    /// :151-156 while a move is under way), and the Mac's minimum height,
    /// enforced through WM_GETMINMAXINFO: Windows App SDK 1.6's presenter has
    /// no minimum size of its own.
    /// </summary>
    private void ApplyMinimumSize()
    {
        if (_closed)
        {
            return;
        }

        double minimum = _transition is PaneTransition transition
            ? MonitorPaneLayout.WindowWidthLowerLimit(transition)
            : MonitorPaneLayout.MinimumWindowWidth(_presented.Map, _presented.Inspector);
        double scale = Scale;
        int extraWidth = AppWindow.Size.Width - AppWindow.ClientSize.Width;
        int extraHeight = AppWindow.Size.Height - AppWindow.ClientSize.Height;
        WindowMinimumSize.Set(
            WinRT.Interop.WindowNative.GetWindowHandle(this),
            MonitorPaneLayout.ToPhysical(minimum, scale) + extraWidth,
            MonitorPaneLayout.ToPhysical(MonitorPaneLayout.WindowMinHeight, scale) + extraHeight);
    }

    // ---- The window's material (W5) ----------------------------------------

    /// <summary>
    /// The hook for W5's material (W5-D1 (b): Mica where supported, painted
    /// glass otherwise). This slice paints the window's own ground
    /// (WindowRoot's background) and records whether Mica is supported, so
    /// W5 lands the material here without moving anything else.
    /// </summary>
    private void ApplyWindowMaterial() => ApplyGlassMaterial();

    // ---- Settings window ---------------------------------------------------

    private void ShowSettingsWindow()
    {
        if (_settingsWindow is null)
        {
            var settings = new SettingsView(_host, ViewModel.LegacyOffer, ViewModel.UpdateChecks);
            settings.ShowPrivateAIControls(EnsurePrivateInferencePage());
            settings.AttachSubscriptionUsage(InsightsModel.Subscriptions);
            // Set up again unenrolled this device: the first run starts,
            // with a fresh NEAR AI sign-in, as on a device never set up.
            settings.SetUpAgainRequested += async (_, _) =>
            {
                OpenOnboarding(OnboardingState.Default()).Activate();
                await ViewModel.RefreshAsync();
            };
            // Updates' Check Now asks the deployment service through the
            // window's updater, which raises the update banner here.
            settings.CheckForUpdatesRequested += async (_, _) => await ViewModel.CheckForUpdateAsync();
            _settingsView = settings;
            settings.AboutRequested += (_, _) => ShowAboutWindow();
            AttachSpendOrganizations(settings);
            settings.Settings.ConsentScopesConfirmed += (before, confirmed) =>
                OnConsentScopesConfirmed(before, confirmed, _settingsWindow?.OpenRoot);
            _settingsWindow = new SettingsWindow(settings);
            _settingsWindow.Closed += async (_, _) =>
            {
                // This view's view model stops listening to the daemon; the next
                // Settings window builds its own.
                settings.Settings.Dispose();
                _settingsWindow = null;
                _settingsView = null;
                // A kind turned on in Settings ends its offer.
                await RefreshNotifyOffersAsync();
            };
        }

        // Updates' last-check line reads against the clock now, not when
        // the kept window was first built.
        _settingsView?.RefreshUpdates();
        _settingsWindow.ShowNearOwner(AppWindow);
    }

    private void ShowPrivateAISettings()
    {
        ShowSettingsWindow();
        _settingsView?.BringPrivateAIIntoView();
    }

    // ---- Notices -----------------------------------------------------------

    /// <summary>
    /// The one-time notification offers (W17-D2; MonitorNotices.swift
    /// offerItems), read from the daemon's settings.
    /// </summary>
    private NotificationKindsStore? _notifyOffers;

    private NotificationKindsStore NotifyOffers =>
        _notifyOffers ??= new NotificationKindsStore((method, json) => _host.CallAsync(method, json));

    /// <summary>Reads the offers again and redraws the notices.</summary>
    private async System.Threading.Tasks.Task RefreshNotifyOffersAsync()
    {
        await NotifyOffers.ReadAsync();
        RefreshNotices();
    }

    /// <summary>
    /// Fills an offer's card for <paramref name="place"/> in the core's
    /// words and answers the offer, or null when none is pending.
    /// </summary>
    private NotifyOffer? DrawNotifyOffer(OfferPlace place, Border card, TextBlock text, Button accept, Button decline, TextBlock refusal)
    {
        if (NotifyOffers.Offers(place) is not { Count: > 0 } offers)
        {
            return null;
        }

        NotifyOffer offer = offers[0];
        text.Text = offer.Text;
        accept.Content = offer.Accept;
        decline.Content = offer.Decline;
        accept.IsEnabled = decline.IsEnabled = !NotifyOffers.Busy;
        bool refused = NotifyOffers.RefusedOfferKind == offer.Kind && NotifyOffers.Refusal is not null;
        refusal.Text = refused ? NotifyOffers.Refusal! : string.Empty;
        refusal.Visibility = refused ? Visibility.Visible : Visibility.Collapsed;
        return offer;
    }

    /// <summary>Enable: the kind on, which ends the offer.</summary>
    private async void OnAcceptNotifyOffer(object sender, RoutedEventArgs e) => await AnswerNotifyOfferAsync(sender, accept: true);

    /// <summary>No thanks: the offer's marker cleared, nothing else.</summary>
    private async void OnDeclineNotifyOffer(object sender, RoutedEventArgs e) => await AnswerNotifyOfferAsync(sender, accept: false);

    private async System.Threading.Tasks.Task AnswerNotifyOfferAsync(object sender, bool accept)
    {
        string? kind = (sender as FrameworkElement)?.Tag as string;
        NotifyOffer? offer = NotifyOffers
            .Offers(kind == "verdicts_landed" ? OfferPlace.History : OfferPlace.Traces)
            .FirstOrDefault(o => o.Kind == kind);
        if (offer is null)
        {
            return;
        }

        await NotifyOffers.AnswerAsync(offer, accept);
        RefreshNotices();
    }

    /// <summary>The cards present now, each with its element.</summary>
    private IEnumerable<(NoticeKind Kind, FrameworkElement Card)> PresentNotices()
    {
        if (ViewModel.IsUpdateBannerVisible) yield return (NoticeCatalog.Update, UpdateCard);
        if (ViewModel.HasLegacyMigrationNotice) yield return (NoticeCatalog.LegacyNotice, LegacyNoticeCard);
        if (ViewModel.LegacyOffer.ShowsCard) yield return (NoticeCatalog.LegacyOffer, LegacyOfferCard);
        if (ViewModel.ShowFirstContribution) yield return (NoticeCatalog.FirstContribution, FirstContributionCard);
        if (ViewModel.HasArmingOffer) yield return (NoticeCatalog.ArmingOffer(ViewModel.ArmingOfferProjectId), ArmingOfferCard);
        if (DrawNotifyOffer(OfferPlace.Traces, IdleOfferCard, IdleOfferText, IdleOfferAccept, IdleOfferDecline, IdleOfferRefusal) is { } idle)
            yield return (NoticeCatalog.NotifyOffer(idle.Kind), IdleOfferCard);
        if (DrawNotifyOffer(OfferPlace.History, VerdictsOfferCard, VerdictsOfferText, VerdictsOfferAccept, VerdictsOfferDecline, VerdictsOfferRefusal) is { } verdicts)
            yield return (NoticeCatalog.NotifyOffer(verdicts.Kind), VerdictsOfferCard);
        if (ViewModel.GrantVoidCards.Count > 0) yield return (NoticeCatalog.GrantVoids, VoidCards);
        if (ViewModel.ArmingRewordingCards.Count > 0) yield return (NoticeCatalog.ArmingRewordings, RewordingCards);
        if (ViewModel.HasGateHeldBanner) yield return (NoticeCatalog.GateHeld, GateHeldCard);
        if (ViewModel.HasWitnessBanner) yield return (NoticeCatalog.WitnessCapacity, WitnessCard);
        if (ViewModel.HasHealthBanner) yield return (NoticeCatalog.Health, HealthCard);
        if (ViewModel.HasUndo) yield return (NoticeCatalog.Undo(ViewModel.UndoEntryIds), UndoCard);
        if (ViewModel.HasPrivateInferenceOffer) yield return (NoticeCatalog.PrivateAIOffer, PrivateAIOfferCard);
        if (ViewModel.HasNotice) yield return (NoticeCatalog.ActionNotice, ActionNoticeCard);
        foreach ((NoticeKind Kind, FrameworkElement Card) transfer in TransferNotices()) yield return transfer;
    }

    private static IEnumerable<FrameworkElement> AllCards(MainWindow w) => new FrameworkElement[]
    {
        w.UpdateCard, w.LegacyNoticeCard, w.LegacyOfferCard, w.FirstContributionCard, w.ArmingOfferCard,
        w.IdleOfferCard, w.VerdictsOfferCard,
        w.RewordingCards, w.VoidCards, w.GateHeldCard, w.WitnessCard, w.HealthCard, w.UndoCard,
        w.PrivateAIOfferCard, w.ActionNoticeCard, w._transferNotice,
    };

    /// <summary>
    /// Shows the front card of this place's stack and the plates behind it;
    /// every other card collapsed (NoticeCatalog, NoticeStack), except the
    /// card that has just left the front, which fades where it is on the
    /// stack's spring while the new one comes in (NoticeMotion).
    /// </summary>
    private void RefreshNotices()
    {
        if (NoticeStackHost is null)
        {
            return;
        }

        var present = PresentNotices().ToList();
        var elements = present.ToDictionary(p => p.Kind.Id, p => p.Card, StringComparer.Ordinal);
        IReadOnlyList<NoticeKind> shown = NoticeCatalog.Shown(NoticeMonitorPlace(), present.Select(p => p.Kind), _closedNotices);
        string[] ids = shown.Select(card => card.Id).ToArray();
        NoticeKind? front = shown.Count == 0 ? null : shown[^1];
        FrameworkElement? previousCard = _frontCard;
        string? previousFront = _frontNotice?.Id;
        FrameworkElement? frontCard = front is null ? null : elements[front.Id];
        bool frontChanged = front?.Id != _frontNotice?.Id;
        NoticeChange change = NoticeMotion.Plan(
            _frontNotice?.Id, front?.Id, _seenNotices, _uiSettings.AnimationsEnabled && _clockGate.MayTick);
        _seenNotices = NoticeStack.SeenAfter(_seenNotices, ids);
        if (frontChanged)
        {
            // A fade still under way from an earlier change ends now.
            FinishOutgoing();
        }

        foreach (FrameworkElement card in AllCards(this))
        {
            if (card != frontCard && card != _outgoingCard)
            {
                card.Visibility = Visibility.Collapsed;
            }
        }

        _frontNotice = front;
        _frontCard = frontCard;
        if (front is null || frontCard is null)
        {
            // W9: an armed offer leaving last fades the stack (MainWindow.Arming.cs).
            if (!BeginArmingStackExit(previousFront, previousCard))
            {
                NoticeStackHost.Visibility = Visibility.Collapsed;
            }

            UpdateNoticeCover();
            return;
        }

        EndArmingStackExit();
        ShowTransferNotice(front);
        frontCard.Visibility = Visibility.Visible;
        Canvas.SetZIndex(frontCard, 1);
        if (frontChanged)
        {
            ResetMotion(frontCard);
            // The same element under a new id (a second approval's undo) has
            // nothing to fade out: it is the card coming in.
            if (change.Outgoing is not null && previousCard is not null && previousCard != frontCard)
            {
                FadeOut(previousCard);
            }

            switch (change.Entrance)
            {
                case NoticeEntrance.Slide:
                    Arrive(frontCard);
                    break;
                case NoticeEntrance.Fade:
                    Animate(frontCard, "Opacity", NoticeMotion.FadeIn, null);
                    break;
            }
        }

        NoticeStackHost.Visibility = Visibility.Visible;

        // The X: none for a card that goes only with its cause.
        NoticeClose.Visibility = front.Close == NoticeRule.None ? Visibility.Collapsed : Visibility.Visible;
        string closeName = NoticeCatalog.CloseWordFor(front) switch
        {
            CloseWord.Decline => ViewModel.PrivateInferenceOfferDecline,
            CloseWord.LegacyDismiss => ViewModel.LegacyOffer.Dismiss,
            CloseWord.StillSends => MonitorWords.CloseNoticeStillSends,
            CloseWord.Dismiss => MonitorWords.Dismiss,
            _ => MonitorWords.Close,
        };
        AutomationProperties.SetName(NoticeClose, closeName);
        ToolTipService.SetToolTip(NoticeClose, closeName);

        LayoutPlates(ids);
        UpdateNoticeCover();
    }

    private NoticePlace NoticeMonitorPlace() => MonitorNavigation.Place(_at);

    private void OnNoticeFrontSizeChanged(object sender, SizeChangedEventArgs e) => RefreshPlatesOnly();

    private void RefreshPlatesOnly()
    {
        var present = PresentNotices().Select(p => p.Kind);
        LayoutPlates(NoticeCatalog.Shown(NoticeMonitorPlace(), present, _closedNotices).Select(card => card.Id).ToArray());
        UpdateNoticeCover();
    }

    /// <summary>The plates behind the front card, its size, peeking below it.</summary>
    private void LayoutPlates(IReadOnlyList<string> ids)
    {
        IReadOnlyList<NoticePlate> plates = NoticeStack.Plates(ids, StackAnchor.Top);
        Border[] borders = { NoticePlate1, NoticePlate2 };
        double width = NoticeFront.ActualWidth;
        double height = NoticeFront.ActualHeight;
        for (int i = 0; i < borders.Length; i++)
        {
            Border plate = borders[i];
            if (i >= plates.Count || height <= 0)
            {
                plate.Visibility = Visibility.Collapsed;
                continue;
            }

            NoticePlate p = plates[i];
            plate.Height = height;
            plate.Opacity = p.Opacity;
            plate.RenderTransform = new CompositeTransform
            {
                ScaleX = p.ScaleX,
                CenterX = width / 2,
                TranslateY = p.OffsetY,
            };
            plate.Visibility = Visibility.Visible;
        }

        NoticeStackHost.Padding = new Thickness(0, 0, 0, NoticeStack.PlateRoom(ids));
    }

    /// <summary>
    /// A new card slides in from the top over the one it covers and fades
    /// in, on the Mac's spring (response 0.36 s, damping 0.86;
    /// PopoverNotice.swift:238, <c>.move(edge: .top)</c> with
    /// <c>.opacity</c>), sampled from <see cref="NoticeMotion"/>.
    /// </summary>
    private void Arrive(FrameworkElement card)
    {
        double height = card.ActualHeight > 0 ? card.ActualHeight : NoticeFront.ActualHeight;
        ElementCompositionPreview.SetIsTranslationEnabled(card, true);
        Animate(card, "Translation.Y", t => NoticeMotion.ArrivalOffset(StackAnchor.Top, height, t), null);
        Animate(card, "Opacity", NoticeMotion.FadeIn, null);
    }

    /// <summary>
    /// The card that left the front stays where it is, under the new one, and
    /// fades on the same spring (PopoverNotice.swift:247 <c>removal: .opacity</c>);
    /// then it is collapsed. It takes no input while it goes.
    /// </summary>
    private void FadeOut(FrameworkElement card)
    {
        _outgoingCard = card;
        card.Visibility = Visibility.Visible;
        card.IsHitTestVisible = false;
        Canvas.SetZIndex(card, 0);
        // An armed offer leaves on its own spring (ArmingOfferMotion.exit,
        // ArmingOfferMotion.swift:35-38); every other card on the stack's.
        bool armedExit = card == ArmingOfferCard && ArmingExitPending();
        Animate(card, "Opacity", armedExit ? ArmingOfferMotion.ExitOpacity : NoticeMotion.FadeOut, () =>
        {
            if (_outgoingCard == card)
            {
                FinishOutgoing();
            }
        }, armedExit ? ArmingOfferMotion.ExitSettling : NoticeMotion.SpringSettling);
    }

    /// <summary>Ends the outgoing card's fade: collapsed, whole again for its next turn in front.</summary>
    private void FinishOutgoing()
    {
        if (_outgoingCard is not FrameworkElement card)
        {
            return;
        }

        _outgoingCard = null;
        ResetMotion(card);
        card.IsHitTestVisible = true;
        if (card != _frontCard)
        {
            card.Visibility = Visibility.Collapsed;
        }
    }

    /// <summary>
    /// Every notice motion at its end state: the front card in place and
    /// whole, the outgoing card gone. For hiding the window mid-motion
    /// (checklist P1).
    /// </summary>
    private void FinishNoticeMotion()
    {
        FinishOutgoing();
        if (_frontCard is FrameworkElement front)
        {
            ResetMotion(front);
        }
    }

    /// <summary>Stops a card's motion and puts it at rest: opaque, in its place.</summary>
    private static void ResetMotion(FrameworkElement card)
    {
        // A card that never slid has no Translation property, and stopping
        // an animation on a property that does not exist throws ("The
        // specified property was not found"; box, 2026-11-19: every launch
        // died here in RefreshNotices). Give it the property first, at rest.
        ElementCompositionPreview.SetIsTranslationEnabled(card, true);
        Visual visual = ElementCompositionPreview.GetElementVisual(card);
        visual.Properties.InsertVector3("Translation", System.Numerics.Vector3.Zero);
        visual.StopAnimation("Opacity");
        visual.StopAnimation("Translation.Y");
        visual.Opacity = 1;
        visual.Properties.InsertVector3("Translation", System.Numerics.Vector3.Zero);
    }

    /// <summary>
    /// Runs <paramref name="curve"/> on one of a card's composition
    /// properties over the spring's settling time, as key frames sampled
    /// from it 60 times a second; the compositor draws it at the display's
    /// rate. <paramref name="completed"/> runs when it ends or is stopped.
    /// </summary>
    private static void Animate(
        FrameworkElement card, string property, Func<double, double> curve, Action? completed,
        double settling = NoticeMotion.SpringSettling)
    {
        Visual visual = ElementCompositionPreview.GetElementVisual(card);
        Compositor compositor = visual.Compositor;
        ScalarKeyFrameAnimation animation = compositor.CreateScalarKeyFrameAnimation();
        CompositionEasingFunction linear = compositor.CreateLinearEasingFunction();
        foreach ((double fraction, double value) in MonitorMotion.KeyFrames(curve, settling))
        {
            animation.InsertKeyFrame((float)fraction, (float)value, linear);
        }

        animation.Duration = TimeSpan.FromSeconds(settling);
        CompositionScopedBatch batch = compositor.CreateScopedBatch(CompositionBatchTypes.Animation);
        visual.StartAnimation(property, animation);
        batch.End();
        if (completed is not null)
        {
            batch.Completed += (_, _) => completed();
        }
    }

    /// <summary>What the front card's X does, by the card's rule.</summary>
    private async void OnNoticeCloseClick(object sender, RoutedEventArgs e)
    {
        if (_frontNotice is not NoticeKind front)
        {
            return;
        }

        switch (front.Id)
        {
            case string id when NoticeCatalog.IsUndo(id):
                OnLetItSend(sender, e);
                break;
            case "action-notice":
                ViewModel.ClearNotice();
                break;
            case "legacy-notice":
                OnAcknowledgeLegacyMigration(sender, e);
                break;
            case "legacy-offer":
                ViewModel.LegacyOffer.DismissCard();
                break;
            case "private-ai-offer":
                OnDeclinePrivateInference(sender, e);
                break;
            case string id when NoticeCatalog.IsTransfer(id):
                _map?.CloseTransfer(NoticeCatalog.TransferId(id));
                break;
            default:
                _closedNotices.Add(front.Id);
                break;
        }

        await System.Threading.Tasks.Task.Yield();
        RefreshNotices();
    }
}

/// <summary>The N mark as a XAML geometry, from <see cref="NearMarkPath.Unit"/>.</summary>
internal static class NearMarkGeometry
{
    public static Geometry Build()
    {
        var geometry = new PathGeometry();
        PathFigure? figure = null;
        foreach (PathStep s in NearMarkPath.Unit)
        {
            Windows.Foundation.Point P(double x, double y) => new(x, y);
            switch (s.Kind)
            {
                case PathStepKind.Move:
                    figure = new PathFigure { StartPoint = P(s.X, s.Y), IsClosed = false, IsFilled = true };
                    geometry.Figures.Add(figure);
                    break;
                case PathStepKind.Line:
                    figure?.Segments.Add(new LineSegment { Point = P(s.X, s.Y) });
                    break;
                case PathStepKind.Cubic:
                    figure?.Segments.Add(new BezierSegment { Point1 = P(s.X1, s.Y1), Point2 = P(s.X2, s.Y2), Point3 = P(s.X, s.Y) });
                    break;
                case PathStepKind.Close:
                    if (figure is not null)
                    {
                        figure.IsClosed = true;
                    }

                    break;
            }
        }

        return geometry;
    }
}

/// <summary>
/// The window's minimum size through WM_GETMINMAXINFO, by subclassing the
/// window procedure (comctl32 SetWindowSubclass).
/// </summary>
internal static class WindowMinimumSize
{
    private const uint WM_GETMINMAXINFO = 0x0024;
    private const uint WM_POWERBROADCAST = 0x0218;
    private const uint WM_ENTERSIZEMOVE = 0x0231;
    private const int PBT_APMRESUMEAUTOMATIC = 0x0012;

    /// <summary>
    /// The machine woke (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC), on the
    /// window's thread: the window asks for its feature flags again, as the
    /// Mac does on <c>didWakeNotification</c> (AppModel.swift:1808).
    /// </summary>
    public static event Action? Resumed;

    /// <summary>
    /// A person began moving or resizing the window (WM_ENTERSIZEMOVE), before
    /// any frame changes: split view ends here, so a drag narrower than a
    /// relaxed minimum meets the normal one.
    /// </summary>
    public static event Action<IntPtr>? SizeMoveStarted;
    private static readonly Dictionary<IntPtr, (int Width, int Height)> Minimums = new();
    private static readonly Dictionary<IntPtr, int> TiledWidths = new();
    private static readonly SubclassProc Proc = WndProc;
    private static readonly HashSet<IntPtr> Installed = new();

    private delegate IntPtr SubclassProc(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data);

    [DllImport("comctl32.dll", SetLastError = true)]
    private static extern bool SetWindowSubclass(IntPtr hwnd, SubclassProc proc, UIntPtr id, UIntPtr data);

    [DllImport("comctl32.dll")]
    private static extern IntPtr DefSubclassProc(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    private struct Point
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MinMaxInfo
    {
        public Point Reserved;
        public Point MaxSize;
        public Point MaxPosition;
        public Point MinTrackSize;
        public Point MaxTrackSize;
    }

    public static void Set(IntPtr hwnd, int width, int height)
    {
        Minimums[hwnd] = (width, height);
        Watch(hwnd);
    }

    /// <summary>
    /// Split view placed <paramref name="hwnd"/> <paramref name="outerWidth"/>
    /// wide: until <see cref="Untile"/>, its minimum width is no more than that
    /// (<see cref="SplitViewGeometry.MinimumTrackWidth"/>).
    /// </summary>
    public static void Tile(IntPtr hwnd, int outerWidth)
    {
        TiledWidths[hwnd] = outerWidth;
        Watch(hwnd);
    }

    /// <summary>
    /// Split view ended: the normal minimum applies again from the next
    /// resize. The window is not resized now, so it does not jump.
    /// </summary>
    public static void Untile(IntPtr hwnd) => TiledWidths.Remove(hwnd);

    /// <summary>Hears <see cref="Resumed"/> on <paramref name="hwnd"/>, with no minimum size yet.</summary>
    public static void Watch(IntPtr hwnd)
    {
        if (Installed.Add(hwnd))
        {
            SetWindowSubclass(hwnd, Proc, (UIntPtr)1, UIntPtr.Zero);
        }
    }

    private static IntPtr WndProc(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam, UIntPtr id, UIntPtr data)
    {
        if (msg == WM_GETMINMAXINFO && Minimums.TryGetValue(hwnd, out (int Width, int Height) minimum))
        {
            var info = Marshal.PtrToStructure<MinMaxInfo>(lParam);
            info.MinTrackSize.X = SplitViewGeometry.MinimumTrackWidth(
                minimum.Width, TiledWidths.TryGetValue(hwnd, out int tiled) ? tiled : null);
            info.MinTrackSize.Y = minimum.Height;
            Marshal.StructureToPtr(info, lParam, false);
            return IntPtr.Zero;
        }

        if (msg == WM_ENTERSIZEMOVE)
        {
            SizeMoveStarted?.Invoke(hwnd);
        }

        if (msg == WM_POWERBROADCAST && (int)wParam == PBT_APMRESUMEAUTOMATIC)
        {
            Resumed?.Invoke();
        }

        return DefSubclassProc(hwnd, msg, wParam, lParam);
    }
}
