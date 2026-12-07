using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// A new chat's empty state (ChatEmptyStateView.swift): the NEAR AI mark at
/// 36, the heading in display type, the tier's tag beside the one-line
/// subtitle, and the four starters two by two (spaced s4, at most 720
/// wide); spaced s8 between spacers of at least s6, padded s9 across.
/// </summary>
internal sealed class ChatEmptyState
{
    private readonly ChatViewContext _context;

    public ChatEmptyState(ChatViewContext context)
    {
        _context = context;
        ChatStore store = context.Store;
        ChatWords words = context.Words;

        var head = new StackPanel { Spacing = GlassTokens.Space.S4, HorizontalAlignment = HorizontalAlignment.Center };
        FrameworkElement mark = ChatLook.NearMark(36);
        mark.HorizontalAlignment = HorizontalAlignment.Center;
        head.Children.Add(mark);
        TextBlock heading = ChatLook.Text(words.Word("empty_heading"), GlassTokens.Type.Display, "TcInkPrimaryBrush", wrap: true);
        heading.TextAlignment = TextAlignment.Center;
        heading.HorizontalAlignment = HorizontalAlignment.Center;
        AutomationProperties.SetHeadingLevel(heading, AutomationHeadingLevel.Level1);
        head.Children.Add(heading);

        string tier = store.ActiveTier;
        string badge = words.TierBadge(tier);
        var subtitle = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S3, HorizontalAlignment = HorizontalAlignment.Center };
        subtitle.Children.Add(ChatLook.Tag(badge, ChatPresentation.TierTone(tier)));
        subtitle.Children.Add(ChatLook.Text(words.EmptySubtitleText(store.ActiveModelDisplayName ?? string.Empty, badge, store.Temporary), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        head.Children.Add(subtitle);

        var grid = new Grid { ColumnSpacing = GlassTokens.Space.S4, RowSpacing = GlassTokens.Space.S4, MaxWidth = GlassTokens.Size.ChatColumnMaxWidth };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        int index = 0;
        foreach (ChatStarter starter in words.Starters)
        {
            if (index % 2 == 0)
            {
                grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            }

            FrameworkElement card = StarterCard(starter);
            Grid.SetRow(card, index / 2);
            Grid.SetColumn(card, index % 2);
            grid.Children.Add(card);
            index++;
        }

        var stack = new StackPanel { Spacing = GlassTokens.Space.S8, VerticalAlignment = VerticalAlignment.Center };
        stack.Children.Add(head);
        stack.Children.Add(grid);

        // Spacer(minLength: s6) above and below, the content centred.
        var root = new Grid { Padding = new Thickness(GlassTokens.Space.S9, GlassTokens.Space.S6, GlassTokens.Space.S9, GlassTokens.Space.S6) };
        root.Children.Add(stack);
        Root = new ScrollViewer { Content = root, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
    }

    public FrameworkElement Root { get; }

    /// <summary>
    /// One starter (:65-101): a quiet card that lifts to cardHover under the
    /// pointer, the title in bodyStrong and the subtitle in tertiary caption
    /// (two lines each), with arrow.up.right at 11 for a tool. A tool
    /// launches; a prompt sends. Only a prompt is held by an unavailable core.
    /// </summary>
    private FrameworkElement StarterCard(ChatStarter starter)
    {
        var lines = new StackPanel { Spacing = GlassTokens.Space.S2 };
        TextBlock title = ChatLook.Text(starter.Title, GlassTokens.Type.BodyStrong, "TcInkPrimaryBrush", wrap: true);
        title.MaxLines = 2;
        title.TextTrimming = TextTrimming.CharacterEllipsis;
        lines.Children.Add(title);
        TextBlock subtitle = ChatLook.Text(starter.Subtitle, GlassTokens.Type.Caption, "TcInkTertiaryBrush", wrap: true);
        subtitle.MaxLines = 2;
        subtitle.TextTrimming = TextTrimming.CharacterEllipsis;
        lines.Children.Add(subtitle);

        var content = new Grid { ColumnSpacing = GlassTokens.Space.S3, Padding = new Thickness(12, 10, 12, 10) };
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.Children.Add(lines);
        if (starter.LaunchTool is not null)
        {
            FontIcon arrow = ChatLook.Glyph("arrow.up.right", 11, "TcInkTertiaryBrush");
            arrow.VerticalAlignment = VerticalAlignment.Top;
            arrow.Margin = new Thickness(0, 2, 0, 0);
            Grid.SetColumn(arrow, 1);
            content.Children.Add(arrow);
        }

        var radius = new CornerRadius(GlassTokens.Radius.CardQuiet);
        var wash = new Border { CornerRadius = radius, Background = ThemeBrushes.Get("TcGlassCardHoverBrush"), IsHitTestVisible = false };
        var surface = new Grid
        {
            Children =
            {
                new Border { CornerRadius = radius, Background = ThemeBrushes.Get("TcGlassCardQuietBrush") },
                wash,
                content,
            },
        };

        Button button = ChatLook.PlainButton(surface, starter.Title, () =>
        {
            (string? launch, string? prompt) = ChatPresentation.StarterAction(starter);
            if (launch is not null)
            {
                _context.Host.LaunchTool(launch);
            }
            else if (prompt is not null)
            {
                _ = _context.Store.SendStarterAsync(prompt);
            }
        });
        button.HorizontalAlignment = HorizontalAlignment.Stretch;
        button.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        button.VerticalAlignment = VerticalAlignment.Stretch;
        button.VerticalContentAlignment = VerticalAlignment.Stretch;
        button.IsEnabled = ChatPresentation.StarterEnabled(starter, _context.IsCoreUnavailable);
        ChatMotion.HoverWash(button, wash);
        return button;
    }
}
