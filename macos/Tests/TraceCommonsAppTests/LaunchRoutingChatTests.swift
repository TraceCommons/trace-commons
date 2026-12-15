@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// Routing and navigation tests for Chat destinations. Upstream's Gateway
/// opens Chat as its primary window; this fork's has no Chat (Ron,
/// 2026-12-09: `NearAISuite.gatewayHasChat`), so what upstream sends to
/// Chat opens the Monitor here, and Chat requests never take a Monitor
/// deep link's place.
@MainActor
final class LaunchRoutingChatTests: XCTestCase {
    func test_theGatewayHasNoChatToOpen() {
        XCTAssertFalse(NearAISuite.gatewayHasChat)
        XCTAssertFalse(LaunchRouting.chatPrimary)
    }

    func test_foregroundLaunchOpensFocusedMonitorWhileQuietAndBackgroundStaySilent() {
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .foreground),
            .focusedMonitor)
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .quiet),
            .nothing,
            "R-44 quiet launch stays in the menu bar")
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                kind: .background),
            .nothing,
            "CLI --background-launch opens no window")
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .running, statusAnswered: true, requiresOnboarding: true,
                kind: .foreground),
            .firstRun)
        XCTAssertEqual(
            LaunchRouting.launchOpening(
                startup: .refused("locked"), statusAnswered: false, requiresOnboarding: true,
                kind: .foreground),
            .monitor)
        XCTAssertEqual(
            LaunchRouting.windowAfterHold(
                startup: .refused("locked"), statusAnswered: false, requiresOnboarding: true,
                destination: nil),
            .monitor)
    }

    func test_genericAndChatDestinationsOpenTheMonitorAsSectionDeepLinksDo() {
        XCTAssertEqual(
            LaunchRouting.window(
                for: nil, startup: .running, requiresOnboarding: false,
                onboardingKnown: true),
            .monitor)
        XCTAssertEqual(
            LaunchRouting.window(
                for: .chat(threadId: "thread-1"), startup: .running, requiresOnboarding: false,
                onboardingKnown: true),
            .monitor)
        XCTAssertEqual(
            LaunchRouting.windowAfterHold(
                startup: .running, statusAnswered: true, requiresOnboarding: false,
                destination: .chat(threadId: nil)),
            .monitor)

        for monitorTab: MonitorDestination in [
            .home(.overview), .inference, .traces(entryId: nil), .idleSessions, .insights,
        ] {
            XCTAssertEqual(
                LaunchRouting.window(
                    for: monitorTab, startup: .running, requiresOnboarding: false,
                    onboardingKnown: true),
                .monitor,
                "\(monitorTab) must open Monitor")
        }

        // Settings still opens Settings alone with no window behind it.
        let settingsOpening = LaunchRouting.opening(
            .settings(.privateAI), startup: .running, requiresOnboarding: false,
            onboardingKnown: true)
        XCTAssertNil(settingsOpening.window)
        XCTAssertEqual(settingsOpening.settings, .privateAI)
    }

    func test_onboardingStillRoutesInferenceToMonitorAndEverythingElseToFirstRun() {
        XCTAssertEqual(
            LaunchRouting.window(
                for: .inference, startup: .running, requiresOnboarding: true,
                onboardingKnown: true),
            .monitor,
            "R-38: Private AI stays reachable before onboarding")
        XCTAssertEqual(
            LaunchRouting.window(
                for: nil, startup: .running, requiresOnboarding: true,
                onboardingKnown: true),
            .firstRun)
        XCTAssertEqual(
            LaunchRouting.window(
                for: .chat(threadId: nil), startup: .running, requiresOnboarding: true,
                onboardingKnown: true),
            .firstRun)
    }

    func test_handOffOpensHomeByDefaultAndKeepsPendingMonitorDestinations() {
        XCTAssertEqual(LaunchRouting.handOff(pending: nil), .home(.overview))
        XCTAssertEqual(
            LaunchRouting.handOff(pending: .traces(entryId: "e-1")),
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
