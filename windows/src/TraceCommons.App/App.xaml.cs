using System;
using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App;

/// <summary>
/// Application entry point.
///
/// Deliberately thin: it creates the window and gets out of the way. The
/// daemon's lifetime belongs to <see cref="DaemonHost"/>, owned by the window,
/// so that "the app is running" and "the daemon is running" stay separable --
/// the window can report a daemon that failed to start instead of the process
/// dying at launch.
/// </summary>
public partial class App : Application
{
    private MainWindow? _window;

    public App()
    {
        // Before InitializeComponent, so a failure in App.xaml itself is logged.
        CrashGuard.Install(this);
        InitializeComponent();
    }

    /// <summary>
    /// The invite from a <c>tracecommons://</c> deep link this process was
    /// launched with, if any.
    /// </summary>
    /// <remarks>
    /// MSIX protocol activations carry their URI through AppInstance rather
    /// than argv. Unpackaged launches retain command-line parsing. Both use
    /// the existing deep-link validator and only prefill Connect.
    ///
    /// Never logged. It is a credential, and invites are reusable.
    /// </remarks>
    internal static string? PendingInvite { get; private set; }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        if (CurrentAppRole.Value == AppRole.Chat)
        {
            LaunchChatApp();
            return;
        }

        // Packaged installs use manifest registration; this helper only
        // registers the scheme for unpackaged installs. A recorded-sample
        // launch never points the scheme at itself.
        if (!Program.IsSampleLaunch)
        {
            UrlSchemeRegistration.EnsureRegistered();
            RunAtLogin.Refresh();
        }

        var activation = AppInstance.GetCurrent().GetActivatedEventArgs();
        string? protocolUri = activation.Kind == ExtendedActivationKind.Protocol
            ? (activation.Data as Windows.ApplicationModel.Activation.IProtocolActivatedEventArgs)?.Uri?.AbsoluteUri ?? string.Empty
            : null;
        PendingInvite = DeepLink.InitialInvite(protocolUri, Environment.GetCommandLineArgs());

        var window = new MainWindow();
        _window = window;
        // The shared core between the two NEAR AI apps: the Gateway takes it
        // from Chat, and an app whose host went away starts its own
        // (CoreHandover; NearAISuite.followCoreHost on macOS). The window's
        // host owns the signals and drops them when it is disposed.
        window.ViewModel.Host.FollowCoreHost();
        Program.ReceiveActivations(activation =>
        {
            string? invite = activation.Kind switch
            {
                ExtendedActivationKind.Protocol when activation.Data is Windows.ApplicationModel.Activation.IProtocolActivatedEventArgs protocol =>
                    DeepLink.InviteFrom(protocol.Uri?.AbsoluteUri),
                ExtendedActivationKind.Launch when activation.Data is Windows.ApplicationModel.Activation.ILaunchActivatedEventArgs launch =>
                    DeepLink.InviteFromCommandLine(launch.Arguments),
                _ => null,
            };
            window.DispatcherQueue.TryEnqueue(() => window.ReceiveActivation(invite));
        });
        bool login = AutostartCommand.IsLoginLaunch(Environment.GetCommandLineArgs(), activation.Kind == ExtendedActivationKind.StartupTask);
        if (PendingInvite is not null)
        {
            // An invite opens Connect, which is the Monitor's: no hold.
            _window.Activate();
        }
        else if (AutostartCommand.OpensWindow(login, window.TrayPresent, hasInvite: false))
        {
            // A launch the person started: no window until the core and the
            // flags have said, then Chat or the Monitor (owner, 2026-12-06).
            _ = Observed.Run(window.OpenAtLaunchAsync(), "launch-open");
        }
        else
        {
            _ = Observed.Run(window.StartInTrayAsync(), "tray-start");
        }
    }

    /// <summary>
    /// The Chat app (spec section 2; <c>NearAIChatShell</c> on macOS):
    /// straight into Chat. No URL scheme or run-at-login registration (Chat
    /// drops the protocol and the StartupTask), no invite, no tray start.
    /// The hidden main window still owns the core and the handover, and
    /// closing Chat closes it, which stops both.
    /// </summary>
    private void LaunchChatApp()
    {
        // Its main window is never shown, and its Chat window closes before
        // the orderly shutdown runs: the process ends only when that
        // shutdown says so (MainWindow.OnClosed), not with the last window.
        DispatcherShutdownMode = DispatcherShutdownMode.OnExplicitShutdown;
        var window = new MainWindow();
        _window = window;
        window.ViewModel.Host.FollowCoreHost();
        Program.ReceiveActivations(activation => window.DispatcherQueue.TryEnqueue(() =>
        {
            window.ReceiveActivation(null);
            _ = Observed.Run(window.ReceiveChatHandoffAsync(), "chat-handoff");
        }));
        window.OpenChatAppAtLaunch();
        _ = Observed.Run(window.ReceiveChatHandoffAsync(), "chat-handoff");
    }
}
