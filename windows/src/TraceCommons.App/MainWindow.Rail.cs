using System;
using System.Collections.Generic;
using TraceCommons.Interop.Chat;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// The tray flyout and the edge rail (W13): the window's half. The flyout is
/// made on the first tray click; the rail exists only while Settings' switch
/// is on (off by default, as on the Mac).
/// </summary>
public sealed partial class MainWindow
{
    private TrayFlyoutWindow? _flyout;
    private EdgeRailWindow? _rail;
    private bool _flyoutWired;

    /// <summary>Shows or removes the rail to match Settings' switch (EdgeRailController.apply).</summary>
    private void ApplyEdgeRail()
    {
        if (!_flyoutWired)
        {
            _flyoutWired = true;
            _tray.FlyoutRequested += anchor => DispatcherQueue.TryEnqueue(() => ShowFlyout(anchor));
        }

        if (_closed)
        {
            return;
        }

        if (_prefs.EdgeRail && _rail is null)
        {
            _rail = new EdgeRailWindow(
                () => _homeModel?.AccountTiles ?? Array.Empty<HomeTile>(),
                () => _homeModel?.TraceTiles ?? Array.Empty<HomeTile>(),
                CreateSubscriptionUsageModel(),
                tab =>
                {
                    // The app's tile (tab null) is OpenMonitor.request(nil)
                    // (EdgeRailView.swift:119-122): Chat while
                    // chat_main_experience is on, the Monitor otherwise.
                    if (tab is MonitorTab t)
                    {
                        BringForward();
                        OpenTab(t);
                    }
                    else
                    {
                        OpenApp(null);
                    }
                },
                ShowSettingsWindow,
                () => ChatOn,
                RailChatList,
                () => _chatWords ??= ChatWords.Load(),
                route => route.Perform(_chatNavigation, () => { }, OpenApp),
                OnTrayQuitRequested);
        }
        else if (!_prefs.EdgeRail && _rail is not null)
        {
            _rail.Close();
            _rail = null;
        }
    }

    private void ShowFlyout((int X, int Y) anchor)
    {
        if (_closed)
        {
            return;
        }

        // The flyout's open is the generic open: Chat while chat_main_experience is on.
        _flyout ??= new TrayFlyoutWindow(() => OpenApp(null), ShowSettingsWindow);
        _flyout.ShowAt(anchor, _tray.HeaderLine, _tray.WeekLine, _tray.PrivateAILine, _tray.MarkTooltip);
    }

    /// <summary>Closes the tool windows with the main window, so none outlives it.</summary>
    private void CloseToolWindows()
    {
        _flyout?.Close();
        _flyout = null;
        _rail?.Close();
        _rail = null;
    }
}
