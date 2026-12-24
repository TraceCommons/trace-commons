using System.Collections.Generic;
using System.Linq;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Look;
using TraceCommons.Interop;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The transcript (ChatThreadView.swift:9-90): turns spaced s7 in a column
/// at most 720 wide, centred, padded s8 across and s7 down, with an s4
/// bottom sentinel. It follows the bottom until the reader scrolls up
/// (<see cref="ChatScrollFollow"/>, near bottom within 32), and offers
/// Jump to latest (arrow.down, small, padded s4 from the bottom-trailing
/// corner) while it does not. A new turn glides down on the fast token; a
/// growing reply follows unanimated.
/// </summary>
/// <remarks>
/// Named for the plan's file; the type is <c>ChatTranscript</c> because
/// Lane A's wire record already holds the name <c>ChatThreadList</c>.
/// Rows are kept per message and rebuilt only when what they draw changes
/// (checklist O2), and a streaming reply updates only its changed blocks.
/// </remarks>
internal sealed class ChatTranscript
{
    private readonly ChatViewContext _context;
    private readonly Grid _root = new();
    private readonly ScrollViewer _scroller;
    private readonly StackPanel _column = new() { Spacing = GlassTokens.Space.S7 };
    private readonly Border _jump = new();
    private readonly ScrollGlide _glide;
    private readonly Dictionary<string, TurnRow> _rows = new();

    // Tool lines and approval cards are kept by id like the turns, so a
    // refresh neither strips the rows after them nor resets a card's typed
    // Deny reason and focus (checklist O2).
    private readonly Dictionary<string, (ChatToolResultView? Tool, string Content, UIElement Line)> _toolLines = new();
    private readonly Dictionary<string, (ChatToolCallStarted Call, UIElement Line)> _runningLines = new();
    private readonly Dictionary<string, ChatToolApprovalCard> _approvalCards = new();
    private string? _toolTheme;
    private readonly ChatScrollFollow _follow = new();
    private int _count = -1;
    private bool? _jumpTheme;

    public ChatTranscript(ChatViewContext context)
    {
        _context = context;
        _column.MaxWidth = GlassTokens.Size.ChatColumnMaxWidth;
        var centred = new Grid
        {
            Padding = new Thickness(GlassTokens.Space.S8, GlassTokens.Space.S7, GlassTokens.Space.S8, GlassTokens.Space.S7 + GlassTokens.Space.S4),
            Children = { _column },
        };
        _column.HorizontalAlignment = HorizontalAlignment.Center;
        _column.Width = double.NaN;
        centred.SizeChanged += (_, e) =>
        {
            // frame(maxWidth: 720).frame(maxWidth: .infinity): the column
            // takes the width it is given, up to 720, centred.
            double inner = e.NewSize.Width - 2 * GlassTokens.Space.S8;
            _column.Width = System.Math.Max(0, System.Math.Min(GlassTokens.Size.ChatColumnMaxWidth, inner));
        };

        _scroller = new ScrollViewer
        {
            Content = centred,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
        };
        _glide = new ScrollGlide(_scroller);
        _scroller.ViewChanged += (_, _) =>
        {
            _follow.Observe(_scroller.VerticalOffset, _scroller.ExtentHeight, _scroller.ViewportHeight);
            RefreshJump();
        };
        // A growing reply follows the bottom unanimated (:74-79).
        centred.SizeChanged += (_, _) =>
        {
            if (_follow.Following && !_glide.Gliding)
            {
                _glide.ToBottom(animated: false);
            }
        };

        _jump.HorizontalAlignment = HorizontalAlignment.Right;
        _jump.VerticalAlignment = VerticalAlignment.Bottom;
        _jump.Margin = new Thickness(GlassTokens.Space.S4);
        _root.Children.Add(_scroller);
        _root.Children.Add(_jump);
        RefreshJump();
    }

    private UIElement BuildToolResultLine(ChatMessage message)
    {
        string toolName = message.Tool?.Name ?? string.Empty;
        // No tool metadata means no known outcome; "" never reads as success.
        string outcome = message.Tool?.Outcome ?? string.Empty;
        var header = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
        header.Children.Add(ChatLook.Text(_context.Words.ToolLineText(toolName, outcome), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        if (!string.IsNullOrEmpty(message.Tool?.Target))
        {
            header.Children.Add(ChatLook.Text(message.Tool!.Target!, GlassTokens.Type.Mono, "TcInkTertiaryBrush"));
        }

        if (string.IsNullOrEmpty(message.Content))
        {
            return header;
        }

        TextBlock body = ChatLook.Text(message.Content, GlassTokens.Type.Mono, "TcInkPrimaryBrush", wrap: false);
        body.IsTextSelectionEnabled = true;
        return new Expander
        {
            Header = header,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new ScrollViewer
            {
                Content = body,
                MaxHeight = 220,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            },
        };
    }

    private UIElement BuildRunningLine(ChatToolCallStarted call)
    {
        var line = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
        line.Children.Add(ChatLook.Text(_context.Words.ToolLineText(call.Tool, null), GlassTokens.Type.Caption, "TcInkSecondaryBrush"));
        if (!string.IsNullOrEmpty(call.Target))
        {
            line.Children.Add(ChatLook.Text(call.Target!, GlassTokens.Type.Mono, "TcInkTertiaryBrush"));
        }

        return line;
    }

    public FrameworkElement Root => _root;

    /// <summary>Brings the transcript up to the store's messages, running tool lines, and pending approvals.</summary>
    public void Refresh(
        IReadOnlyList<ChatMessage> messages,
        bool streaming,
        string? inspectedId,
        IReadOnlyList<ChatToolCallStarted>? runningToolCalls = null,
        IReadOnlyList<ChatToolApprovalRequest>? pendingApprovals = null,
        IReadOnlyList<ChatMessageVersion>? versions = null)
    {
        IReadOnlyDictionary<string, IReadOnlyList<ChatMessageVersion>> versionRows =
            ChatPresentation.VersionRows(messages, versions ?? System.Array.Empty<ChatMessageVersion>());
        var keep = new HashSet<string>(messages.Select(m => m.Id));
        foreach (string gone in _rows.Keys.Where(id => !keep.Contains(id)).ToList())
        {
            _rows.Remove(gone);
        }

        foreach (string gone in _toolLines.Keys.Where(id => !keep.Contains(id)).ToList())
        {
            _toolLines.Remove(gone);
        }

        var running = new HashSet<string>((runningToolCalls ?? System.Array.Empty<ChatToolCallStarted>()).Select(c => c.CallId));
        foreach (string gone in _runningLines.Keys.Where(id => !running.Contains(id)).ToList())
        {
            _runningLines.Remove(gone);
        }

        var pending = new HashSet<string>((pendingApprovals ?? System.Array.Empty<ChatToolApprovalRequest>()).Select(a => a.CallId));
        foreach (string gone in _approvalCards.Keys.Where(id => !pending.Contains(id)).ToList())
        {
            _approvalCards.Remove(gone);
        }

        // The theme is part of every cached line's key, as in TurnRow: each
        // brush is drawn from the theme in force when a line is built. A card
        // rebuilt for a new theme keeps its typed Deny reason.
        string theme = $"{ThemeBrushes.Dark}|{SystemSettingWatch.HighContrast}";
        var carriedReasons = new Dictionary<string, string>();
        if (_toolTheme != theme)
        {
            _toolTheme = theme;
            foreach (KeyValuePair<string, ChatToolApprovalCard> entry in _approvalCards)
            {
                carriedReasons[entry.Key] = entry.Value.DenyReason;
            }

            _toolLines.Clear();
            _runningLines.Clear();
            _approvalCards.Clear();
        }

        var order = new List<UIElement>(messages.Count + running.Count + pending.Count);
        foreach (ChatMessage message in messages)
        {
            if (message.Role == "tool")
            {
                // Rebuilt only when what it draws changed: a refetch hands
                // back new records for the same lines.
                if (!_toolLines.TryGetValue(message.Id, out (ChatToolResultView? Tool, string Content, UIElement Line) tool)
                    || !Equals(tool.Tool, message.Tool)
                    || tool.Content != message.Content)
                {
                    tool = (message.Tool, message.Content, BuildToolResultLine(message));
                    _toolLines[message.Id] = tool;
                }

                order.Add(tool.Line);
                continue;
            }

            if (ChatPresentation.DrawsNothing(message))
            {
                continue;
            }

            if (!_rows.TryGetValue(message.Id, out TurnRow? row))
            {
                row = new TurnRow(_context, message.Role == "user");
                _rows[message.Id] = row;
            }

            row.Update(
                message, streaming, inspectedId == message.Id,
                versionRows.TryGetValue(message.Id, out IReadOnlyList<ChatMessageVersion>? kept) ? kept : System.Array.Empty<ChatMessageVersion>());
            order.Add(row.Root);
        }

        if (runningToolCalls is not null)
        {
            foreach (ChatToolCallStarted call in runningToolCalls)
            {
                if (!_runningLines.TryGetValue(call.CallId, out (ChatToolCallStarted Call, UIElement Line) line) || !Equals(line.Call, call))
                {
                    line = (call, BuildRunningLine(call));
                    _runningLines[call.CallId] = line;
                }

                order.Add(line.Line);
            }
        }

        if (pendingApprovals is not null)
        {
            foreach (ChatToolApprovalRequest req in pendingApprovals)
            {
                // One card per call for as long as the call waits: the
                // daemon never changes what a call asks.
                if (!_approvalCards.TryGetValue(req.CallId, out ChatToolApprovalCard? card))
                {
                    string callId = req.CallId;
                    card = new ChatToolApprovalCard(
                        _context.Words,
                        req,
                        decision => _ = _context.Store.ResolveToolCallAsync(callId, decision));
                    if (carriedReasons.TryGetValue(req.CallId, out string? reason))
                    {
                        card.DenyReason = reason;
                    }

                    _approvalCards[req.CallId] = card;
                }

                // While a decision is out the actions wait; a failed one
                // turns them back on with the typed reason still there.
                card.SetBusy(_context.Store.IsResolvingToolCall(req.CallId));
                order.Add(card.Root);
            }
        }

        // The column's children change only when the turns themselves do:
        // re-adding a row unloads it, which drops a selection, restarts a
        // spinner and resets a Copied latch (checklist O2).
        bool same = order.Count == _column.Children.Count;
        for (int i = 0; same && i < order.Count; i++)
        {
            same = ReferenceEquals(order[i], _column.Children[i]);
        }

        if (!same)
        {
            // Common case: turns appended at the end.
            int prefix = 0;
            while (prefix < order.Count && prefix < _column.Children.Count && ReferenceEquals(order[prefix], _column.Children[prefix]))
            {
                prefix++;
            }

            while (_column.Children.Count > prefix)
            {
                _column.Children.RemoveAt(_column.Children.Count - 1);
            }

            for (int i = prefix; i < order.Count; i++)
            {
                _column.Children.Add(order[i]);
            }
        }

        // A new turn while following glides to the bottom on the fast
        // token, at once under Reduce Motion (:69-72, :81-89).
        if (messages.Count != _count)
        {
            bool first = _count < 0;
            _count = messages.Count;
            if (_follow.Following)
            {
                _glide.ToBottom(animated: !first);
            }
        }

        RefreshJump();
    }

    private void RefreshJump()
    {
        if (_jumpTheme != ThemeBrushes.Dark)
        {
            _jumpTheme = ThemeBrushes.Dark;
            _jump.Child = null;
        }

        string word = _context.Words.Word("jump_to_latest");
        if (_follow.Following || string.IsNullOrEmpty(word))
        {
            _jump.Child = null;
            return;
        }

        if (_jump.Child is null)
        {
            _jump.Child = ChatLook.RoundButton(word, "arrow.down", small: true, () =>
            {
                _follow.Reset();
                _jump.Child = null;
                _glide.ToBottom(animated: true);
            });
        }
    }

    /// <summary>One turn, rebuilt only when what it draws changed.</summary>
    private sealed class TurnRow
    {
        private readonly ChatViewContext _context;
        private readonly bool _user;
        private readonly StackPanel _assistant = new() { Spacing = GlassTokens.Space.S4 };
        private readonly Border _body = new();
        private readonly Border _status = new();
        private readonly Border _footer = new();
        private ChatMarkdownView? _markdown;
        private string? _content;
        private string? _chromeKey;
        private string? _theme;

        public TurnRow(ChatViewContext context, bool user)
        {
            _context = context;
            _user = user;
            Root = user ? new Grid() : _assistant;
            if (!user)
            {
                // Fixed slots, shown or hidden, never re-added: re-adding
                // unloads the Markdown and drops its selection.
                _assistant.Children.Add(_body);
                _assistant.Children.Add(_status);
                _assistant.Children.Add(_footer);
            }
        }

        public FrameworkElement Root { get; }

        private ChatWords Words => _context.Words;

        /// <summary>
        /// A content change (a streamed delta) updates only the Markdown's
        /// changed blocks; the status and footer are rebuilt only when what
        /// they draw changes, so the spinner runs on and a Copied latch holds.
        /// </summary>
        public void Update(ChatMessage message, bool streaming, bool inspected, IReadOnlyList<ChatMessageVersion> versions)
        {
            // The theme is part of both keys: every brush is drawn from the
            // theme in force when a part is built.
            string theme = $"{ThemeBrushes.Dark}|{SystemSettingWatch.HighContrast}";
            bool themeChanged = _theme != theme;
            _theme = theme;
            string chrome = $"{message.Status}|{message.ErrorLabel}|{message.ReceiptSummary}|{message.ModelId}|{message.Tier}|{streaming}|{inspected}|{message.Content.Length == 0}|{theme}|{_context.Store.CanSelectVersion}|{_context.Store.WaitingForVersion}|{string.Join(";", versions)}";

            if (_user)
            {
                if (themeChanged || chrome != _chromeKey || message.Content != _content)
                {
                    _chromeKey = chrome;
                    _content = message.Content;
                    BuildUser(message);
                }

                return;
            }

            if (themeChanged)
            {
                _markdown = null;
                _body.Child = null;
            }

            bool contentChanged = message.Content != _content;
            _content = message.Content;
            if (_markdown is null && message.Content.Length > 0)
            {
                _markdown = new ChatMarkdownView(Words, message.Content);
                _body.Child = _markdown.Root;
            }
            else if (contentChanged && _markdown is not null)
            {
                _markdown.Update(message.Content);
            }

            if (chrome != _chromeKey)
            {
                _chromeKey = chrome;
                UpdateChrome(message, streaming, inspected, versions);
            }
        }

        /// <summary>
        /// A user turn (ChatUserTurnRow, :123-155): a spacer of at least 64,
        /// then a quiet card at most 78% of 720, trailing, holding the
        /// attachment chips spaced s2 and the text, selectable.
        /// </summary>
        private void BuildUser(ChatMessage message)
        {
            var grid = (Grid)Root;
            grid.Children.Clear();
            var stack = new StackPanel { Spacing = GlassTokens.Space.S3 };
            if (message.Attachments.Count > 0)
            {
                var chips = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2 };
                foreach (ChatAttachment item in message.Attachments)
                {
                    chips.Children.Add(ChatLook.Chip(item.DisplayName));
                }

                stack.Children.Add(chips);
            }

            if (message.Content.Length > 0)
            {
                stack.Children.Add(ChatLook.Text(message.Content, GlassTokens.Type.Body, "TcInkPrimaryBrush", wrap: true, selectable: true));
            }

            Border card = ChatLook.Card(stack, quiet: true);
            card.HorizontalAlignment = HorizontalAlignment.Right;
            card.MaxWidth = GlassTokens.Size.ChatColumnMaxWidth * 0.78;
            card.Margin = new Thickness(64, 0, 0, 0);
            grid.Children.Add(card);
        }

        /// <summary>
        /// An assistant turn (ChatAssistantTurnRow, :157-279): the Markdown,
        /// then the spinner and "streaming", or "cancelled", or the error in
        /// the outside ink; and once it is not streaming, the footer.
        /// </summary>
        private void UpdateChrome(ChatMessage message, bool streaming, bool inspected, IReadOnlyList<ChatMessageVersion> versions)
        {
            _status.Child = message.Status switch
            {
                ChatMessageStatus.Streaming => ChatLook.Label(
                    new GlassSpinner(),
                    ChatLook.Text(Words.Word("status_streaming"), GlassTokens.Type.Caption, "TcInkTertiaryBrush")),
                ChatMessageStatus.Cancelled => ChatLook.Text(Words.Word("status_cancelled"), GlassTokens.Type.Caption, "TcInkTertiaryBrush"),
                ChatMessageStatus.Error => ChatLook.Text(Words.ErrorMessage(message.ErrorLabel), GlassTokens.Type.Caption, "TcStatusOutsideTextBrush", wrap: true),
                _ => null,
            };
            if (message.Status == ChatMessageStatus.Streaming)
            {
                ((StackPanel)_status.Child!).Spacing = GlassTokens.Space.S3;
            }

            _footer.Child = message.Status == ChatMessageStatus.Streaming ? null : Footer(message, streaming, inspected, versions);
            _body.Visibility = ChatLook.Shown(message.Content.Length > 0);
            _status.Visibility = ChatLook.Shown(_status.Child is not null);
            _footer.Visibility = ChatLook.Shown(_footer.Child is not null);
        }

        /// <summary>
        /// The footer (:211-271), spaced s3: Copy (the reply; Copied for
        /// 1.5 s), Regenerate (disabled while a reply streams), the versions
        /// of a regenerated part (previous, "2 of 3", next), the model id
        /// in tertiary caption truncated in the middle, a spacer, and the
        /// proof pill when there is a receipt or the reply is complete.
        /// </summary>
        private UIElement Footer(ChatMessage message, bool streaming, bool inspected, IReadOnlyList<ChatMessageVersion> versions)
        {
            var row = new Grid { ColumnSpacing = GlassTokens.Space.S3 };
            int column = 0;
            void Add(FrameworkElement element, bool fill = false)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = fill ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
                Grid.SetColumn(element, column++);
                row.Children.Add(element);
            }

            if (message.Content.Length > 0)
            {
                var copyLabel = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S1 };
                Button copy = ChatLook.PlainButton(copyLabel, Words.Word("copy_response_accessibility"), () => { });
                var latch = new CopiedLatch(copy, copied =>
                {
                    copyLabel.Children.Clear();
                    copyLabel.Children.Add(ChatLook.Glyph(copied ? "checkmark" : "doc.on.doc", 10, "TcInkTertiaryBrush"));
                    copyLabel.Children.Add(ChatLook.Text(Words.Word(copied ? "copied" : "copy"), GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
                });
                copy.Click += (sender, _) =>
                {
                    // The reply as it is now, not as it was when the footer was built.
                    if (ClipboardCopy.TryCopy(_content ?? string.Empty, sender))
                    {
                        latch.Copied();
                    }
                };
                Add(copy);
            }

            var regenerateLabel = ChatLook.Label(
                ChatLook.Glyph("arrow.clockwise", 10, "TcInkTertiaryBrush"),
                ChatLook.Text(Words.Word("regenerate"), GlassTokens.Type.Caption, "TcInkTertiaryBrush"));
            regenerateLabel.Spacing = GlassTokens.Space.S1;
            string id = message.Id;
            Button regenerate = ChatLook.PlainButton(regenerateLabel, Words.Word("regenerate_accessibility"), () => _ = _context.Store.RegenerateAsync(id));
            regenerate.IsEnabled = !streaming && !_context.Store.WaitingForVersion;
            Add(regenerate);

            foreach (ChatMessageVersion version in versions)
            {
                Add(VersionControl(version));
            }

            string modelId = ChatPresentation.TurnModelId(message);
            if (modelId.Length > 0)
            {
                // .truncationMode(.middle): by characters (plan 5.1.5).
                TextBlock model = ChatLook.Text(ChatPresentation.MiddleTruncate(modelId, 40), GlassTokens.Type.Caption, "TcInkTertiaryBrush");
                model.VerticalAlignment = VerticalAlignment.Center;
                Add(model);
            }

            // Spacer(minLength: s3).
            Add(new Border { MinWidth = GlassTokens.Space.S3 }, fill: true);

            if (ChatPresentation.ShowsTurnPill(message))
            {
                (string label, ChatTone tone) = ChatPresentation.ProofPill(message.ReceiptSummary, ChatPresentation.TurnTier(message), _context.Host.MonitorWord);
                Button pill = ChatLook.PlainButton(ChatLook.Tag(label, tone), Words.InspectReceiptLabel(label, modelId), () => _ = _context.Store.InspectReceiptAsync(id));
                // .accessibilityAddTraits(.isSelected) while inspected (:264)
                // has no Button equivalent and no core word: not ported.
                Add(pill);
            }

            return row;
        }

        /// <summary>Disabled at either end, and while a reply is written: the core refuses a change then.</summary>
        private StackPanel VersionControl(ChatMessageVersion version)
        {
            bool enabled = _context.Store.CanSelectVersion;
            Button Step(string word, string symbol, int index)
            {
                Button step = ChatLook.PlainButton(
                    ChatLook.Glyph(symbol, 10, "TcInkTertiaryBrush"),
                    Words.Word(word),
                    () => _ = _context.Store.SelectVersionAsync(version.MessageId, index));
                step.IsEnabled = enabled && index >= 1 && index <= version.Count;
                return step;
            }

            TextBlock position = ChatLook.Text(Words.VersionPosition(version.Index, version.Count), GlassTokens.Type.Caption, "TcInkTertiaryBrush");
            position.VerticalAlignment = VerticalAlignment.Center;
            StackPanel control = ChatLook.Label(
                Step("version_previous", "chevron.left", version.Index - 1),
                position,
                Step("version_next", "chevron.right", version.Index + 1));
            control.Spacing = GlassTokens.Space.S1;
            return control;
        }
    }
}
