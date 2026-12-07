using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// One fenced code block (ChatCodeBlockView, ChatThreadView.swift:328-385):
/// a header padded s5 by s3 with the language in tertiary caption and Copy
/// (secondary ink, doc.on.doc at 10, Copied with checkmark for 1.5 s), a
/// chartGrid rule, then the code in mono type padded s5, scrolling across,
/// selectable; on chartSurface at the quiet card radius.
/// </summary>
/// <remarks>
/// The quiet card's edge (<c>glassEdge(cardEdgeQuiet)</c>, a rim highlight)
/// is not ported: Windows has no shadow token row for it (listed).
/// </remarks>
internal sealed class ChatCodeBlock
{
    public ChatCodeBlock(ChatWords words, string? language, string code)
    {
        Language = language;
        Code = code;

        var header = new Grid { ColumnSpacing = GlassTokens.Space.S3, Padding = new Thickness(GlassTokens.Space.S5, GlassTokens.Space.S3, GlassTokens.Space.S5, GlassTokens.Space.S3) };
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        header.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        if (!string.IsNullOrEmpty(language))
        {
            header.Children.Add(ChatLook.Text(language!, GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
        }

        var copyLabel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S1 };
        Button copy = ChatLook.PlainButton(copyLabel, words.CopyCodeLabel(language), () => { });
        var latch = new CopiedLatch(copy, copied =>
        {
            copyLabel.Children.Clear();
            copyLabel.Children.Add(ChatLook.Glyph(copied ? "checkmark" : "doc.on.doc", 10, "TcInkSecondaryBrush"));
            copyLabel.Children.Add(ChatLook.Text(words.Word(copied ? "copied" : "copy"), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        });
        copy.Click += (sender, _) =>
        {
            if (ClipboardCopy.TryCopy(code, sender))
            {
                latch.Copied();
            }
        };
        Grid.SetColumn(copy, 1);
        header.Children.Add(copy);

        TextBlock text = ChatLook.Text(code, GlassTokens.Type.Mono, "TcInkPrimaryBrush", selectable: true);
        text.TextTrimming = TextTrimming.None;
        text.Margin = new Thickness(GlassTokens.Space.S5);
        var scroller = new ScrollViewer
        {
            Content = text,
            HorizontalScrollMode = ScrollMode.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden,
            VerticalScrollMode = ScrollMode.Disabled,
            VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };

        var stack = new StackPanel();
        stack.Children.Add(header);
        stack.Children.Add(ChatLook.Hairline("TcChartGridBrush"));
        stack.Children.Add(scroller);
        Root = new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.CardQuiet),
            Background = ThemeBrushes.Get("TcChartSurfaceBrush"),
            Child = stack,
        };
    }

    public string? Language { get; }

    public string Code { get; }

    public FrameworkElement Root { get; }
}
