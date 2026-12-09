import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

@MainActor
final class SuiteFeatureFlagsTests: XCTestCase {
    private func snapshot(flags: [String: Bool]) throws -> FeatureFlagSnapshot {
        let profile = try JSONDecoder().decode(
            BuildFeatureProfile.self,
            from: Data(try XCTUnwrap(TCFeatureFlags.buildProfileJSON()).utf8))
        let encodedFlags = flags.mapValues { on in
            ["enabled": on, "pending": on, "capability_blocked": false, "timing": "live"] as [String: Any]
        }
        let object: [String: Any] = [
            "schema_version": 1,
            "environment": profile.environment,
            "profile_digest": profile.profileDigest,
            "instance_id": "5b0f2f7c-0a43-4b52-9a8f-3c1d2e4f5a6b",
            "generation": 1,
            "sampled_at": ISO8601DateFormatter().string(from: Date()),
            "source": "remote",
            "revision": 1,
            "fresh": true,
            "flags": encodedFlags,
        ]
        return try JSONDecoder().decode(
            FeatureFlagSnapshot.self,
            from: JSONSerialization.data(withJSONObject: object))
    }

    func test_appRoleCollapsesToGatewayWhenBuildLacksSuiteCapability() {
        XCTAssertEqual(AppRole.resolve(infoRole: "chat", envRole: "apps-manager", suiteCapable: false), .gateway)
        XCTAssertEqual(AppRole.resolve(infoRole: "apps-manager", envRole: nil, suiteCapable: false), .gateway)
        XCTAssertEqual(AppRole.resolve(infoRole: nil, envRole: nil, suiteCapable: false), .gateway)

        XCTAssertEqual(AppRole.resolve(infoRole: "chat", envRole: nil, suiteCapable: true), .chat)
        XCTAssertEqual(AppRole.resolve(infoRole: "apps-manager", envRole: nil, suiteCapable: true), .appsManager)
        XCTAssertEqual(AppRole.resolve(infoRole: "chat", envRole: "apps-manager", suiteCapable: true), .appsManager)
        XCTAssertEqual(AppRole.resolve(infoRole: "unknown", envRole: nil, suiteCapable: true), .gateway)
    }

    func test_gatewayKeepsSharedSurfacesWhenSuiteFlagIsOffEvenIfAppsManagerExists() {
        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .gateway, suiteEnabled: false, appsManagerInstalled: true))
        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .gateway, suiteEnabled: false, appsManagerInstalled: false))
        XCTAssertFalse(NearAISuite.drawsSharedSurfaces(role: .gateway, suiteEnabled: true, appsManagerInstalled: true))
        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .gateway, suiteEnabled: true, appsManagerInstalled: false))

        XCTAssertTrue(NearAISuite.drawsSharedSurfaces(role: .appsManager, suiteEnabled: false, appsManagerInstalled: true))
        XCTAssertFalse(NearAISuite.drawsSharedSurfaces(role: .chat, suiteEnabled: true, appsManagerInstalled: true))
    }

    /// The launcher's host: the Apps Manager when it is installed and the
    /// suite flag is on; otherwise a Gateway with the flag on hosts it
    /// itself (owner, 2026-12-09: the launcher integrated into the Gateway).
    /// Chat never hosts it.
    func test_launcherHostFollowsRoleFlagAndAppsManagerInstall() {
        let cases: [(AppRole, Bool, Bool, Bool)] = [
            (.gateway, true, false, true),
            (.gateway, true, true, false),
            (.gateway, false, false, false),
            (.gateway, false, true, false),
            (.appsManager, true, true, true),
            (.appsManager, false, true, true),
            (.chat, true, false, false),
            (.chat, true, true, false),
        ]
        for (role, suite, installed, hosts) in cases {
            XCTAssertEqual(
                NearAISuite.hostsLauncher(role: role, suiteEnabled: suite, appsManagerInstalled: installed), hosts,
                "\(role) suite \(suite) installed \(installed)")
        }
    }

    /// The Apps window's "On this Mac" cards: only apps this Mac can open.
    /// A Gateway alone shows Chat while its own Chat is on, the menu bar,
    /// and itself; the Apps Manager shows the bundles beside it.
    func test_onThisMacShowsOnlyAppsThisMacCanOpen() {
        typealias Card = AppsManagerCards.Card
        let none: [AppRole: Bool] = [:]
        let cases: [(AppRole, [AppRole: Bool], Bool, [Card])] = [
            (.gateway, none, true, [.chat, .menuBar, .gateway]),
            (.gateway, none, false, [.menuBar, .gateway]),
            (.gateway, [.chat: true], false, [.chat, .menuBar, .gateway]),
            (.appsManager, [.chat: true, .gateway: true], false, [.chat, .menuBar, .gateway]),
            (.appsManager, [.gateway: true], false, [.menuBar, .gateway]),
            (.appsManager, none, false, [.menuBar]),
        ]
        for (role, installed, chatInProcess, cards) in cases {
            XCTAssertEqual(
                AppsManagerCards.onThisMac(role: role, installed: installed, chatInProcess: chatInProcess), cards,
                "\(role) \(installed) chat \(chatInProcess)")
        }
    }

    func test_modelFlagsDefaultFalseAndTrackSnapshotUpdates() throws {
        let model = AppModel()
        let menu = ChatPrimaryMenuState(model: model)
        XCTAssertFalse(model.nearAiAppsSuiteEnabled)
        XCTAssertFalse(model.chatProofSealEnabled)
        XCTAssertFalse(menu.suiteEnabled)

        model.featureFlags = try snapshot(flags: [
            NearAISuite.suiteFlagID: true,
            NearAISuite.proofSealFlagID: true,
        ])
        XCTAssertTrue(model.nearAiAppsSuiteEnabled)
        XCTAssertTrue(model.chatProofSealEnabled)
        XCTAssertTrue(menu.suiteEnabled)

        model.featureFlags = try snapshot(flags: [
            NearAISuite.suiteFlagID: false,
            NearAISuite.proofSealFlagID: false,
        ])
        XCTAssertFalse(model.nearAiAppsSuiteEnabled)
        XCTAssertFalse(model.chatProofSealEnabled)
        XCTAssertFalse(menu.suiteEnabled)
    }

    /// Every profile carries Chat, the launcher and the proof seal since
    /// registry 10 (owner, 2026-12-09).
    func test_buildProfileCapabilityMatchesDefaultProductionProfile() {
        XCTAssertTrue(TCFeatureFlags.buildProfileHasCapability("chat_main_experience_v1"))
        XCTAssertTrue(TCFeatureFlags.buildProfileHasCapability(NearAISuite.suiteCapability))
        XCTAssertTrue(TCFeatureFlags.buildProfileHasCapability("chat_proof_seal_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("nonexistent_cap"))
    }

    func test_edgeRailChatPeekVisibilityFollowsChatFlag() {
        XCTAssertFalse(EdgeRailPeek.shown(chat: false).contains(.chat))
        XCTAssertTrue(EdgeRailPeek.shown(chat: true).contains(.chat))
    }
}
