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

    func test_buildProfileCapabilityMatchesDefaultProductionProfile() {
        XCTAssertTrue(TCFeatureFlags.buildProfileHasCapability("chat_main_experience_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability(NearAISuite.suiteCapability))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("chat_proof_seal_v1"))
        XCTAssertFalse(TCFeatureFlags.buildProfileHasCapability("nonexistent_cap"))
    }

    func test_edgeRailChatPeekVisibilityFollowsChatFlag() {
        XCTAssertFalse(EdgeRailPeek.shown(chat: false).contains(.chat))
        XCTAssertTrue(EdgeRailPeek.shown(chat: true).contains(.chat))
    }
}
