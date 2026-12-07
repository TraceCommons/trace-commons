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

    /// <summary>LaunchRoutingChatTests.swift:9-44.</summary>
    [Fact]
    public void ChatPrimaryForegroundLaunchOpensFocusedChatWhileQuietAndBackgroundStaySilent()
    {
        Assert.Equal(LaunchOpening.FocusedChat, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Foreground, true));
        Assert.Equal(LaunchOpening.Nothing, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Quiet, true));
        Assert.Equal(LaunchOpening.Nothing, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Background, true));
        Assert.Equal(LaunchOpening.FirstRun, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, true, LaunchKind.Foreground, true));
        // A refused daemon has no flags: its refusal shows in the Monitor (:32-38).
        Assert.Equal(LaunchOpening.Monitor, ChatRouting.LaunchOpeningFor(ChatStartup.Refused, false, true, LaunchKind.Foreground, true));
        Assert.Equal(LaunchWindow.Monitor, ChatRouting.WindowAfterHold(ChatStartup.Refused, false, true, null, true));
    }

    /// <summary>LaunchRoutingChatTests.swift:48-66: flag off, every launch is the launch from before Chat.</summary>
    [Theory]
    [InlineData(ChatStartup.Running, true, false, LaunchKind.Foreground, LaunchOpening.FocusedMonitor)]
    [InlineData(ChatStartup.Running, true, false, LaunchKind.Quiet, LaunchOpening.Nothing)]
    [InlineData(ChatStartup.Running, true, false, LaunchKind.Background, LaunchOpening.Nothing)]
    [InlineData(ChatStartup.Running, true, true, LaunchKind.Foreground, LaunchOpening.FirstRun)]
    [InlineData(ChatStartup.Running, false, false, LaunchKind.Foreground, LaunchOpening.Wait)]
    [InlineData(ChatStartup.Refused, false, true, LaunchKind.Foreground, LaunchOpening.Monitor)]
    [InlineData(ChatStartup.NeedsRoots, false, true, LaunchKind.Foreground, LaunchOpening.FirstRun)]
    [InlineData(ChatStartup.Starting, false, false, LaunchKind.Foreground, LaunchOpening.Wait)]
    public void FlagOffLaunchIsTheMonitorLaunch(ChatStartup startup, bool answered, bool onboarding, LaunchKind kind, LaunchOpening expected)
    {
        Assert.Equal(expected, ChatRouting.LaunchOpeningFor(startup, answered, onboarding, kind, false));
    }

    /// <summary>LaunchRoutingChatTests.swift:71-107.</summary>
    [Fact]
    public void FlagsNotYetLoadedWaitInsteadOfLatchingTheMonitor()
    {
        foreach (LaunchKind kind in new[] { LaunchKind.Foreground, LaunchKind.Quiet })
        {
            Assert.Equal(LaunchOpening.Wait, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, kind, null));
        }

        Assert.Equal(LaunchOpening.Nothing, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, false, LaunchKind.Background, null));
        Assert.Equal(LaunchOpening.FirstRun, ChatRouting.LaunchOpeningFor(ChatStartup.Running, true, true, LaunchKind.Foreground, null));

        Assert.True(ChatRouting.HoldsForCore(null, onboardingKnown: true, chatPrimaryKnown: false));
        Assert.True(ChatRouting.HoldsForCore(new AppDestination.Chat(null), onboardingKnown: true, chatPrimaryKnown: false));
        Assert.False(ChatRouting.HoldsForCore(new AppDestination.Monitor(MonitorDestination.Traces), onboardingKnown: true, chatPrimaryKnown: false));
        Assert.False(ChatRouting.HoldsForCore(null, onboardingKnown: true, chatPrimaryKnown: true));

        // launchChatPrimary (:97-106): nil only while a running daemon's flags are unsettled.
        Assert.Null(ChatRouting.LaunchChatPrimary(ChatStartup.Running, flagsSettled: false, chatEnabled: false));
        Assert.Equal(false, ChatRouting.LaunchChatPrimary(ChatStartup.Running, flagsSettled: true, chatEnabled: false));
        Assert.Equal(false, ChatRouting.LaunchChatPrimary(ChatStartup.Refused, flagsSettled: false, chatEnabled: false));
    }

    /// <summary>LaunchRoutingChatTests.swift:109-138.</summary>
    [Fact]
    public void GenericAndChatDestinationsOpenChatWhileSectionDeepLinksOpenMonitor()
    {
        Assert.Equal(LaunchWindow.Chat, ChatRouting.Window(null, ChatStartup.Running, false, true, true));
        Assert.Equal(LaunchWindow.Chat, ChatRouting.Window(new AppDestination.Chat("thread-1"), ChatStartup.Running, false, true, true));
        foreach (MonitorDestination tab in new[] { MonitorDestination.Home, MonitorDestination.Inference, MonitorDestination.Traces, MonitorDestination.Insights })
        {
            Assert.Equal(LaunchWindow.Monitor, ChatRouting.Window(new AppDestination.Monitor(tab), ChatStartup.Running, false, true, true));
        }

        ChatOpening settings = ChatRouting.Opening(new AppDestination.Settings(SettingsSection.PrivateAI), ChatStartup.Running, false, true, true);
        Assert.Null(settings.Window);
        Assert.Equal(SettingsSection.PrivateAI, settings.Settings);
    }

    /// <summary>LaunchRoutingChatTests.swift:140-157.</summary>
    [Fact]
    public void OnboardingStillRoutesInferenceToMonitorAndEverythingElseToFirstRun()
    {
        Assert.Equal(LaunchWindow.Monitor, ChatRouting.Window(Inference, ChatStartup.Running, true, true, true));
        Assert.Equal(LaunchWindow.FirstRun, ChatRouting.Window(null, ChatStartup.Running, true, true, true));
        Assert.Equal(LaunchWindow.FirstRun, ChatRouting.Window(new AppDestination.Chat(null), ChatStartup.Running, true, true, true));
    }

    /// <summary>LaunchRoutingChatTests.swift:159-173.</summary>
    [Fact]
    public void HandOffAndMonitorConsumptionRespectChatPrimary()
    {
        Assert.Equal(new AppDestination.Chat(null), ChatRouting.HandOff(null, chatPrimary: true));
        Assert.Equal(new AppDestination.Monitor(MonitorDestination.Home), ChatRouting.HandOff(null, chatPrimary: false));
        var traces = new AppDestination.Monitor(MonitorDestination.Traces);
        Assert.Equal(traces, ChatRouting.HandOff(traces, chatPrimary: true));
        Assert.False(ChatRouting.MonitorConsumes(new AppDestination.Chat("t-1"), requiresOnboarding: false, onboardingKnown: true));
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

    /// <summary>EdgeRailChatPeekTests.swift:38-46: off, the rail has exactly the peeks it had.</summary>
    [Fact]
    public void FlagOffTheRailHasOnlyItsExistingPeeks()
    {
        Assert.Equal(new[] { EdgeRailPeek.PrivateAI, EdgeRailPeek.Traces, EdgeRailPeek.Insights }, EdgeRailPeeks.Shown(chat: false));
        Assert.Equal(EdgeRailPeek.PrivateAI, EdgeRailPeeks.Resolved(EdgeRailPeek.Chat, chat: false));
        Assert.Equal(EdgeRailPeek.Traces, EdgeRailPeeks.Resolved(EdgeRailPeek.Traces, chat: false));
    }

    /// <summary>EdgeRailChatPeekTests.swift:49-56: on, Chat is the third peek, named with the core's rail_chat.</summary>
    [Fact]
    public void FlagOnTheRailShowsTheChatPeek()
    {
        Assert.Equal(new[] { EdgeRailPeek.PrivateAI, EdgeRailPeek.Traces, EdgeRailPeek.Insights, EdgeRailPeek.Chat }, EdgeRailPeeks.Shown(chat: true));
        Assert.Equal(EdgeRailPeek.Chat, EdgeRailPeeks.Resolved(EdgeRailPeek.Chat, chat: true));
        // EdgeRailView.swift:362-366: Private AI's own section from its peek, General from the others.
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

    /// <summary>
    /// The foreground launch's window once it stops waiting, pinned to the
    /// Mac's launchOpening table for kind .foreground
    /// (LaunchRoutingChatTests.swift:9-42, :48-66, :71-91). At the deadline
    /// the Monitor, always (owner, 2026-12-06), where the Mac's holdForCore
    /// (TraceCommonsAppMain.swift:804-817) would open Chat for flags that
    /// said Chat before the status answered: the last row.
    /// </summary>
    [Theory]
    // Flag on, everything answered: focused Chat (:10-14).
    [InlineData(ChatStartup.Running, true, false, true, false, LaunchWindow.Chat)]
    // Flag off: focused Monitor (:50).
    [InlineData(ChatStartup.Running, true, false, false, false, LaunchWindow.Monitor)]
    // Onboarding required: first run, flag on or unsettled (:27-31, :85-90).
    [InlineData(ChatStartup.Running, true, true, true, false, LaunchWindow.FirstRun)]
    [InlineData(ChatStartup.Running, true, true, null, false, LaunchWindow.FirstRun)]
    [InlineData(ChatStartup.NeedsRoots, false, true, false, false, LaunchWindow.FirstRun)]
    // A refused daemon: the Monitor at once, whatever the flag (:34-38).
    [InlineData(ChatStartup.Refused, false, true, true, false, LaunchWindow.Monitor)]
    [InlineData(ChatStartup.Refused, false, true, false, false, LaunchWindow.Monitor)]
    // Still waiting: starting, status unanswered, flags unsettled (:55, :57, :74-79).
    [InlineData(ChatStartup.Starting, false, false, false, false, null)]
    [InlineData(ChatStartup.Running, false, false, false, false, null)]
    [InlineData(ChatStartup.Running, true, false, null, false, null)]
    // The deadline: the Monitor, whatever the flags said.
    [InlineData(ChatStartup.Starting, false, false, false, true, LaunchWindow.Monitor)]
    [InlineData(ChatStartup.Running, true, false, null, true, LaunchWindow.Monitor)]
    [InlineData(ChatStartup.Running, false, false, false, true, LaunchWindow.Monitor)]
    [InlineData(ChatStartup.Running, false, false, true, true, LaunchWindow.Monitor)]
    public void TheLaunchOpensTheMacsWindowOnceItStopsWaiting(
        ChatStartup startup, bool answered, bool onboarding, bool? chatPrimary, bool deadline, LaunchWindow? expected)
    {
        Assert.Equal(expected, ChatRouting.LaunchWindowAt(new LaunchFacts(startup, answered, onboarding, chatPrimary), deadline));
    }

    /// <summary>
    /// The hold itself: it opens nothing while the core and the flags have
    /// not said, opens the window as soon as they do, and gives up at
    /// coreAnswerDeadline, 2 s (MonitorNavigation.swift:291), on the
    /// Monitor. A refused daemon does not wait at all.
    /// </summary>
    [Fact]
    public async Task TheLaunchHoldsUntilTheCoreAndTheFlagsSayThenOpensOnce()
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

        var starting = new LaunchFacts(ChatStartup.Starting, false, false, false);
        var unsettled = new LaunchFacts(ChatStartup.Running, true, false, null);
        var chat = new LaunchFacts(ChatStartup.Running, true, false, true);

        // Starting, then running with unsettled flags, then the flags say Chat: Chat, after 7 ticks.
        Assert.Equal((LaunchWindow.Chat, 7), await Hold(t => t < 3 ? starting : t < 7 ? unsettled : chat));

        // Never settles: the Monitor at the 2 s deadline (40 ticks of 50 ms), not before.
        Assert.Equal((LaunchWindow.Monitor, 40), await Hold(_ => unsettled));

        // Refused: the Monitor with no wait.
        Assert.Equal((LaunchWindow.Monitor, 0), await Hold(_ => new LaunchFacts(ChatStartup.Refused, false, false, false)));
    }

    /// <summary>
    /// The flags settle on any answered read, a failed one too, and unsettle
    /// on a restart (AppModel+FeatureFlags.swift:18-22, launchChatPrimary
    /// :43-48); with no daemon to ask they are settled from the start.
    /// </summary>
    [Fact]
    public async Task TheFlagsSettleOnAnyAnsweredReadAndUnsettleOnRestart()
    {
        var gate = new FeatureFlagGate((_, _) => Task.FromResult(DaemonResponse.Parse("{\"id\":0,\"error\":{\"code\":-32601,\"message\":\"no\"}}")));
        Assert.False(gate.Settled);
        Assert.Null(ChatRouting.LaunchChatPrimary(ChatStartup.Running, gate.Settled, gate.IsChatMainExperienceEnabled));

        await gate.RefreshAsync();
        Assert.True(gate.Settled);
        Assert.Equal(false, ChatRouting.LaunchChatPrimary(ChatStartup.Running, gate.Settled, gate.IsChatMainExperienceEnabled));

        gate.Reset();
        Assert.False(gate.Settled);

        Assert.True(new FeatureFlagGate(null).Settled);
    }
}
