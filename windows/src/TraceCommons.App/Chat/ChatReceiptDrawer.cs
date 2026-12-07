using System;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Look;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The trailing 340 receipt drawer (AttestationReceiptDrawer.swift): a pane
/// on the inspector insets (16 across, 18 down), spaced s5: the title and
/// the close button, a rule, then the spinner, the receipt, the reply's
/// own summary, or the unverified sentence; a rule; Open ledger.
/// The quote and MRTD rows show only for a verified proof
/// (<see cref="ChatReceipt.VerifiedQuoteSha256"/>). Escape closes it (the
/// window's accelerator).
/// </summary>
internal sealed class ChatReceiptDrawer
{
    private readonly ChatViewContext _context;
    private readonly Grid _stack = new() { RowSpacing = GlassTokens.Space.S5 };
    private readonly Border _body = new();
    private string? _key;

    public ChatReceiptDrawer(ChatViewContext context)
    {
        _context = context;
        for (int i = 0; i < 5; i++)
        {
            _stack.RowDefinitions.Add(new RowDefinition { Height = i == 2 ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
        }

        Root = ChatLook.Pane(_stack, new Thickness(GlassTokens.Space.InspectorPaddingHorizontal, GlassTokens.Space.InspectorPaddingVertical, GlassTokens.Space.InspectorPaddingHorizontal, GlassTokens.Space.InspectorPaddingVertical));
        Root.Width = GlassTokens.Size.ChatReceiptDrawerWidth;
    }

    public Border Root { get; }

    private ChatWords Words => _context.Words;

    public void Refresh()
    {
        ChatStore store = _context.Store;
        ChatReceiptSummary? fallback = store.ReceiptMessageId is { } id
            ? store.Messages.FirstOrDefault(m => m.Id == id)?.ReceiptSummary
            : null;
        string key = $"{store.ReceiptMessageId}|{store.ReceiptLoading}|{store.Receipt}|{fallback}|{ThemeBrushes.Dark}|{SystemSettingWatch.HighContrast}";
        if (key == _key)
        {
            return;
        }

        _key = key;
        string? focused = ChatLook.FocusedName(_stack);
        Root.Background = ThemeBrushes.Get("TcGlassPaneBrush");
        _stack.Children.Clear();

        var head = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        TextBlock title = ChatLook.Text(Words.Word("receipt_title"), GlassTokens.Type.Title, "TcInkPrimaryBrush");
        title.VerticalAlignment = VerticalAlignment.Center;
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level2);
        head.Children.Add(title);
        Button close = ChatLook.RoundButton(Words.Word("receipt_close_accessibility"), "xmark", small: true, _context.Window.CloseReceipt);
        Grid.SetColumn(close, 1);
        head.Children.Add(close);
        Place(head, 0);
        Place(ChatLook.Hairline("TcGlassRuleBrush"), 1);

        FrameworkElement body;
        if (store.ReceiptLoading)
        {
            FrameworkElement spinner = ChatLook.Awaiting();
            spinner.Margin = new Thickness(0, GlassTokens.Space.S8, 0, GlassTokens.Space.S8);
            spinner.VerticalAlignment = VerticalAlignment.Top;
            body = spinner;
        }
        else if (store.Receipt is { } receipt)
        {
            body = Scroll(ReceiptFields(receipt));
        }
        else if (fallback is not null)
        {
            body = Scroll(SummaryFields(fallback));
        }
        else
        {
            body = ChatLook.Text(Words.Word("receipt_unverified_summary"), GlassTokens.Type.Caption, "TcInkSecondaryBrush", wrap: true);
            body.VerticalAlignment = VerticalAlignment.Top;
        }

        Place(body, 2);
        Place(ChatLook.Hairline("TcGlassRuleBrush"), 3);

        var ledgerLabel = ChatLook.Label(new TextBlock { Text = Words.Word("receipt_open_ledger") }, ChatLook.Glyph("arrow.up.right", 10, "TcInkPrimaryBrush"));
        ledgerLabel.HorizontalAlignment = HorizontalAlignment.Center;
        Button ledger = ChatLook.InlineButton(ledgerLabel, Words.Word("receipt_open_ledger_accessibility"), _context.Host.OpenLedger);
        ledger.HorizontalAlignment = HorizontalAlignment.Stretch;
        Place(ledger, 4);
        ChatLook.Refocus(_stack, focused);
    }

    private void Place(FrameworkElement element, int row)
    {
        Grid.SetRow(element, row);
        _stack.Children.Add(element);
    }

    private static ScrollViewer Scroll(UIElement content) => new()
    {
        Content = content,
        VerticalScrollBarVisibility = ScrollBarVisibility.Hidden,
        HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
    };

    /// <summary>The header, then Status, Model, Tier, the hashes present, and Usage (:47-91).</summary>
    private UIElement ReceiptFields(ChatReceipt receipt)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S5 };
        ProofLabel proof = receipt.ProofLabel;
        string proofWord = _context.ProofWord(proof);
        stack.Children.Add(Header(proof, proofWord, receipt.Tier, receipt.IsVerifiedTee));
        stack.Children.Add(Field(Words.Word("receipt_field_status"), proofWord));
        stack.Children.Add(Field(Words.Word("receipt_field_model"), receipt.ModelId, mono: true));
        stack.Children.Add(Field(Words.Word("receipt_field_tier"), Words.TierBadge(receipt.Tier)));
        AddHash(stack, "receipt_field_quote_hash", receipt.VerifiedQuoteSha256, "receipt_copy_quote_accessibility");
        AddHash(stack, "receipt_field_mrtd", receipt.VerifiedMrtd, "receipt_copy_mrtd_accessibility");
        AddHash(stack, "receipt_field_prompt_hash", receipt.RequestSha256, "receipt_copy_prompt_hash_accessibility");
        AddHash(stack, "receipt_field_response_hash", receipt.ResponseSha256, "receipt_copy_response_hash_accessibility");
        stack.Children.Add(Field(Words.Word("receipt_field_usage"), ChatPresentation.UsageLine(receipt, _context.Host.InsightsWord, _context.Unknown), mono: true));
        return stack;
    }

    /// <summary>The reply's own summary when no receipt was found: no hashes (:92-110).</summary>
    private UIElement SummaryFields(ChatReceiptSummary summary)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S5 };
        ProofLabel proof = summary.ProofLabel;
        string proofWord = _context.ProofWord(proof);
        stack.Children.Add(Header(proof, proofWord, summary.Tier, summary.IsVerifiedTee));
        stack.Children.Add(Field(Words.Word("receipt_field_status"), proofWord));
        stack.Children.Add(Field(Words.Word("receipt_field_model"), summary.ModelId, mono: true));
        stack.Children.Add(Field(Words.Word("receipt_field_tier"), Words.TierBadge(summary.Tier)));
        stack.Children.Add(Field(Words.Word("receipt_field_usage"), ChatPresentation.UsageLine(summary, _context.Host.InsightsWord, _context.Unknown), mono: true));
        return stack;
    }

    /// <summary>
    /// The proof's tag in its tone, the no-provider-TEE ask tag for a
    /// gateway-only proof or an incognito tier, and the summary sentence
    /// (:150-180).
    /// </summary>
    private UIElement Header(ProofLabel proof, string proofWord, string tier, bool verifiedTee)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S3 };
        var tags = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
        tags.Children.Add(ChatLook.Tag(proofWord, ChatPresentation.Tone(tier, proof)));
        if (ChatPresentation.ShowsNoProviderTee(proof, tier))
        {
            tags.Children.Add(ChatLook.Tag(Words.Word("receipt_no_provider_tee"), ChatTone.Ask));
        }

        stack.Children.Add(tags);
        string summary = verifiedTee
            ? "receipt_verified_summary"
            : proof switch
            {
                ProofLabel.GatewayOnly => "receipt_gateway_only_summary",
                ProofLabel.Pending => "receipt_pending_summary",
                _ => "receipt_unverified_summary",
            };
        stack.Children.Add(ChatLook.Text(Words.Word(summary), GlassTokens.Type.Caption, "TcInkSecondaryBrush", wrap: true));
        return stack;
    }

    /// <summary>The label in eyebrow type over the value, mono or label type, selectable (:182-193).</summary>
    private static UIElement Field(string label, string value, bool mono = false)
    {
        var stack = new StackPanel { Spacing = GlassTokens.Space.S1 };
        stack.Children.Add(ChatLook.Text(label, GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush"));
        stack.Children.Add(ChatLook.Text(value, mono ? GlassTokens.Type.Mono : GlassTokens.Type.Label, "TcInkPrimaryBrush", wrap: true, selectable: true));
        return stack;
    }

    /// <summary>
    /// A hash row (CopyableHashRow, :224-270): the label and Copy (Copied
    /// for 1.5 s, secondary ink), then the hash in mono, two lines, cut in
    /// the middle, selectable.
    /// </summary>
    private void AddHash(StackPanel stack, string labelKey, string? value, string copyKey)
    {
        if (string.IsNullOrEmpty(value))
        {
            return;
        }

        var head = new Grid { ColumnSpacing = GlassTokens.Space.S2 };
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        head.Children.Add(ChatLook.Text(Words.Word(labelKey), GlassTokens.Type.Eyebrow, "TcInkTertiaryBrush"));
        var copyLabel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S1 };
        Button copy = ChatLook.PlainButton(copyLabel, Words.Word(copyKey), () => { });
        var latch = new CopiedLatch(copy, copied =>
        {
            copyLabel.Children.Clear();
            copyLabel.Children.Add(ChatLook.Glyph(copied ? "checkmark" : "doc.on.doc", 10, "TcInkSecondaryBrush"));
            copyLabel.Children.Add(ChatLook.Text(Words.Word(copied ? "copied" : "copy"), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        });
        copy.Click += (sender, _) =>
        {
            if (ClipboardCopy.TryCopy(value!, sender))
            {
                latch.Copied();
            }
        };
        Grid.SetColumn(copy, 1);
        head.Children.Add(copy);

        // lineLimit(2).truncationMode(.middle): two lines; WinUI cuts a
        // wrapped block only at its tail (listed). The full hash is the
        // selection, the copy and the accessible name.
        TextBlock hash = ChatLook.Text(value!, GlassTokens.Type.Mono, "TcInkPrimaryBrush", wrap: true, selectable: true);
        hash.MaxLines = 2;
        hash.TextTrimming = TextTrimming.CharacterEllipsis;
        AutomationProperties.SetName(hash, value!);

        var row = new StackPanel { Spacing = GlassTokens.Space.S1 };
        row.Children.Add(head);
        row.Children.Add(hash);
        stack.Children.Add(row);
    }
}
