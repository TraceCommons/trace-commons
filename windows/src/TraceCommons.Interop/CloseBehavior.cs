namespace TraceCommons.Interop;

public enum CloseRequestOutcome
{
    Quit,
    HideToTray,
    AskToQuit,
    KeepConfirmationVisible,

    /// <summary>
    /// Another main window (Chat or the Monitor) is still visible: only this
    /// window goes, and the app, its tray and its daemon stay as they are.
    /// </summary>
    CloseThisWindowOnly,

    /// <summary>
    /// The last visible main window closed with no tray icon: the window goes
    /// and the app keeps running, hidden, as the Mac's menu-bar app does.
    /// Start, a second launch or the edge rail opens it again; Chat's and the
    /// rail's Quit buttons quit it.
    /// </summary>
    KeepRunningHidden,
}

/// <summary>Keep window dismissal separate from stopping the hosted daemon.</summary>
/// <remarks>
/// Closing a window never quits: the Mac's app lives on in the menu bar when
/// its last window closes (TraceCommonsAppMain.swift, a <c>MenuBarExtra</c>;
/// AppDelegate.swift does not override
/// <c>applicationShouldTerminateAfterLastWindowClosed</c>, whose AppKit
/// default is false), and Quit is an explicit button.
/// </remarks>
public static class CloseBehavior
{
    /// <param name="otherMainWindowVisible">
    /// Whether the app's other main window is visible: Chat while the
    /// Monitor closes, or the Monitor while Chat closes.
    /// </param>
    public static CloseRequestOutcome OnWindowClose(
        bool quitConfirmed, bool trayPresent, bool confirmationPending, bool otherMainWindowVisible = false)
    {
        if (quitConfirmed)
        {
            return CloseRequestOutcome.Quit;
        }
        if (confirmationPending)
        {
            return CloseRequestOutcome.KeepConfirmationVisible;
        }
        if (otherMainWindowVisible)
        {
            return CloseRequestOutcome.CloseThisWindowOnly;
        }
        if (trayPresent)
        {
            return CloseRequestOutcome.HideToTray;
        }
        return CloseRequestOutcome.KeepRunningHidden;
    }
}
