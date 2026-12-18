using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using TraceCommons.Interop.Shell;
using Xunit;

namespace TraceCommons.Interop.Tests;

/// <summary>
/// Chat-primary routing, ported from the Mac's LaunchRoutingChatTests.swift
/// and the route and flag half of EdgeRailChatPeekTests.swift at d7b011e83.
/// Every expected value is the Swift test's own, cited by line.
/// </summary>
public sealed class ChatRoutingTests
{
    private static readonly AppDestination Inference = new AppDestination.Monitor(MonitorDestination.Inference);

    /// <summary>LaunchRoutingChatTests.swift.</summary>
    [Fact]
    public void ForegroundLaunchOpensFocusedChatWhileQuietAndBackgroundStaySilent()
    {
        Assert.Equal(LaunchOpening.FocusedChat, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Foreground));
        Assert.Equal(LaunchOpening.Nothing, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Quiet));
        Assert.Equal(LaunchOpening.Nothing, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Background));
        Assert.Equal(LaunchOpening.FirstRun, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, true, LaunchKind.Foreground));
        Assert.Equal(LaunchOpening.Monitor, ChatRouting.LaunchOpeningFor(ChatStartup.Refused, false, true, LaunchKind.Foreground));
        Assert.Equal(LaunchWindow.Monitor, ChatRouting.WindowAfterHold(ChatStartup.Refused, false, true, null));
    }

    /// <summary>LaunchRoutingChatTests.swift.</summary>
    [Fact]
    public void GenericAndChatDestinationsOpenChatWhileSectionDeepLinksOpenMonitor()
    {
        Assert.Equal(LaunchWindow.Chat, ChatRouting.Window(null, ChatStartup.Running, false, true));
        Assert.Equal(LaunchWindow.Chat, ChatRouting.Window(new AppDestination.Chat("thread-1"), ChatStartup.Running, false, true));
        foreach (MonitorDestination tab in new[] { MonitorDestination.Home, MonitorDestination.Inference, MonitorDestination.Traces, MonitorDestination.Insights })
        {
            Assert.Equal(LaunchWindow.Monitor, ChatRouting.Window(new AppDestination.Monitor(tab), ChatStartup.Running, false, true));
        }

        ChatOpening settings = ChatRouting.Opening(new AppDestination.Settings(SettingsSection.PrivateAI), ChatStartup.Running, false, true);
        Assert.Null(settings.Window);
        Assert.Equal(SettingsSection.PrivateAI, settings.Settings);
    }

    /// <summary>LaunchRoutingChatTests.swift.</summary>
    [Fact]
    public void OnboardingStillRoutesInferenceToMonitorAndEverythingElseToFirstRun()
    {
        Assert.Equal(LaunchWindow.Monitor, ChatRouting.Window(Inference, ChatStartup.Running, true, true));
        Assert.Equal(LaunchWindow.FirstRun, ChatRouting.Window(null, ChatStartup.Running, true, true));
        Assert.Equal(LaunchWindow.FirstRun, ChatRouting.Window(new AppDestination.Chat(null), ChatStartup.Running, true, true));
    }

    /// <summary>LaunchRoutingChatTests.swift.</summary>
    [Fact]
    public void HandOffOpensChatByDefaultAndKeepsPendingMonitorDestinations()
    {
        Assert.Equal(new AppDestination.Chat(null), ChatRouting.HandOff(null));
        var traces = new AppDestination.Monitor(MonitorDestination.Traces);
        Assert.Equal(traces, ChatRouting.HandOff(traces));
        Assert.False(ChatRouting.MonitorConsumes(new AppDestination.Chat("t-1"), requiresOnboarding: false, onboardingKnown: true));
    }

    /// <summary>
    /// The Chat app's one window (<c>NearAIChatShell</c>, SuiteApps.swift):
    /// whatever the core says and whatever was asked for, the Chat role
    /// opens Chat, never the Monitor, first run or Settings.
    /// </summary>
    [Fact]
    public void Chat_role_always_opens_chat()
    {
        AppDestination?[] destinations =
        {
            null,
            new AppDestination.Chat(null),
            new AppDestination.Chat("thread-1"),
            new AppDestination.Monitor(MonitorDestination.Home),
            Inference,
            new AppDestination.Monitor(MonitorDestination.Traces),
            new AppDestination.Settings(SettingsSection.PrivateAI),
        };
        foreach (ChatStartup startup in Enum.GetValues<ChatStartup>())
        {
            foreach (bool requiresOnboarding in new[] { false, true })
            {
                foreach (bool onboardingKnown in new[] { false, true })
                {
                    foreach (AppDestination? destination in destinations)
                    {
                        Assert.Equal(
                            LaunchWindow.Chat,
                            ChatRouting.Window(destination, startup, requiresOnboarding, onboardingKnown, AppRole.Chat));
                        Assert.Equal(
                            new ChatOpening(LaunchWindow.Chat, null),
                            ChatRouting.Opening(destination, startup, requiresOnboarding, onboardingKnown, AppRole.Chat));
                    }
                }
            }
        }

        // The Gateway keeps its routing: a refused core still opens the Monitor.
        Assert.Equal(LaunchWindow.Monitor, ChatRouting.Window(null, ChatStartup.Refused, false, true, AppRole.Gateway));
    }

    /// <summary>LaunchRoutingChatTests.swift:175-195.</summary>
    [Fact]
    public void MainWindowNavigationSeparatesChatAndMonitorRequests()
    {
        var navigation = new ChatNavigation();
        var traces = new AppDestination.Monitor(MonitorDestination.Traces);
        navigation.Leave(traces);
        Assert.Equal(traces, navigation.Pending);
        Assert.Equal(1, navigation.Requests);

        navigation.Leave(new AppDestination.Chat("t-1"));
        Assert.Equal(traces, navigation.Pending);
        Assert.Equal(1, navigation.Requests);

        navigation.LeaveChat("t-1");
        Assert.Equal("t-1", navigation.PendingChatThreadId);
        Assert.Equal(1, navigation.ChatRequests);
        Assert.Equal(traces, navigation.Pending);

        navigation.RequestNewChat();
        Assert.Null(navigation.PendingChatThreadId);
        Assert.Equal(1, navigation.NewChatRequests);
        Assert.Equal(traces, navigation.Pending);
    }

    /// <summary>EdgeRailChatPeekTests.swift: Chat is always on the rail.</summary>
    [Fact]
    public void TheRailShowsTheChatPeek()
    {
        Assert.Equal(new[] { EdgeRailPeek.PrivateAI, EdgeRailPeek.Traces, EdgeRailPeek.Insights, EdgeRailPeek.Chat }, EdgeRailPeeks.Shown);
        Assert.Equal(SettingsSection.PrivateAI, EdgeRailPeeks.SettingsSectionFor(EdgeRailPeek.PrivateAI));
        Assert.Equal(SettingsSection.Insights, EdgeRailPeeks.SettingsSectionFor(EdgeRailPeek.Insights));
        Assert.Equal(SettingsSection.General, EdgeRailPeeks.SettingsSectionFor(EdgeRailPeek.Chat));
    }

    private static (List<AppDestination?> Opened, ChatNavigation Navigation, Action<AppDestination?> Open) Record()
    {
        var opened = new List<AppDestination?>();
        var navigation = new ChatNavigation();
        // The app's opener records each destination, as OpenMonitor's handler does (TraceCommonsAppMain.swift:866-873).
        return (opened, navigation, destination =>
        {
            navigation.Record(destination);
            opened.Add(destination);
        });
    }

    /// <summary>EdgeRailChatPeekTests.swift:165-172.</summary>
    [Fact]
    public void ARowOpensItsThread()
    {
        var (opened, navigation, open) = Record();
        int closed = 0;
        new EdgeRailChatRoute.Thread("t-42").Perform(navigation, () => closed++, open);
        Assert.Equal(1, closed);
        Assert.Equal(new AppDestination?[] { new AppDestination.Chat("t-42") }, opened);
        Assert.Equal(0, navigation.NewChatRequests);
        Assert.Equal("t-42", navigation.PendingChatThreadId);
    }

    /// <summary>EdgeRailChatPeekTests.swift:176-185.</summary>
    [Fact]
    public void NewChatStartsANewDraftAndOpensChat()
    {
        var (opened, navigation, open) = Record();
        navigation.PendingChatThreadId = "stale";
        int closed = 0;
        new EdgeRailChatRoute.NewChat().Perform(navigation, () => closed++, open);
        Assert.Equal(1, closed);
        Assert.Equal(1, navigation.NewChatRequests);
        Assert.Null(navigation.PendingChatThreadId);
        Assert.Equal(new AppDestination?[] { new AppDestination.Chat(null) }, opened);
    }

    /// <summary>EdgeRailChatPeekTests.swift:188-195.</summary>
    [Fact]
    public void OpenChatOpensTheChatWindow()
    {
        var (opened, navigation, open) = Record();
        int closed = 0;
        new EdgeRailChatRoute.OpenChat().Perform(navigation, () => closed++, open);
        Assert.Equal(1, closed);
        Assert.Equal(new AppDestination?[] { new AppDestination.Chat(null) }, opened);
        Assert.Equal(0, navigation.NewChatRequests);
    }

    [Theory]
    // Running and answered: focused Chat.
    [InlineData(ChatStartup.Running, true, false, false, LaunchWindow.Chat)]
    // Onboarding required: first run.
    [InlineData(ChatStartup.Running, true, true, false, LaunchWindow.FirstRun)]
    [InlineData(ChatStartup.NeedsRoots, false, true, false, LaunchWindow.FirstRun)]
    // A refused daemon: the Monitor at once.
    [InlineData(ChatStartup.Refused, false, true, false, LaunchWindow.Monitor)]
    // Still waiting: starting or status unanswered.
    [InlineData(ChatStartup.Starting, false, false, false, null)]
    [InlineData(ChatStartup.Running, false, false, false, null)]
    // The deadline: the Monitor.
    [InlineData(ChatStartup.Starting, false, false, true, LaunchWindow.Monitor)]
    [InlineData(ChatStartup.Running, false, false, true, LaunchWindow.Monitor)]
    public void TheLaunchOpensTheMacsWindowOnceItStopsWaiting(
        ChatStartup startup, bool answered, bool onboarding, bool deadline, LaunchWindow? expected)
    {
        Assert.Equal(expected, ChatRouting.LaunchWindowAt(new LaunchFacts(startup, answered, onboarding), deadline));
    }

    [Fact]
    public async Task TheLaunchHoldsUntilTheCoreSaysThenOpensOnce()
    {
        static async Task<(LaunchWindow Window, int Ticks)> Hold(Func<int, LaunchFacts> factsAtTick)
        {
            int ticks = 0;
            LaunchWindow window = await ChatRouting.HoldLaunchAsync(
                () => factsAtTick(ticks),
                () => TimeSpan.FromMilliseconds(50 * ticks),
                () => { ticks++; return Task.CompletedTask; });
            return (window, ticks);
        }

        var starting = new LaunchFacts(ChatStartup.Starting, false, false);
        var chat = new LaunchFacts(ChatStartup.Running, true, false);

        // Starting, then running with status answered: Chat after 3 ticks.
        Assert.Equal((LaunchWindow.Chat, 3), await Hold(t => t < 3 ? starting : chat));

        // Never settles: the Monitor at the 2 s deadline (40 ticks of 50 ms), not before.
        Assert.Equal((LaunchWindow.Monitor, 40), await Hold(_ => starting));

        // Refused: the Monitor with no wait.
        Assert.Equal((LaunchWindow.Monitor, 0), await Hold(_ => new LaunchFacts(ChatStartup.Refused, false, false)));
    }
}
