import Foundation
import TCBridge
import TCShellCore
import TCUpdates
import XCTest
@testable import TraceCommonsApp

@MainActor
final class SuiteFeatureFlagsTests: XCTestCase {
    func testExploreOffersOnlyTheMissingCompanionThenMovesItToOnThisMac() {
        typealias Card = ExploreCards.Card
        let cases: [(CompanionApp, Bool, [Card])] = [
            (.chat, false, [.menuBar]),
            (.chat, true, [.companion, .menuBar]),
            (.gateway, false, []),
            (.gateway, true, [.menuBar, .companion]),
        ]
        for (target, installed, expected) in cases {
            let cards = ExploreCards(target: target, installed: installed)
            XCTAssertEqual(cards.onThisMac, expected)
            XCTAssertEqual(cards.offersInstall, !installed)
        }
    }

    func testChatInstallationUsesItsOwnDownloadAndCoreWords() throws {
        let chat = CompanionApp.chat
        XCTAssertEqual(chat.role, .chat)
        XCTAssertEqual(chat.download?.absoluteString, "https://gateway.near.ai/download/chat/latest")
        XCTAssertEqual(CompanionApp.gateway.download?.absoluteString, "https://gateway.near.ai/download/latest")
        let copy = try XCTUnwrap(AppsManagerWords.table)
        XCTAssertEqual(chat.name, copy.chatName)
        XCTAssertEqual(chat.line, copy.chatLine)
        XCTAssertEqual(copy.actionInstall, "Install")
        XCTAssertEqual(copy.openChatApp, "Open NEAR AI Chat")
        for line in [chat.words(for: .downloading(fraction: nil)), chat.words(for: .checking),
                     chat.words(for: .installing), chat.homebrewLine, chat.failure] {
            XCTAssertTrue(line.contains("NEAR AI Chat"), line)
        }
    }

    func testGatewayPicksUpHomebrewInstallAndRemovalAcrossScreens() {
        @MainActor final class Inventory { var found = false }
        let inventory = Inventory()
        let install = CompanionInstallModel(target: .chat) { role in
            XCTAssertEqual(role, .chat)
            return inventory.found
        }
        let explore = ExploreList(companion: install)
        let privateAI = OpenChatAppCard(model: install)
        XCTAssertEqual(install.state, .idle)
        install.start(hostIdentifier: HomebrewDetector.productionBundleIdentifier,
                      homebrew: .init(isManaged: true, caskName: HomebrewDetector.caskName, caskroomPath: "/brew"))
        install.refresh()
        XCTAssertEqual(privateAI.model.state, .homebrew(command: "brew install --cask near-ai-chat"))
        inventory.found = true
        install.refresh()
        XCTAssertTrue(explore.companion.isInstalled)
        XCTAssertTrue(privateAI.model.isInstalled)
        inventory.found = false
        install.refresh()
        XCTAssertEqual(explore.companion.state, .idle)
        XCTAssertFalse(privateAI.model.isInstalled)
    }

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

    /// The edge rail needs the Gateway on this Mac (Ron, 2026-12-22), and
    /// Chat never draws one.
    func testTheEdgeRailNeedsTheGateway() {
        XCTAssertTrue(NearAISuite.drawsEdgeRail(role: .gateway, appsManagerInstalled: false, gatewayInstalled: true))
        XCTAssertFalse(NearAISuite.drawsEdgeRail(role: .gateway, appsManagerInstalled: false, gatewayInstalled: false))
        XCTAssertTrue(NearAISuite.drawsEdgeRail(role: .appsManager, appsManagerInstalled: true, gatewayInstalled: true))
        XCTAssertFalse(NearAISuite.drawsEdgeRail(role: .appsManager, appsManagerInstalled: true, gatewayInstalled: false))
        XCTAssertFalse(NearAISuite.drawsEdgeRail(role: .chat, appsManagerInstalled: false, gatewayInstalled: true))
    }

    /// The launcher's host: the Apps Manager, always. The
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

    /// No Chat peek on the Gateway's rail (Ron, 2026-12-09);
    /// tests run as the Gateway. `EdgeRailChatPeekTests` covers the rest.
    func test_theGatewayRailHasNoChatPeek() {
        XCTAssertEqual(AppRole.current, .gateway)
        XCTAssertFalse(EdgeRailPeek.shown.contains(.chat))
    }
    /// The released NEAR AI Chat app starts the same two launch hooks the
    /// Gateway's does (owner, 2026-12-15). Without the self-test, the release
    /// job's launch of the signed Chat (`verify-macos-entitlements.sh`) waits
    /// 30 seconds for a report that never comes; without the updater, Chat's
    /// own appcast is never read and a DMG install never updates.
    func test_theSuiteBootstrapStartsTheUpdaterAndTheSelfTest() throws {
        let source = try MonitorNavigationTests.text("Suite/SuiteApps.swift")
        let start = try XCTUnwrap(source.range(of: "enum SuiteBootstrap"))
        let bootstrap = String(source[start.lowerBound...].prefix(4000))
        XCTAssertTrue(bootstrap.contains("UpdateController.shared.start()"))
        XCTAssertTrue(bootstrap.contains("SelfTest.runIfRequested(model: model)"))
    }
}
