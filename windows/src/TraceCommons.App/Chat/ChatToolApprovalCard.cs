using System;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// Inline write-tool approval card (ChatToolApprovalCard.swift).
/// Zero prose is authored here: every label comes from <see cref="ChatWords"/>.
/// </summary>
internal sealed class ChatToolApprovalCard
{
    private readonly System.Collections.Generic.List<Button> _actions = new();
    private readonly TextBox _feedback;

    public ChatToolApprovalCard(
        ChatWords words,
        ChatToolApprovalRequest request,
        Action<ChatToolDecision> onResolve)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S4 };

        string title = words.ApprovalTitleText(request.Tool, request.Target);
        stack.Children.Add(ChatLook.Text(title, GlassTokens.Type.Body, "TcInkPrimaryBrush", weight: 600, wrap: true));

        FrameworkElement? preview = BuildPreview(request.Preview);
        if (preview is not null)
        {
            stack.Children.Add(preview);
        }

        var feedback = _feedback = new TextBox
        {
            PlaceholderText = words.Word("approval_deny_reason_placeholder"),
            FontSize = GlassTokens.Type.Caption.Size,
        };
        stack.Children.Add(feedback);

        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S3 };
        actions.Children.Add(Track(ChatLook.PrimaryButton(
            new TextBlock { Text = words.Word("approval_allow") },
            words.Word("approval_allow"),
            () => onResolve(ChatToolDecision.Allow))));

        if (request.OfferAllowForChat)
        {
            actions.Children.Add(Track(ChatLook.InlineButton(
                new TextBlock { Text = words.Word("approval_allow_for_chat") },
                words.Word("approval_allow_for_chat"),
                () => onResolve(ChatToolDecision.AllowForChat))));
        }

        actions.Children.Add(Track(ChatLook.InlineButton(
            ChatLook.Text(words.Word("approval_deny"), GlassTokens.Type.Label, "TcStatusOutsideTextBrush", weight: 600),
            words.Word("approval_deny"),
            () =>
            {
                string trimmed = feedback.Text.Trim();
                onResolve(ChatToolDecision.Deny(trimmed.Length == 0 ? null : trimmed));
            })));

        stack.Children.Add(actions);

        Border card = ChatLook.Card(stack, quiet: false);
        card.MaxWidth = GlassTokens.Size.ChatColumnMaxWidth;
        Root = card;
    }

    public FrameworkElement Root { get; }

    /// <summary>The typed Deny reason, carried into a card rebuilt for a new theme.</summary>
    public string DenyReason
    {
        get => _feedback.Text;
        set => _feedback.Text = value;
    }

    /// <summary>Turns the actions off while a decision is out to the daemon, and back on if it failed.</summary>
    public void SetBusy(bool busy)
    {
        foreach (Button button in _actions)
        {
            button.IsEnabled = !busy;
        }
    }

    private Button Track(Button button)
    {
        _actions.Add(button);
        return button;
    }

    private static FrameworkElement? BuildPreview(ChatToolApprovalPreview preview)
    {
        switch (preview)
        {
            case ChatToolApprovalPreview.FileDiff diff:
            {
                var panel = new StackPanel { Spacing = GlassTokens.Space.S2 };
                panel.Children.Add(ChatLook.Text(diff.Path, GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
                panel.Children.Add(BuildDiffBox(diff.Diff));
                return panel;
            }
            case ChatToolApprovalPreview.FileNew fileNew:
            {
                var panel = new StackPanel { Spacing = GlassTokens.Space.S2 };
                panel.Children.Add(ChatLook.Text(fileNew.Path, GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
                panel.Children.Add(BuildMonoBox(fileNew.Content));
                return panel;
            }
            case ChatToolApprovalPreview.FileMkdir mkdir:
                return BuildMonoBox(mkdir.Path);
            case ChatToolApprovalPreview.FileMove move:
                return BuildMonoBox($"{move.From} \u2192 {move.To}");
            case ChatToolApprovalPreview.Fields fields:
            {
                var panel = new StackPanel { Spacing = GlassTokens.Space.S2 };
                foreach (ChatToolApprovalField field in fields.Items)
                {
                    var row = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                    row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
                    row.Children.Add(ChatLook.Text(field.Name, GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
                    TextBlock val = ChatLook.Text(field.Value, GlassTokens.Type.Mono, "TcInkPrimaryBrush", wrap: true);
                    val.IsTextSelectionEnabled = true;
                    Grid.SetColumn(val, 1);
                    row.Children.Add(val);
                    panel.Children.Add(row);
                }

                return panel;
            }
            case ChatToolApprovalPreview.Unsupported unsupported:
                return ChatLook.Text(unsupported.Kind, GlassTokens.Type.Caption, "TcInkTertiaryBrush");
            default:
                return null;
        }
    }

    private static FrameworkElement BuildDiffBox(string diff)
    {
        var lines = new StackPanel { Spacing = 1, Padding = new Thickness(GlassTokens.Space.S3) };
        foreach (string line in diff.Split('\n'))
        {
            string brush = line.StartsWith('+') && !line.StartsWith("+++", StringComparison.Ordinal)
                ? "TcStatusOnTextBrush"
                : line.StartsWith('-') && !line.StartsWith("---", StringComparison.Ordinal)
                    ? "TcStatusOutsideTextBrush"
                    : line.StartsWith("@@", StringComparison.Ordinal)
                        ? "TcInkTertiaryBrush"
                        : "TcInkPrimaryBrush";
            TextBlock tb = ChatLook.Text(line, GlassTokens.Type.Mono, brush);
            tb.IsTextSelectionEnabled = true;
            lines.Children.Add(tb);
        }

        return new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.CardQuiet),
            Background = ThemeBrushes.Get("TcChartSurfaceBrush"),
            Child = new ScrollViewer
            {
                Content = lines,
                MaxHeight = 240,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            },
        };
    }

    private static FrameworkElement BuildMonoBox(string content)
    {
        TextBlock tb = ChatLook.Text(content, GlassTokens.Type.Mono, "TcInkPrimaryBrush", wrap: false);
        tb.IsTextSelectionEnabled = true;
        tb.Margin = new Thickness(GlassTokens.Space.S3);
        return new Border
        {
            CornerRadius = new CornerRadius(GlassTokens.Radius.CardQuiet),
            Background = ThemeBrushes.Get("TcChartSurfaceBrush"),
            Child = new ScrollViewer
            {
                Content = tb,
                MaxHeight = 240,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            },
        };
    }
}
