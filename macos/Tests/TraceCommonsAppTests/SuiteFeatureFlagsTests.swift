import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

@MainActor
final class SuiteFeatureFlagsTests: XCTestCase {
    func test_appRoleResolvesFromEnvOrInfoPlist() {
        XCTAssertEqual(AppRole.resolve(infoRole: "chat", envRole: nil), .chat)
        XCTAssertEqual(AppRole.resolve(infoRole: "apps-manager", envRole: nil), .appsManager)
        XCTAssertEqual(AppRole.resolve(infoRole: "chat", envRole: "apps-manager"), .appsManager)
        XCTAssertEqual(AppRole.resolve(infoRole: "unknown", envRole: nil), .gateway)
        XCTAssertEqual(AppRole.resolve(infoRole: nil, envRole: nil), .gateway)
    }

    func test_gatewayKeepsSharedSurfacesWhenNoAppsManagerExists() {
        XCTAssertFalse(NearAISuite.drawsSharedSurfaces(role: .gateway, appsManagerInstalled: true))
        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .gateway, appsManagerInstalled: false))

        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .appsManager, appsManagerInstalled: true))
        XCTAssertFalse(NearAISuite.drawsSharedSurfaces(role: .chat, appsManagerInstalled: true))
    }

    /// The launcher's host: the Apps Manager, always. In this fork the
    /// Gateway never hosts it, even with no Apps Manager installed (Ron,
    /// 2026-12-14). Chat never hosts it.
    func test_launcherHostFollowsRoleAndAppsManagerInstall() {
        let cases: [(AppRole, Bool, Bool)] = [
            (.gateway, false, false),
            (.gateway, true, false),
            (.appsManager, true, true),
            (.appsManager, false, true),
            (.chat, false, false),
            (.chat, true, false),
        ]
        for (role, installed, hosts) in cases {
            XCTAssertEqual(
                NearAISuite.hostsLauncher(role: role, appsManagerInstalled: installed), hosts,
                "\(role) installed \(installed)")
        }
    }

    /// The Apps window's "On this Mac" cards: only apps this Mac can open.
    /// A Gateway alone shows Chat (in-process), the menu bar, and itself;
    /// the Apps Manager shows the bundles beside it.
    func test_onThisMacShowsOnlyAppsThisMacCanOpen() {
        typealias Card = AppsManagerCards.Card
        let none: [AppRole: Bool] = [:]
        let cases: [(AppRole, [AppRole: Bool], [Card])] = [
            (.gateway, none, [.chat, .menuBar, .gateway]),
            (.gateway, [.chat: true], [.chat, .menuBar, .gateway]),
            (.appsManager, [.chat: true, .gateway: true], [.chat, .menuBar, .gateway]),
            (.appsManager, [.gateway: true], [.menuBar, .gateway]),
            (.appsManager, none, [.menuBar]),
        ]
        for (role, installed, cards) in cases {
            XCTAssertEqual(
                AppsManagerCards.onThisMac(role: role, installed: installed), cards,
                "\(role) \(installed)")
        }
    }

    /// Retired Chat and launcher capabilities are absent from profiles since
    /// registry 11 while live product capabilities stay queryable.
    func test_buildProfileCapabilityOmitsRetiredChatAndSuiteCapabilities() {
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("chat_main_experience_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("near_ai_apps_suite_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("chat_proof_seal_v1"))
        XCTAssertTrue(TCFeatureFlags.buildProfileHasCapability("claude_desktop_private_ai_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("nonexistent_cap"))
    }

    /// No Chat peek on the Gateway's rail in this fork (Ron, 2026-12-09);
    /// tests run as the Gateway. `EdgeRailChatPeekTests` covers the rest.
    func test_theGatewayRailHasNoChatPeek() {
        XCTAssertEqual(AppRole.current, .gateway)
        XCTAssertFalse(EdgeRailPeek.shown.contains(.chat))
    }
}
