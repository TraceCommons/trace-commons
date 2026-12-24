using System;
using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;
using System.Threading;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// The shell's own choices for Home, the tray and the rail, kept beside the
/// app's other local state. The Mac keeps the same keys in its defaults:
/// <c>CreditIconAnimationEnabled</c> (BalanceArrival.swift:140, on unless
/// turned off), <c>edge_rail_enabled</c> (TCShellCore/EdgeRail.swift:7, off
/// until turned on), <c>home.closedCampaignFingerprint</c>, <c>home.insightsCardClosed</c> and
/// <c>home.showsPromotions</c> (HomeViews.swift:133-144), and the Balance
/// tile's last-shown reading (BalanceArrivalFlourish.swift:115-116). None of
/// them is a daemon setting: the core does nothing differently for them.
/// </summary>
public sealed class ShellPreferences : TraceCommons.Interop.Chat.IChatPreferences
{
    private readonly string _path;
    private Values _values;

    public ShellPreferences(string path)
    {
        _path = path ?? throw new ArgumentNullException(nameof(path));
        _values = Read(path);
    }

    private static readonly Lazy<ShellPreferences> SharedPreferences = new(Default);

    /// <summary>The one instance the app's windows share, so a switch in Settings is seen by the window at once.</summary>
    public static ShellPreferences Shared => SharedPreferences.Value;

    /// <summary>Choices hold for this run only and are never written: a sample launch writes nothing.</summary>
    public bool ReadOnly { get; set; }

    /// <summary>Raised after any choice changes.</summary>
    public event Action? Changed;

    /// <summary>The default file under the user's local application data.</summary>
    public static ShellPreferences Default() => new(Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "TraceCommons",
        "shell-preferences.json"));

    /// <summary>Settings' credit-arrival switch: on unless turned off.</summary>
    public bool CreditIconAnimation
    {
        get => CreditCelebration.IsOn(_values.CreditIconAnimation);
        set => Write(v => v with { CreditIconAnimation = value });
    }

    /// <summary>Settings' edge rail switch: off until turned on.</summary>
    public bool EdgeRail
    {
        get => _values.EdgeRail ?? false;
        set => Write(v => v with { EdgeRail = value });
    }

    /// <summary>The campaign closed with its X, as it was then; empty for none.</summary>
    public string ClosedCampaign
    {
        get => _values.ClosedCampaign ?? string.Empty;
        set => Write(v => v with { ClosedCampaign = value });
    }

    /// <summary>The Insights promotion stays closed on this computer. Its tab stays available.</summary>
    public bool InsightsCardClosed => _values.InsightsCardClosed;

    /// <summary>A campaign returns when its contents change. Insights has its own permanent switch.</summary>
    public void CloseHomeCard(HomeGround ground, Campaign? campaign)
    {
        switch (ground)
        {
            case HomeGround.Campaign when campaign is not null:
                ClosedCampaign = HomeFacts.CampaignFingerprint(campaign);
                break;
            case HomeGround.Insights:
                Write(v => v with { InsightsCardClosed = true });
                break;
        }
    }

    /// <summary>Whether the user dismissed the Red Team setup instructions in Private AI.</summary>
    public bool RedTeamSetupDismissed
    {
        get => _values.RedTeamSetupDismissed;
        set => Write(v => v with { RedTeamSetupDismissed = value });
    }

    /// <summary>
    /// Chat's default model for a new chat (<c>"chat.selectedModelId"</c>,
    /// ChatStore.swift:57); null until one is chosen or reconciled.
    /// </summary>
    public string? SelectedModelId
    {
        get => _values.ChatSelectedModelId;
        set => Write(v => v with { ChatSelectedModelId = value }, notify: false);
    }

    /// <summary>Whether Chat's sidebar shows (<c>"chat.showsSidebar"</c>, ChatWindowView.swift:18): on unless turned off.</summary>
    public bool SidebarShown
    {
        get => _values.ChatShowsSidebar ?? true;
        set => Write(v => v with { ChatShowsSidebar = value }, notify: false);
    }

    /// <summary>
    /// Whether Chat's one-time offer to add the Gateway was dismissed or used
    /// (<c>"NearAIChatGatewayOfferDone"</c>, GatewayInstall.swift
    /// <c>GatewayOffer.doneKey</c>): written on Not now or when an install
    /// finishes, and the offer never shows again.
    /// </summary>
    public bool GatewayOfferSeen
    {
        get => _values.ChatGatewayOfferSeen;
        set => Write(v => v with { ChatGatewayOfferSeen = value }, notify: false);
    }

    /// <summary>Settings' "Show promotions": on unless turned off.</summary>
    public bool ShowsPromotions
    {
        get => _values.ShowsPromotions ?? true;
        set => Write(v => v with { ShowsPromotions = value });
    }

    /// <summary>The remembered widths of the main pane beside the map and of the map itself.</summary>
    public (double Main, double Map) MonitorPaneWidths => (
        ValidPaneWidth(_values.MonitorMainWidth, MonitorPaneLayout.MainWidth, MonitorPaneLayout.MainWidth),
        ValidPaneWidth(_values.MonitorMapWidth, MonitorPaneLayout.MapMinWidth, MonitorPaneLayout.DefaultMapWidth));

    public void KeepMonitorPaneWidths(double main, double map) => Write(v => v with
    {
        MonitorMainWidth = ValidPaneWidth(main, MonitorPaneLayout.MainWidth, MonitorPaneLayout.MainWidth),
        MonitorMapWidth = ValidPaneWidth(map, MonitorPaneLayout.MapMinWidth, MonitorPaneLayout.DefaultMapWidth),
    }, notify: false);

    private static double ValidPaneWidth(double? value, double minimum, double fallback) =>
        value is double width && double.IsFinite(width) && width >= minimum ? width : fallback;

    /// <summary>What the Balance tile last drew, so credit that arrived while the app was closed is marked next time.</summary>
    public BalanceArrival.Reading? BalanceShown
    {
        get => _values.BalanceShownReceived is long received ? new BalanceArrival.Reading(received, _values.BalanceShownRemaining) : null;
        set => Write(v => v with { BalanceShownReceived = value?.ReceivedNanos, BalanceShownRemaining = value?.RemainingNanos });
    }

    /// <summary>The credit-arrival baseline saved for <paramref name="scope"/>, or null for no scope or another account's.</summary>
    public (long? ReceivedNanos, double? CreditFinal)? CreditBaseline(string? scope) =>
        scope is not null && _values.CreditBaselineScope == scope
            ? (_values.CreditBaselineReceived, _values.CreditBaselineFinal)
            : null;

    /// <summary>Keeps the credit-arrival baseline for <paramref name="scope"/>. Without a scope nothing is kept.</summary>
    public void SetCreditBaseline(string? scope, long? receivedNanos, double? creditFinal)
    {
        if (scope is null)
        {
            return;
        }

        Write(v => v with
        {
            CreditBaselineScope = scope,
            CreditBaselineReceived = receivedNanos,
            CreditBaselineFinal = creditFinal,
        });
    }

    /// <summary>
    /// Applies <paramref name="change"/> in memory and to the file. The
    /// Chat app and the Gateway share this file, each with its own
    /// instance, so the write is a read-modify-write: under a lock file held
    /// across processes, the file is read again, only this change is
    /// applied to what it holds, and the result goes to a temporary file
    /// moved into place. Keys another instance wrote since this one read
    /// survive. Reads stay in memory and touch no file.
    /// </summary>
    private void Write(Func<Values, Values> change, bool notify = true)
    {
        Values previous = _values;
        _values = change(_values);
        if (!ReadOnly)
        {
            if (Persist(change) is Values merged)
            {
                _values = merged;
            }
        }

        if (notify && _values != previous)
        {
            Changed?.Invoke();
        }
    }

    /// <summary>
    /// The read-modify-write under the lock; the merged record written, or
    /// null when nothing could be saved (the choice still holds for this run).
    /// </summary>
    private Values? Persist(Func<Values, Values> change)
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(_path)!);
            using FileStream? held = AcquireLock(_path + ".lock");

            // A file that is missing, corrupt, or cannot be read now (a
            // sharing violation, a permission) is never read as empty here:
            // that would write defaults over every key and reset this
            // instance's own. This instance's memory is the base then, as
            // the whole record was before writes merged.
            Values merged = change(ReadForWrite(_path) ?? _values);
            string temp = _path + "." + Guid.NewGuid().ToString("N") + ".tmp";
            try
            {
                File.WriteAllText(temp, JsonSerializer.Serialize(merged));
                MoveIntoPlace(temp, _path);
            }
            finally
            {
                if (File.Exists(temp))
                {
                    File.Delete(temp);
                }
            }

            return merged;
        }
        catch (IOException)
        {
            return null;
        }
        catch (UnauthorizedAccessException)
        {
            return null;
        }
    }

    /// <summary>
    /// Opens the lock file exclusively (FileShare.None, which other
    /// processes honour on Windows and, through an advisory lock, on Unix),
    /// retrying briefly while another instance holds it. Null when it never
    /// comes: the write then goes ahead unlocked, still re-reading first,
    /// rather than dropping the choice.
    /// </summary>
    private static FileStream? AcquireLock(string lockPath)
    {
        for (int attempt = 0; attempt < 50; attempt++)
        {
            try
            {
                return new FileStream(lockPath, FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.None);
            }
            catch (IOException)
            {
                Thread.Sleep(10);
            }
            catch (UnauthorizedAccessException)
            {
                return null;
            }
        }

        return null;
    }

    /// <summary>
    /// Replaces the file with <paramref name="temp"/>, retrying briefly: on
    /// Windows the move fails while a reader (another instance opening) has
    /// the file open.
    /// </summary>
    private static void MoveIntoPlace(string temp, string path)
    {
        for (int attempt = 0; ; attempt++)
        {
            try
            {
                File.Move(temp, path, overwrite: true);
                return;
            }
            catch (Exception e) when (attempt < 10 && e is IOException or UnauthorizedAccessException)
            {
                Thread.Sleep(10);
            }
        }
    }

    /// <summary>The file's record for a write, or null when it is missing, corrupt or cannot be read now.</summary>
    private static Values? ReadForWrite(string path)
    {
        try
        {
            return File.Exists(path) ? JsonSerializer.Deserialize<Values>(File.ReadAllText(path)) : null;
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException)
        {
            return null;
        }
    }

    private static Values Read(string path)
    {
        try
        {
            return File.Exists(path) ? JsonSerializer.Deserialize<Values>(File.ReadAllText(path)) ?? new Values() : new Values();
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException)
        {
            // Unreadable reads as never chosen: every default is the Mac's.
            return new Values();
        }
    }

    private sealed record Values
    {
        [JsonPropertyName("credit_icon_animation")]
        public bool? CreditIconAnimation { get; init; }

        [JsonPropertyName("edge_rail")]
        public bool? EdgeRail { get; init; }

        [JsonPropertyName("closed_campaign")]
        public string? ClosedCampaign { get; init; }

        [JsonPropertyName("insights_card_closed")]
        public bool InsightsCardClosed { get; init; }

        [JsonPropertyName("red_team_setup_dismissed")]
        public bool RedTeamSetupDismissed { get; init; }

        [JsonPropertyName("shows_promotions")]
        public bool? ShowsPromotions { get; init; }

        [JsonPropertyName("monitor_main_width")]
        public double? MonitorMainWidth { get; init; }

        [JsonPropertyName("monitor_map_width")]
        public double? MonitorMapWidth { get; init; }

        [JsonPropertyName("balance_shown_received")]
        public long? BalanceShownReceived { get; init; }

        [JsonPropertyName("balance_shown_remaining")]
        public long? BalanceShownRemaining { get; init; }

        [JsonPropertyName("credit_baseline_scope")]
        public string? CreditBaselineScope { get; init; }

        [JsonPropertyName("credit_baseline_received")]
        public long? CreditBaselineReceived { get; init; }

        [JsonPropertyName("credit_baseline_final")]
        public double? CreditBaselineFinal { get; init; }

        [JsonPropertyName("chat_selected_model_id")]
        public string? ChatSelectedModelId { get; init; }

        [JsonPropertyName("chat_shows_sidebar")]
        public bool? ChatShowsSidebar { get; init; }

        [JsonPropertyName("chat_gateway_offer_seen")]
        public bool ChatGatewayOfferSeen { get; init; }
    }
}
