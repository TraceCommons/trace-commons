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
    // tc-win-az at 150%: floor((1920 - 15) / 2) = 952, below both windows'
    // minimums (Chat 1144, the Monitor 1219 or more): the halves still hold.
    [InlineData(0, 0, 1920, 1008, 1.5, 0, 952, 967, 952)]
    // tc-win-az at 125%: floor((1920 - 13) / 2) = 953; the Monitor at 966.
    [InlineData(0, 0, 1920, 1020, 1.25, 0, 953, 966, 953)]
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
    /// The minimum a window reports: its normal one, or while tiled no more
    /// than its tiled width. Numbers from tc-win-az at 150%: Chat's 760-DIP
    /// minimum is 1162 px outer (1140 client and 22 of frame), its tiled half 970 px outer.
    /// </summary>
    [Theory]
    [InlineData(1162, null, 1162)]
    [InlineData(1162, 970, 970)]
    [InlineData(812, 969, 812)]
    public void TheMinimumIsRelaxedToTheTiledWidthOnlyWhileTiled(int normal, int? tiled, int expected) =>
        Assert.Equal(expected, SplitViewGeometry.MinimumTrackWidth(normal, tiled));

    public static TheoryData<bool, bool, PixelRect?, PixelRect?, PixelRect?, PixelRect?, bool> HoldsCases()
    {
        var chat = new PixelRect(0, 0, 952, 1008);
        var monitor = new PixelRect(967, 0, 952, 1008);
        var moved = new PixelRect(20, 0, 952, 1008);
        var wider = new PixelRect(967, 0, 1000, 1008);
        return new()
        {
            { true, true, chat, chat, monitor, monitor, true },
            { true, true, chat, moved, monitor, monitor, false },
            { true, true, chat, chat, monitor, wider, false },
            { false, true, chat, chat, monitor, monitor, false },
            { true, false, chat, chat, monitor, monitor, false },
            { true, true, chat, null, monitor, monitor, false },
            { true, true, null, null, monitor, monitor, false },
        };
    }

    /// <summary>Split view holds only while both windows are shown and drawn where the tile placed them.</summary>
    [Theory]
    [MemberData(nameof(HoldsCases))]
    public void SplitViewHoldsOnlyWhereTheTilePlacedBothWindows(
        bool chatShown, bool monitorShown, PixelRect? chatPlaced, PixelRect? chatDrawn, PixelRect? monitorPlaced, PixelRect? monitorDrawn, bool expected) =>
        Assert.Equal(expected, SplitViewGeometry.Holds(chatShown, monitorShown, chatPlaced, chatDrawn, monitorPlaced, monitorDrawn));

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
