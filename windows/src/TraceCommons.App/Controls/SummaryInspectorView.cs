using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.Json;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Automation.Provider;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using TraceCommons.App.Chat;
using TraceCommons.App.Look;
using TraceCommons.Interop;
using TraceCommons.Interop.Map;
using TraceCommons.Interop.Shell;
using Windows.UI.ViewManagement;
using Color = Windows.UI.Color;

namespace TraceCommons.App.Controls;

/// <summary>
/// The inspector with nothing selected: the Mac's <c>SummaryInspector</c>
/// (Views/Monitor/SummaryInspector.swift), headed by its
/// <c>InspectorHeader</c> (TracesInspectorHost.swift:93-121). In the Mac's
/// order: "Summary" over the tools watched, projects and traces waiting;
/// the shared and kept legend; the history rollup's failure line; Decisions
/// (waiting, contributed, pending credit); Statistics (top projects and
/// tools); and the safeguards card.
/// </summary>
/// <remarks>
/// <para>Every word is the core's (<see cref="SummaryWords"/>) and every rule
/// <see cref="SummaryFacts"/>'s: a count the core did not give, or gave from
/// a read that failed or was capped, is a dash.</para>
/// <para>The tree, History and the tool destinations come from the map's
/// read (<see cref="Feed"/>), where a failed read is null; the status, the
/// rollup and the commons' credit are read here while the Summary is shown,
/// each null when its read failed, as the Mac's <c>SummaryFacts.fresh</c>
/// drops a value whose last read failed.</para>
/// <para>Not drawn here: the certificates held and the traces no longer
/// waiting. On the Mac they close the Summary; this shell's Traces tab
/// already draws both under its tree, so they are not drawn twice.</para>
/// </remarks>
internal sealed class SummaryInspectorView : UserControl
{
    /// <summary>SummaryInspector.swift:113: the pending line's glyph.</summary>
    private const string PendingGlyph = "hourglass";

    /// <summary>SummaryInspector.swift:156: the contributed line's placeholder, about "57 contributed" wide.</summary>
    private const double LineLoadingWidth = 96;

    /// <summary>Containers.swift:564: the legend's placeholder, about two figures wide.</summary>
    private const double LegendLoadingWidth = 24;

    private readonly DaemonHost _host;
    private readonly StackPanel _root = new() { Spacing = GlassTokens.Space.CardGap };
    private readonly UISettings _ui = new();
    private readonly AccessibilitySettings _accessibility = new();

    private MapSnapshot? _snapshot;
    private DaemonStatus? _status;
    private HistoryRollup? _rollup;
    private bool _rollupAnswered;
    private bool? _rollupUnreachable;
    private CommonsCredit? _credit;
    private bool _decisionsOpen = true;
    private bool _statisticsOpen = true;
    private bool _shown;
    private bool _reading;
    private bool _readAgain;

    public SummaryInspectorView(DaemonHost host)
    {
        _host = host ?? throw new ArgumentNullException(nameof(host));
        IsTabStop = false;
        Visibility = Visibility.Collapsed;
        var scroller = new ScrollViewer
        {
            Content = _root,
            Padding = new Thickness(
                GlassTokens.Space.InspectorPaddingHorizontal, GlassTokens.Space.InspectorPaddingVertical,
                GlassTokens.Space.InspectorPaddingHorizontal, GlassTokens.Space.InspectorPaddingVertical),
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            IsTabStop = false,
        };
        AutomationProperties.SetAutomationId(scroller, "SummaryInspector");
        // The region reads as its title, as the Mac's inspector header does.
        AutomationProperties.SetName(scroller, SummaryWords.Core.Screens?.Summary ?? string.Empty);
        Content = scroller;
        ActualThemeChanged += (_, _) => Render();
        // A live theme or high contrast switch too (ThemeBrushes).
        ThemeBrushes.RedrawOnChange(this, Render);
        Render();
    }

    /// <summary>
    /// Whether the inspector shows the Summary now (<see cref="InspectorShown"/>):
    /// shown, it reads what it draws again.
    /// </summary>
    public bool Shown
    {
        get => _shown;
        set
        {
            if (_shown == value)
            {
                return;
            }

            _shown = value;
            Visibility = value ? Visibility.Visible : Visibility.Collapsed;
            if (value)
            {
                _ = Observed.Run(ReadAsync(), "summary-read");
            }
        }
    }

    /// <summary>The map's read: the tree, History and the tool destinations. Read again while shown.</summary>
    public void Feed(MapSnapshot snapshot)
    {
        _snapshot = snapshot;
        Render();
        if (_shown)
        {
            _ = Observed.Run(ReadAsync(), "summary-read");
        }
    }

    /// <summary>The status, the rollup and the commons' credit, each null when its read failed.</summary>
    private async Task ReadAsync()
    {
        if (_reading)
        {
            _readAgain = true;
            return;
        }

        _reading = true;
        try
        {
            do
            {
                _readAgain = false;
                Task<DaemonResponse> status = _host.CallAsync(DaemonProtocol.Methods.Status);
                Task<DaemonResponse> rollup = _host.CallAsync(DaemonProtocol.Methods.HistoryRollup);
                Task<DaemonResponse> credit = _host.CallAsync(HomeFacts.CommonsCreditSummaryMethod);
                await Task.WhenAll(status, rollup, credit).ConfigureAwait(true);
                _status = status.Result.IsError ? null : status.Result.ResultAs<DaemonStatus>();
                _rollup = rollup.Result.IsError ? null : rollup.Result.ResultAs<HistoryRollup>();
                _rollupAnswered = true;
                _rollupUnreachable = _rollup is not null ? null
                    : rollup.Result.Error is { } error && InferenceLedgerModel.UnreachableMessages.Contains(error.Message);
                _credit = credit.Result.IsError ? null : CommonsCredit.Parse(credit.Result.Result);
                Render();
            }
            while (_readAgain);
        }
        finally
        {
            _reading = false;
        }
    }

    private static string? Count(ulong value) => HistoryCopy.CountFigure((long)value);

    private static string? Figure(double value) => HistoryCopy.CreditFigure(value);

    private void Render()
    {
        string? focused = ChatLook.FocusedName(_root);
        _root.Children.Clear();
        SummaryWords words = SummaryWords.Core;
        bool loaded = _snapshot?.Ready == true;
        TracesTree tree = _snapshot?.Tree(MapFeed.CoreScansWhenUnset) ?? TracesTree.Empty;
        IReadOnlyList<MapEntry> sessions = tree.AllSessions;

        _root.Children.Add(Header(
            words.Screens?.Summary ?? string.Empty,
            words.Traces is { } traces ? SummaryFacts.Subline(traces, _snapshot?.Destinations, loaded, tree.Folders.Count, sessions.Count) : null));

        // The legend says its words or is not drawn, as Decisions.
        if (words.Screens is { } screens)
        {
            var legend = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
            legend.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            legend.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            legend.Children.Add(LegendCell(screens.Shared, "dataShared", SummaryFacts.Contributed(_rollup, Count), loading: !_rollupAnswered));
            FrameworkElement kept = LegendCell(screens.Kept, "dataKept", SummaryFacts.Kept(loaded, sessions.Count, Count), loading: false);
            Grid.SetColumn(kept, 1);
            legend.Children.Add(kept);
            _root.Children.Add(legend);

            if (_rollupUnreachable is bool unreachable)
            {
                _root.Children.Add(OutsideNotice(SummaryFacts.FailureLine(unreachable, screens)));
            }
        }

        if (words.Traces is { } traceWords)
        {
            _root.Children.Add(Section(traceWords.Decisions, _decisionsOpen, open => _decisionsOpen = open, Decisions(traceWords, words.Screens)));
            if (loaded)
            {
                IReadOnlyList<SummaryFacts.Stat> projects = SummaryFacts.TopProjects(tree.Folders, _snapshot?.History, traceWords, Count, WatchCopy.ModeLabel);
                IReadOnlyList<SummaryFacts.Stat> tools = SummaryFacts.TopTools(sessions, _snapshot?.History, traceWords, Count);
                if (projects.Count > 0 || tools.Count > 0)
                {
                    // A full step between the two groups.
                    var groups = new StackPanel { Spacing = GlassTokens.Space.S8 };
                    if (projects.Count > 0)
                    {
                        groups.Children.Add(Stat(traceWords.TopProjects, projects));
                    }

                    if (tools.Count > 0)
                    {
                        groups.Children.Add(Stat(traceWords.TopTools, tools));
                    }

                    _root.Children.Add(Section(traceWords.Statistics, _statisticsOpen, open => _statisticsOpen = open, groups));
                }
            }
        }

        if (words.Screens is { } guards && _status?.Routing is { } routing)
        {
            _root.Children.Add(Safeguards(routing, guards));
        }

        ChatLook.Refocus(_root, focused);
    }

    /// <summary>
    /// <c>InspectorHeader</c> (TracesInspectorHost.swift:93-121): the title
    /// at the heading size, bold, on one line, over a tertiary sub line; read
    /// as one heading.
    /// </summary>
    private static FrameworkElement Header(string title, string? sub)
    {
        var stack = new StackPanel();
        TextBlock heading = ChatLook.Text(title, GlassTokens.Type.Heading, "TcInkPrimaryBrush", weight: 700);
        AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
        stack.Children.Add(heading);
        if (!string.IsNullOrEmpty(sub))
        {
            stack.Children.Add(ChatLook.Text(sub, GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
        }

        return stack;
    }

    /// <summary>
    /// A legend cell (<c>GlassLegendCell</c>, Containers.swift:555-596): an
    /// 8 pt dot in its status ink, the label in secondary ink, the value in
    /// primary semibold, 28 tall in a well, 10 in from each side; a
    /// placeholder for the value until its first reply.
    /// </summary>
    private FrameworkElement LegendCell(string label, string token, string value, bool loading)
    {
        var dot = new Ellipse
        {
            Width = 8,
            Height = 8,
            StrokeThickness = 1,
            VerticalAlignment = VerticalAlignment.Center,
            Fill = new SolidColorBrush(Ink(token)),
            Stroke = new SolidColorBrush(Ink("ink", 0.08)),
        };
        AutomationProperties.SetAccessibilityView(dot, AccessibilityView.Raw);
        var name = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7 };
        name.Children.Add(dot);
        TextBlock labelText = ChatLook.Text(label, GlassTokens.Type.Label, "TcInkSecondaryBrush");
        labelText.FontSize = 12;
        labelText.VerticalAlignment = VerticalAlignment.Center;
        name.Children.Add(labelText);
        FrameworkElement figure;
        if (loading)
        {
            figure = new GlassSkeleton { Width = LegendLoadingWidth, VerticalAlignment = VerticalAlignment.Center };
        }
        else
        {
            TextBlock text = ChatLook.Text(value, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600);
            text.FontSize = 12;
            text.VerticalAlignment = VerticalAlignment.Center;
            figure = text;
        }

        var row = new Grid { ColumnSpacing = 8, Padding = new Thickness(10, 0, 10, 0), Height = 28 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.Children.Add(name);
        Grid.SetColumn(figure, 1);
        row.Children.Add(figure);
        return new Grid
        {
            CornerRadius = (CornerRadius)Application.Current.Resources["TcControlCornerRadius"],
            Background = ThemeBrushes.Get("TcSurfaceInsetBrush"),
            Children = { row },
        };
    }

    /// <summary>
    /// <c>GlassNotice(tone: .outside, title:)</c> (Containers.swift:753-812):
    /// the warning triangle at 13 in the outside colour, s4 from the title
    /// (label semibold, primary), padded s5, on the outside colour at 0.14,
    /// the quiet card radius.
    /// </summary>
    private static FrameworkElement OutsideNotice(string title)
    {
        var row = new Grid { ColumnSpacing = GlassTokens.Space.S4, Padding = new Thickness(GlassTokens.Space.S5) };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        FontIcon icon = ChatLook.Glyph("exclamationmark.triangle.fill", 13, "TcGlassStatusOutsideBrush");
        icon.VerticalAlignment = VerticalAlignment.Top;
        icon.Margin = new Thickness(0, 1, 0, 0);
        row.Children.Add(icon);
        TextBlock words = ChatLook.Text(title, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600, wrap: true);
        Grid.SetColumn(words, 1);
        row.Children.Add(words);
        var fill = new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.CardQuiet),
            Background = ThemeBrushes.Get("TcGlassStatusOutsideBrush"),
            Opacity = 0.14,
        };
        return new Grid { Children = { fill, row } };
    }

    /// <summary>
    /// Waiting, and contributed with its pending credit, in Ron's order
    /// (SummaryInspector.swift:87-110). Pending is a figure only beside the
    /// commons' statement of what it waits on (D6); the statement is not drawn.
    /// </summary>
    private FrameworkElement Decisions(SummaryWords.TracesWords words, SummaryWords.ScreensWords? screens)
    {
        static string Fill(string template, string count) => template.Replace("{count}", count, StringComparison.Ordinal);
        var lines = new StackPanel { Spacing = GlassTokens.Space.S4 };
        lines.Children.Add(DecisionLine("rectangle.split.2x1", "TcStatusAskTextBrush",
            Fill(words.WaitingForYou, SummaryFacts.Waiting(_status?.DecisionsOwed, Count)), loading: false));
        lines.Children.Add(DecisionLine("checkmark", "TcStatusOnTextBrush",
            Fill(words.ContributedCount, SummaryFacts.Contributed(_rollup, Count)), loading: !_rollupAnswered));
        lines.Children.Add(DecisionLine(PendingGlyph, "TcInkTertiaryBrush",
            (screens?.Pending ?? string.Empty) + " " + SummaryFacts.Pending(_rollup, _credit, Figure), loading: false));
        return lines;
    }

    /// <summary>
    /// One decision line (<c>SummaryDecisionLine</c>, SummaryInspector.swift:150-184):
    /// the glyph at 12 semibold in its tone, in a 20 column, 10 before the
    /// line; a placeholder bar until the first reply, never the line with a dash.
    /// </summary>
    private static FrameworkElement DecisionLine(string glyph, string toneInk, string text, bool loading)
    {
        var row = new Grid { ColumnSpacing = GlassTokens.Space.S5 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(20) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        FontIcon icon = ChatLook.Glyph(glyph, 12, toneInk);
        icon.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        icon.VerticalAlignment = VerticalAlignment.Center;
        row.Children.Add(icon);
        FrameworkElement line = loading
            ? new GlassSkeleton { Width = LineLoadingWidth, HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center }
            : ChatLook.Text(text, GlassTokens.Type.Body, "TcInkPrimaryBrush", wrap: true);
        Grid.SetColumn(line, 1);
        row.Children.Add(line);
        return row;
    }

    /// <summary>
    /// A statistic (<c>SummaryStat</c>, SummaryInspector.swift:212-258): its
    /// label as an eyebrow, then each item's tile beside its name in the label
    /// face, semibold, over its counts in secondary caption.
    /// </summary>
    private static FrameworkElement Stat(string label, IReadOnlyList<SummaryFacts.Stat> lines)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S3 };
        TextBlock eyebrow = ChatLook.Text(label, GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush");
        AutomationProperties.SetHeadingLevel(eyebrow, AutomationHeadingLevel.Level4);
        stack.Children.Add(eyebrow);
        var items = new StackPanel { Spacing = GlassTokens.Space.S5 };
        foreach (SummaryFacts.Stat line in lines)
        {
            var row = new Grid { ColumnSpacing = GlassTokens.Space.S5 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            if (line.Tile is { } tile)
            {
                row.Children.Add(new ToolTileView(tile) { VerticalAlignment = VerticalAlignment.Center });
            }

            var text = new StackPanel { Spacing = GlassTokens.Space.S1 };
            TextBlock title = ChatLook.Text(line.Title, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600);
            text.Children.Add(title);
            text.Children.Add(ChatLook.Text(line.Sub, GlassTokens.Type.Caption, "TcInkSecondaryBrush", wrap: true));
            Grid.SetColumn(text, 1);
            row.Children.Add(text);
            items.Children.Add(row);
        }

        stack.Children.Add(items);
        return stack;
    }

    /// <summary>
    /// Ron's inspector <c>Section</c> (<c>InspectorSection</c>,
    /// TracesInspectorHost.swift:123-165): an expander heading over its
    /// content on a quiet card, 6 between them, the content inset 4; open by
    /// default, collapsible.
    /// </summary>
    private FrameworkElement Section(string title, bool open, Action<bool> remember, FrameworkElement content)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S3 };
        var toggle = new DisclosureButton(title, open);
        toggle.Click += (_, _) =>
        {
            remember(!open);
            Render();
        };
        stack.Children.Add(toggle);
        if (open)
        {
            content.Margin = new Thickness(GlassTokens.Space.S2, 0, GlassTokens.Space.S2, 0);
            stack.Children.Add(content);
        }

        return ChatLook.Card(stack, quiet: true);
    }

    /// <summary>
    /// Inference routing (Ron's <c>QueueStatusPanel</c>, SummaryInspector.swift:126-145)
    /// on an eyebrowed card: the heading, then a cell per row, its label bold
    /// over its value, and the unreadable rows when there are some.
    /// </summary>
    private static FrameworkElement Safeguards(RoutingStatusSnapshot routing, SummaryWords.ScreensWords words)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S4 };
        TextBlock eyebrow = ChatLook.Text(words.SafeguardsEyebrow, GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush", wrap: true);
        AutomationProperties.SetHeadingLevel(eyebrow, AutomationHeadingLevel.Level3);
        stack.Children.Add(eyebrow);
        var inner = new StackPanel { Spacing = GlassTokens.Space.S3 };
        inner.Children.Add(ChatLook.Text(words.SafeguardsHeading, GlassTokens.Type.BodyStrong, "TcInkPrimaryBrush", wrap: true));
        IReadOnlyList<SummaryFacts.Safeguard> rows = SummaryFacts.SafeguardRows(routing, words);
        var grid = new Grid { ColumnSpacing = GlassTokens.Space.S4, Padding = new Thickness(0, GlassTokens.Space.S2, 0, GlassTokens.Space.S2) };
        for (int i = 0; i < rows.Count; i++)
        {
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var cell = new StackPanel { Spacing = GlassTokens.Space.S1 };
            cell.Children.Add(ChatLook.Text(rows[i].Label, GlassTokens.Type.BodyStrong, "TcInkPrimaryBrush", wrap: true));
            cell.Children.Add(ChatLook.Text(rows[i].Value, GlassTokens.Type.Caption, "TcInkSecondaryBrush", wrap: true));
            Grid.SetColumn(cell, i);
            grid.Children.Add(cell);
        }

        inner.Children.Add(grid);
        if (SummaryFacts.UnreadableRows(routing, words) is { } unreadable)
        {
            inner.Children.Add(ChatLook.Text(unreadable, GlassTokens.Type.Caption, "TcInkTertiaryBrush", wrap: true));
        }

        stack.Children.Add(inner);
        return ChatLook.Card(stack, quiet: false);
    }

    /// <summary>A generated flat ink for the theme (MapArt); under High Contrast the system's text colour.</summary>
    private Color Ink(string token, double alpha = 1)
    {
        if (_accessibility.HighContrast)
        {
            Color system = _ui.UIElementColor(UIElementType.WindowText);
            return Color.FromArgb((byte)Math.Round(255 * Math.Clamp(alpha, 0, 1)), system.R, system.G, system.B);
        }

        IReadOnlyDictionary<string, MapRgba> inks = ThemeBrushes.Dark ? MapArt.Dark : MapArt.Light;
        if (!inks.TryGetValue(token, out MapRgba c))
        {
            c = inks["textPrimary"];
        }

        return Color.FromArgb((byte)Math.Round(255 * Math.Clamp(c.A * alpha, 0, 1)), c.R, c.G, c.B);
    }

    /// <summary>
    /// The section heading (<c>GlassExpander</c>, Controls.swift:637-675): a
    /// chevron at 10 semibold in tertiary, turned down when open, 8 before
    /// the title in the label face, semibold, padded 6 above and 2 on the
    /// other sides. Assistive technology reads it as a disclosure, expanded
    /// or collapsed, as the Mac's <c>DisclosureGroup</c> representation does.
    /// </summary>
    private sealed class DisclosureButton : Button
    {
        private readonly bool _open;

        public DisclosureButton(string title, bool open)
        {
            _open = open;
            var chevron = ChatLook.Glyph("chevron.right", 10, "TcInkTertiaryBrush");
            chevron.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
            chevron.Width = 12;
            chevron.RenderTransformOrigin = new Windows.Foundation.Point(0.5, 0.5);
            chevron.RenderTransform = new RotateTransform { Angle = open ? 90 : 0 };
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S4 };
            row.Children.Add(chevron);
            row.Children.Add(ChatLook.Text(title, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600));
            Content = row;
            Padding = new Thickness(2, 6, 2, 2);
            HorizontalAlignment = HorizontalAlignment.Stretch;
            HorizontalContentAlignment = HorizontalAlignment.Left;
            Background = ThemeBrushes.Get("TcGlassCardQuietBrush");
            BorderThickness = new Thickness(0);
            AutomationProperties.SetName(this, title);
        }

        protected override AutomationPeer OnCreateAutomationPeer() => new Peer(this);

        private sealed class Peer : ButtonAutomationPeer, IExpandCollapseProvider
        {
            private readonly DisclosureButton _owner;

            public Peer(DisclosureButton owner)
                : base(owner)
            {
                _owner = owner;
            }

            public ExpandCollapseState ExpandCollapseState =>
                _owner._open ? ExpandCollapseState.Expanded : ExpandCollapseState.Collapsed;

            public void Expand()
            {
                if (!_owner._open)
                {
                    Invoke();
                }
            }

            public void Collapse()
            {
                if (_owner._open)
                {
                    Invoke();
                }
            }

            protected override object GetPatternCore(PatternInterface patternInterface) =>
                patternInterface == PatternInterface.ExpandCollapse ? this : base.GetPatternCore(patternInterface);
        }
    }
}
