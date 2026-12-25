using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// Quitting the Gateway while the Chat app uses the core this process runs:
/// the app is away at once, and ends when <see cref="QuitWait"/> says the
/// core is no longer needed. Opening the Gateway again cancels it.
/// </summary>
public sealed partial class MainWindow
{
    /// <summary>The open preview sheets, which the main window does not otherwise keep.</summary>
    private readonly List<Window> _previews = new();

    /// <summary>What the waiting quit hid, in the order it was hidden.</summary>
    private readonly List<Window> _hiddenByQuit = new();

    private QuitWait? _quitWaitState;
    private Guid _quitId;

    private QuitWait Quitting => _quitWaitState ??= new QuitWait(
        () => ChatUsesOurCore,
        () => _host.CallAsync(CoreHandover.ReadyMethod, $"{{\"reserve_quit\":\"{_quitId:D}\"}}"));

    /// <summary>This app runs the core, and the Chat app is open on it.</summary>
    private bool ChatUsesOurCore => !IsChatApp && _host.HostsCore && _host.ChatRunning;

    /// <summary>Closing, or away until Chat is done: nothing opens by itself.</summary>
    private bool Leaving => _closed || Quitting.Waiting;

    /// <summary>The confirmed quit: at once, or as soon as Chat no longer needs the core.</summary>
    private async Task FinishQuitAsync()
    {
        if (Quitting.Active || _closed)
        {
            return;
        }

        Guid quit = _quitId = Guid.NewGuid();
        try
        {
            if (!await Quitting.RunAsync(HideWhileQuitWaits) || _closed)
            {
                return;
            }

            _quitConfirmed = true;
            Close();
        }
        finally
        {
            // Reopened even as a final probe was in flight. Release only
            // this quit's reservation, after its last answer arrived.
            if (!_closed && !_quitConfirmed && _host.HostsCore)
            {
                await _host.CallAsync(CoreHandover.ReadyMethod, $"{{\"cancel_quit\":\"{quit:D}\"}}");
            }
        }
    }

    /// <summary>
    /// Hidden rather than closed: a sign-in one of them started may be what
    /// is being waited for, and opening the app again shows them as they were.
    /// </summary>
    private void HideWhileQuitWaits()
    {
        _tray.SetShown(false);
        CloseToolWindows();
        var others = new List<Window?> { _settingsWindow, _chatWindow, _aboutWindow, _onboarding, _sessionRoots };
        others.AddRange(_previews);
        foreach (Window? other in others)
        {
            if (other is { AppWindow.IsVisible: true })
            {
                // One that closes itself meanwhile has nothing to show again.
                _hiddenByQuit.Add(other);
                other.Closed += (_, _) => _hiddenByQuit.Remove(other);
                other.AppWindow.Hide();
            }
        }

        SetHiddenToTray(true);
        AppWindow.Hide();
    }

    /// <summary>The app was opened again while its quit waited: it stays, with its windows.</summary>
    private void CancelQuitWait()
    {
        bool waited = Quitting.Waiting;
        Quitting.Cancel();
        if (!waited)
        {
            return;
        }

        _tray.SetShown(true);
        ApplyEdgeRail();
        BringForward();
        foreach (Window hidden in _hiddenByQuit)
        {
            hidden.AppWindow.Show();
        }

        _hiddenByQuit.Clear();
        _ = Observed.Run(RefreshTrayAsync(), "quit-cancelled");
    }
}
