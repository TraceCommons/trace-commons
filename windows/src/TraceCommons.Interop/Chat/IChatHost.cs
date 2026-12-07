using System;
using System.Threading;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;

namespace TraceCommons.Interop.Chat;

/// <summary>
/// One <c>tc_call</c>: a method name and its params JSON, answered with the
/// daemon's frame. <c>DaemonHost.CallAsync</c> in the app, a fake in tests.
/// </summary>
public delegate Task<DaemonResponse> DaemonCall(string method, string paramsJson);

/// <summary>
/// The two Chat choices kept between launches, as the Mac keeps them in its
/// defaults: the default model for a new chat (<c>ChatStore.selectedModelKey</c>,
/// <c>"chat.selectedModelId"</c>, ChatStore.swift:57) and whether the sidebar
/// shows (<c>@AppStorage("chat.showsSidebar")</c>, ChatWindowView.swift:18,
/// on unless turned off). Never drafts, search text or file paths
/// (ChatStore.swift:9-13).
/// </summary>
public interface IChatPreferences
{
    /// <summary>The default model for a new chat; null until one is chosen or reconciled.</summary>
    string? SelectedModelId { get; set; }

    /// <summary>Whether the sidebar shows; true unless turned off.</summary>
    bool SidebarShown { get; set; }
}

/// <summary>
/// The clock the Chat state reads: the instant, the local zone the sidebar
/// groups days in (<c>Calendar.current</c>, ChatModels.swift:724), and the
/// one delay the store waits on (the stop timeout, ChatStore.swift:743-752).
/// Tests complete the delay by hand.
/// </summary>
public interface IChatClock
{
    DateTimeOffset Now { get; }

    /// <summary>The zone Today and Yesterday are counted in.</summary>
    TimeZoneInfo Zone { get; }

    /// <summary>Completes after <paramref name="delay"/>, or is cancelled by <paramref name="token"/>.</summary>
    Task Delay(TimeSpan delay, CancellationToken token);
}

/// <summary>
/// What the Chat window reads from the rest of the app, as plain values.
/// Filled by the host (Lane C), read by <see cref="ChatPresentation"/>.
/// </summary>
/// <param name="CoreAvailable">
/// The app's startup is running: neither starting (<c>model.startup ==
/// .starting</c>) nor refused (<c>.refused</c>), ChatWindowView.swift:51-58.
/// </param>
/// <param name="StartupRefusedLine">The refusal sentence when startup was refused (<c>StartupRefusedBanner</c>); null otherwise.</param>
/// <param name="CoreDownLine">The core-down title (<c>TracesHealth.coreDownLine.title</c>); null when the core has none.</param>
/// <param name="RequiresOnboarding"><c>model.requiresOnboarding</c>.</param>
/// <param name="Paused"><c>model.status.paused</c>.</param>
/// <param name="DecisionsLoading">Unused by the badge rule, which reads the core-loading state instead; kept for the host.</param>
/// <param name="DecisionsOwed"><c>model.decisionsOwed</c>; null is unknown, never zero.</param>
/// <param name="AccountLine">The sidebar footer's login or destination line; null for unknown.</param>
/// <param name="BalanceLine">The sidebar footer's balance line; null for none.</param>
/// <param name="OffersNearAiSignIn"><c>NearAiSignInOffer.balanceOffers(...)</c> (ChatComposerView.swift:21-26).</param>
/// <param name="SigningIn">A NEAR AI sign-in is in flight and cannot be restarted (the button is disabled).</param>
/// <param name="PrivateAiStatusLine">The <c>PrivateAIStatusLabel</c> sentence.</param>
/// <param name="PrivateAiDot">The <c>PrivateAIStatusLabel</c> dot.</param>
public sealed record ChatHostSnapshot(
    bool CoreAvailable, string? StartupRefusedLine, string? CoreDownLine,
    bool RequiresOnboarding, bool Paused, bool DecisionsLoading, int? DecisionsOwed,
    string? AccountLine, string? BalanceLine, bool OffersNearAiSignIn, bool SigningIn,
    string? PrivateAiStatusLine, DotStatus PrivateAiDot)
{
    /// <summary>The core-down detail line (<c>TracesHealth.coreDownLine.detail</c>).</summary>
    public string? CoreDownDetail { get; init; }

    /// <summary>The monitor table's <c>request_failed</c> word, the banner's first fallback (ChatWindowView.swift:64).</summary>
    public string? RequestFailedWord { get; init; }

    /// <summary><c>TracesHealth.unknownWord</c>, the banner's last fallback (ChatWindowView.swift:67).</summary>
    public string? UnknownWord { get; init; }

    /// <summary>A snapshot with nothing known: core not yet available, every line unknown.</summary>
    public static ChatHostSnapshot Unknown { get; } = new(
        false, null, null, false, false, false, null, null, null, false, false, null, DotStatus.None);
}

/// <summary>
/// The host's side of the Chat window: words it does not own, and the moves
/// that leave the window. Implemented by the app (Lane C, MainWindow.Chat.cs)
/// with Interop types only, so the window (Lane B) and the host compile apart.
/// </summary>
public interface IChatHost
{
    ChatHostSnapshot Snapshot { get; }

    event Action? SnapshotChanged;

    /// <summary><c>model.managedText</c>: tool titles and <c>model_group_&lt;tier&gt;</c> headings.</summary>
    Func<string, string> ManagedText { get; }

    /// <summary>Insights words (<c>metric_input_tokens</c>, <c>metric_output_tokens</c>).</summary>
    Func<string, string> InsightsWord { get; }

    /// <summary>Monitor words: <c>proof_*</c>, <c>close</c>, the unavailable title.</summary>
    Func<string, string> MonitorWord { get; }

    /// <summary>Opens or focuses the Monitor, on <paramref name="tab"/> when given.</summary>
    void OpenMonitor(MonitorTab? tab);

    /// <summary>Opens Settings on Private AI (ChatWindowView.swift:313-316).</summary>
    void OpenSettings();

    /// <summary>
    /// Quits the app the way the tray's Quit does, its confirmation included
    /// when quitting would stop something live (owner, 2026-12-07: with the
    /// flag on and no tray, closing Chat keeps the app running, so Chat
    /// carries a Quit).
    /// </summary>
    void Quit();

    /// <summary>Opens the Monitor's Private AI tab, where the ledger is (AttestationReceiptDrawer onOpenLedger).</summary>
    void OpenLedger();

    /// <summary><c>model.pendingManagedLaunch = slug</c> and the Monitor's Private AI tab (ChatWindowView.swift:308-311).</summary>
    void LaunchTool(string slug);

    void StartNearAiSignIn();

    void AddFunds();

    /// <summary>Chat on the left half of its monitor's work area, the Monitor on the right (ChatWindowView.swift:327-344).</summary>
    void SplitView();
}
