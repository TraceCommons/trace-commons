using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading.Tasks;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// Where an outside opener (the tray, the edge rail, the tray flyout, a
/// shortcut) asks the app to go: Gateway Chat, a Monitor destination, or a
/// Settings section. The Mac folds all three into one
/// <c>MonitorDestination</c> (MonitorNavigation.swift:32-58); Windows keeps
/// its <see cref="MonitorDestination"/> as it is, so the flag-off app is
/// unchanged, and wraps it here.
/// </summary>
public abstract record AppDestination
{
    private AppDestination()
    {
    }

    /// <summary><c>.chat(threadId:)</c>: Chat, at a thread or as it was.</summary>
    public sealed record Chat(string? ThreadId) : AppDestination;

    /// <summary>One of the Monitor's own destinations.</summary>
    public sealed record Monitor(MonitorDestination Destination) : AppDestination;

    /// <summary><c>.settings(section)</c>: the Settings window alone.</summary>
    public sealed record Settings(SettingsSection Section) : AppDestination;

    /// <summary><c>isChat</c> (MonitorNavigation.swift:46-50).</summary>
    public bool IsChat => this is Chat;

    /// <summary><c>chatThreadId</c> (MonitorNavigation.swift:52-56).</summary>
    public string? ChatThreadId => this is Chat chat ? chat.ThreadId : null;

    /// <summary><c>settingsSection</c> (MonitorNavigation.swift:58-62).</summary>
    public SettingsSection? SettingsSection => this is Settings settings ? settings.Section : null;

    /// <summary>Whether this is the Monitor's Inference destination (<c>destination == .inference</c>).</summary>
    public bool IsInference => this is Monitor { Destination: MonitorDestination.Inference };
}

/// <summary>The daemon's start, as the launch reads it (<c>AppModel.Startup</c>, AppModel.swift:246-262).</summary>
public enum ChatStartup
{
    Starting,
    Running,
    /// <summary>Refused for a cause other than undeclared session folders.</summary>
    Refused,
    /// <summary>Refused because nobody said which session folders to watch.</summary>
    NeedsRoots,
}

/// <summary>
/// What a foreground launch knows at one moment: the daemon's start, whether
/// its status has answered, and whether onboarding is required.
/// </summary>
public readonly record struct LaunchFacts(ChatStartup Startup, bool StatusAnswered, bool RequiresOnboarding);

/// <summary><c>LaunchRouting.Window</c> (MonitorNavigation.swift:157).</summary>
public enum LaunchWindow
{
    FirstRun,
    Chat,
    Monitor,
}

/// <summary><c>LaunchRouting.LaunchOpening</c> (MonitorNavigation.swift:197).</summary>
public enum LaunchOpening
{
    Wait,
    Nothing,
    FirstRun,
    FocusedChat,
    Monitor,
}

/// <summary><c>LaunchRouting.LaunchKind</c> (MonitorNavigation.swift:200-210).</summary>
public enum LaunchKind
{
    /// <summary>The person started it and is looking at it.</summary>
    Foreground,
    /// <summary>A login launch, or one the person left: stay in the tray.</summary>
    Quiet,
    /// <summary>The CLI's background launch: no window at all.</summary>
    Background,
}

/// <summary>
/// <c>LaunchRouting.Opening</c> (MonitorNavigation.swift:272-275): the
/// window one request opens, and the Settings section it opens.
/// </summary>
public readonly record struct ChatOpening(LaunchWindow? Window, SettingsSection? Settings);

/// <summary>
/// The Mac's <c>LaunchRouting</c> (MonitorNavigation.swift), the pure rules
/// for which window a request or a launch opens.
/// </summary>
public static class ChatRouting
{
    /// <summary>
    /// <c>coreAnswerDeadline</c> (MonitorNavigation.swift): how long a launch
    /// waits on the core before opening.
    /// </summary>
    public static readonly TimeSpan CoreAnswerDeadline = TimeSpan.FromSeconds(2);

    private static bool Generic(AppDestination? destination) => destination is null || destination.IsChat;

    /// <summary>
    /// <c>window(for:...)</c> (MonitorNavigation.swift). The Chat app has one
    /// window (<c>NearAIChatShell</c>, SuiteApps.swift): in that role every
    /// request opens Chat, never the Monitor or first run, since Chat asks
    /// for sign-in only and shows nothing of the Gateway.
    /// </summary>
    public static LaunchWindow Window(
        AppDestination? destination, ChatStartup startup, bool requiresOnboarding, bool onboardingKnown,
        AppRole role = AppRole.Gateway)
    {
        if (role == AppRole.Chat)
        {
            return LaunchWindow.Chat;
        }

        if (startup == ChatStartup.Refused)
        {
            return LaunchWindow.Monitor;
        }

        if (onboardingKnown && requiresOnboarding)
        {
            return destination is not null && destination.IsInference ? LaunchWindow.Monitor : LaunchWindow.FirstRun;
        }

        if (Generic(destination))
        {
            return LaunchWindow.Chat;
        }

        return LaunchWindow.Monitor;
    }

    /// <summary><c>handOff(pending:)</c> (MonitorNavigation.swift).</summary>
    public static AppDestination HandOff(AppDestination? pending) =>
        pending ?? new AppDestination.Chat(null);

    /// <summary><c>launchOpening(...)</c> (MonitorNavigation.swift).</summary>
    public static LaunchOpening LaunchOpeningFor(
        ChatStartup startup, bool statusAnswered, bool requiresOnboarding, LaunchKind kind = LaunchKind.Quiet)
    {
        if (kind == LaunchKind.Background)
        {
            return LaunchOpening.Nothing;
        }

        return startup switch
        {
            ChatStartup.Starting => LaunchOpening.Wait,
            ChatStartup.Refused => LaunchOpening.Monitor,
            ChatStartup.NeedsRoots => LaunchOpening.FirstRun,
            _ when !statusAnswered => LaunchOpening.Wait,
            _ when requiresOnboarding => LaunchOpening.FirstRun,
            _ => kind == LaunchKind.Foreground ? LaunchOpening.FocusedChat : LaunchOpening.Nothing,
        };
    }

    /// <summary>
    /// <c>opening(...)</c> (MonitorNavigation.swift): a Settings destination
    /// opens Settings alone. In the Chat role it opens Chat: the Settings
    /// window is the Gateway's (macOS Chat's Settings is a dialog over its
    /// one window, <c>ChatAppLaunch</c>, SuiteApps.swift).
    /// </summary>
    public static ChatOpening Opening(
        AppDestination? destination, ChatStartup startup, bool requiresOnboarding, bool onboardingKnown,
        AppRole role = AppRole.Gateway)
    {
        if (role != AppRole.Chat && destination?.SettingsSection is SettingsSection section)
        {
            return new ChatOpening(null, section);
        }

        return new ChatOpening(Window(destination, startup, requiresOnboarding, onboardingKnown, role), null);
    }

    /// <summary><c>holdsForCore(...)</c> (MonitorNavigation.swift).</summary>
    public static bool HoldsForCore(AppDestination? destination, bool onboardingKnown) =>
        !onboardingKnown && !(destination is not null && destination.IsInference) && destination?.SettingsSection is null;

    /// <summary><c>windowAfterHold(...)</c> (MonitorNavigation.swift).</summary>
    public static LaunchWindow WindowAfterHold(
        ChatStartup startup, bool statusAnswered, bool requiresOnboarding, AppDestination? destination = null)
    {
        LaunchWindow fallback = Generic(destination) ? LaunchWindow.Chat : LaunchWindow.Monitor;
        return startup switch
        {
            ChatStartup.NeedsRoots => LaunchWindow.FirstRun,
            ChatStartup.Running => statusAnswered && requiresOnboarding ? LaunchWindow.FirstRun : fallback,
            _ => LaunchWindow.Monitor,
        };
    }

    /// <summary><c>monitorConsumes(...)</c> (MonitorNavigation.swift:333-337): the Monitor never consumes a Chat destination.</summary>
    public static bool MonitorConsumes(AppDestination destination, bool requiresOnboarding, bool onboardingKnown)
    {
        if (destination.IsChat)
        {
            return false;
        }

        if (destination.SettingsSection is not null || destination.IsInference)
        {
            return true;
        }

        return onboardingKnown && !requiresOnboarding;
    }

    /// <summary>
    /// The window a foreground launch opens once it stops waiting, or null
    /// while it still waits (owner, 2026-12-06: hold like the Mac). Before
    /// the deadline it is <see cref="LaunchOpeningFor"/> for a
    /// <see cref="LaunchKind.Foreground"/> launch (MonitorNavigation.swift:254-270):
    /// first run, focused Chat, or the Monitor (a refused daemon, or the flag
    /// off). At <see cref="CoreAnswerDeadline"/> a launch still waiting opens
    /// the Monitor (owner, 2026-12-06: "a refused core or deadline opens the
    /// Monitor"). This differs from the Mac in one corner: its
    /// <c>holdForCore</c> (TraceCommonsAppMain.swift:804-817) opens Chat at
    /// the deadline when the flags have said Chat is primary but the status
    /// has not answered, and relies on <c>openAtLaunch(.firstRun)</c> to
    /// replace Chat if onboarding then turns out to be required. Windows'
    /// first run opens only from the Monitor, so here the Monitor opens.
    /// </summary>
    public static LaunchWindow? LaunchWindowAt(LaunchFacts facts, bool deadlinePassed) =>
        LaunchOpeningFor(facts.Startup, facts.StatusAnswered, facts.RequiresOnboarding, LaunchKind.Foreground) switch
        {
            LaunchOpening.FirstRun => LaunchWindow.FirstRun,
            LaunchOpening.FocusedChat => LaunchWindow.Chat,
            LaunchOpening.Wait => deadlinePassed ? LaunchWindow.Monitor : null,
            _ => LaunchWindow.Monitor,
        };

    /// <summary>
    /// The foreground launch's hold: reads the facts, and while
    /// <see cref="LaunchWindowAt"/> says wait and the deadline has not
    /// passed, waits one tick and reads again. No window opens before it
    /// answers, so the Monitor never shows only to give way to Chat.
    /// </summary>
    /// <param name="read">The launch's facts now (status, flags, onboarding).</param>
    /// <param name="elapsed">Time since the launch began.</param>
    /// <param name="tick">One wait between reads (the app's: 50 ms on the UI thread).</param>
    public static async Task<LaunchWindow> HoldLaunchAsync(Func<LaunchFacts> read, Func<TimeSpan> elapsed, Func<Task> tick)
    {
        while (true)
        {
            bool deadlinePassed = elapsed() >= CoreAnswerDeadline;
            if (LaunchWindowAt(read(), deadlinePassed) is LaunchWindow window)
            {
                return window;
            }

            await tick().ConfigureAwait(true);
        }
    }
}

/// <summary>
/// The Mac's <c>MainWindowNavigation</c> request half
/// (MainWindowNavigation.swift:8-51): the destination an opener left for the
/// Monitor, kept apart from the Chat requests.
/// </summary>
public sealed class ChatNavigation
{
    /// <summary>A Monitor destination waiting to be consumed.</summary>
    public AppDestination? Pending { get; private set; }

    /// <summary>Bumped by every request that leaves a Monitor destination.</summary>
    public int Requests { get; private set; }

    /// <summary>The thread an outside opener asked Chat for.</summary>
    public string? PendingChatThreadId { get; set; }

    /// <summary>Bumped by every Chat request, so a repeated one is seen.</summary>
    public int ChatRequests { get; private set; }

    /// <summary>Bumped by Ctrl+N and the rail's New chat.</summary>
    public int NewChatRequests { get; private set; }

    /// <summary>
    /// <c>leave(_:)</c> (:24-28): a request with none, a Settings or a Chat
    /// destination never overwrites a waiting Monitor deep link.
    /// </summary>
    public void Leave(AppDestination? destination)
    {
        if (destination is null || destination.SettingsSection is not null || destination.IsChat)
        {
            return;
        }

        Pending = destination;
        Requests++;
    }

    /// <summary>Takes the waiting Monitor destination, once.</summary>
    public AppDestination? TakePending()
    {
        AppDestination? pending = Pending;
        Pending = null;
        return pending;
    }

    /// <summary><c>leaveChat(threadId:)</c> (:42-45).</summary>
    public void LeaveChat(string? threadId)
    {
        PendingChatThreadId = threadId;
        ChatRequests++;
    }

    /// <summary><c>requestNewChat()</c> (:48-51).</summary>
    public void RequestNewChat()
    {
        PendingChatThreadId = null;
        NewChatRequests++;
    }

    /// <summary>
    /// <c>recordDestination</c> (TraceCommonsAppMain.swift:866-873): a Chat
    /// destination is left for Chat, anything else for the Monitor.
    /// </summary>
    public void Record(AppDestination? destination)
    {
        if (destination is AppDestination.Chat chat)
        {
            LeaveChat(chat.ThreadId);
        }
        else
        {
            Leave(destination);
        }
    }
}

/// <summary>
/// The edge rail's peeks (<c>EdgeRailPeek</c>, EdgeRailController.swift):
/// Private AI, Traces, Insights, and Chat.
/// </summary>
public enum EdgeRailPeek
{
    PrivateAI,
    Traces,
    Insights,
    Chat,
}

/// <summary>The rail's peek rules (EdgeRailController.swift, EdgeRailView.swift).</summary>
public static class EdgeRailPeeks
{
    public static readonly IReadOnlyList<EdgeRailPeek> Shown =
        new[] { EdgeRailPeek.PrivateAI, EdgeRailPeek.Traces, EdgeRailPeek.Insights, EdgeRailPeek.Chat };

    /// <summary>The Settings section each peek opens on macOS.</summary>
    public static SettingsSection SettingsSectionFor(EdgeRailPeek peek) => peek switch
    {
        EdgeRailPeek.PrivateAI => SettingsSection.PrivateAI,
        EdgeRailPeek.Insights => SettingsSection.Insights,
        _ => SettingsSection.General,
    };

    /// <summary>The Monitor tab a peek summarises; Chat has none.</summary>
    public static MonitorTab? Tab(EdgeRailPeek peek) => peek switch
    {
        EdgeRailPeek.PrivateAI => MonitorTab.Inference,
        EdgeRailPeek.Traces => MonitorTab.Traces,
        EdgeRailPeek.Insights => MonitorTab.Insights,
        _ => null,
    };
}

/// <summary>
/// Where the Chat peek's three actions go (<c>EdgeRailChatRoute</c>,
/// EdgeRailChat.swift:139-160). Each closes the rail first.
/// </summary>
public abstract record EdgeRailChatRoute
{
    private EdgeRailChatRoute()
    {
    }

    /// <summary>A saved chat, opened in the Chat window.</summary>
    public sealed record Thread(string Id) : EdgeRailChatRoute;

    /// <summary>A new chat, as Ctrl+N starts one.</summary>
    public sealed record NewChat : EdgeRailChatRoute;

    /// <summary>The Chat window as it was.</summary>
    public sealed record OpenChat : EdgeRailChatRoute;

    /// <summary>
    /// <c>perform(navigation:close:)</c>: closes the rail, then asks the app
    /// to open Chat through <paramref name="open"/> (the app's
    /// <c>OpenMonitor.request</c>).
    /// </summary>
    public void Perform(ChatNavigation? navigation, Action close, Action<AppDestination?> open)
    {
        close();
        switch (this)
        {
            case Thread thread:
                open(new AppDestination.Chat(thread.Id));
                break;
            case NewChat:
                navigation?.RequestNewChat();
                open(new AppDestination.Chat(null));
                break;
            default:
                open(new AppDestination.Chat(null));
                break;
        }
    }
}
