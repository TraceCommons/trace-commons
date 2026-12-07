using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using TraceCommons.Interop;
using TraceCommons.Interop.Generated;
using TraceCommons.Interop.Shell;
using Windows.UI;
using Windows.UI.ViewManagement;
using TraceCommons.App.Look;

namespace TraceCommons.App;

/// <summary>
/// The edge rail (W13; the Mac's <c>EdgeRailController</c> and
/// <c>EdgeRailView</c>, Views/EdgeRail/): off until turned on in Settings.
/// Closed, a 4 by 240 zone with its 3 by 72 handle on the primary screen's
/// right edge; with the pointer on it, a 484 by 680 rail slides in from the
/// trailing edge: a peek of the hovered tab beside a column of icons, the
/// tabs' and then the app's N. It closes 300 ms after the pointer leaves.
/// </summary>
/// <remarks>
/// Hover never takes the keyboard; a click inside does, and it is given back
/// as the close starts (<see cref="EdgeRailHover"/>). The window is a tool
/// window, out of Alt-Tab and the taskbar, never matched by its title
/// (<see cref="ToolWindows"/>).
/// </remarks>
internal sealed class EdgeRailWindow : Window
{
    private readonly IntPtr _hwnd;
    private readonly EdgeRailHover _hover = new();
    private readonly DispatcherQueueTimer _closeTimer;
    private readonly Grid _root = new() { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    private Rectangle? _handle;
    private Microsoft.UI.Xaml.Shapes.Path? _mark;
    private readonly Grid _closed = new();
    private readonly Grid _open = new();
    private readonly TranslateTransform _slide = new();
    private readonly Stopwatch _slideClock = new();
    private readonly StackPanel _peek = new() { Spacing = HomeTrayInks.Measures.CardGap };
    private readonly Func<IReadOnlyList<HomeTile>> _privateAITiles;
    private readonly Func<IReadOnlyList<HomeTile>> _tracesTiles;
    private readonly SubscriptionUsageModel _subscriptions;
    private readonly Action<MonitorTab?> _openApp;
    private readonly Action _openSettings;
    private readonly DispatcherQueueTimer _usageClock;
    private CancellationTokenSource? _usageObserve;
    private bool _sliding;
    private bool _slidingOpen;
    private readonly EdgeRailFocus _focus;
    private readonly IDisposable _foreground;
    private IntPtr _handBack;
    private MonitorTab _peekTab = MonitorTab.Inference;

    public EdgeRailWindow(Func<IReadOnlyList<HomeTile>> privateAITiles, Func<IReadOnlyList<HomeTile>> tracesTiles, SubscriptionUsageModel subscriptions, Action<MonitorTab?> openApp, Action openSettings)
    {
        _openSettings = openSettings;
        _privateAITiles = privateAITiles;
        _tracesTiles = tracesTiles;
        _subscriptions = subscriptions;
        _openApp = openApp;
        Title = WindowTitles.EdgeRail;
        _hwnd = ToolWindows.Prepare(this, OnWindowMessage, transparent: true);

        // The window the keyboard goes back to is the last one other than
        // the rail in the foreground, followed as it changes: a press on the
        // zone activates the rail before any handler here runs (M2).
        _focus = new EdgeRailFocus(_hwnd);
        _focus.Foreground(ToolWindows.Foreground());
        _foreground = ToolWindows.WatchForeground(_focus.Foreground);
        Closed += (_, _) => _foreground.Dispose();

        _closeTimer = DispatcherQueue.GetForCurrentThread().CreateTimer();
        _closeTimer.Interval = TimeSpan.FromMilliseconds(50);
        _closeTimer.Tick += (_, _) => Step(_hover.Tick(DateTimeOffset.UtcNow));
        _usageClock = DispatcherQueue.GetForCurrentThread().CreateTimer();
        _usageClock.Interval = TimeSpan.FromSeconds(60);
        _usageClock.Tick += (_, _) =>
        {
            if (!_windowClosed && _hover.Open && _peekTab == MonitorTab.Insights)
            {
                ShowPeek(MonitorTab.Insights);
            }
        };
        _subscriptions.Changed += OnSubscriptionsChanged;
        _rootLatch = new WindowRootLatch<XamlRoot>(() => Content?.XamlRoot);

        // A slide, the hover timer and queued placement can outlast the
        // window, where reading its members throws and ends the process.
        Closed += (_, _) =>
        {
            _windowClosed = true;
            _rootLatch.MarkClosed();
            _closeTimer.Stop();
            _usageClock.Stop();
            _subscriptions.Changed -= OnSubscriptionsChanged;
            SyncUsageObservation();
            if (_sliding)
            {
                _sliding = false;
                CompositionTarget.Rendering -= OnSlideFrame;
            }
        };

        BuildClosed();
        BuildOpen();
        // The handle and the mark pick their own colours: again on a change
        // of theme or high contrast while the rail lives.
        ThemeBrushes.Changed += OnThemeChanged;
        Closed += (_, _) => ThemeBrushes.Changed -= OnThemeChanged;
        _root.Children.Add(_closed);
        _root.Children.Add(_open);
        _open.Visibility = Visibility.Collapsed;
        // An enter counts only with the system cursor on the window: WinUI
        // can report one from a stale position as the window resizes.
        _root.PointerEntered += (_, _) => Step(_hover.PointerEntered(ToolWindows.CursorInside(_hwnd)));
        _root.PointerExited += (_, _) =>
        {
            _hover.PointerExited(DateTimeOffset.UtcNow, ToolWindows.CursorInside(_hwnd));
            if (_hover.CloseAt is not null)
            {
                _closeTimer.Start();
            }
        };
        // A move on the closed zone opens it too: WinUI sends no new enter
        // while it still counts the pointer inside after the rail shrank
        // under it (tc-win-az10).
        _root.PointerMoved += (_, _) =>
        {
            if (!_hover.Open)
            {
                Step(_hover.PointerEntered(ToolWindows.CursorInside(_hwnd)));
            }
        };
        _root.PointerPressed += (_, _) =>
        {
            if (_hover.HoldsKeyboard)
            {
                return;
            }

            // WinUI focuses its input site on the press, which activates the
            // rail before this handler runs; the foreground trail still names
            // the window before it (tc-win-az5: the rail handed the keyboard
            // to 0x0). A press on the closed zone opens the rail (a touch or
            // pen tap has no hover; tc-win-az10: a click after Escape
            // activated the 4 px zone and opened nothing).
            _focus.Opening(ToolWindows.Foreground());
            Step(_hover.Pressed());
            ToolWindows.TakeKeyboard(_hwnd);

            // A click on the card or the zone focuses nothing, and with
            // nothing focused Escape never reaches the rail (tc-win-az5: the
            // rail stayed open). The first control takes focus without a
            // ring, as a pointer click gives it.
            ToolWindows.FocusFirst(_open, FocusState.Pointer, () => _hover.HoldsKeyboard);
        };
        _root.KeyDown += (_, e) =>
        {
            if (e.Key == Windows.System.VirtualKey.Escape)
            {
                Step(_hover.CloseNow());
                e.Handled = true;
            }
        };
        AutomationProperties.SetName(_root, MonitorShellCopy.Section("edge_rail", "rail_label"));
        Content = _root;
        // The root still receives hover across the gap between the two panes.
        ToolWindows.ClearBackdrop(this);
        Place(open: false);
    }

    /// <summary>A display arriving, leaving or changing, a DPI change, or the work area moving: the rail is placed again (EdgeRailController.swift:67).</summary>
    private void OnWindowMessage(uint message, long wParam)
    {
        if (EdgeRailReplace.After(message, wParam))
        {
            DispatcherQueue.TryEnqueue(() => Place(_hover.Open));
        }
    }

    /// <summary>Puts the window on the primary screen's right edge at the size the state needs (EdgeRailController.swift:102-106).</summary>
    private void Place(bool open)
    {
        if (_windowClosed)
        {
            return;
        }

        (double scale, (int X, int Y, int Width, int Height) work) = ToolWindows.Primary();
        ToolWindows.PlaceAndShow(this, EdgeRailGeometry.FramePixels(open, work, scale));
    }

    private void Step(EdgeRailStep step)
    {
        switch (step)
        {
            case EdgeRailStep.GrowThenOpen:
                _focus.Opening(ToolWindows.Foreground());

                // The window grows before the rail draws open into it
                // (EdgeRailController.swift:142-147).
                Place(open: true);
                ShowPeek(_peekTab);
                _closed.Visibility = Visibility.Collapsed;
                _open.Visibility = Visibility.Visible;
                StartSlide(opening: true);
                SyncUsageObservation();
                break;
            case EdgeRailStep.CloseThenShrink:
                _closeTimer.Stop();

                // The keyboard goes back as the close starts (checklist M2),
                // and again once the rail has gone if it came back: the focused
                // control collapsing moves XAML focus inside the rail, which
                // activated it again (tc-win-az5).
                ToolWindows.ReleaseKeyboard(_hwnd);
                _handBack = _focus.HandBack();
                ToolWindows.ReturnFocus(_handBack);
                StartSlide(opening: false);
                SyncUsageObservation();
                break;
        }

        // The timer runs only while a close is pending (checklist O3).
        if (_hover.CloseAt is null)
        {
            _closeTimer.Stop();
        }
    }

    /// <summary>The slide: from the trailing edge with a fade over 0.25 s on the token curve; under reduce motion it opens and closes at once, as the Mac's nil animation does (EdgeRailView.swift:82).</summary>
    private void StartSlide(bool opening)
    {
        _slidingOpen = opening;
        _slideClock.Restart();
        if (!_sliding)
        {
            _sliding = true;
            CompositionTarget.Rendering += OnSlideFrame;
        }

        OnSlideFrame(null, EventArgs.Empty);
    }

    private readonly FocusFramePace<XamlRoot> _slideFramePace = new(WindowClocks.Windows);
    private readonly WindowRootLatch<XamlRoot> _rootLatch;
    private bool _windowClosed;

    private void OnSlideFrame(object? sender, object e)
    {
        // The window's frame rule (FocusFrameRule): at most 15 a second while unfocused.
        if (_slideFramePace.Skips(_rootLatch.WhileOpen(), GlassClock.Now))
        {
            return;
        }

        bool reduce = !SystemSettingWatch.AnimationsEnabled;
        (double offset, double opacity, bool done) = reduce && !_slidingOpen
            ? (0, 0, true)
            : EdgeRailHover.Slide(_slidingOpen, reduce ? EdgeRailHover.SlideSeconds : _slideClock.Elapsed.TotalSeconds, reduce);
        _slide.X = offset * EdgeRailGeometry.OpenWidth;
        _open.Opacity = opacity;
        if (!done)
        {
            return;
        }

        _sliding = false;
        CompositionTarget.Rendering -= OnSlideFrame;
        if (!_slidingOpen)
        {
            // Shrinks only once the rail has gone (EdgeRailController.swift:148-155).
            _open.Visibility = Visibility.Collapsed;
            _closed.Visibility = Visibility.Visible;
            Place(open: false);

            // After the layout pass that moves XAML focus off the collapsed
            // controls: that move activated the rail again when the keyboard
            // went back any sooner.
            IntPtr returnTo = _handBack;
            _handBack = IntPtr.Zero;

            // A cursor already off the shrunk zone ends the wait after Escape,
            // so the next real hover opens the rail.
            if (!ToolWindows.CursorInside(_hwnd))
            {
                _hover.CursorAway();
            }

            DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
            {
                if (ToolWindows.Foreground() == _hwnd)
                {
                    ToolWindows.ReturnFocus(returnTo);
                }
            });
        }
    }

    private void BuildClosed()
    {
        _handle = new Rectangle
        {
            Width = EdgeRailGeometry.HandleWidth,
            Height = EdgeRailGeometry.HandleHeight,
            RadiusX = EdgeRailGeometry.HandleWidth / 2 + 0.5,
            RadiusY = EdgeRailGeometry.HandleWidth / 2 + 0.5,
            HorizontalAlignment = HorizontalAlignment.Right,
            VerticalAlignment = VerticalAlignment.Center,
        };
        _closed.Children.Add(_handle);
        TintMarks();
        AutomationProperties.SetName(_closed, MonitorShellCopy.Section("edge_rail", "handle_label"));
    }

    private void BuildOpen()
    {
        _open.RenderTransform = _slide;
        _open.Padding = new Thickness(EdgeRailGeometry.ShadowRoom, 0, EdgeRailGeometry.Inset, 0);
        _open.ColumnSpacing = EdgeRailGeometry.Gap;
        _open.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(EdgeRailGeometry.PeekWidth) });
        _open.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(EdgeRailGeometry.RailWidth) });

        var peekCard = new Border
        {
            Padding = new Thickness(HomeTrayInks.Measures.PanePadding),
            CornerRadius = new CornerRadius(HomeTrayInks.Measures.CardRadius),
            Child = _peek,
            VerticalAlignment = VerticalAlignment.Center,
        };
        ThemeBrushes.Bind(peekCard, Border.BackgroundProperty, "TcSurfaceCardBrush");
        _open.Children.Add(peekCard);

        var icons = new StackPanel
        {
            Spacing = HomeTrayInks.Measures.S1,
            Padding = new Thickness(0, HomeTrayInks.Measures.S3, 0, HomeTrayInks.Measures.S3),
            VerticalAlignment = VerticalAlignment.Center,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        icons.Children.Add(Tile(MonitorTab.Inference, new FontIcon { Glyph = "", FontSize = 17 }));
        icons.Children.Add(Tile(MonitorTab.Traces, TraceNodes()));
        icons.Children.Add(Tile(MonitorTab.Insights, new FontIcon { Glyph = "\uE9D2", FontSize = 17 }));
        var rule = new Rectangle
        {
            Width = EdgeRailGeometry.RuleWidth,
            Height = 1,
            Margin = new Thickness(0, HomeTrayInks.Measures.S2, 0, HomeTrayInks.Measures.S2),
        };
        ThemeBrushes.Bind(rule, Shape.FillProperty, "TcHairlineBrush");
        icons.Children.Add(rule);
        _mark = Mark(20);
        TintMarks();
        var app = new Button { Width = EdgeRailGeometry.Tile, Height = EdgeRailGeometry.Tile, Content = _mark };
        string openApp = MonitorShellCopy.Section("edge_rail", "open_app");
        AutomationProperties.SetName(app, openApp);
        ToolTipService.SetToolTip(app, openApp);
        app.Click += (_, _) =>
        {
            Step(_hover.CloseNow());
            _openApp(null);
        };
        icons.Children.Add(app);
        var iconPane = new Border
        {
            Child = icons,
            CornerRadius = new CornerRadius(HomeTrayInks.Measures.CardRadius),
            VerticalAlignment = VerticalAlignment.Center,
        };
        ThemeBrushes.Bind(iconPane, Border.BackgroundProperty, "TcGlassPaneBrush");
        Grid.SetColumn(iconPane, 1);
        _open.Children.Add(iconPane);
    }

    /// <summary>One icon: hovering or clicking shows its peek (EdgeRailView.swift:136-160).</summary>
    private Button Tile(MonitorTab tab, UIElement glyph)
    {
        var button = new Button { Width = EdgeRailGeometry.Tile, Height = EdgeRailGeometry.Tile, Content = glyph };
        string name = MonitorWords.TabTitle(tab);
        AutomationProperties.SetName(button, name);
        ToolTipService.SetToolTip(button, name);
        button.PointerEntered += (_, _) => ShowPeek(tab);
        button.Click += (_, _) => ShowPeek(tab);
        return button;
    }

    /// <summary>
    /// The hovered icon's peek: its tab's name, the Settings button, and its
    /// figures as Home's tiles draw them. The Mac's peek also holds the
    /// folder list, the shared and kept graph, the tool buttons and a small
    /// Private AI map (EdgeRailView.swift:236-280); those surfaces are other
    /// slices' and are listed as not ported in W13.
    /// </summary>
    private void ShowPeek(MonitorTab tab)
    {
        _peekTab = tab;
        SyncUsageObservation();
        _peek.Children.Clear();
        var header = new Grid();
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        header.Children.Add(new TextBlock { Text = MonitorWords.TabTitle(tab), Style = (Style)Application.Current.Resources["TcTitleCardTextStyle"] });
        var settings = new Button { Content = new FontIcon { Glyph = "", FontSize = 14 } };
        AutomationProperties.SetName(settings, MonitorWords.SettingsTitle);
        ToolTipService.SetToolTip(settings, MonitorWords.SettingsTitle);
        settings.Click += (_, _) =>
        {
            Step(_hover.CloseNow());
            _openSettings();
        };
        Grid.SetColumn(settings, 1);
        header.Children.Add(settings);
        _peek.Children.Add(header);
        if (tab == MonitorTab.Insights)
        {
            BuildUsagePeek();
            return;
        }

        foreach (HomeTile tile in tab == MonitorTab.Inference ? _privateAITiles() : _tracesTiles())
        {
            var stack = new StackPanel { Spacing = HomeTrayInks.Measures.S2 };
            stack.Children.Add(new TextBlock { Text = tile.Label, Style = (Style)Application.Current.Resources["TcEyebrowTextStyle"] });
            stack.Children.Add(new TextBlock { Text = tile.Value, Style = (Style)Application.Current.Resources["TcMetricValueTextStyle"] });
            _peek.Children.Add(stack);
        }
    }

    private void OnThemeChanged()
    {
        TintMarks();
        if (!_windowClosed && _hover.Open)
        {
            ShowPeek(_peekTab);
        }
    }

    private void OnSubscriptionsChanged() => DispatcherQueue.TryEnqueue(() =>
    {
        if (!_windowClosed && _hover.Open && _peekTab == MonitorTab.Insights)
        {
            ShowPeek(MonitorTab.Insights);
        }
    });

    private void SyncUsageObservation()
    {
        bool active = !_windowClosed && _hover.Open && _peekTab == MonitorTab.Insights;
        if (active)
        {
            _usageClock.Start();
            if (_usageObserve is null)
            {
                var cts = new CancellationTokenSource();
                _usageObserve = cts;
                _ = ObserveUsageAsync(cts.Token);
            }
        }
        else
        {
            _usageClock.Stop();
            if (_usageObserve is not null)
            {
                _usageObserve.Cancel();
                _usageObserve.Dispose();
                _usageObserve = null;
            }
        }
    }

    private async Task ObserveUsageAsync(CancellationToken cancellation)
    {
        try
        {
            await _subscriptions.ObserveAsync(readOnOpen: true, cancellation);
        }
        catch (OperationCanceledException)
        {
        }
    }

    private void BuildUsagePeek()
    {
        static string Text(string key) => InsightsSettingsWords.Text(key);
        IReadOnlyList<InsightsLimitsRows.Row> logins = InsightsLimitsRows.Rows(_subscriptions.SupportedProviders, DateTimeOffset.Now, Text);
        if (logins.Count > 0 && !_subscriptions.IsRefreshing)
        {
            _peek.Children.Add(PeekCaption(Text("analytics_subscriptions_refresh_hint")));
        }

        if (_subscriptions.FailureKey is { } failure && logins.Count > 0)
        {
            TextBlock error = PeekCaption(Text(failure));
            error.Foreground = ThemeBrushes.Get("TcStatusOutsideTextBrush");
            _peek.Children.Add(error);
        }

        if (logins.Count == 0)
        {
            TextBlock caption = PeekCaption(_subscriptions.FailureKey is { } key ? Text(key) : Text("analytics_subscriptions_empty"));
            if (_subscriptions.FailureKey is not null)
            {
                caption.Foreground = ThemeBrushes.Get("TcStatusOutsideTextBrush");
            }

            _peek.Children.Add(new Border
            {
                Background = ThemeBrushes.Get("TcSurfaceInsetBrush"),
                BorderBrush = ThemeBrushes.Get("TcHairlineBrush"),
                BorderThickness = new Thickness(1),
                CornerRadius = new CornerRadius(8),
                Padding = new Thickness(10),
                Child = caption,
            });
            return;
        }

        var cards = new StackPanel { Spacing = HomeTrayInks.Measures.CardGap };
        foreach (InsightsLimitsRows.Row row in logins)
        {
            cards.Children.Add(UsageLoginCard(row, Text));
        }

        _peek.Children.Add(new ScrollViewer
        {
            MaxHeight = 540,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Content = cards,
        });
    }

    private UIElement UsageLoginCard(InsightsLimitsRows.Row row, Func<string, string?> copy)
    {
        static string Text(Func<string, string?> words, string key) => words(key) ?? string.Empty;

        var panel = new StackPanel { Spacing = HomeTrayInks.Measures.S2 };
        var header = new Grid { ColumnSpacing = 8 };
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var title = new TextBlock
        {
            Text = row.Account,
            Style = (Style)Application.Current.Resources["TcBodyTextStyle"],
            FontWeight = FontWeights.SemiBold,
            TextWrapping = TextWrapping.Wrap,
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetHeadingLevel(title, Microsoft.UI.Xaml.Automation.Peers.AutomationHeadingLevel.Level4);
        header.Children.Add(title);

        string providerName = Text(copy, "analytics_subscriptions_provider_" + row.Provider);
        var refresh = new GlassRefreshButton
        {
            Content = MonitorShellCopy.Shell("settings_refresh"),
            IsRefreshing = _subscriptions.IsRefreshingLogin(row.Provider, row.LoginId),
            IsEnabled = _subscriptions.CanRefresh(row.Provider, row.LoginId),
            VerticalAlignment = VerticalAlignment.Top,
        };
        AutomationProperties.SetName(refresh, InsightsAnalyticsWords.Fill(
            Text(copy, "analytics_subscriptions_refresh_login_accessibility"),
            ("harness", providerName), ("login", row.LoginLabel)));
        string tipKey = row.Provider switch
        {
            "claude" => "analytics_subscriptions_claude_detail",
            "gemini" => "analytics_subscriptions_gemini_detail",
            _ => "analytics_subscriptions_codex_detail",
        };
        ToolTipService.SetToolTip(refresh, Text(copy, tipKey));
        refresh.Click += (_, _) => _ = _subscriptions.Refresh(row.Provider, row.LoginId);
        Grid.SetColumn(refresh, 1);
        header.Children.Add(refresh);
        panel.Children.Add(header);

        if (row.Headline is { } headline)
        {
            var lead = new TextBlock
            {
                Text = headline,
                Style = (Style)Application.Current.Resources["TcCaptionTextStyle"],
                FontWeight = FontWeights.SemiBold,
                TextWrapping = TextWrapping.Wrap,
            };
            if (row.PaceWarns) lead.Foreground = ThemeBrushes.Get("TcStatusOutsideTextBrush");
            panel.Children.Add(lead);
        }

        if (row.Session is { } session)
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_limits_session_left"), session));
            panel.Children.Add(UsageProgressBar(row.SessionPermille, row.PaceWarns));
        }

        if (row.SessionReset is { } sessionReset)
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_usage_session_resets"), sessionReset));
        }

        if (row.Weekly is { } weekly)
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_limits_weekly_left"), weekly));
            panel.Children.Add(UsageProgressBar(row.WeeklyPermille, row.PaceWarns));
        }

        if (row.WeeklyReset is { } weeklyReset)
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_usage_weekly_resets"), weeklyReset));
        }

        foreach (InsightsLimitsRows.ModelWindow modelWindow in row.ModelWindows)
        {
            panel.Children.Add(PeekUsageRow(modelWindow.Label, modelWindow.Remaining));
            panel.Children.Add(UsageProgressBar(modelWindow.RemainingPermille, (modelWindow.RemainingPermille ?? 1_000) <= 200));
            if (modelWindow.Reset is { } modelReset)
            {
                panel.Children.Add(PeekCaption(InsightsAnalyticsWords.Fill(
                    Text(copy, "analytics_subscriptions_resets"), ("time", modelReset))));
            }
        }

        if (row.Headline is null && (row.Session is not null || row.Weekly is not null || row.ModelWindows.Count > 0))
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_limits_pace"), row.Pace, row.PaceWarns));
        }

        if (row.Banked is { } banked)
        {
            panel.Children.Add(PeekUsageRow(Text(copy, "analytics_subscriptions_banked"), banked));
        }

        if (!row.Measured)
        {
            panel.Children.Add(PeekCaption(row.State ?? Text(copy, "analytics_limits_refresh_to_see")));
        }

        if (row.Freshness is { } freshness)
        {
            panel.Children.Add(PeekCaption(freshness));
        }

        return new Border
        {
            Background = ThemeBrushes.Get("TcSurfaceInsetBrush"),
            BorderBrush = ThemeBrushes.Get("TcHairlineBrush"),
            BorderThickness = new Thickness(1),
            CornerRadius = new CornerRadius(8),
            Padding = new Thickness(10),
            Child = panel,
        };
    }

    private static UIElement PeekUsageRow(string label, string value, bool warns = false)
    {
        var grid = new Grid { ColumnSpacing = 8 };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        grid.Children.Add(PeekCaption(label));
        var figure = new TextBlock
        {
            Text = value,
            Style = (Style)Application.Current.Resources["TcCaptionTextStyle"],
            FontWeight = FontWeights.SemiBold,
        };
        if (warns) figure.Foreground = ThemeBrushes.Get("TcStatusOutsideTextBrush");
        Grid.SetColumn(figure, 1);
        grid.Children.Add(figure);
        AutomationProperties.SetName(grid, label + ", " + value);
        return grid;
    }

    private static TextBlock PeekCaption(string text) => new()
    {
        Text = text,
        Style = (Style)Application.Current.Resources["TcCaptionTextStyle"],
        Foreground = ThemeBrushes.Get("TcInkSecondaryBrush"),
        TextWrapping = TextWrapping.Wrap,
    };

    private static UIElement UsageProgressBar(int? remainingPermille, bool warns)
    {
        var track = new Border
        {
            Height = 3,
            CornerRadius = new CornerRadius(1.5),
            Background = ThemeBrushes.Get("TcHairlineBrush"),
        };
        AutomationProperties.SetAccessibilityView(track, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        if (remainingPermille is int permille)
        {
            int clamped = Math.Clamp(permille, 0, 1_000);
            if (clamped > 0)
            {
                var fillGrid = new Grid();
                fillGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(clamped, GridUnitType.Star) });
                if (clamped < 1_000)
                {
                    fillGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1_000 - clamped, GridUnitType.Star) });
                }

                fillGrid.Children.Add(new Border
                {
                    CornerRadius = new CornerRadius(1.5),
                    Background = ThemeBrushes.Get(warns ? "TcStatusOutsideTextBrush" : "TcChartSeries1Brush"),
                });
                track.Child = fillGrid;
            }
        }

        return track;
    }

    private static bool ActualDark => ThemeBrushes.Key != "Light";

    /// <summary>Four nodes in a T (<c>GlassTraceNodesGlyph</c>, Logos/GlassTraceNodesGlyph.swift), 20 points.</summary>
    private static UIElement TraceNodes()
    {
        const double side = 20;
        var canvas = new Canvas { Width = side, Height = side };
        (double X, double Y)[] nodes = { (0.16, 0.3), (0.5, 0.3), (0.84, 0.3), (0.5, 0.84) };
        foreach ((int from, int to) in new[] { (0, 2), (1, 3) })
        {
            var line = new Line
            {
                X1 = nodes[from].X * side,
                Y1 = nodes[from].Y * side,
                X2 = nodes[to].X * side,
                Y2 = nodes[to].Y * side,
                StrokeThickness = 0.08 * side,
                StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round,
            };
            ThemeBrushes.Bind(line, Shape.StrokeProperty, "TcInkPrimaryBrush");
            canvas.Children.Add(line);
        }

        double r = 0.12 * side;
        foreach ((double x, double y) in nodes)
        {
            var dot = new Ellipse { Width = r * 2, Height = r * 2 };
            ThemeBrushes.Bind(dot, Shape.FillProperty, "TcInkPrimaryBrush");
            Canvas.SetLeft(dot, x * side - r);
            Canvas.SetTop(dot, y * side - r);
            canvas.Children.Add(dot);
        }

        AutomationProperties.SetAccessibilityView(canvas, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return canvas;
    }

    /// <summary>
    /// The handle's and the mark's colours: the Mac's fixed tints, or the
    /// ink under high contrast (checklist D2); set again on every change.
    /// </summary>
    private void TintMarks()
    {
        bool highContrast = SystemSettingWatch.HighContrast;
        if (_handle is not null)
        {
            _handle.Fill = highContrast
                ? ThemeBrushes.Get("TcInkPrimaryBrush")
                : new SolidColorBrush(Argb(ActualDark ? HomeTrayInks.Dark.EdgeRailHandle : HomeTrayInks.Light.EdgeRailHandle));
        }

        if (_mark is not null)
        {
            _mark.Fill = highContrast ? ThemeBrushes.Get("TcInkPrimaryBrush") : new SolidColorBrush(Argb(HomeTrayInks.Dark.HeroTints[1]));
        }
    }

    /// <summary>The NEAR AI N in the brand blue on the app's tile (EdgeRailView.swift:111-114).</summary>
    private static Microsoft.UI.Xaml.Shapes.Path Mark(double side)
    {
        var path = new Microsoft.UI.Xaml.Shapes.Path
        {
            Data = NearMarkGeometry.Build(),
            Stretch = Stretch.Uniform,
            Width = side,
            Height = side,
        };
        AutomationProperties.SetAccessibilityView(path, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        return path;
    }

    private static Color Argb(uint argb) =>
        Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb);
}
