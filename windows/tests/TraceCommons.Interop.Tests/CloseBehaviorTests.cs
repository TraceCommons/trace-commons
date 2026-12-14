using TraceCommons.Interop;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Closing never quits: the Mac's menu-bar app lives on after its last window
/// closes (TraceCommonsAppMain.swift, <c>MenuBarExtra</c>). Only a confirmed,
/// explicit Quit lets a close through.
/// </summary>
public sealed class CloseBehaviorTests
{
    [Theory]
    // The last visible main window: to the tray, or with no tray kept running hidden. Never a quit prompt.
    [InlineData(false, true, false, false, CloseRequestOutcome.HideToTray)]
    [InlineData(false, false, false, false, CloseRequestOutcome.KeepRunningHidden)]
    // One of two visible main windows (Chat and the Monitor): only that one goes, tray or not.
    [InlineData(false, false, false, true, CloseRequestOutcome.CloseThisWindowOnly)]
    [InlineData(false, true, false, true, CloseRequestOutcome.CloseThisWindowOnly)]
    // A confirmation already up stays up, and a confirmed Quit goes through.
    [InlineData(false, false, true, false, CloseRequestOutcome.KeepConfirmationVisible)]
    [InlineData(false, true, true, false, CloseRequestOutcome.KeepConfirmationVisible)]
    [InlineData(true, false, false, false, CloseRequestOutcome.Quit)]
    [InlineData(true, true, false, false, CloseRequestOutcome.Quit)]
    [InlineData(true, false, true, false, CloseRequestOutcome.Quit)]
    [InlineData(true, true, true, false, CloseRequestOutcome.Quit)]
    [InlineData(true, false, false, true, CloseRequestOutcome.Quit)]
    public void ClosingFollowsWindowAndTrayState(
        bool confirmed, bool trayPresent, bool confirmationPending, bool otherVisible, CloseRequestOutcome expected)
    {
        Assert.Equal(expected, CloseBehavior.OnWindowClose(confirmed, trayPresent, confirmationPending, otherVisible));
    }

    /// <summary>
    /// Chat's and the rail's Quit buttons carry the core's own Quit word, the
    /// one the Mac's rail button reads (<c>MenuWords.quit</c> = monitor
    /// table <c>quit</c>, MenuBarGlassPanel.swift:1072, EdgeRailView.swift:251;
    /// preview_copy.rs:1632 "Quit"), read through the real FFI.
    /// </summary>
    [Fact]
    public void TheQuitButtonsReadTheCoresQuitWord()
    {
        Assert.Equal("Quit", TraceCommons.Interop.Shell.MonitorWords.Quit);
    }
}
