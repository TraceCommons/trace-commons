using System;
using System.Collections.Generic;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The Chat window's 256 sidebar (ChatSidebarView.swift): the wordmark and
/// the collapse button, New chat, Search chats, the grouped saved chats, the
/// Monitor launcher card, a rule, and the account footer, spaced s4 in a
/// pane padded s5.
/// </summary>
/// <remarks>
/// The Mac's 30 pt top inset clears its traffic lights inside a hidden title
/// bar (:62); this window keeps the system title bar, so it has no inset
/// (listed as not ported).
/// </remarks>
internal sealed class ChatSidebar
{
    private readonly ChatViewContext _context;
    private readonly Grid _stack = new() { RowSpacing = GlassTokens.Space.S4 };
    private readonly Border _header = new();
    private readonly Border _newChat = new();
    private readonly TextBox _search = new();
    private readonly StackPanel _list = new() { Spacing = GlassTokens.Space.S5 };
    private readonly ScrollViewer _scroller;
    private readonly Border _launcher = new();
    private readonly Border _rule = new();
    private readonly Border _footer = new();
    private bool _writingSearch;

    public ChatSidebar(ChatViewContext context)
    {
        _context = context;
        _search.PlaceholderText = Words.Word("search_placeholder");
        AutomationProperties.SetName(_search, Words.Word("search_accessibility"));
        _search.TextChanged += (_, _) =>
        {
            if (!_writingSearch)
            {
                _context.Store.SearchQuery = _search.Text;
            }
        };
        _scroller = new ScrollViewer
        {
            Content = _list,
            VerticalScrollBarVisibility = ScrollBarVisibility.Hidden,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };

        Place(_header);
        if (CurrentAppRole.Value == AppRole.Chat)
        {
            // The Chat app and the Chat peek share the compact search row.
            // Keep the text field mounted during redraws so typing keeps focus.
            var row = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.Children.Add(_search);
            Grid.SetColumn(_newChat, 1);
            _newChat.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(_newChat);
            Place(row);
        }
        else
        {
            Place(_newChat);
            Place(_search);
        }

        Place(_scroller, fill: true);
        Place(_launcher);
        if (CurrentAppRole.Value != AppRole.Chat)
        {
            Place(_rule);
        }

        Place(_footer);

        Root = ChatLook.Pane(_stack, new Thickness(GlassTokens.Space.S5));
        Root.Width = GlassTokens.Size.ChatSidebarWidth;
    }

    public Border Root { get; }

    private ChatWords Words => _context.Words;

    public void Detach()
    {
    }

    /// <summary>Redraws the sidebar's parts from the store and the host, keeping focus on the row it was on.</summary>
    public void Refresh()
    {
        Root.Background = ThemeBrushes.Get("TcGlassPaneBrush");
        string? focusedThread = FocusedThreadId();
        string? focusedName = focusedThread is null ? ChatLook.FocusedName(_stack) : null;

        _header.Child = Header();
        _newChat.Child = NewChatButton();
        if (_search.Text != _context.Store.SearchQuery)
        {
            _writingSearch = true;
            _search.Text = _context.Store.SearchQuery;
            _writingSearch = false;
        }

        BuildList();
        // The Monitor launcher is the Gateway's (ChatSidebarView.swift: the
        // Chat app's sidebar has none). In its place the Chat app shows "Add
        // the Gateway" while no Gateway is installed (spec 2026-12-17
        // section 4): Windows has no app menu, so this is the menu item.
        _launcher.Child = CurrentAppRole.Value == AppRole.Chat ? AddGatewayItem() : LauncherCard();
        if (CurrentAppRole.Value != AppRole.Chat)
        {
            _rule.Child = ChatLook.Hairline("TcGlassRuleBrush");
        }

        _footer.Child = Footer();

        if (focusedThread is not null)
        {
            Button? again = _list.Children.OfType<FrameworkElement>()
                .SelectMany(Descendants)
                .OfType<Button>()
                .FirstOrDefault(b => b.Tag as string == focusedThread);
            again?.Focus(FocusState.Programmatic);
        }
        else
        {
            // New chat, the launcher's pills, Sign in or the gear: back to
            // the control by its name (checklist O2).
            ChatLook.Refocus(_stack, focusedName);
        }
    }

    private void Place(FrameworkElement element, bool fill = false)
    {
        Grid.SetRow(element, _stack.RowDefinitions.Count);
        _stack.RowDefinitions.Add(new RowDefinition { Height = fill ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
        _stack.Children.Add(element);
    }

    /// <summary>
    /// "Add the Gateway", which opens the same dialog as the one-time offer;
    /// null once the Gateway is installed or the words are missing. The word
    /// is also its accessible name.
    /// </summary>
    private UIElement? AddGatewayItem()
    {
        if (!ChatGatewayOffer.ShowsMenuItem)
        {
            return null;
        }

        string title = TraceCommons.Interop.GatewayInstallWords.OfferTitle;
        Button item = ChatLook.InlineButton(
            ChatLook.Text(title, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600),
            title,
            () =>
            {
                if (Root.XamlRoot is { } root)
                {
                    ChatGatewayOffer.Open(root, Refresh);
                }
            });
        item.HorizontalAlignment = HorizontalAlignment.Stretch;
        item.HorizontalContentAlignment = HorizontalAlignment.Left;
        return item;
    }

    /// <summary>The wordmark at 16 high and the collapse button (ChatSidebarView.swift:69-80).</summary>
    private UIElement Header()
    {
        var row = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        FrameworkElement mark = ChatLook.Wordmark(16);
        mark.VerticalAlignment = VerticalAlignment.Center;
        row.Children.Add(mark);
        Button collapse = ChatLook.RoundButton(Words.Word("collapse_sidebar_accessibility"), "sidebar.left", small: true, () => _context.Window.SetSidebarShown(false));
        Grid.SetColumn(collapse, 1);
        row.Children.Add(collapse);
        return row;
    }

    /// <summary>New chat is a round button in Chat and a full-width label in Gateway.</summary>
    private UIElement NewChatButton()
    {
        string name = Words.Word("new_chat_accessibility");
        void Start() => _ = _context.Store.StartNewChatAsync();
        if (CurrentAppRole.Value == AppRole.Chat)
        {
            Button compact = ChatLook.RoundButton(name, ChatLook.NewChatGlyph(), small: false, Start);
            compact.Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
            return compact;
        }

        UIElement label = ChatLook.Label(ChatLook.Glyph("plus", 11, "TcInkPrimaryBrush"), ChatLook.Text(Words.Word("new_chat"), GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600));
        Button button = ChatLook.InlineButton(label, name, Start);
        button.HorizontalAlignment = HorizontalAlignment.Stretch;
        button.HorizontalContentAlignment = HorizontalAlignment.Left;
        return button;
    }

    /// <summary>
    /// The saved chats (ChatSidebarView.swift:108-158): the spinner while the
    /// core loads or the first read is out; with none to show, "no matching
    /// chats" for a search, "no chats yet" only once the read answered, and
    /// nothing for a failed read (unknown, never empty); else the sections
    /// under their eyebrow headings.
    /// </summary>
    private void BuildList()
    {
        _list.Children.Clear();
        ChatStore store = _context.Store;
        IReadOnlyList<ChatThreadSection> sections = store.VisibleSections;
        if (_context.IsCoreLoading || (store.ThreadsPhase == ChatPhase.Awaiting && store.Threads.Count == 0))
        {
            FrameworkElement spinner = ChatLook.Awaiting();
            spinner.Margin = new Thickness(0, GlassTokens.Space.S8, 0, GlassTokens.Space.S8);
            _list.Children.Add(spinner);
            return;
        }

        if (sections.Count == 0)
        {
            string? line = !string.IsNullOrWhiteSpace(store.SearchQuery)
                ? Words.Word("no_matching_chats")
                : store.ThreadsPhase == ChatPhase.Loaded ? Words.Word("no_chats_yet") : null;
            if (line is not null)
            {
                TextBlock text = ChatLook.Text(line, GlassTokens.Type.Caption, "TcInkTertiaryBrush", wrap: true);
                text.Margin = new Thickness(GlassTokens.Space.S3, GlassTokens.Space.S4, GlassTokens.Space.S3, GlassTokens.Space.S4);
                _list.Children.Add(text);
            }

            return;
        }

        foreach (ChatThreadSection section in sections)
        {
            var group = new StackPanel { Spacing = GlassTokens.Space.S2 };
            TextBlock heading = ChatLook.Text(Words.GroupHeading(section.Bucket), GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush");
            heading.Margin = new Thickness(GlassTokens.Space.S3, 0, GlassTokens.Space.S3, 0);
            AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level2);
            group.Children.Add(heading);
            foreach (ChatThreadSummary thread in section.Threads)
            {
                group.Children.Add(Row(thread, store.ActiveThread?.Id == thread.Id));
            }

            _list.Children.Add(group);
        }
    }

    /// <summary>
    /// One saved chat (ChatThreadRow, ChatSidebarView.swift:266-340): pin.fill
    /// at 9 when pinned, the title (semibold, selected ink when selected), and
    /// on hover pin and trash at 10, else the tier's 6 dot; padded s3 on the
    /// control radius, the selected fill or the row hover. Its context menu
    /// holds Pin or Unpin, Rename and Delete, which the keyboard reaches with
    /// Shift+F10; the hover glyphs stay out of the Tab order (plan 5.2.6).
    /// </summary>
    private UIElement Row(ChatThreadSummary thread, bool selected)
    {
        string ink = selected ? "TcGlassSelectedInkBrush" : "TcInkPrimaryBrush";
        string glyphInk = selected ? "TcGlassSelectedInkBrush" : "TcInkTertiaryBrush";

        var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
        if (thread.Pinned)
        {
            title.Children.Add(ChatLook.Glyph("pin.fill", 9, glyphInk));
        }

        TextBlock name = ChatLook.Text(thread.Title, GlassTokens.Type.Label, ink, weight: selected ? 600 : 400);
        title.Children.Add(name);
        Button open = ChatLook.PlainButton(title, thread.Title, () => _ = _context.Store.OpenThreadAsync(thread.Id));
        open.HorizontalAlignment = HorizontalAlignment.Stretch;
        open.HorizontalContentAlignment = HorizontalAlignment.Left;
        open.Tag = thread.Id;

        var trailing = new Border { VerticalAlignment = VerticalAlignment.Center };
        Ellipse dot = ChatLook.Dot(ChatPresentation.TierDot(thread.Tier), 6);
        trailing.Child = dot;

        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S1 };
        Button pin = ChatLook.PlainButton(ChatLook.Glyph(thread.Pinned ? "pin.slash" : "pin", 10, glyphInk), Words.PinChatLabel(thread.Title, thread.Pinned), () => _ = _context.Store.TogglePinAsync(thread.Id));
        Button trash = ChatLook.PlainButton(ChatLook.Glyph("trash", 10, glyphInk), Words.DeleteChatLabel(thread.Title), () => _context.Window.RequestDelete(thread));
        pin.IsTabStop = false;
        trash.IsTabStop = false;
        actions.Children.Add(pin);
        actions.Children.Add(trash);

        var content = new Grid { ColumnSpacing = GlassTokens.Space.S1, Padding = new Thickness(GlassTokens.Space.S3) };
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.Children.Add(open);
        Grid.SetColumn(trailing, 1);
        content.Children.Add(trailing);

        var radius = new CornerRadius(GlassTokens.Radius.Control);
        // A transparent fill so the whole row hears the pointer.
        var row = new Grid { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
        if (selected)
        {
            row.Children.Add(new Border { CornerRadius = radius, Background = ThemeBrushes.Get("TcGlassControlSelectedBrush") });
            row.Children.Add(content);
        }
        else
        {
            var wash = new Border { CornerRadius = radius, Background = ThemeBrushes.Get("TcGlassRowHoverBrush"), IsHitTestVisible = false };
            row.Children.Add(wash);
            row.Children.Add(content);
            ChatMotion.HoverWash(row, wash);
        }

        // The hover swaps the dot for the pin and trash buttons (:299-319).
        row.PointerEntered += (_, _) => trailing.Child = actions;
        row.PointerExited += (_, _) => trailing.Child = dot;
        row.PointerCanceled += (_, _) => trailing.Child = dot;

        var menu = new MenuFlyout();
        menu.Items.Add(MenuItem(Words.Word(thread.Pinned ? "unpin" : "pin"), Words.PinChatLabel(thread.Title, thread.Pinned), () => _ = _context.Store.TogglePinAsync(thread.Id)));
        menu.Items.Add(MenuItem(Words.Word("rename"), Words.RenameChatLabel(thread.Title), () => _context.Window.RequestRename(thread)));
        menu.Items.Add(MenuItem(Words.Word("delete"), Words.DeleteChatLabel(thread.Title), () => _context.Window.RequestDelete(thread)));
        row.ContextFlyout = menu;
        return row;
    }

    private static MenuFlyoutItem MenuItem(string text, string name, Action action)
    {
        var item = new MenuFlyoutItem { Text = text };
        AutomationProperties.SetName(item, name);
        item.Click += (_, _) => action();
        return item;
    }

    /// <summary>
    /// The Monitor launcher (ChatSidebarView.swift:162-225): a quiet card with
    /// the eyebrow and the status badge, the Private AI status line (opens
    /// Inference), and the four tabs two by two, each but Inference disabled
    /// while onboarding is required.
    /// </summary>
    private UIElement LauncherCard()
    {
        ChatHostSnapshot snapshot = _context.Snapshot;
        var stack = new StackPanel { Spacing = GlassTokens.Space.S3 };

        var head = new Grid { ColumnSpacing = GlassTokens.Space.S2 };
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        head.Children.Add(ChatLook.Text(Words.Word("monitor_launcher_title"), GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush"));
        if (StatusBadge(snapshot) is UIElement badge)
        {
            Grid.SetColumn((FrameworkElement)badge, 1);
            head.Children.Add(badge);
        }

        stack.Children.Add(head);

        if (!string.IsNullOrEmpty(snapshot.PrivateAiStatusLine))
        {
            // GlassStatusLabel (Indicators.swift:33-53): the dotLarge dot,
            // 7 apart, the line in label type and secondary ink.
            var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7 };
            if (snapshot.PrivateAiDot != DotStatus.None)
            {
                // GlassStatusLabel's dot (MenuBarGlassPanel.swift:356).
                var dot = new Microsoft.UI.Xaml.Shapes.Ellipse
                {
                    Width = GlassTokens.Size.DotLarge,
                    Height = GlassTokens.Size.DotLarge,
                    VerticalAlignment = VerticalAlignment.Center,
                    Fill = ThemeBrushes.Get(snapshot.PrivateAiDot switch
                    {
                        DotStatus.On => "TcGlassStatusOnBrush",
                        DotStatus.Ask => "TcGlassStatusAskBrush",
                        DotStatus.Outside => "TcGlassStatusOutsideBrush",
                        _ => "TcGlassStatusOffBrush",
                    }),
                };
                AutomationProperties.SetAccessibilityView(dot, AccessibilityView.Raw);
                line.Children.Add(dot);
            }

            line.Children.Add(ChatLook.Text(snapshot.PrivateAiStatusLine!, GlassTokens.Type.Label, "TcInkSecondaryBrush"));
            stack.Children.Add(ChatLook.PlainButton(line, snapshot.PrivateAiStatusLine!, () => _context.Host.OpenMonitor(MonitorTab.Inference)));
        }

        var tabs = new Grid { ColumnSpacing = GlassTokens.Space.S2, RowSpacing = GlassTokens.Space.S2 };
        tabs.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        tabs.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        tabs.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        tabs.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        (MonitorTab Tab, int Row, int Column)[] cells =
        {
            (MonitorTab.Home, 0, 0), (MonitorTab.Inference, 0, 1), (MonitorTab.Traces, 1, 0), (MonitorTab.Insights, 1, 1),
        };
        foreach ((MonitorTab tab, int r, int c) in cells)
        {
            string title = MonitorWords.TabTitle(tab);
            TextBlock text = ChatLook.Text(title, GlassTokens.Type.Caption, "TcInkPrimaryBrush", weight: 500);
            text.HorizontalAlignment = HorizontalAlignment.Center;
            Button pill = ChatLook.InlineButton(text, title, () => _context.Host.OpenMonitor(tab));
            pill.HorizontalAlignment = HorizontalAlignment.Stretch;
            pill.IsEnabled = ChatPresentation.LauncherTabEnabled(tab, snapshot.RequiresOnboarding);
            Grid.SetRow(pill, r);
            Grid.SetColumn(pill, c);
            tabs.Children.Add(pill);
        }

        stack.Children.Add(tabs);
        return ChatLook.Card(stack, quiet: true);
    }

    /// <summary>
    /// The launcher's badge (ChatSidebarView.swift:200-211): subtle while
    /// loading; Paused as an ask tag; the count with the core's waiting
    /// sentence; subtle when unknown; nothing at a known zero.
    /// </summary>
    private UIElement? StatusBadge(ChatHostSnapshot snapshot)
    {
        ChatBadge badge = ChatPresentation.MonitorBadge(snapshot.DecisionsOwed, _context.IsCoreLoading, snapshot.Paused);
        if (badge.Paused)
        {
            return ChatLook.Tag(Words.Word("monitor_paused"), ChatTone.Ask);
        }

        if (badge.Subtle)
        {
            return ChatLook.Badge(null, subtle: true);
        }

        return badge.Count is int count && count > 0 ? ChatLook.Badge(count, subtle: false, label: Words.WaitingBadge(count)) : null;
    }

    /// <summary>
    /// The account footer (ChatSidebarView.swift:229-263): Sign in when the
    /// balance offers it, else the login (or the destination, or unknown)
    /// over the balance; then the gear, which opens Settings.
    /// </summary>
    private UIElement Footer()
    {
        ChatHostSnapshot snapshot = _context.Snapshot;
        var row = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (snapshot.OffersNearAiSignIn)
        {
            Button signIn = ChatLook.InlineButton(
                ChatLook.Text(Words.Word("account_sign_in"), GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600),
                _context.Host.ManagedText("sign_in_near_ai_accessibility"),
                _context.Host.StartNearAiSignIn);
            signIn.IsEnabled = !snapshot.SigningIn;
            signIn.HorizontalAlignment = HorizontalAlignment.Left;
            row.Children.Add(signIn);
        }
        else
        {
            var lines = new StackPanel { Spacing = 1 };
            // The title is the core's "NEAR AI balance" word, never the sign-in method tag (owner, 2026-12-07).
            TextBlock login = ChatLook.Text(Words.Word("account_balance_title"), GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600);
            // .truncationMode(.middle) (:247): WinUI trims only the tail;
            // listed as not ported.
            lines.Children.Add(login);
            string balance = _context.IsCoreLoading || snapshot.BalanceLine is null ? Words.Word("unknown_value") : snapshot.BalanceLine;
            TextBlock figure = ChatLook.Text(balance, GlassTokens.Type.Caption, "TcInkSecondaryBrush");
            // .monospacedDigit() (:250): unverified on WinUI with no call
            // site here; listed as not ported.
            lines.Children.Add(figure);
            row.Children.Add(lines);
        }

        Button gear = ChatLook.RoundButton(Words.Word("account_settings_accessibility"), ChatLook.Glyph(GlassGlyphs.Gear, "TcInkPrimaryBrush"), small: true, _context.Host.OpenSettings);
        // Settings is the Gateway's window; the Chat app has none to open.
        gear.Visibility = ChatLook.Shown(CurrentAppRole.Value != AppRole.Chat);
        Grid.SetColumn(gear, 1);
        row.Children.Add(gear);

        // Quit (owner, 2026-12-07): with no tray, closing Chat keeps the
        // Gateway running, so Chat carries the tray's Quit, its confirmation
        // included; the Chat app quits at once, as closing its window does.
        // The core's Quit word is both what shows and the accessible name.
        string quitWord = MonitorWords.Quit;
        Button quit = ChatLook.InlineButton(
            ChatLook.Text(quitWord, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600), quitWord, _context.Host.Quit);
        Grid.SetColumn(quit, 2);
        row.Children.Add(quit);
        return row;
    }

    private string? FocusedThreadId()
    {
        if (Root.XamlRoot is null)
        {
            return null;
        }

        return FocusManager.GetFocusedElement(Root.XamlRoot) is Button { Tag: string id } button && IsInside(button, _list) ? id : null;
    }

    private static bool IsInside(DependencyObject element, DependencyObject ancestor)
    {
        for (DependencyObject? at = element; at is not null; at = VisualTreeHelper.GetParent(at))
        {
            if (at == ancestor)
            {
                return true;
            }
        }

        return false;
    }

    private static IEnumerable<DependencyObject> Descendants(DependencyObject root)
    {
        yield return root;
        int count = VisualTreeHelper.GetChildrenCount(root);
        for (int i = 0; i < count; i++)
        {
            foreach (DependencyObject child in Descendants(VisualTreeHelper.GetChild(root, i)))
            {
                yield return child;
            }
        }
    }
}
