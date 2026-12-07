using System;
using System.Collections.Generic;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.UI.Text;

namespace TraceCommons.App.Chat;

/// <summary>
/// A reply's Markdown (ChatMarkdownView, ChatThreadView.swift:281-326): the
/// core's block parse (<see cref="ChatMarkdownBlock"/>, the port of
/// <c>TCShellCore.ChatMarkdownBlock</c>), prose in body type and primary
/// ink, selectable, and fenced code as <see cref="ChatCodeBlock"/>, spaced
/// s4.
/// </summary>
/// <remarks>
/// A streamed delta changes the tail of the reply: <see cref="Update"/>
/// keeps every block that parses the same and rebuilds from the first that
/// differs, which during a stream is the last one (checklist O3).
/// </remarks>
internal sealed class ChatMarkdownView
{
    private readonly ChatWords _words;
    private readonly StackPanel _stack = new() { Spacing = GlassTokens.Space.S4 };
    private readonly List<ChatMarkdownBlock> _blocks = new();

    public ChatMarkdownView(ChatWords words, string markdown)
    {
        _words = words;
        Update(markdown);
    }

    public FrameworkElement Root => _stack;

    public void Update(string markdown)
    {
        IReadOnlyList<ChatMarkdownBlock> blocks = ChatMarkdownBlock.Parse(markdown);
        int same = 0;
        while (same < blocks.Count && same < _blocks.Count && Equals(blocks[same], _blocks[same]))
        {
            same++;
        }

        while (_blocks.Count > same)
        {
            _blocks.RemoveAt(_blocks.Count - 1);
            _stack.Children.RemoveAt(_stack.Children.Count - 1);
        }

        for (int i = same; i < blocks.Count; i++)
        {
            _blocks.Add(blocks[i]);
            _stack.Children.Add(Build(blocks[i]));
        }
    }

    private UIElement Build(ChatMarkdownBlock block) => block switch
    {
        ChatMarkdownBlock.Code code => new ChatCodeBlock(_words, code.Language, code.Text).Root,
        ChatMarkdownBlock.Prose prose => Prose(prose.Text),
        _ => new Border(),
    };

    /// <summary>
    /// Prose, with the inline syntax the Mac's
    /// <c>AttributedString(markdown:, .inlineOnlyPreservingWhitespace)</c>
    /// draws (:304-318), parsed in Interop (<see cref="ChatInlineMarkdown"/>):
    /// strong, emphasis, code, strikethrough, and links. A run is a
    /// <see cref="Hyperlink"/> only when the parser gave it an http or https
    /// address (owner, 2026-12-06); it opens in the default browser.
    /// </summary>
    private static UIElement Prose(string text)
    {
        var block = new RichTextBlock
        {
            IsTextSelectionEnabled = true,
            TextWrapping = TextWrapping.Wrap,
            Foreground = ThemeBrushes.Get("TcInkPrimaryBrush"),
            FontSize = GlassTokens.Type.Body.Size,
            LineHeight = GlassTokens.Type.Body.LineHeight,
            LineStackingStrategy = LineStackingStrategy.BlockLineHeight,
            FontWeight = new FontWeight { Weight = (ushort)GlassTokens.Type.Body.Weight },
            FontFamily = (FontFamily)Application.Current.Resources["TcUiFontFamily"],
        };
        var paragraph = new Paragraph();
        foreach (ChatInline run in ChatInlineMarkdown.Parse(text))
        {
            paragraph.Inlines.Add(RunFor(run));
        }

        block.Blocks.Add(paragraph);
        return block;
    }

    private static Inline RunFor(ChatInline run)
    {
        var words = new Run { Text = run.Text };
        if (run.Style.HasFlag(ChatInlineStyle.Strong))
        {
            words.FontWeight = new FontWeight { Weight = 700 };
        }

        if (run.Style.HasFlag(ChatInlineStyle.Emphasis))
        {
            words.FontStyle = Windows.UI.Text.FontStyle.Italic;
        }

        if (run.Style.HasFlag(ChatInlineStyle.Code))
        {
            words.FontFamily = (FontFamily)Application.Current.Resources["TcMonoFontFamily"];
        }

        if (run.Style.HasFlag(ChatInlineStyle.Strikethrough))
        {
            words.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough;
        }

        if (run.Link is not Uri link)
        {
            return words;
        }

        // Opened from Click only: NavigateUri as well would open it twice.
        // The accent text token, not the system accent the default draws in.
        var hyperlink = new Hyperlink { Foreground = ThemeBrushes.Get("TcAccentTextBrush") };
        hyperlink.Inlines.Add(words);
        hyperlink.Click += (_, _) =>
        {
            if (ChatInlineMarkdown.WebLink(link.OriginalString) is Uri web)
            {
                _ = Windows.System.Launcher.LaunchUriAsync(web);
            }
        };
        return hyperlink;
    }
}
