using System;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.Controls;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Chat;

/// <summary>
/// The Chat app's offer to add the Gateway (spec 2026-12-17 section 4; macOS
/// <c>GatewayOffer</c> and <c>GatewayInstallControl</c>): one content dialog,
/// opened once on Chat's first open on a PC with no Gateway, and again from
/// the sidebar's "Add the Gateway" item. Its body is the Gateway line, then
/// the install control in place: Install; the stage, its progress and Cancel;
/// or the failure line and "Download in browser". Not now closes it. One
/// install at a time, UI thread only.
/// </summary>
/// <remarks>
/// Every word is macOS Chat's, from the core (<see cref="GatewayInstallWords"/>);
/// with any word missing nothing is offered. Accessibility names are the
/// same words. The dialog stays open while an install runs (no Not now, as on
/// macOS, where the modal is busy) and never opens a second dialog: the
/// failure shows inside it.
/// </remarks>
internal static class ChatGatewayOffer
{
    private static bool _open;
    private static bool _running;

    /// <summary>
    /// Whether the sidebar shows "Add the Gateway": the Chat app, no Gateway
    /// installed, and the words present.
    /// </summary>
    internal static bool ShowsMenuItem =>
        CurrentAppRole.Value == AppRole.Chat
        && GatewayInstallWords.Complete
        && !SiblingApp.IsInstalled(AppRoles.GatewayPackageName);

    /// <summary>
    /// The one-time offer, on the Chat window's first open: shown when
    /// <see cref="GatewayInstall.ShowsOneTimeOffer"/> holds, in the Chat app
    /// only, and never in a sample launch that writes nothing.
    /// </summary>
    internal static void OfferOnce(XamlRoot root, Action changed)
    {
        ShellPreferences preferences = ShellPreferences.Shared;
        if (CurrentAppRole.Value != AppRole.Chat
            || preferences.ReadOnly
            || !GatewayInstallWords.Complete
            || !GatewayInstall.ShowsOneTimeOffer(preferences.GatewayOfferSeen, SiblingApp.IsInstalled(AppRoles.GatewayPackageName)))
        {
            return;
        }

        _ = ShowAsync(root, changed);
    }

    /// <summary>The sidebar item: the same dialog, whether or not the offer was seen.</summary>
    internal static void Open(XamlRoot root, Action changed)
    {
        if (CurrentAppRole.Value != AppRole.Chat || !GatewayInstallWords.Complete)
        {
            return;
        }

        _ = ShowAsync(root, changed);
    }

    private static async Task ShowAsync(XamlRoot root, Action changed)
    {
        if (_open)
        {
            return;
        }

        _open = true;
        try
        {
            await ShowDialogAsync(root, changed).ConfigureAwait(true);
        }
        finally
        {
            _open = false;
        }
    }

    private static async Task ShowDialogAsync(XamlRoot root, Action changed)
    {
        var control = new ContentControl { HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var body = new StackPanel { Spacing = GlassTokens.Space.S6 };
        body.Children.Add(ChatLook.Text(GatewayInstallWords.GatewayLine, GlassTokens.Type.Body, "TcInkSecondaryBrush", wrap: true));
        body.Children.Add(control);

        var dialog = new ContentDialog
        {
            XamlRoot = root,
            Title = GatewayInstallWords.OfferTitle,
            Content = body,
            CloseButtonText = GatewayInstallWords.NotNow,
            DefaultButton = ContentDialogButton.None,
        };

        CancellationTokenSource? cancel = null;
        bool shown = false;
        dialog.Opened += (_, _) => shown = true;

        // While an install runs nothing closes the dialog, Escape included;
        // Cancel is the way out.
        dialog.Closing += (_, args) =>
        {
            if (_running)
            {
                args.Cancel = true;
            }
        };

        void ShowIdle()
        {
            dialog.CloseButtonText = GatewayInstallWords.NotNow;
            string install = GatewayInstallWords.Install;
            Button button = ChatLook.PrimaryButton(
                new TextBlock { Text = install },
                install,
                () => _ = InstallAsync());
            button.HorizontalAlignment = HorizontalAlignment.Left;
            control.Content = button;
        }

        // The progress row is built once per install and updated in place,
        // so focus on Cancel and a click on it survive every progress tick;
        // only a change of stage redraws it.
        var bar = new ProgressBar { Width = 80, Minimum = 0, Maximum = 1, VerticalAlignment = VerticalAlignment.Center };
        GatewayInstallState? shownStage = null;

        void ShowStage(GatewayInstallState stage, double fraction)
        {
            bool downloading = stage == GatewayInstallState.Downloading;
            bar.Value = fraction;
            bar.IsIndeterminate = !downloading || fraction <= 0;
            if (shownStage == stage)
            {
                return;
            }

            shownStage = stage;
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = GlassTokens.Space.S4 };
            if (bar.Parent is Panel previous)
            {
                previous.Children.Remove(bar);
            }

            row.Children.Add(bar);
            string words = downloading ? GatewayInstallWords.Downloading : GatewayInstallWords.Installing;
            TextBlock line = ChatLook.Text(words, GlassTokens.Type.Body, "TcInkSecondaryBrush");
            line.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(line);
            if (downloading)
            {
                // Cancel beside the download's progress, as on macOS.
                string cancelWord = GatewayInstallWords.Cancel;
                row.Children.Add(ChatLook.InlineButton(
                    ChatLook.Text(cancelWord, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600),
                    cancelWord,
                    () => cancel?.Cancel()));
            }

            control.Content = row;
        }

        void ShowFailed()
        {
            dialog.CloseButtonText = GatewayInstallWords.NotNow;
            var row = new StackPanel { Spacing = GlassTokens.Space.S4 };
            row.Children.Add(ChatLook.Text(GatewayInstallWords.Failed, GlassTokens.Type.Body, "TcInkSecondaryBrush", wrap: true));
            string browser = GatewayInstallWords.DownloadInBrowser;
            Button open = ChatLook.InlineButton(
                ChatLook.Text(browser, GlassTokens.Type.Label, "TcInkPrimaryBrush", weight: 600),
                browser,
                OpenBrowserFallback);
            open.HorizontalAlignment = HorizontalAlignment.Left;
            row.Children.Add(open);
            control.Content = row;
        }

        async Task InstallAsync()
        {
            if (_running)
            {
                return;
            }

            // Not the production Chat (staging, unpackaged): the feed serves
            // the production Gateway, so this build keeps the browser.
            bool production = GatewayInstall.IsProductionChat(PackageName(), MonitorWords.ChannelLabel);
            if (!GatewayInstall.OffersInstall(CurrentAppRole.Value, SiblingApp.IsInstalled(AppRoles.GatewayPackageName), production))
            {
                OpenBrowserFallback();
                Finish();
                dialog.Hide();
                return;
            }

            _running = true;
            dialog.CloseButtonText = string.Empty;
            shownStage = null;
            cancel = new CancellationTokenSource();
            ShowStage(GatewayInstallState.Downloading, 0);
            var progress = new Progress<double>(fraction =>
            {
                if (_running)
                {
                    ShowStage(GatewayInstall.StageFor(fraction), fraction);
                }
            });

            CancellationTokenSource running = cancel;
            GatewayInstallOutcome outcome;
            try
            {
                outcome = await new GatewayInstaller().InstallAsync(progress, running.Token).ConfigureAwait(true);
            }
            finally
            {
                _running = false;
                cancel = null;
                running.Dispose();
            }

            changed();
            switch (outcome)
            {
                case { State: GatewayInstallState.Done }:
                case { FailureLabel: GatewayInstall.FailureLaunch }:
                    // Installed and ours. A launch Windows refused still
                    // leaves it installed: the item goes, the offer closes.
                    Finish();
                    dialog.Hide();
                    break;
                case { FailureLabel: GatewayInstall.FailureCancelled }:
                    // Cancel goes back to Install, as on macOS.
                    ShowIdle();
                    break;
                default:
                    Finish();
                    ShowFailed();
                    break;
            }
        }

        ShowIdle();
        ContentDialogResult result = await DialogGuard.ShowOnceAsync(dialog).ConfigureAwait(true);
        if (shown && result == ContentDialogResult.None && !_running)
        {
            // Not now (or Escape): the one-time offer does not come back.
            Finish();
        }
    }

    /// <summary>Marks the one-time offer seen: on Not now or when an install finishes.</summary>
    private static void Finish() => ShellPreferences.Shared.GatewayOfferSeen = true;

    private static void OpenBrowserFallback() =>
        _ = Windows.System.Launcher.LaunchUriAsync(GatewayInstall.BrowserFallback);

    private static string? PackageName()
    {
        if (!PackageIdentity.IsPackaged())
        {
            return null;
        }

        try
        {
            return Windows.ApplicationModel.Package.Current.Id.Name;
        }
        catch (InvalidOperationException)
        {
            return null;
        }
    }
}
