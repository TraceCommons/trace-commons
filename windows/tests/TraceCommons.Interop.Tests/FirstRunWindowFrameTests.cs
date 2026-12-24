using System;
using System.Collections.Generic;
using System.IO;
using TraceCommons.Interop.FirstRun;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// The first-run window's first frame and minimum: wholly on the work area,
/// the Mac's size wherever the display has room.
/// </summary>
public sealed class FirstRunWindowFrameTests
{
    public static IEnumerable<object[]> Frames() => new[]
    {
        // A 1024x768 display whose work area ends at 720 (the taskbar), the
        // window opened at y = 60: it fits whole, moved up to stay on.
        new object[] { new LayoutRect(81, 60, 762, 674), 1.0, 2.0, 2.0, new LayoutRect(0, 0, 1024, 720), new LayoutRect(81, 46, 762, 674) },
        // 1920x1080: room enough, so the Mac's size where Windows put it.
        new object[] { new LayoutRect(529, 135, 762, 674), 1.0, 2.0, 2.0, new LayoutRect(0, 0, 1920, 1032), new LayoutRect(529, 135, 762, 674) },
        // Windows' first size is not the first run's: the frame takes that size.
        new object[] { new LayoutRect(200, 100, 640, 480), 1.0, 2.0, 2.0, new LayoutRect(0, 0, 1920, 1032), new LayoutRect(200, 100, 762, 674) },
        // 1024x768 at 125%: 952 by 842 is held to the work area's height.
        new object[] { new LayoutRect(40, 20, 952, 842), 1.25, 2.0, 2.0, new LayoutRect(0, 0, 1024, 720), new LayoutRect(40, 0, 952, 720) },
        // A second monitor below the first: its own work area's origin counts.
        new object[] { new LayoutRect(100, 1500, 762, 674), 1.0, 2.0, 2.0, new LayoutRect(0, 1080, 1920, 1032), new LayoutRect(100, 1438, 762, 674) },
    };

    [Theory]
    [MemberData(nameof(Frames))]
    public void TheFirstRunWindowIsWhollyOnTheWorkArea(LayoutRect frame, double scale, double extraWidth, double extraHeight, LayoutRect work, LayoutRect want)
    {
        Assert.Equal(want, FirstRunStageLayout.FirstWindowFrame(frame, scale, extraWidth, extraHeight, work));
    }

    [Theory]
    // Room enough: the Mac's minimum, 760 by 640, its title bar and the frame.
    [InlineData(1.0, 1920, 1032, 762, 674)]
    // 1024x768 at 125%: 842 tall would put the window past the 720 work area.
    [InlineData(1.25, 1024, 720, 952, 720)]
    public void TheMinimumNeverExceedsTheWorkArea(double scale, double workWidth, double workHeight, int width, int height)
    {
        Assert.Equal((width, height), FirstRunStageLayout.MinimumWindow(scale, 2, 2, new LayoutRect(0, 0, workWidth, workHeight)));
    }

    [Fact]
    public void TheFirstRunWindowIsSizedWithTheFirstFrame()
    {
        string path = Path.Combine(AppContext.BaseDirectory, "shell-source", "TraceCommons.App/FirstRunWindow.xaml.cs.txt");
        string source = File.ReadAllText(path);
        Assert.Contains("FirstRunStageLayout.FirstWindowFrame(", source);
        Assert.Contains("FirstRunStageLayout.MinimumWindow(", source);

        // The stage starts below the title bar in the layout, the drawing and the size alike.
        string xaml = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "shell-source", "TraceCommons.App/FirstRunWindow.xaml.txt"));
        Assert.Contains($"x:Name=\"DragStrip\" Height=\"{FirstRunStageLayout.TitleBar}\"", xaml);
        Assert.Contains($"VerticalAlignment=\"Center\" Margin=\"0,{FirstRunStageLayout.TitleBar},0,0\"", xaml);
        Assert.Contains("topInset: FirstRunStageLayout.TitleBar", source);
    }
}
