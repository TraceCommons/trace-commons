using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Split view, the Mac's <c>tileWithMonitor</c> (ChatWindowView.swift:327-344):
/// <c>halfWidth = floor((width - paneGap) / 2)</c>, Chat at <c>minX</c>, the
/// Monitor at <c>minX + halfWidth + paneGap</c>, both the full visible
/// height; paneGap 10 (GlassTokens.swift:520). The expected rectangles are
/// that arithmetic worked by hand for each work area, in physical pixels.
/// </summary>
public sealed class SplitViewGeometryTests
{
    [Theory]
    // 1920 wide at 100%: floor((1920 - 10) / 2) = 955; the Monitor at 965.
    [InlineData(0, 0, 1920, 1040, 1.0, 0, 955, 965, 955)]
    // 150%: the gap is 15 px; floor((2880 - 15) / 2) = 1432; the Monitor at 1447.
    [InlineData(0, 0, 2880, 1560, 1.5, 0, 1432, 1447, 1432)]
    // 125%: gap ceil(12.5) = 13; floor((2400 - 13) / 2) = 1193; Monitor at 1206.
    [InlineData(0, 0, 2400, 1300, 1.25, 0, 1193, 1206, 1193)]
    // A second monitor left of the primary, negative origin: offsets carry.
    [InlineData(-1920, 40, 1920, 1000, 1.0, -1920, 955, -955, 955)]
    public void ChatTakesTheLeftHalfAndTheMonitorTheRightAfterThePaneGap(
        int x, int y, int width, int height, double scale, int chatX, int chatWidth, int monitorX, int monitorWidth)
    {
        (PixelRect chat, PixelRect monitor) = SplitViewGeometry.Halves(new PixelRect(x, y, width, height), scale);
        Assert.Equal(new PixelRect(chatX, y, chatWidth, height), chat);
        Assert.Equal(new PixelRect(monitorX, y, monitorWidth, height), monitor);
    }

    /// <summary>
    /// A Monitor whose minimum width is wider than the half keeps its
    /// minimum against the right edge, and Chat takes what is left of the
    /// gap, as AppKit's clamp leaves the Mac's frames: 1920 - 1000 - 10 = 910.
    /// </summary>
    [Fact]
    public void AMonitorWiderThanTheHalfKeepsItsMinimum()
    {
        (PixelRect chat, PixelRect monitor) = SplitViewGeometry.Halves(new PixelRect(0, 0, 1920, 1040), 1.0, monitorMinWidth: 1000);
        Assert.Equal(new PixelRect(0, 0, 910, 1040), chat);
        Assert.Equal(new PixelRect(920, 0, 1000, 1040), monitor);
    }

    /// <summary>
    /// The invisible resize borders: a window whose DWM frame is 7 px inside
    /// its outer rectangle on the left, right and bottom is moved 7 px
    /// further out on each, so the drawn frame lands on the half.
    /// </summary>
    [Fact]
    public void TheInvisibleBordersArePaddedBackOn()
    {
        FrameInsets insets = FrameInsets.Between(new PixelRect(100, 100, 1000, 800), new PixelRect(107, 100, 986, 793));
        Assert.Equal(new FrameInsets(7, 0, 7, 7), insets);
        Assert.Equal(new PixelRect(-7, 0, 969, 1047), insets.Outer(new PixelRect(0, 0, 955, 1040)));
    }
}
