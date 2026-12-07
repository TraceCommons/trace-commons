using System;

namespace TraceCommons.Interop.Shell;

/// <summary>A window rectangle in physical pixels.</summary>
public readonly record struct PixelRect(int X, int Y, int Width, int Height);

/// <summary>
/// How far a window's outer rectangle reaches past what is drawn, in
/// physical pixels: the invisible resize borders Windows adds around a
/// window, which <c>AppWindow.MoveAndResize</c> includes and
/// <c>DWMWA_EXTENDED_FRAME_BOUNDS</c> leaves out.
/// </summary>
public readonly record struct FrameInsets(int Left, int Top, int Right, int Bottom)
{
    public static FrameInsets None => default;

    /// <summary>
    /// The insets from a window's outer rectangle and the frame DWM draws
    /// (<c>DWMWA_EXTENDED_FRAME_BOUNDS</c>), both in screen pixels.
    /// </summary>
    public static FrameInsets Between(PixelRect outer, PixelRect drawn) => new(
        Math.Max(0, drawn.X - outer.X),
        Math.Max(0, drawn.Y - outer.Y),
        Math.Max(0, outer.X + outer.Width - (drawn.X + drawn.Width)),
        Math.Max(0, outer.Y + outer.Height - (drawn.Y + drawn.Height)));

    /// <summary>The outer rectangle that draws <paramref name="visible"/>.</summary>
    public PixelRect Outer(PixelRect visible) =>
        new(visible.X - Left, visible.Y - Top, visible.Width + Left + Right, visible.Height + Top + Bottom);
}

/// <summary>
/// Split view (<c>ChatWindowView.tileWithMonitor</c>,
/// ChatWindowView.swift:327-344): Chat on the left half of the work area of
/// Chat's own screen, the Monitor on the right half, a pane gap between them,
/// at once, with no animation. Physical pixels, per-monitor DPI.
/// </summary>
public static class SplitViewGeometry
{
    /// <summary><c>GlassTokens.Space.paneGap</c> (ChatWindowView.swift:330), the generated token.</summary>
    public const double GapDips = GlassTokens.Space.PaneGap;

    /// <summary>
    /// The drawn rectangles for Chat (left) and the Monitor (right) on a
    /// work area <paramref name="work"/> at <paramref name="scale"/>:
    /// <c>half = floor((width - gap) / 2)</c>, Chat at the work area's left,
    /// the Monitor at <c>left + half + gap</c>, both the work area's height
    /// (ChatWindowView.swift:331-334). When the Monitor's minimum width
    /// (<paramref name="monitorMinWidth"/>, physical pixels) exceeds the half,
    /// the Monitor takes its minimum against the right edge and Chat the rest,
    /// as AppKit's clamp leaves it.
    /// </summary>
    public static (PixelRect Chat, PixelRect Monitor) Halves(PixelRect work, double scale, int monitorMinWidth = 0)
    {
        if (!(scale > 0))
        {
            scale = 1;
        }

        int gap = MonitorPaneLayout.ToPhysical(GapDips, scale);
        int half = (int)Math.Floor((work.Width - gap) / 2.0);
        int chatWidth = half;
        int monitorWidth = half;
        if (monitorMinWidth > half)
        {
            monitorWidth = Math.Min(monitorMinWidth, work.Width);
            chatWidth = Math.Max(0, work.Width - monitorWidth - gap);
        }

        int monitorX = monitorWidth == half ? work.X + half + gap : work.X + work.Width - monitorWidth;
        return (new PixelRect(work.X, work.Y, chatWidth, work.Height), new PixelRect(monitorX, work.Y, monitorWidth, work.Height));
    }
}
