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
    /// (ChatWindowView.swift:331-334). Neither window's minimum counts: the
    /// Mac's setFrame is not held to minSize, and the owner chose the same here
    /// (2026-12-07), so the two never overlap. While the tile holds, each
    /// window's minimum is relaxed to its tiled width
    /// (<see cref="MinimumTrackWidth"/>).
    /// </summary>
    public static (PixelRect Chat, PixelRect Monitor) Halves(PixelRect work, double scale)
    {
        if (!(scale > 0))
        {
            scale = 1;
        }

        int gap = MonitorPaneLayout.ToPhysical(GapDips, scale);
        int half = Math.Max(0, (int)Math.Floor((work.Width - gap) / 2.0));
        return (new PixelRect(work.X, work.Y, half, work.Height), new PixelRect(work.X + half + gap, work.Y, half, work.Height));
    }

    /// <summary>
    /// The minimum track width a window reports through WM_GETMINMAXINFO:
    /// its normal minimum, or, while split view holds, no more than the
    /// outer width the tile gave it (<paramref name="tiledWidth"/>), so the
    /// tile can place it below its minimum and the window can stay there.
    /// </summary>
    public static int MinimumTrackWidth(int normal, int? tiledWidth) =>
        tiledWidth is int tiled ? Math.Min(normal, Math.Max(0, tiled)) : normal;

    /// <summary>
    /// Whether split view still holds: both windows shown, and each drawn
    /// exactly where the tile placed it. Any move or resize by the person,
    /// Chat closing or the Monitor hiding ends it, and with it the relaxed
    /// minimums. A frame that could not be read never holds.
    /// </summary>
    public static bool Holds(bool chatShown, bool monitorShown, PixelRect? chatPlaced, PixelRect? chatDrawn, PixelRect? monitorPlaced, PixelRect? monitorDrawn) =>
        chatShown && monitorShown
        && chatPlaced is not null && chatPlaced == chatDrawn
        && monitorPlaced is not null && monitorPlaced == monitorDrawn;
}
