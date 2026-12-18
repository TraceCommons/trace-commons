using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The top bar of the Chat pane (ChatTopBarView.swift): the expand button
/// while the sidebar is collapsed, the model picker, a spacer of at least
/// s4, the proof pill of the latest complete reply (opens the receipt),
/// Temporary, and the Monitor button with its badge; padded s6
/// across, s4 above and s4 below (s1 while temporary, when the temporary
/// hint follows padded s6 across and s3 below); then a rule.
/// </summary>
/// <remarks>
/// The Mac's 78 pt spacer before the expand button clears its traffic
/// lights (:34-36); this window keeps the system title bar, so there is no
/// spacer (listed as not ported).
/// </remarks>
internal sealed class ChatTopBar
{
    private readonly ChatViewContext _context;
    private readonly ChatModelPicker _picker;
    private readonly StackPanel _stack = new() { Spacing = GlassTokens.Space.S2 };

    // The row's skeleton is built once: the picker's button lives in it for
    // the window's life, so its flyout survives a redraw. Only the expand
    // slot and the trailing controls are rebuilt.
    private readonly Grid _row = new();
    private readonly Border _expand = new();
    private readonly StackPanel _trailing = new() { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S3 };
    private readonly TextBlock _hint;
    private readonly Border _rule = new();
    private string? _pillKey;

    public ChatTopBar(ChatViewContext context)
    {
        _context = context;
        _picker = new ChatModelPicker(context);
        _row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        // HStack(spacing: s3) around Spacer(minLength: s4) (:31, :54): the
        // spacer column holds both s3 gaps, so a missing expand button
        // leaves no gap.
        _row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star), MinWidth = GlassTokens.Space.S4 + 2 * GlassTokens.Space.S3 });
        _row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        _expand.VerticalAlignment = VerticalAlignment.Center;
        _expand.Margin = new Thickness(0, 0, GlassTokens.Space.S3, 0);
        _row.Children.Add(_expand);
        Grid.SetColumn(_picker.Root, 1);
        _picker.Root.VerticalAlignment = VerticalAlignment.Center;
        _row.Children.Add(_picker.Root);
        // Spacer(minLength: s4) (:54) is column 2.
        Grid.SetColumn(_trailing, 3);
        _trailing.VerticalAlignment = VerticalAlignment.Center;
        _row.Children.Add(_trailing);

        _hint = ChatLook.Text(string.Empty, GlassTokens.Type.Caption, "TcInkTertiaryBrush", wrap: true);
        _hint.Margin = new Thickness(GlassTokens.Space.S6, 0, GlassTokens.Space.S6, GlassTokens.Space.S3);
        _stack.Children.Add(_row);
        _stack.Children.Add(_hint);
        _stack.Children.Add(_rule);
        Root = _stack;
    }

    public FrameworkElement Root { get; }

    private ChatWords Words => _context.Words;

    /// <summary>
    /// A transcript change redraws the bar only when the latest complete
    /// reply's pill would change, never per streamed delta (checklist O2, O3).
    /// </summary>
    public void RefreshPill()
    {
        if (PillKey() != _pillKey)
        {
            Refresh();
        }
    }

    private string? PillKey() => _context.Store.LatestAssistantMessage is { } latest
        ? $"{latest.Id}|{latest.Status}|{latest.ReceiptSummary?.ProofLabel}|{latest.ReceiptSummary?.Tier ?? latest.Tier}"
        : null;

    public void Refresh()
    {
        ChatStore store = _context.Store;
        string? focused = ChatLook.FocusedName(_stack);
        _pillKey = PillKey();
        _picker.Refresh();

        bool temporary = store.Temporary;
        _row.Padding = new Thickness(GlassTokens.Space.S6, GlassTokens.Space.S4, GlassTokens.Space.S6, temporary ? GlassTokens.Space.S1 : GlassTokens.Space.S4);
        _expand.Visibility = ChatLook.Shown(!_context.Window.SidebarShown);
        _expand.Child = _context.Window.SidebarShown
            ? null
            : ChatLook.RoundButton(Words.Word("expand_sidebar_accessibility"), "sidebar.left", small: true, () => _context.Window.SetSidebarShown(true));

        _trailing.Children.Clear();
        if (store.LatestAssistantMessage is { } latest && ChatPresentation.ShowsTopBarPill(latest))
        {
            (string label, ChatTone tone) = ChatPresentation.ProofPill(latest.ReceiptSummary, ChatPresentation.TurnTier(latest), _context.Host.MonitorWord);
            string model = ChatPresentation.TurnModelId(latest);
            Button pill = ChatLook.PlainButton(ChatLook.Tag(label, tone), Words.InspectReceiptLabel(label, model), _context.Window.InspectLatest);
            _trailing.Children.Add(pill);
        }

        // Temporary: eye.slash, filled while on, in the selected state;
        // disabled unless a new chat can turn it (:70-82). Its help is the
        // temporary hint (owner-pending words, ported as on the Mac).
        string eye = temporary ? "eye.slash.fill" : "eye.slash";
        string ink = temporary ? "TcGlassSelectedInkBrush" : "TcInkPrimaryBrush";
        var temporaryLabel = ChatLook.Label(ChatLook.Glyph(eye, 11, ink), ChatLook.Text(Words.Word("temporary_toggle"), GlassTokens.Type.Label, ink, weight: 600));
        Button toggle = ChatLook.InlineButton(temporaryLabel, Words.Word("temporary_toggle_accessibility"), () => _ = store.SetTemporaryAsync(!store.Temporary));
        if (temporary)
        {
            toggle.Background = ThemeBrushes.Get("TcGlassControlSelectedBrush");
        }

        toggle.IsEnabled = store.CanToggleTemporary;
        string hint = Words.Word("temporary_hint");
        if (!string.IsNullOrEmpty(hint))
        {
            ToolTipService.SetToolTip(toggle, hint);
        }

        _trailing.Children.Add(toggle);

        // The Monitor pill is the Gateway's (ChatTopBarView.swift: none in
        // the Chat app).
        if (CurrentAppRole.Value != AppRole.Chat)
        {
            AddMonitorButton();
        }

        // The temporary hint under the row, padded s6 across and s3 below.
        _hint.Text = hint;
        _hint.Foreground = ThemeBrushes.Get("TcInkTertiaryBrush");
        _hint.Visibility = ChatLook.Shown(temporary && hint.Length > 0);
        _rule.Child = ChatLook.Hairline("TcGlassRuleBrush");
        ChatLook.Refocus(_stack, focused);
    }

    private void AddMonitorButton()
    {
        // The Monitor button and its badge (:84-98): subtle while loading,
        // the count above zero, subtle when unknown; no Paused here.
        var monitorLabel = ChatLook.Label(ChatLook.Text(Words.Word("open_monitor"), GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600));
        ChatHostSnapshot snapshot = _context.Snapshot;
        ChatBadge badge = ChatPresentation.MonitorBadge(snapshot.DecisionsOwed, _context.IsCoreLoading, paused: false);
        if (badge.Subtle)
        {
            monitorLabel.Children.Add(ChatLook.Badge(null, subtle: true));
        }
        else if (badge.Count is int count && count > 0)
        {
            monitorLabel.Children.Add(ChatLook.Badge(count, subtle: false));
        }

        _trailing.Children.Add(ChatLook.InlineButton(monitorLabel, Words.Word("open_monitor_accessibility"), () => _context.Host.OpenMonitor(MonitorTab.Home)));
    }
}
