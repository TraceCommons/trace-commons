using System;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using TraceCommons.App.Look;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;
using Windows.UI.Text;

namespace TraceCommons.App.Chat;

/// <summary>
/// The Chat window's motion, every number the Mac's (Views/Chat/*):
/// the sidebar and the receipt drawer move in from their edge with a fade
/// on the standard token (ChatWindowView.swift:103, :115, :118, :282, :305;
/// GlassMotion.standard 0.22 s on (0.2, 0.8, 0.2, 1)), and under Reduce
/// Motion they come and go at once, as SwiftUI's nil animation does
/// (GlassMotion.swift:21-35). Hover washes fade on the fast token
/// (GlassPress.swift:100-130, <see cref="GlassControlMotion.HoverFade"/>).
/// </summary>
internal static class ChatMotion
{
    /// <summary>
    /// Shows or hides a side pane: on show it is made visible and moves in
    /// from <paramref name="fromX"/> (negative for the leading edge) with a
    /// fade; on hide it moves out to <paramref name="fromX"/> and fades, and
    /// collapses once the run ends. <see cref="GlassComposition.Run"/>
    /// settles at once when things may not move (Reduce Motion, a hidden
    /// window), which is the Mac's instant change.
    /// </summary>
    public static void ShowSide(FrameworkElement pane, bool show, double fromX)
    {
        MotionSpec spec = MotionSpec.Token(GlassTokens.Motion.Standard);
        if (show)
        {
            pane.Visibility = Visibility.Visible;
            pane.IsHitTestVisible = true;
            GlassComposition.Run(pane, "Translation.X", (float)fromX, 0, spec);
            GlassComposition.Run(pane, "Opacity", 0, 1, spec);
            return;
        }

        // A pane on its way out takes no pointer and no Tab (checklist E2).
        pane.IsHitTestVisible = false;
        GlassComposition.Run(pane, "Translation.X", 0, (float)fromX, spec);
        GlassComposition.Run(pane, "Opacity", 1, 0, spec, () =>
        {
            pane.Visibility = Visibility.Collapsed;
            GlassComposition.Settle(pane, "Translation.X", 0);
            GlassComposition.Settle(pane, "Opacity", 1);
        });
    }

    /// <summary>
    /// A hover wash under <paramref name="host"/>'s content: the wash fades in
    /// over the fast token while the pointer is on the host and out when it
    /// leaves (<c>GlassPressStyle</c>/<c>glassSurface</c> hover,
    /// GlassPress.swift:100-130). <paramref name="hovering"/> hears each
    /// change, for rows that swap their trailing glyphs on hover
    /// (ChatSidebarView.swift:299-319).
    /// </summary>
    public static void HoverWash(UIElement host, UIElement wash, Action<bool>? hovering = null)
    {
        // The visual's opacity, not the element's: the two multiply.
        GlassComposition.Settle(wash, "Opacity", 0);
        host.PointerEntered += (_, _) =>
        {
            GlassComposition.Run(wash, "Opacity", 0, 1, GlassControlMotion.HoverFade);
            hovering?.Invoke(true);
        };
        host.PointerExited += (_, _) =>
        {
            GlassComposition.Run(wash, "Opacity", 1, 0, GlassControlMotion.HoverFade);
            hovering?.Invoke(false);
        };
        host.PointerCanceled += (_, _) =>
        {
            GlassComposition.Settle(wash, "Opacity", 0);
            hovering?.Invoke(false);
        };
    }
}

/// <summary>
/// Copy, then Copied for 1.5 s, then Copy again (ChatThreadView.swift:223,
/// :348; AttestationReceiptDrawer.swift:232). No animation on the Mac. The
/// timer has one owner and stops when its element unloads (checklist P1).
/// </summary>
internal sealed class CopiedLatch
{
    private readonly DispatcherQueueTimer _timer;
    private readonly Action<bool> _show;

    public CopiedLatch(FrameworkElement owner, Action<bool> show)
    {
        _show = show;
        _timer = DispatcherQueue.GetForCurrentThread().CreateTimer();
        _timer.Interval = ChatPresentation.CopiedFor;
        _timer.IsRepeating = false;
        _timer.Tick += (_, _) => _show(false);
        owner.Unloaded += (_, _) =>
        {
            _timer.Stop();
            _show(false);
        };
        _show(false);
    }

    public void Copied()
    {
        _timer.Stop();
        _show(true);
        _timer.Start();
    }
}

/// <summary>
/// The transcript's glide to the bottom on a new message: the fast token,
/// 0.15 s on the token curve (ChatThreadView.swift:86), stepped per frame
/// on the element's own clock, which stops while the window is hidden or
/// minimised (checklist P1). At once under Reduce Motion (:83-84) and when
/// a glide is cut short by hiding (it completes its end state).
/// </summary>
internal sealed class ScrollGlide
{
    private readonly ScrollViewer _scroller;
    private readonly GlassClock _clock;
    private double _from;
    private double _startedAt;
    private bool _gliding;

    public ScrollGlide(ScrollViewer scroller)
    {
        _scroller = scroller;
        _clock = new GlassClock(scroller, 1.0 / 60, Draw) { Paused = true };
        void OnMotion()
        {
            if (_gliding && !GlassMotionSettings.MayMoveFor(_scroller))
            {
                Finish();
            }
        }

        scroller.Loaded += (_, _) => GlassMotionSettings.Changed += OnMotion;
        scroller.Unloaded += (_, _) =>
        {
            GlassMotionSettings.Changed -= OnMotion;
            if (_gliding)
            {
                Finish();
            }
        };
    }

    /// <summary>Glides to the bottom, or jumps there when nothing may move.</summary>
    public void ToBottom(bool animated)
    {
        if (!animated || !GlassMotionSettings.MayMoveFor(_scroller))
        {
            Finish();
            return;
        }

        _from = _scroller.VerticalOffset;
        _startedAt = GlassClock.Now;
        _gliding = true;
        _clock.Paused = false;
        _clock.Update();
    }

    /// <summary>Stops a glide where it is (the reader took the scroll).</summary>
    public void Cancel()
    {
        _gliding = false;
        _clock.Paused = true;
    }

    public bool Gliding => _gliding;

    private void Draw(double now)
    {
        if (!_gliding)
        {
            return;
        }

        double t = Math.Clamp((now - _startedAt) / GlassTokens.Motion.Fast, 0, 1);
        double to = _scroller.ScrollableHeight;
        _scroller.ChangeView(null, _from + (to - _from) * GlassMotion.Curve(t), null, disableAnimation: true);
        if (t >= 1)
        {
            Finish();
        }
    }

    private void Finish()
    {
        _gliding = false;
        _clock.Paused = true;
        _scroller.ChangeView(null, _scroller.ScrollableHeight, null, disableAnimation: true);
    }
}

/// <summary>
/// The glass parts the Chat window is built from, each drawn from the
/// generated tokens through the theme in force (<see cref="ThemeBrushes.Get"/>;
/// never <see cref="ThemeBrushes.Bind"/>, which holds its target for the
/// app's life, and these rows are rebuilt). A view that builds with these
/// rebuilds on <see cref="ThemeBrushes.RedrawOnChange"/>.
/// </summary>
internal static class ChatLook
{
    /// <summary>A text run in one of the Mac's type roles (GlassTokens.swift:743-754).</summary>
    public static TextBlock Text(string text, GlassTokens.TypeRole role, string inkKey, int? weight = null, bool wrap = false, bool selectable = false)
    {
        var block = new TextBlock
        {
            // TypeScale.eyebrow is uppercase (GlassTokens.swift:745, GlassStyle.swift:72).
            Text = role == GlassTokens.Type.Eyebrow ? text.ToUpper(System.Globalization.CultureInfo.CurrentCulture) : text,
            Foreground = ThemeBrushes.Get(inkKey),
            IsTextSelectionEnabled = selectable,
            TextWrapping = wrap ? TextWrapping.Wrap : TextWrapping.NoWrap,
            TextTrimming = wrap ? TextTrimming.None : TextTrimming.CharacterEllipsis,
        };
        Apply(block, role, weight);
        return block;
    }

    /// <summary>Sets a type role's size, line height, weight, tracking and family on a text element.</summary>
    public static void Apply(TextBlock block, GlassTokens.TypeRole role, int? weight = null)
    {
        block.FontSize = role.Size;
        block.LineHeight = role.LineHeight;
        block.LineStackingStrategy = LineStackingStrategy.BlockLineHeight;
        block.FontWeight = new FontWeight { Weight = (ushort)(weight ?? role.Weight) };
        // Points of tracking as the thousandths of an em CharacterSpacing takes.
        block.CharacterSpacing = (int)Math.Round(role.Tracking / role.Size * 1000);
        block.FontFamily = (FontFamily)Application.Current.Resources[role.Monospaced ? "TcMonoFontFamily" : "TcUiFontFamily"];
    }

    /// <summary>An SF Symbol as its Segoe glyph, decorative (hidden from UI Automation).</summary>
    public static FontIcon Glyph(string symbol, double size, string inkKey)
    {
        var icon = new FontIcon
        {
            // A symbol the table does not hold yet draws nothing rather than
            // the wrong glyph; the table's test lists every Mac symbol.
            Glyph = SymbolGlyphs.For(symbol)?.Text ?? string.Empty,
            FontFamily = new FontFamily(SymbolGlyphs.FontFamily),
            FontSize = size,
            Foreground = ThemeBrushes.Get(inkKey),
        };
        AutomationProperties.SetAccessibilityView(icon, AccessibilityView.Raw);
        return icon;
    }

    // GlassNewChatGlyph in Controls.swift draws the bubble and plus on
    // a 16-unit grid. The sidebar and the edge rail share the same icon.
    private static readonly GlassGlyph NewChatIcon = new("newChat",
        "M6,2H10A4.5,4.5,0,0,1,14.5,6.5V7.5A4.5,4.5,0,0,1,10,12H7L3,14.8Q1.9,12,1.5,8.5V6.5A4.5,4.5,0,0,1,6,2Z"
        + "M5.6,7H10.4M8,4.6V9.4", 16, 16, 1.3, 17, 17);

    public static FrameworkElement NewChatGlyph() => Glyph(NewChatIcon, "TcInkPrimaryBrush");

    /// <summary>One of the Mac's own exported glyphs (<see cref="GlassGlyphs"/>) at its drawn size.</summary>
    public static FrameworkElement Glyph(GlassGlyph glyph, string inkKey)
    {
        var path = new Path
        {
            Data = (Geometry)XamlBindingHelper.ConvertValue(typeof(Geometry), glyph.Data),
            Width = glyph.ViewWidth,
            Height = glyph.ViewHeight,
        };
        if (glyph.Stroke > 0)
        {
            path.Stroke = ThemeBrushes.Get(inkKey);
            path.StrokeThickness = glyph.Stroke;
            path.StrokeLineJoin = PenLineJoin.Round;
            if (glyph == NewChatIcon)
            {
                path.StrokeStartLineCap = PenLineCap.Round;
                path.StrokeEndLineCap = PenLineCap.Round;
            }
        }
        else
        {
            path.Fill = ThemeBrushes.Get(inkKey);
        }

        var box = new Viewbox { Width = glyph.Width, Height = glyph.Height, Child = new Canvas { Width = glyph.ViewWidth, Height = glyph.ViewHeight, Children = { path } } };
        AutomationProperties.SetAccessibilityView(box, AccessibilityView.Raw);
        return box;
    }

    /// <summary>
    /// <c>GlassHairline</c> (Containers.swift:4-25): one physical pixel, at
    /// least half a point.
    /// </summary>
    public static Rectangle Hairline(string brushKey)
    {
        var rule = new Rectangle { Height = 1, Fill = ThemeBrushes.Get(brushKey), HorizontalAlignment = HorizontalAlignment.Stretch };
        rule.Loaded += (_, _) =>
        {
            double scale = rule.XamlRoot?.RasterizationScale ?? 1;
            rule.Height = Math.Max(0.5, 1 / Math.Max(scale, 1));
        };
        AutomationProperties.SetAccessibilityView(rule, AccessibilityView.Raw);
        return rule;
    }

    /// <summary>
    /// <c>GlassTag</c> (Indicators.swift:113-140): micro type, padding 3 by 8,
    /// a capsule in the tone's tint behind its text-safe ink; a failed check
    /// is also outlined 1 pt so it is never the outside pill.
    /// </summary>
    public static Border Tag(string title, ChatTone tone)
    {
        string ink = ToneInk(tone);
        var tag = new Border
        {
            Padding = new Thickness(8, 3, 8, 3),
            CornerRadius = new CornerRadius(GlassTokens.Radius.Pill),
            Background = ThemeBrushes.Get(ToneFill(tone)),
            BorderBrush = ThemeBrushes.Get(ink),
            BorderThickness = new Thickness(tone == ChatTone.Failed ? 1 : 0),
            Child = Text(title, GlassTokens.Type.Micro, ink),
            VerticalAlignment = VerticalAlignment.Center,
        };
        return tag;
    }

    /// <summary>GlassTag's ink per tone (Indicators.swift:124-130).</summary>
    public static string ToneInk(ChatTone tone) => tone switch
    {
        ChatTone.On => "TcStatusOnTextBrush",
        ChatTone.Ask => "TcStatusAskTextBrush",
        ChatTone.Outside or ChatTone.Failed => "TcStatusOutsideTextBrush",
        ChatTone.Accent => "TcAccentTextBrush",
        _ => "TcInkSecondaryBrush",
    };

    /// <summary>GlassTag's fill per tone (Indicators.swift:124-130).</summary>
    public static string ToneFill(ChatTone tone) => tone switch
    {
        ChatTone.On => "TcTintOnBrush",
        ChatTone.Ask => "TcTintAskBrush",
        ChatTone.Outside or ChatTone.Failed => "TcTintOutsideBrush",
        ChatTone.Accent => "TcGlassTintAccentBrush",
        _ => "TcTintNeutralBrush",
    };

    /// <summary>
    /// <c>GlassStatusDot</c> (Indicators.swift:3-30) for a tier
    /// (ChatWords.swift:219-226): on green, kept dataKept, ask amber, off
    /// statusOff. A fixed-size ellipse (checklist A2).
    /// </summary>
    public static Ellipse Dot(ChatDot dot, double size)
    {
        var ellipse = new Ellipse
        {
            Width = size,
            Height = size,
            Fill = ThemeBrushes.Get(dot switch
            {
                ChatDot.On => "TcGlassStatusOnBrush",
                ChatDot.Kept => "TcDataKeptBrush",
                ChatDot.Ask => "TcGlassStatusAskBrush",
                _ => "TcGlassStatusOffBrush",
            }),
            VerticalAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetAccessibilityView(ellipse, AccessibilityView.Raw);
        return ellipse;
    }

    /// <summary>
    /// <c>GlassBadge</c> (Indicators.swift:143-200): micro type, padding 5
    /// across, at least 16 by 16 (a subtle one 14 high), a capsule; a nil
    /// count is unknown and draws a dash, never a number; past 99, 99+.
    /// <paramref name="label"/> is the core's sentence, read in place of the
    /// count (checklist E1).
    /// </summary>
    public static Border Badge(int? count, bool subtle, string? label = null)
    {
        string text = count is int n ? (n > 99 ? "99+" : n.ToString(System.Globalization.CultureInfo.CurrentCulture)) : "—";
        var glyphs = Text(text, GlassTokens.Type.Micro, subtle ? "TcInkPrimaryBrush" : "TcOnStatusBrush");
        glyphs.HorizontalAlignment = HorizontalAlignment.Center;
        glyphs.VerticalAlignment = VerticalAlignment.Center;
        var badge = new Border
        {
            Padding = new Thickness(5, 0, 5, 0),
            MinWidth = subtle ? 0 : 16,
            MinHeight = subtle ? 14 : 16,
            CornerRadius = new CornerRadius(GlassTokens.Radius.Pill),
            Background = ThemeBrushes.Get(subtle ? "TcBadgeFillSubtleBrush" : "TcBadgeFillBrush"),
            Child = glyphs,
            VerticalAlignment = VerticalAlignment.Center,
        };
        if (label is not null)
        {
            AutomationProperties.SetName(badge, label);
        }
        else if (count is null)
        {
            // An unknown count says nothing on its own: decorative.
            AutomationProperties.SetAccessibilityView(badge, AccessibilityView.Raw);
        }
        else
        {
            AutomationProperties.SetName(badge, text);
        }

        return badge;
    }

    /// <summary>
    /// <c>GlassChip</c> (Indicators.swift:57-104), the plain one: mono type,
    /// padding 3 by 9, secondary ink, the neutral tint (flat).
    /// </summary>
    public static Border Chip(string title) => new()
    {
        Padding = new Thickness(9, 3, 9, 3),
        CornerRadius = new CornerRadius(GlassTokens.Radius.Pill),
        Background = ThemeBrushes.Get("TcTintNeutralBrush"),
        Child = Text(title, GlassTokens.Type.Mono, "TcInkSecondaryBrush"),
        VerticalAlignment = VerticalAlignment.Center,
    };

    /// <summary>
    /// <c>GlassCard</c> (Containers.swift:28-52): quiet pads 10 by 12, the
    /// card pads cardPaddingVertical by cardPaddingHorizontal, on its tier's
    /// fill and radius.
    /// </summary>
    public static Border Card(UIElement child, bool quiet) => new()
    {
        Padding = quiet
            ? new Thickness(12, 10, 12, 10)
            : new Thickness(GlassTokens.Space.CardPaddingHorizontal, GlassTokens.Space.CardPaddingVertical, GlassTokens.Space.CardPaddingHorizontal, GlassTokens.Space.CardPaddingVertical),
        CornerRadius = new CornerRadius(quiet ? GlassTokens.Radius.CardQuiet : GlassTokens.Radius.Card),
        Background = ThemeBrushes.Get(quiet ? "TcGlassCardQuietBrush" : "TcGlassCardBrush"),
        Child = child,
    };

    /// <summary>A <c>GlassPane</c>: the pane fill at the pane radius.</summary>
    public static Border Pane(UIElement child, Thickness padding) => new()
    {
        Padding = padding,
        CornerRadius = new CornerRadius(GlassTokens.Radius.Pane),
        Background = ThemeBrushes.Get("TcGlassPaneBrush"),
        Child = child,
    };

    /// <summary>
    /// <c>GlassRoundButton</c> (Controls.swift:286-331): a circle the
    /// control's side (small 26, else 28) with the glyph at 11 or 13,
    /// named by the core's words, which are its tooltip too (<c>.help(label)</c>).
    /// </summary>
    public static Button RoundButton(string name, string symbol, bool small, Action action) =>
        RoundButton(name, Glyph(symbol, small ? 11 : 13, "TcInkPrimaryBrush"), small, action);

    public static Button RoundButton(string name, FrameworkElement glyph, bool small, Action action)
    {
        double side = small ? GlassTokens.Size.Control : GlassTokens.Size.ControlLarge;
        var button = new Button
        {
            Width = side,
            Height = side,
            Padding = new Thickness(0),
            CornerRadius = new CornerRadius(side / 2),
            Background = ThemeBrushes.Get("TcGlassControlBrush"),
            BorderThickness = new Thickness(0),
            Content = glyph,
            HorizontalContentAlignment = HorizontalAlignment.Center,
            VerticalContentAlignment = VerticalAlignment.Center,
        };
        AutomationProperties.SetName(button, name);
        if (!string.IsNullOrEmpty(name))
        {
            ToolTipService.SetToolTip(button, name);
        }

        button.Click += (_, _) => action();
        return button;
    }

    /// <summary>
    /// <c>GlassButtonStyle(.glass, size: .inline)</c>: the app's secondary
    /// button (DesignSystem.xaml), named by the core's accessibility words.
    /// </summary>
    public static Button InlineButton(UIElement content, string name, Action action)
    {
        var button = new Button
        {
            Style = (Style)Application.Current.Resources["TcSecondaryButtonStyle"],
            Content = content,
        };
        AutomationProperties.SetName(button, name);
        button.Click += (_, _) => action();
        return button;
    }

    /// <summary><c>GlassButtonStyle(.primary, small: true)</c>: the app's primary button.</summary>
    public static Button PrimaryButton(UIElement content, string name, Action action)
    {
        var button = new Button
        {
            Style = (Style)Application.Current.Resources["TcPrimaryButtonStyle"],
            Content = content,
        };
        AutomationProperties.SetName(button, name);
        button.Click += (_, _) => action();
        return button;
    }

    /// <summary>A glyph and a word side by side, spaced s2 (the Mac's button labels).</summary>
    public static StackPanel Label(params UIElement[] parts)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S2, VerticalAlignment = VerticalAlignment.Center };
        foreach (UIElement part in parts)
        {
            row.Children.Add(part);
        }

        return row;
    }

    /// <summary>A plain glyph-and-caption button (<c>GlassPressStyle</c>) with no chrome.</summary>
    public static Button PlainButton(UIElement content, string name, Action action)
    {
        var button = new Button
        {
            Content = content,
            Padding = new Thickness(0),
            Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent),
            BorderThickness = new Thickness(0),
        };
        AutomationProperties.SetName(button, name);
        if (content is FontIcon && !string.IsNullOrEmpty(name))
        {
            ToolTipService.SetToolTip(button, name);
        }

        button.Click += (_, _) => action();
        return button;
    }

    /// <summary><c>SettingsAwaiting</c> (SettingsStateRow.swift:29-33): the spinner alone, centred.</summary>
    public static FrameworkElement Awaiting() => new GlassSpinner
    {
        HorizontalAlignment = HorizontalAlignment.Center,
        VerticalAlignment = VerticalAlignment.Center,
    };

    /// <summary>
    /// The NEAR AI N alone in the brand blue (<c>GlassNearMark</c>,
    /// GlassNearWordmark.swift:76-89), square; the system ink under high
    /// contrast (checklist D2).
    /// </summary>
    public static FrameworkElement NearMark(double side)
    {
        var path = new Path
        {
            Data = NearMarkGeometry.Build(),
            Stretch = Stretch.Uniform,
            Width = side,
            Height = side,
            Fill = SystemSettingWatch.HighContrast ? ThemeBrushes.Get("TcInkPrimaryBrush") : new SolidColorBrush(Argb(NearWordmark.BrandBlue)),
        };
        AutomationProperties.SetAccessibilityView(path, AccessibilityView.Raw);
        return path;
    }

    /// <summary>
    /// The NEAR AI wordmark (<c>GlassNearWordmark</c>,
    /// GlassNearWordmark.swift:14-56): "near" in the menu item's mark ink,
    /// white on dark and black on light, "AI" in the brand blue, at
    /// <paramref name="height"/> with the artwork's aspect.
    /// </summary>
    public static FrameworkElement Wordmark(double height)
    {
        bool contrast = SystemSettingWatch.HighContrast;
        Brush near = contrast
            ? ThemeBrushes.Get("TcInkPrimaryBrush")
            : new SolidColorBrush(Argb(ThemeBrushes.Dark ? TraceCommons.Interop.Generated.HomeTrayInks.Dark.MenuItemMark : TraceCommons.Interop.Generated.HomeTrayInks.Light.MenuItemMark));
        Brush ai = contrast ? ThemeBrushes.Get("TcInkPrimaryBrush") : new SolidColorBrush(Argb(NearWordmark.BrandBlue));
        var art = new Canvas { Width = NearWordmark.ViewBox.Width, Height = NearWordmark.ViewBox.Height };
        foreach (string data in NearWordmark.Near)
        {
            art.Children.Add(new Path { Data = (Geometry)XamlBindingHelper.ConvertValue(typeof(Geometry), data), Fill = near });
        }

        foreach (string data in NearWordmark.Ai)
        {
            art.Children.Add(new Path { Data = (Geometry)XamlBindingHelper.ConvertValue(typeof(Geometry), data), Fill = ai });
        }

        var box = new Viewbox
        {
            Height = height,
            Width = height * NearWordmark.ViewBox.Width / NearWordmark.ViewBox.Height,
            Stretch = Stretch.Uniform,
            Child = art,
            HorizontalAlignment = HorizontalAlignment.Left,
        };
        AutomationProperties.SetAccessibilityView(box, AccessibilityView.Raw);
        return box;
    }

    public static Visibility Shown(bool value) => value ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>
    /// The automation name of the control that holds focus inside
    /// <paramref name="region"/>, so a region rebuilt from the store gives
    /// focus back to the same control (checklist O2).
    /// </summary>
    public static string? FocusedName(FrameworkElement region)
    {
        if (region.XamlRoot is null
            || Microsoft.UI.Xaml.Input.FocusManager.GetFocusedElement(region.XamlRoot) is not Control focused
            || !IsInside(focused, region))
        {
            return null;
        }

        string name = AutomationProperties.GetName(focused);
        return string.IsNullOrEmpty(name) ? null : name;
    }

    /// <summary>Focuses the enabled control named <paramref name="name"/> inside <paramref name="region"/>, if any.</summary>
    public static void Refocus(FrameworkElement region, string? name)
    {
        if (name is null)
        {
            return;
        }

        foreach (DependencyObject element in Descendants(region))
        {
            if (element is Control { IsEnabled: true } control && AutomationProperties.GetName(control) == name)
            {
                control.Focus(FocusState.Keyboard);
                return;
            }
        }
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

    private static System.Collections.Generic.IEnumerable<DependencyObject> Descendants(DependencyObject root)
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

    private static Windows.UI.Color Argb(uint argb) =>
        Windows.UI.Color.FromArgb((byte)(argb >> 24), (byte)(argb >> 16), (byte)(argb >> 8), (byte)argb);
}
