using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.System;
using Windows.UI.Core;

namespace TraceCommons.App.Chat;

/// <summary>
/// The composer (ChatComposerView.swift): the recovery bar, a card (not
/// quiet) holding the pending attachments, the growing text field, the
/// toolbar and the hint, then the one-line tier disclosure; spaced s3,
/// at most 720 wide, padded s8 across, s3 above and s5 below.
/// </summary>
internal sealed class ChatComposer
{
    /// <summary>ChatGrowingTextView's height bounds (ChatComposerView.swift:303-304).</summary>
    private const double FieldMinHeight = 38;
    private const double FieldMaxHeight = 180;

    private readonly ChatViewContext _context;
    private readonly StackPanel _stack = new() { Spacing = GlassTokens.Space.S3 };
    private readonly Border _recovery = new() { MaxWidth = GlassTokens.Size.ChatColumnMaxWidth };
    private readonly StackPanel _cardStack = new() { Spacing = GlassTokens.Space.S3 };
    private readonly Border _card;
    private readonly ScrollViewer _attachments = new()
    {
        HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden,
        HorizontalScrollMode = ScrollMode.Auto,
        VerticalScrollBarVisibility = ScrollBarVisibility.Disabled,
        VerticalScrollMode = ScrollMode.Disabled,
    };
    private readonly TextBox _field = new();
    private readonly Grid _toolbar = new() { ColumnSpacing = GlassTokens.Space.S3 };
    private readonly TextBlock _hint;
    private readonly TextBlock _disclosure;
    private Button? _send;
    private bool _writingDraft;
    private bool _composing;
    private string? _attachmentsKey;

    public ChatComposer(ChatViewContext context)
    {
        _context = context;

        // The growing field: body type, 38 to 180 high, scrolling past that;
        // Return sends, Shift+Return breaks the line, and nothing sends while
        // an input method is composing (ChatComposerView.swift:296-420).
        _field.AcceptsReturn = true;
        _field.TextWrapping = TextWrapping.Wrap;
        _field.MinHeight = FieldMinHeight;
        _field.MaxHeight = FieldMaxHeight;
        _field.FontSize = GlassTokens.Type.Body.Size;
        _field.FontFamily = (FontFamily)Application.Current.Resources["TcUiFontFamily"];
        _field.BorderThickness = new Thickness(0);
        _field.Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        _field.PlaceholderText = Words.Word("composer_placeholder");
        ScrollViewer.SetVerticalScrollBarVisibility(_field, ScrollBarVisibility.Auto);
        AutomationProperties.SetName(_field, Words.Word("composer_accessibility"));
        _field.TextChanged += (_, _) =>
        {
            if (!_writingDraft)
            {
                _context.Store.Draft = _field.Text;
            }
        };
        // Unverified on this Mac (no WinUI build here): TextBox's
        // composition events, checked on the build box.
        _field.TextCompositionStarted += (_, _) => _composing = true;
        _field.TextCompositionEnded += (_, _) => _composing = false;
        _field.PreviewKeyDown += OnFieldKeyDown;

        _hint = ChatLook.Text(string.Empty, GlassTokens.Type.Caption, "TcInkTertiaryBrush", wrap: true);
        _cardStack.Children.Add(_attachments);
        _cardStack.Children.Add(_field);
        _cardStack.Children.Add(_toolbar);
        _cardStack.Children.Add(_hint);
        _card = ChatLook.Card(_cardStack, quiet: false);
        _card.MaxWidth = GlassTokens.Size.ChatColumnMaxWidth;

        _disclosure = ChatLook.Text(string.Empty, GlassTokens.Type.Caption, "TcInkTertiaryBrush");
        _disclosure.MaxWidth = GlassTokens.Size.ChatColumnMaxWidth;
        _disclosure.HorizontalAlignment = HorizontalAlignment.Center;

        _stack.Children.Add(_recovery);
        _stack.Children.Add(_card);
        _stack.Children.Add(_disclosure);
        _stack.Padding = new Thickness(GlassTokens.Space.S8, GlassTokens.Space.S3, GlassTokens.Space.S8, GlassTokens.Space.S5);
        Root = _stack;
    }

    public FrameworkElement Root { get; }

    private ChatWords Words => _context.Words;

    public void Detach()
    {
        _field.PreviewKeyDown -= OnFieldKeyDown;
    }

    public void Refresh()
    {
        ChatStore store = _context.Store;
        string? focused = ChatLook.FocusedName(_toolbar);
        _card.Background = ThemeBrushes.Get("TcGlassCardBrush");

        RefreshRecovery();
        RefreshAttachments();
        _field.IsReadOnly = _context.IsInputDisabled;
        RefreshToolbar();
        RefreshDraft();
        ChatLook.Refocus(_toolbar, focused);

        // The hint: Collect trace's while it is on, else, in a temporary
        // chat, the one saying why it cannot be (:76-87).
        string? hintKey = ChatPresentation.CollectTraceHintKey(store.CollectTrace, store.Temporary);
        string hint = hintKey is null ? string.Empty : Words.Word(hintKey);
        _hint.Text = hint;
        _hint.Foreground = ThemeBrushes.Get("TcInkTertiaryBrush");
        _disclosure.Foreground = ThemeBrushes.Get("TcInkTertiaryBrush");
        _hint.Visibility = ChatLook.Shown(hint.Length > 0);

        // composerTierDisclosure (:45-53): one line, cut at the tail.
        _disclosure.Text = Words.TierDisclosure(store.ActiveTier, store.Temporary);
        _disclosure.TextTrimming = TextTrimming.CharacterEllipsis;
    }

    /// <summary>
    /// A keystroke's share of a redraw: the field when the store changed
    /// the draft, and Send's state. A programmatic change (a send clears
    /// it; a new chat empties it) clears the undo history, as the Mac's new
    /// text view does (<c>.id(store.composerID)</c>).
    /// </summary>
    public void RefreshDraft()
    {
        ChatStore store = _context.Store;
        if (_field.Text != store.Draft)
        {
            _writingDraft = true;
            _field.Text = store.Draft;
            _field.SelectionStart = _field.Text.Length;
            // Unverified on this Mac: TextBox.ClearUndoRedoHistory, checked on the build box.
            _field.ClearUndoRedoHistory();
            _writingDraft = false;
        }

        if (_send is not null)
        {
            _send.IsEnabled = _context.CanSend;
        }
    }

    private void OnFieldKeyDown(object sender, KeyRoutedEventArgs e)
    {
        if (e.Key != VirtualKey.Enter || _composing)
        {
            return;
        }

        bool shift = InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down);
        if (shift)
        {
            return;
        }

        e.Handled = true;
        if (_context.CanSend)
        {
            _ = _context.Store.SendAsync();
        }
    }

    /// <summary>Account problems get a notice card. Other failures stay a plain caption.</summary>
    private void RefreshRecovery()
    {
        string? error = _context.Store.ErrorLabel;
        ChatHostSnapshot snapshot = _context.Snapshot;
        string funds = _context.Window.AddFundsLabel;
        ChatRecoveryNotice? notice = ChatPresentation.RecoveryNotice(error, snapshot.OffersNearAiSignIn, funds.Length > 0);
        string? focused = ChatLook.FocusedName(_recovery);
        if (notice is not null)
        {
            Button? action = null;
            if (notice.Action == ChatRecovery.SignIn)
            {
                action = ChatLook.PrimaryButton(
                    new TextBlock { Text = _context.Host.ManagedText("sign_in_near_ai") },
                    _context.Host.ManagedText("sign_in_near_ai_accessibility"),
                    _context.Host.StartNearAiSignIn);
                action.IsEnabled = !snapshot.SigningIn;
            }
            else if (notice.Action == ChatRecovery.Funding)
            {
                action = ChatLook.InlineButton(new TextBlock { Text = funds }, funds, _context.Host.AddFunds);
            }

            _recovery.Child = RecoveryCard(Words.ErrorMessage(notice.ErrorLabel), action);
        }
        else
        {
            _recovery.Child = string.IsNullOrEmpty(error)
                ? null
                : ChatLook.Text(Words.ErrorMessage(error), GlassTokens.Type.Caption, "TcStatusOutsideTextBrush", wrap: true);
        }

        _recovery.Visibility = ChatLook.Shown(_recovery.Child is not null);
        ChatLook.Refocus(_recovery, focused);
    }

    /// <summary>
    /// GlassPopoverNotice with an ask mark, a wrapping title and the action
    /// at the end of the line. There is no dismiss control.
    /// </summary>
    private static Border RecoveryCard(string message, Button? action)
    {
        var row = new Grid { ColumnSpacing = GlassTokens.Space.S5 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.Children.Add(ChatLook.Glyph("exclamationmark.circle.fill", ArmingOfferMotion.MarkSide, "TcGlassStatusAskBrush"));

        TextBlock title = ChatLook.Text(message, GlassTokens.Type.BodyStrong, "TcInkPrimaryBrush", wrap: true);
        title.VerticalAlignment = VerticalAlignment.Center;
        AutomationProperties.SetHeadingLevel(title, AutomationHeadingLevel.Level2);
        Grid.SetColumn(title, 1);
        row.Children.Add(title);
        if (action is not null)
        {
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            Grid.SetColumn(action, 2);
            action.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(action);
        }

        return new Border
        {
            Padding = new Thickness(GlassTokens.Space.S6),
            CornerRadius = new CornerRadius(GlassTokens.Radius.Card),
            Background = ThemeBrushes.Get("TcSurfaceCardBrush"),
            BorderBrush = ThemeBrushes.Get("TcHairlineBrush"),
            BorderThickness = new Thickness(1),
            Child = row,
        };
    }

    /// <summary>The pending files as chips with a remove button (xmark at 9), spaced s2, scrolling across (:157-178).</summary>
    private void RefreshAttachments()
    {
        IReadOnlyList<ChatAttachmentInput> pending = _context.Store.PendingAttachments;
        string key = string.Join("\u0001", System.Linq.Enumerable.Select(pending, a => a.DisplayName));
        if (key + "|" + ThemeBrushes.Dark == _attachmentsKey)
        {
            return;
        }

        _attachmentsKey = key + "|" + ThemeBrushes.Dark;
        _attachments.Visibility = ChatLook.Shown(pending.Count > 0);
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
        for (int i = 0; i < pending.Count; i++)
        {
            int index = i;
            ChatAttachmentInput item = pending[i];
            var chip = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
            chip.Children.Add(ChatLook.Chip(item.DisplayName));
            chip.Children.Add(ChatLook.PlainButton(ChatLook.Glyph("xmark", 9, "TcInkTertiaryBrush"), Words.RemoveAttachmentLabel(item.DisplayName), () => _context.Store.RemoveAttachment(index)));
            row.Children.Add(chip);
        }

        _attachments.Content = row;
    }

    /// <summary>
    /// The toolbar (:180-266), spaced s3: Attach, Collect trace, a
    /// spacer, the tier's dot, then Stop while a reply streams or Send.
    /// </summary>
    private void RefreshToolbar()
    {
        ChatStore store = _context.Store;
        _toolbar.Children.Clear();
        _toolbar.ColumnDefinitions.Clear();
        int column = 0;
        void Add(FrameworkElement element, bool fill = false)
        {
            _toolbar.ColumnDefinitions.Add(new ColumnDefinition { Width = fill ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            Grid.SetColumn(element, column++);
            element.VerticalAlignment = VerticalAlignment.Center;
            _toolbar.Children.Add(element);
        }

        // Attach: plus at 11 and the word; off while input is off or a reply streams.
        Button attach = ChatLook.InlineButton(
            ChatLook.Label(ChatLook.Glyph("plus", 11, "TcInkPrimaryBrush"), new TextBlock { Text = Words.Word("attach") }),
            Words.Word("attach_accessibility"),
            () => _ = PickAttachmentsAsync());
        attach.IsEnabled = !_context.IsInputDisabled && !store.IsStreaming;
        Add(attach);

        // Tools menu flyout when the daemon reports chat tool groups.
        if (store.ToolList is { Groups.Count: > 0 } toolList)
        {
            int activeCount = store.ActiveEnabledTools.Count;
            string menuTitle = Words.Word("tools_menu_title");
            string labelText = activeCount > 0 ? $"{menuTitle} ({activeCount})" : menuTitle;
            var flyout = new MenuFlyout();
            if (!toolList.ModelSupportsTools)
            {
                flyout.Items.Add(new MenuFlyoutItem { Text = Words.Word("tools_model_unsupported"), IsEnabled = false });
                flyout.Items.Add(new MenuFlyoutSeparator());
            }

            foreach (ChatToolGroupStatus group in toolList.Groups)
            {
                string groupName = group.Group;
                string title = Words.ToolGroupLabel(groupName);
                bool isOn = System.Linq.Enumerable.Contains(store.ActiveEnabledTools, groupName, StringComparer.Ordinal);
                if (group.Ready)
                {
                    var item = new ToggleMenuFlyoutItem
                    {
                        Text = title,
                        IsChecked = isOn,
                        IsEnabled = toolList.ModelSupportsTools,
                    };
                    item.Click += (_, _) => _ = store.SetToolEnabledAsync(groupName, !isOn);
                    flyout.Items.Add(item);
                }
                else if (Words.ToolNeedsHint(group.Needs) is { Length: > 0 } needsHint)
                {
                    var item = new MenuFlyoutItem { Text = $"{title} \u00b7 {needsHint}" };
                    item.Click += (_, _) => _context.Host.OpenSettings();
                    flyout.Items.Add(item);
                }
            }

            flyout.Items.Add(new MenuFlyoutSeparator());
            flyout.Items.Add(new MenuFlyoutItem { Text = Words.Word("tools_privacy_note"), IsEnabled = false });

            Button toolsButton = ChatLook.InlineButton(
                new TextBlock { Text = labelText },
                Words.Word("tools_menu_accessibility"),
                () => { });
            toolsButton.Flyout = flyout;
            toolsButton.IsEnabled = !_context.IsInputDisabled && !store.IsStreaming;
            Add(toolsButton);
        }

        // Collect trace: the word in secondary caption and the glass switch;
        // off while the core is out, a temporary chat, or onboarding (:39-43).
        var toggle = new ToggleSwitch { IsOn = store.CollectTrace, OnContent = null, OffContent = null, MinWidth = 0 };
        AutomationProperties.SetName(toggle, Words.Word("collect_trace_accessibility"));
        toggle.IsEnabled = !ChatPresentation.CollectTraceDisabled(_context.IsCoreUnavailable, store.Temporary, _context.Snapshot.RequiresOnboarding);
        toggle.Toggled += (_, _) =>
        {
            if (toggle.IsOn != store.CollectTrace)
            {
                _ = store.SetCollectTraceAsync(toggle.IsOn);
            }
        };
        string help = Words.Word(ChatPresentation.CollectTraceHelpKey(store.Temporary));
        var collect = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S3 };
        collect.Children.Add(ChatLook.Text(Words.Word("collect_trace"), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        collect.Children.Add(toggle);
        if (help.Length > 0)
        {
            ToolTipService.SetToolTip(collect, help);
        }

        Add(collect);

        Add(new Border { MinWidth = GlassTokens.Space.S3 }, fill: true);
        Add(ChatLook.Dot(ChatPresentation.TierDot(store.ActiveTier), GlassTokens.Size.Dot));

        _send = null;
        if (store.IsStreaming)
        {
            // GlassButtonStyle(.destructive, size: .inline): the inline
            // glass button in the outside ink; Windows has no destructive
            // button style (listed).
            Button stop = ChatLook.InlineButton(
                ChatLook.Label(ChatLook.Glyph("stop.fill", 10, "TcStatusOutsideTextBrush"), ChatLook.Text(Words.Word("stop"), GlassTokens.Type.Label, "TcStatusOutsideTextBrush", weight: 600)),
                Words.Word("stop_accessibility"),
                () => _ = store.StopAsync());
            stop.IsEnabled = !store.IsStopping;
            Add(stop);
        }
        else
        {
            Button send = ChatLook.PrimaryButton(
                ChatLook.Label(new TextBlock { Text = Words.Word("send") }, ChatLook.Glyph("arrow.up", 11, "TcOnStatusBrush")),
                Words.Word("send_accessibility"),
                () => _ = store.SendAsync());
            ToolTipService.SetToolTip(send, Words.Word("send_accessibility"));
            send.IsEnabled = _context.CanSend;
            _send = send;
            Add(send);
        }
    }

    /// <summary>
    /// Attach: the system file picker, several at once; each file goes to
    /// the store, which reads and checks it (ChatComposerView.swift:268-272).
    /// The Mac filters to text, source and JSON types; the store refuses
    /// anything that is not UTF-8 text, so this picker shows every file
    /// (listed as a difference).
    /// </summary>
    private async Task PickAttachmentsAsync()
    {
        var picker = new FileOpenPicker { ViewMode = PickerViewMode.List };
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, _context.Window.Handle);
        IReadOnlyList<StorageFile> files = await picker.PickMultipleFilesAsync();
        if (files is null || !_context.Window.IsOpen)
        {
            return;
        }

        foreach (StorageFile file in files)
        {
            await _context.Store.AddAttachmentAsync(file.Path);
        }
    }
}
