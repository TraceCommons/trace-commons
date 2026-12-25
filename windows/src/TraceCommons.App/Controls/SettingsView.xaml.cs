using System;
using System.Threading.Tasks;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using TraceCommons.App.ViewModels;
using TraceCommons.Interop;
using TraceCommons.Interop.Shell;

namespace TraceCommons.App.Controls;

/// <summary>
/// The Settings screen's markup and wiring.
///
/// Thin by design, like <see cref="HistoryView"/> and <see cref="PreviewSheet"/>:
/// device behavior lives in <see cref="ContributorSettingsViewModel"/> and
/// profile behavior in <see cref="PublicProfileViewModel"/>. Contract shapes
/// and serializers live one layer further down in TraceCommons.Interop so
/// they can be tested off Windows. This file wires controls and one dialog.
///
/// Nothing here is logged. A handle and a bio are public by construction, but
/// they are contributor identity and never reach a log line.
/// </summary>
public sealed partial class SettingsView : UserControl
{
    private bool _tokenContributionDialogOpen;
    private bool _inferenceEvidenceDialogOpen;

    public SettingsView(DaemonHost host, LegacyMigrationOfferViewModel legacyOffer, UpdateCheckClock updateChecks)
    {
        LegacyOffer = legacyOffer ?? throw new ArgumentNullException(nameof(legacyOffer));
        ArgumentNullException.ThrowIfNull(updateChecks);
        InitializeComponent();
        BuildSections(host, updateChecks);
        LegacyOfferView.Offer = LegacyOffer;
        ManagedTerminalHost.Content = new ManagedTerminalPicker(host);
        ManagedFavoritesHost.Content = new ManagedFavoritesCard(host);

        // Gateway Chat tools, under the favourite models as on the Mac
        // (PrivateAISection.swift:66-68).
        BodyPrivateAI.Children.Insert(
            BodyPrivateAI.Children.IndexOf(ManagedFavoritesHost) + 1,
            new global::TraceCommons.App.Controls.Settings.ChatToolsSettingsSection(host, () => SettingsOwnerHandle));
        BodySavedAccounts.Children.Add(new ManagedSessionsView(host, savedAccounts: true));
        PrivateAILedgerFeedHost.Content = new PrivateAILedgerFeedCard(host);
        InitializeShellSwitches();

        // The Traces map's style (W6-D1), its card in General after the edge
        // rail, as the Mac's (GeneralSection.swift:28); left out when the
        // core gave no words for it.
        if (MapStyleSwitch.Build() is { } mapStyle)
        {
            MapStyleHost.Content = mapStyle;
        }
        else
        {
            MapStyleCard.Visibility = Visibility.Collapsed;
        }

        ViewModel = new PublicProfileViewModel((method, parameters) => host.CallAsync(method, parameters), host.Account);
        ViewModel.PropertyChanged += (_, e) =>
        {
            if (e.PropertyName is nameof(ViewModel.ReadFailed) or nameof(ViewModel.ShowsReadNotice))
            {
                DrawProfileReadNotice();
            }
        };
        DrawProfileReadNotice();
        Settings = new ContributorSettingsViewModel(host);
        Settings.ConsentReadChanged += DrawConsentReadNotice;
        DrawConsentReadNotice();
        Settings.AuditReadChanged += DrawAuditNotice;
        DrawAuditNotice();
        Loaded += OnFirstLoaded;
    }

    /// <summary>
    /// The change log's read notice: a spinner until list_audit answers,
    /// then the failure line with Retry while nothing has answered
    /// (ChangesSection.swift:11-15); nothing once a read answered.
    /// </summary>
    private void DrawAuditNotice()
    {
        AuditLogRead audit = Settings.Audit;
        AuditNoticeHost.Content = audit.ShowsReadNotice
            ? global::TraceCommons.App.Controls.Settings.SettingsCards.ReadNotice(audit.ReadFailed, async (_, _) => await Settings.RetryAuditAsync())
            : null;
    }

    public PublicProfileViewModel ViewModel { get; }

    /// <summary>The offer to move a legacy invite identity, shared with the notices card.</summary>
    public LegacyMigrationOfferViewModel LegacyOffer { get; }

    public ContributorSettingsViewModel Settings { get; }

    /// <summary>
    /// Reads the profile once the view is on screen rather than in the
    /// constructor, matching <see cref="HistoryView"/>: an IPC call that runs
    /// before the pane has been laid out reads as the nav click having done
    /// nothing.
    /// </summary>
    private async void OnFirstLoaded(object sender, RoutedEventArgs e)
    {
        Loaded -= OnFirstLoaded;
        await Task.WhenAll(ViewModel.LoadAsync(), Settings.LoadAsync(), Settings.RefreshStartupAsync());
    }

    internal void ShowPrivateAIControls(PrivateInferenceView page)
    {
        var controls = new PrivateInferenceSettingsView(page.ViewModel);
        controls.Loaded += async (_, _) => await page.EnsureLoadedAsync();
        PrivateInferenceSettingsHost.Content = controls;
        AccountCredentialHost.Content = new PrivateInferenceSettingsView(page.ViewModel, accountOnly: true);
        if (page.ViewModel.Available)
            PrivateAIFundingHost.Content = new NearAiFundingCard(page.ViewModel.SettingsFunding);
    }

    internal void BringPrivateAIIntoView()
    {
        void ScrollWhenArranged() => DispatcherQueue.TryEnqueue(
            Microsoft.UI.Dispatching.DispatcherQueuePriority.Low,
            () => ScrollTo(SettingsSection.PrivateAI));

        if (IsLoaded)
        {
            ScrollWhenArranged();
            return;
        }

        Loaded += OnLoaded;
        void OnLoaded(object sender, RoutedEventArgs e)
        {
            Loaded -= OnLoaded;
            ScrollWhenArranged();
        }
    }

    /// <summary>
    /// Asks the window to start the first run once "Set up again" unenrolled
    /// this device. The window owns the onboarding navigation.
    /// </summary>
    public event EventHandler? SetUpAgainRequested;

    /// <summary>
    /// Opens the About window (spec W24-D1 (a): a row in Settings and one in
    /// the tray menu). Raised for the window to open, as the others are.
    /// </summary>
    public event EventHandler? AboutRequested;

    /// <summary>The About row's word: "About" and the app's name (<c>about_app</c>).</summary>
    public string AboutTitle => TraceCommons.Interop.Shell.AboutLines.Title;

    private void OnAbout(object sender, RoutedEventArgs e) => AboutRequested?.Invoke(this, EventArgs.Empty);

    private bool _setUpAgainDialogOpen;

    /// <summary>
    /// "Set up again" asks first, in the Rust's words. Only the primary
    /// button unenrolls; Cancel, Escape, Enter and a dialog that never
    /// appeared change nothing.
    /// </summary>
    private async void OnSetUpAgain(object sender, RoutedEventArgs e)
    {
        // Not while another settings write runs: the confirmation would ask
        // for something that could not start.
        if (_setUpAgainDialogOpen || (!Settings.HasAccountAttention && !CanSetUpAccountAgain) || Settings.IsBusy || _accountActionBusy)
        {
            return;
        }

        bool fromAttention = Settings.HasAccountAttention;
        long? accountGeneration = _accountHost?.Account.Current;
        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = fromAttention ? Settings.AccountAttentionConfirmTitle : AccountSetupWords!.ConfirmTitle,
            Content = new TextBlock
            {
                Text = fromAttention ? Settings.AccountAttentionConfirmBody : AccountSetupWords!.ConfirmBody,
                TextWrapping = TextWrapping.Wrap,
            },
            PrimaryButtonText = fromAttention ? Settings.AccountAttentionConfirmAction : AccountSetupWords!.ConfirmAction,
            CloseButtonText = fromAttention ? Settings.AccountAttentionConfirmCancel : AccountSetupWords!.ConfirmCancel,

            // Keeping the enrollment is what Enter and Escape both do: the
            // primary button drops it.
            DefaultButton = ContentDialogButton.Close,
        };

        _setUpAgainDialogOpen = true;
        try
        {
            if (await DialogGuard.ShowOnceAsync(dialog) != ContentDialogResult.Primary)
            {
                return;
            }
        }
        finally
        {
            _setUpAgainDialogOpen = false;
        }

        if (_accountHost?.Account.Current != accountGeneration)
        {
            return;
        }

        _accountSetupNotice = string.Empty;
        if (await Settings.SetUpAgainAsync())
        {
            SetUpAgainRequested?.Invoke(this, EventArgs.Empty);
        }
        else if (!fromAttention)
        {
            _accountSetupNotice = AccountSetupWords!.Failed;
            DrawAccountLeave();
        }
    }

    private bool _loginChangeDialogOpen;

    /// <summary>
    /// "Use a different account" and "Add a NEAR AI login" (F10): starts or
    /// resumes the ceremony, then shows its three-step dialog. A refused
    /// start shows the generic line under the entry point instead.
    /// </summary>
    private async void OnUseDifferentAccount(object sender, RoutedEventArgs e)
    {
        if (_loginChangeDialogOpen || Settings.LoginChange.Calling)
        {
            return;
        }

        _loginChangeDialogOpen = true;
        try
        {
            await Settings.LoginChange.BeginAsync();
            await AccountLoginChangeDialog.ShowAsync(XamlRoot, Settings.LoginChange, Settings.WalletAccountLabel);
        }
        finally
        {
            _loginChangeDialogOpen = false;
        }
    }

    /// <summary>The mismatch block's Sign in: a NEAR AI sign-in with the account's own login.</summary>
    private async void OnLoginMismatchSignIn(object sender, RoutedEventArgs e)
    {
        await Settings.MismatchSignInAsync();
    }

    private async void OnDisableInferenceEvidence(object sender, RoutedEventArgs e)
    {
        await Settings.SetInferenceEvidenceAsync(false);
    }

    private async void OnInferenceEvidence(object sender, RoutedEventArgs e)
    {
        if (_inferenceEvidenceDialogOpen || !Settings.InferenceEvidenceControlsEnabled)
        {
            return;
        }

        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Settings.PrivacyConfirmTitle,
            Content = new ScrollViewer
            {
                Content = new TextBlock
                {
                    Text = ContributorSettingsViewModel.JoinParagraphs(Settings.PrivacyConfirmDescription, Settings.InferenceEvidenceDisclosure,
                        Settings.InferenceEvidenceCaptureNote, Settings.InferenceEvidenceScopeNote),
                    TextWrapping = TextWrapping.Wrap,
                },
            },
            PrimaryButtonText = Settings.InferenceEvidenceConfirm,
            CloseButtonText = Settings.InferenceEvidenceCancel,
            DefaultButton = ContentDialogButton.Close,
        };

        _inferenceEvidenceDialogOpen = true;
        try
        {
            if (await DialogGuard.ShowOnceAsync(dialog) == ContentDialogResult.Primary)
            {
                await Settings.SetInferenceEvidenceAsync(true, disclosureConfirmed: true);
            }
        }
        finally
        {
            _inferenceEvidenceDialogOpen = false;
        }
    }
    private async void OnLocalProbabilityCapture(object sender, RoutedEventArgs e) {
        if (Settings.ProbabilityStorage is not { } storage) return;
        if (storage.CaptureEnabled) { await Settings.SetLocalProbabilityCaptureAsync(false); return; }
        var dialog = new ContentDialog { XamlRoot = XamlRoot, Title = storage.CaptureLabel,
            Content = storage.CaptureConfirmation, PrimaryButtonText = storage.CaptureLabel,
            CloseButtonText = storage.CancelLabel, DefaultButton = ContentDialogButton.Close };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await Settings.SetLocalProbabilityCaptureAsync(true);
    }
    private async void OnCleanProbabilityStorage(object sender, RoutedEventArgs e) {
        await Settings.CleanProbabilityStorageAsync(false);
    }
    private async void OnDiscardProbabilityStorage(object sender, RoutedEventArgs e) {
        if (Settings.ProbabilityStorage is not { } storage) return;
        var title = string.IsNullOrEmpty(storage.DiscardTitle) ? storage.DiscardLabel : storage.DiscardTitle;
        var dialog = new ContentDialog { XamlRoot = XamlRoot, Title = title,
            Content = storage.DiscardConfirmation, PrimaryButtonText = storage.ConfirmLabel,
            CloseButtonText = storage.CancelLabel, DefaultButton = ContentDialogButton.Close };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await Settings.CleanProbabilityStorageAsync(true);
    }
    private async void OnDisableTokenContribution(object sender, RoutedEventArgs e)
    {
        await Settings.SetTokenContributionAsync(false);
    }

    private async void OnTokenContribution(object sender, RoutedEventArgs e)
    {
        if (_tokenContributionDialogOpen || !Settings.TokenContributionControlsEnabled)
        {
            return;
        }

        var dialog = new ContentDialog
        {
            XamlRoot = XamlRoot,
            Title = Settings.PrivacyConfirmTitle,
            Content = new ScrollViewer
            {
                Content = new TextBlock
                {
                    Text = ContributorSettingsViewModel.JoinParagraphs(Settings.PrivacyConfirmDescription, Settings.TokenContributionDisclosure,
                        Settings.TokenContributionCaptureNote, Settings.TokenContributionScopeNote),
                    TextWrapping = TextWrapping.Wrap,
                },
            },
            PrimaryButtonText = Settings.TokenContributionConfirm,
            CloseButtonText = Settings.TokenContributionCancel,
            DefaultButton = ContentDialogButton.Close,
        };

        _tokenContributionDialogOpen = true;
        try
        {
            if (await DialogGuard.ShowOnceAsync(dialog) == ContentDialogResult.Primary)
            {
                await Settings.SetTokenContributionAsync(true, disclosureConfirmed: true);
            }
        }
        finally
        {
            _tokenContributionDialogOpen = false;
        }
    }

    private async void OnStartAtLoginToggled(object sender, RoutedEventArgs e)
    {
        if (sender is ToggleSwitch toggle && Settings.StartupControlsEnabled)
        {
            await Settings.SetStartAtLoginAsync(toggle.IsOn);
        }
    }

    public string StartupEyebrow => MonitorShellCopy.Shell("desktop_eyebrow");
    public string StartupTitle => MonitorShellCopy.Shell("desktop_title");
    public string StartupRefresh => MonitorShellCopy.Shell("settings_refresh");
    public string StartupRefreshName => MonitorShellCopy.Shell("settings_refresh_desktop");

    private async void OnRefreshStartup(object sender, RoutedEventArgs e) => await Settings.RefreshStartupAsync();

    private async void OnConsentChanged(object sender, RoutedEventArgs e)
    {
        if (sender is FrameworkElement { Tag: ConsentScopeViewModel pressed })
        {
            await Settings.SaveConsentAsync(pressed);
        }
    }

    /// <summary>
    /// The declaration switch. Written the moment it moves, like every other
    /// knob on this screen.
    /// </summary>
    /// <remarks>
    /// <para>
    /// Nothing here waits on a restart: the daemon picks the declaration up on
    /// its next poll, which is what the line under the switch says.
    /// </para>
    /// <para>
    /// This also fires when the binding moves the switch, which a repaint
    /// driven by a daemon event now does. <c>SetRoutingEnabledAsync</c>
    /// refuses a write that matches what it already holds, and the view model
    /// sets its field before it notifies, so a repaint cannot write anything
    /// back through here.
    /// </para>
    /// </remarks>
    private async void OnRoutingToggled(object sender, RoutedEventArgs e)
    {
        if (sender is ToggleSwitch toggle && Settings.IsLoaded)
        {
            await Settings.SetRoutingEnabledAsync(toggle.IsOn);
        }
    }

    /// <summary>
    /// Rewrites the declaration from the port and folder boxes and asks
    /// again. Those two are written on this button rather than on every
    /// keystroke, which is why they are the only controls on this screen that
    /// are not live.
    /// </summary>
    private async void OnRoutingApply(object sender, RoutedEventArgs e)
    {
        await Settings.ApplyRoutingAsync();
    }

    /// <summary>
    /// The one press the discovered case costs: turn it on and check.
    /// </summary>
    /// <remarks>
    /// It declares the port that is on screen -- which discovery filled in,
    /// or whatever was typed over it -- rather than one rebuilt from the
    /// pointer, so a press cannot declare a number different from the one
    /// displayed.
    /// </remarks>
    private async void OnRoutingConnect(object sender, RoutedEventArgs e)
    {
        await Settings.ConnectRoutingAsync();
    }

    /// <summary>
    /// Asks what the machine knows again, for somebody who started IronWire
    /// after opening this window. It reads a file and declares nothing.
    /// </summary>
    private async void OnRoutingLookAgain(object sender, RoutedEventArgs e)
    {
        await Settings.LookAgainAsync();
    }

    /// <summary>
    /// Points this device at the witness in the three fields above.
    /// </summary>
    /// <remarks>
    /// The state is re-read from the ABI afterwards whether or not the write
    /// landed, so this card never shows a configuration that was asked for
    /// rather than one that is in force.
    /// </remarks>
    private async void OnWitnessConfigure(object sender, RoutedEventArgs e)
    {
        await Settings.ConfigureWitnessAsync();
    }

    /// <summary>
    /// Stops using a witness, returning this device to local redaction.
    /// </summary>
    /// <remarks>
    /// Not an off switch, and the sentence beside the button says so: the
    /// redaction still happens, here, and what changes is that later sessions
    /// carry this app's own judgement of what was left rather than a signed
    /// record of it.
    /// </remarks>
    private async void OnWitnessClear(object sender, RoutedEventArgs e)
    {
        await Settings.ClearWitnessAsync();
    }

    private async void OnGoPublic(object sender, RoutedEventArgs e) =>
        await GoPublicDialog.RunAsync(XamlRoot, ViewModel);

    private async void OnSaveProfile(object sender, RoutedEventArgs e)
    {
        await ViewModel.SaveAsync();
    }

    /// <summary>
    /// Leaving the roster.
    /// </summary>
    /// <remarks>
    /// Unconfirmed, and deliberately so. This is the withdrawal of a consent,
    /// not a deletion: it removes a handle from future snapshots and is
    /// reversible by claiming again, so putting a "are you sure" in front of
    /// it would make stopping being public harder than becoming public. The
    /// gate belongs on the way in, which is where <see cref="GoPublicDialog"/>
    /// is.
    /// </remarks>
    private async void OnLeaveRoster(object sender, RoutedEventArgs e)
    {
        await ViewModel.LeaveRosterAsync();
    }
}
