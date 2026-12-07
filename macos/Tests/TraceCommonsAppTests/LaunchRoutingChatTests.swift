@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// Routing and navigation tests for Chat-primary mode (`chatPrimary: true`)
/// alongside Monitor secondary window routing.
@MainActor
final class LaunchRoutingChatTests: XCTestCase {
    func test_chatPrimaryForegroundLaunchOpensFocusedChatWhileQuietAndBackgroundStaySilent() {
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .foreground, chatPrimary: true),
            .focusedChat)
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .quiet, chatPrimary: true),
            .nothing,
            "R-44 quiet launch stays in the menu bar")
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .background, chatPrimary: true),
            .nothing,
            "CLI --background-launch opens no window")
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: true,
                kind: .foreground, chatPrimary: true),
            .firstRun)
        // A refused daemon has no flags, so it can never be Chat-primary: its
        // refusal shows in the Monitor, quietly.
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .refused("locked"), statusAnswered: false, requiresOnboarding: true,
                kind: .foreground, chatPrimary: true),
            .monitor)
        XCTAssertEqual(
            LaunchRouting.windowAfterHold(
                startup: .refused("locked"), statusAnswered: false, requiresOnboarding: true,
                destination: nil, chatPrimary: true),
            .monitor)
    }

    /// With `chat_main_experience` off, every launch is the launch from
    /// before Chat: never `focusedChat`.
    func test_flagOffLaunchIsTheMonitorLaunch() {
        let cases: [(AppModel.Startup, Bool, Bool, LaunchRouting.LaunchKind, LaunchRouting.LaunchOpening)] = [
            (.running, true, false, .foreground, .focusedMonitor),
            (.running, true, false, .quiet, .nothing),
            (.running, true, false, .background, .nothing),
            (.running, true, true, .foreground, .firstRun),
            (.running, false, false, .foreground, .wait),
            (.refused("locked"), false, true, .foreground, .monitor),
            (.needsRoots, false, true, .foreground, .firstRun),
            (.starting, false, false, .foreground, .wait),
        ]
        for (startup, answered, onboarding, kind, expected) in cases {
            XCTAssertEqual(
                LaunchRouting.launchOpening(
                    startup: startup, statusAnswered: answered, requiresOnboarding: onboarding,
                    kind: kind, chatPrimary: false),
                expected, "\(startup) answered=\(answered) onboarding=\(onboarding) \(kind)")
        }
    }

    /// Status can answer before the flag read: the launch waits rather than
    /// latching the Monitor for a Chat-primary install. Only a background
    /// launch, whose answer the flags cannot change, goes at once.
    func test_flagsNotYetLoadedWaitInsteadOfLatchingTheMonitor() {
        for kind: LaunchRouting.LaunchKind in [.foreground, .quiet] {
            XCTAssertEqual(
                LaunchRouting.launchOpening(
                    startup: .running, statusAnswered: true, requiresOnboarding: false,
                    kind: kind, chatPrimary: nil),
                .wait, "\(kind)")
        }
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .background, chatPrimary: nil),
            .nothing)
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: true,
                kind: .foreground, chatPrimary: nil),
            .firstRun, "first run does not depend on the flags")

        // A request that opens Chat or the Monitor by the flags waits for them;
        // a Monitor tab does not.
        XCTAssertTrue(LaunchRouting.holdsForCore(nil, onboardingKnown: true, chatPrimaryKnown: false))
        XCTAssertTrue(LaunchRouting.holdsForCore(.chat(threadId: nil), onboardingKnown: true, chatPrimaryKnown: false))
        XCTAssertFalse(LaunchRouting.holdsForCore(.traces(entryId: nil), onboardingKnown: true, chatPrimaryKnown: false))
        XCTAssertFalse(LaunchRouting.holdsForCore(nil, onboardingKnown: true, chatPrimaryKnown: true))

        // The model's answer: nil only while a running daemon's flags are unsettled.
        let model = AppModel()
        model.setStartupForTesting(.running)
        model.featureFlagsSettled = false
        XCTAssertNil(model.launchChatPrimary)
        model.featureFlagsSettled = true
        XCTAssertEqual(model.launchChatPrimary, false, "no flags read: the flag-off default")
        model.setStartupForTesting(.refused("locked"))
        model.featureFlagsSettled = false
        XCTAssertEqual(model.launchChatPrimary, false)
    }

    func test_genericAndChatDestinationsOpenChatWhileSectionDeepLinksOpenMonitor() {
        XCTAssertEqual(
            LaunchRouting.window(
                for: nil, startup: .running, requiresOnboarding: false,
                onboardingKnown: true, chatPrimary: true),
            .chat)
        XCTAssertEqual(
            LaunchRouting.window(
                for: .chat(threadId: "thread-1"), startup: .running, requiresOnboarding: false,
                onboardingKnown: true, chatPrimary: true),
            .chat)

        for monitorTab: MonitorDestination in [
            .home(.overview), .inference, .traces(entryId: nil), .idleSessions, .insights,
        ] {
            XCTAssertEqual(
                LaunchRouting.window(
                    for: monitorTab, startup: .running, requiresOnboarding: false,
                    onboardingKnown: true, chatPrimary: true),
                .monitor,
                "\(monitorTab) must open Monitor")
        }

        // Settings still opens Settings alone with no window behind it.
        let settingsOpening = LaunchRouting.opening(
            .settings(.privateAI), startup: .running, requiresOnboarding: false,
            onboardingKnown: true, chatPrimary: true)
        XCTAssertNil(settingsOpening.window)
        XCTAssertEqual(settingsOpening.settings, .privateAI)
    }

    func test_onboardingStillRoutesInferenceToMonitorAndEverythingElseToFirstRun() {
        XCTAssertEqual(
            LaunchRouting.window(
                for: .inference, startup: .running, requiresOnboarding: true,
                onboardingKnown: true, chatPrimary: true),
            .monitor,
            "R-38: Private AI stays reachable before onboarding")
        XCTAssertEqual(
            LaunchRouting.window(
                for: nil, startup: .running, requiresOnboarding: true,
                onboardingKnown: true, chatPrimary: true),
            .firstRun)
        XCTAssertEqual(
            LaunchRouting.window(
                for: .chat(threadId: nil), startup: .running, requiresOnboarding: true,
                onboardingKnown: true, chatPrimary: true),
            .firstRun)
    }

    func test_handOffAndMonitorConsumptionRespectChatPrimary() {
        XCTAssertEqual(
            LaunchRouting.handOff(pending: nil, chatPrimary: true),
            .chat(threadId: nil))
        XCTAssertEqual(
            LaunchRouting.handOff(pending: nil, chatPrimary: false),
            .home(.overview))
        XCTAssertEqual(
            LaunchRouting.handOff(pending: .traces(entryId: "e-1"), chatPrimary: true),
            .traces(entryId: "e-1"))

        XCTAssertFalse(
            LaunchRouting.monitorConsumes(
                .chat(threadId: "t-1"), requiresOnboarding: false, onboardingKnown: true))
    }

    func test_mainWindowNavigationSeparatesChatAndMonitorRequests() {
        let navigation = MainWindowNavigation()
        navigation.leave(.traces(entryId: "e-7"))
        XCTAssertEqual(navigation.pending, .traces(entryId: "e-7"))
        XCTAssertEqual(navigation.requests, 1)

        // `.chat` destination must not overwrite a pending Monitor deep link.
        navigation.leave(.chat(threadId: "t-1"))
        XCTAssertEqual(navigation.pending, .traces(entryId: "e-7"))
        XCTAssertEqual(navigation.requests, 1)

        navigation.leaveChat(threadId: "t-1")
        XCTAssertEqual(navigation.pendingChatThreadId, "t-1")
        XCTAssertEqual(navigation.chatRequests, 1)
        XCTAssertEqual(navigation.pending, .traces(entryId: "e-7"))

        navigation.requestNewChat()
        XCTAssertNil(navigation.pendingChatThreadId)
        XCTAssertEqual(navigation.newChatRequests, 1)
        XCTAssertEqual(navigation.pending, .traces(entryId: "e-7"))
    }
}
