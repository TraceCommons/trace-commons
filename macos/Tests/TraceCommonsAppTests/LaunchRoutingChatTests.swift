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
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .refused("locked"), statusAnswered: false, requiresOnboarding: true,
                kind: .foreground, chatPrimary: true),
            .chat)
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
