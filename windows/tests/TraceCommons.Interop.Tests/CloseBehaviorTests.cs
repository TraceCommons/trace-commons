using TraceCommons.Interop;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Owner, 2026-12-07: with chat_main_experience off, closing is the pre-Chat
/// rule (the rows of CloseBehaviorTests at the base, 688727828: a reachable
/// tray hides, otherwise ask to quit); with it on, closing never quits, as
/// the Mac's menu-bar app lives on after its last window closes
/// (TraceCommonsAppMain.swift:109, <c>MenuBarExtra</c>). Only a confirmed,
/// explicit Quit lets a close through, flag on or off.
/// </summary>
public sealed class CloseBehaviorTests
{
    [Theory]
    // Flag off: the pre-Chat table, unchanged.
    [InlineData(false, false, false, false, false, CloseRequestOutcome.AskToQuit)]
    [InlineData(false, true, false, false, false, CloseRequestOutcome.HideToTray)]
    [InlineData(false, false, true, false, false, CloseRequestOutcome.KeepConfirmationVisible)]
    [InlineData(false, true, true, false, false, CloseRequestOutcome.KeepConfirmationVisible)]
    [InlineData(true, false, false, false, false, CloseRequestOutcome.Quit)]
    [InlineData(true, true, false, false, false, CloseRequestOutcome.Quit)]
    [InlineData(true, false, true, false, false, CloseRequestOutcome.Quit)]
    [InlineData(true, true, true, false, false, CloseRequestOutcome.Quit)]
    // Flag on, the last visible main window: to the tray, or with no tray kept running hidden. Never a quit prompt.
    [InlineData(false, true, false, false, true, CloseRequestOutcome.HideToTray)]
    [InlineData(false, false, false, false, true, CloseRequestOutcome.KeepRunningHidden)]
    // Flag on, one of two visible main windows (Chat and the Monitor): only that one goes, tray or not.
    [InlineData(false, false, false, true, true, CloseRequestOutcome.CloseThisWindowOnly)]
    [InlineData(false, true, false, true, true, CloseRequestOutcome.CloseThisWindowOnly)]
    // Flag on: a confirmation already up stays up, and a confirmed Quit goes through.
    [InlineData(false, false, true, false, true, CloseRequestOutcome.KeepConfirmationVisible)]
    [InlineData(true, false, false, true, true, CloseRequestOutcome.Quit)]
    public void ClosingFollowsTheFlag(
        bool confirmed, bool trayPresent, bool confirmationPending, bool otherVisible, bool chatOn, CloseRequestOutcome expected)
    {
        Assert.Equal(expected, CloseBehavior.OnWindowClose(confirmed, trayPresent, confirmationPending, otherVisible, chatOn));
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
