import AppKit
import os
import SwiftUI
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// Script the daemon boundary while the real app and Join drive setup.
private final class JoinDaemon: DaemonCalling {
    private struct State: Sendable {
        var attemptID = 0
        var attempt: String?
        var enrolled = false
        var completed = false
        var calls: [String] = []
    }
    private let state = OSAllocatedUnfairLock(initialState: State())
    var calls: [String] { state.withLock { $0.calls } }
    let refuseFirstLogin: Bool
    let multipleOrganizations: Bool

    init(refuseFirstLogin: Bool = false, multipleOrganizations: Bool = false) {
        self.refuseFirstLogin = refuseFirstLogin
        self.multipleOrganizations = multipleOrganizations
    }

    func finishBrowserSignIn(cancelled: Bool = false, alreadyEnrolled: Bool = false) {
        state.withLock {
            $0.attempt = cancelled ? "cancelled" : "complete"
            $0.enrolled = alreadyEnrolled
        }
    }

    func call(_ method: String, params: String) -> String {
        state.withLock { state in
            state.calls.append(method)
            switch method {
            case "near_ai_credential_start":
                state.attemptID += 1
                return #"{"result":{"attempt_id":"test-\#(state.attemptID)","browser_url":"https://example.invalid/login","status":"waiting_for_browser"}}"#
            case "near_ai_credential_status":
                guard let attempt = state.attempt else {
                    return #"{"result":{"state":"absent","session_state":"absent"}}"#
                }
                return #"{"result":{"state":"present","session_state":"present","attempt_id":"test-\#(state.attemptID)","attempt_status":"\#(attempt)"}}"#
            case "hello":
                return #"{"result":{"methods":["account_session_status"]}}"#
            case "account_session_status":
                return #"{"result":{"signed_in":true,"sign_in":"near_ai"}}"#
            case "near_ai_account_enroll":
                if state.enrolled { return #"{"error":{"code":"unavailable","message":"near_ai_enroll_unavailable"}}"# }
                if refuseFirstLogin && state.calls.filter({ $0 == method }).count == 1 {
                    return #"{"error":{"code":"unavailable","message":"near_ai_enroll_token_unavailable"}}"#
                }
                state.enrolled = true
                return #"{"result":{"enrolled":true,"tenant_id":"join-tests","account_id":"account","device_key_id":"key"}}"#
            case "status":
                // Acknowledging complete_setup and notifying the UI are separate calls.
                if state.completed { return #"{"error":{"code":"unavailable","message":"daemon-gone"}}"# }
                guard state.enrolled else { return #"{"result":{"logged_in":false}}"# }
                return #"{"result":{"logged_in":true,"tenant_id":"join-tests","account_scope":"owner","setup_scope":"scope","setup_complete":false,"account_login":"google","account_signed_in":true}}"#
            case "consent_options":
                return #"{"result":{"scopes":[{"name":"debugging_evaluation","title":"Debugging","description":"","always_on":true,"grants_data_use":true}]}}"#
            case "near_ai_spend_organizations":
                let listing = SpendOrganizationSurfaceFixture.payload(
                    organizations: multipleOrganizations ? [("org", true), ("other", false)] : [("org", true)])
                return #"{"result":\#(listing)}"#
            case "payout_link_orgs":
                if multipleOrganizations {
                    return #"{"result":{"organizations":[{"id":"org","name":"Personal"},{"id":"other","name":"Team"}],"orgs_revision":"revision"}}"#
                }
                return #"{"result":{"organizations":[{"id":"org","name":"Current"}],"orgs_revision":"revision"}}"#
            case "payout_rails_status":
                if multipleOrganizations {
                    return #"{"result":{"rails":[{"rail_id":"near_ai","mode":"live","linked":false,"version":0}]}}"#
                }
                return #"{"result":{"rails":[{"rail_id":"near_ai","mode":"live","linked":true,"version":1,"state":"active","recipient_ref_check":"match","organization_id":"org"}]}}"#
            case "near_ai_spend_organization_select":
                return #"{"result":{}}"#
            case "withdraw_automatic_grant":
                return #"{"result":{"withdrawn":false}}"#
            case "set_consent_scopes":
                return #"{"result":{"consent_scopes":["debugging_evaluation"]}}"#
            case "complete_setup":
                state.completed = true
                return #"{"result":{"complete":true}}"#
            default:
                return #"{"error":{"code":"unavailable","message":"unscripted"}}"#
            }
        }
    }

    func searchOriginal(entryID: String, needle: String) -> Int? { nil }
    func openPreview(entryID: String) throws -> TCPreview { throw TCDaemon.TCError.daemonGone }
}

@MainActor
final class JoinBrowserSignInTests: XCTestCase {
    private func joinState() throws -> FirstRunState {
        var state = FirstRunState(step: .join, daemonStarted: true)
        state.answer(.claudeCode, .watch(path: "/test"))
        state.answer(.codex, .off)
        state.startedSettingsJSON = try XCTUnwrap(state.sessionRoots.settingsJSON())
        return state
    }

    func testRejectedSessionRequiresFreshBrowserOnExplicitRetry() async throws {
        let daemon = JoinDaemon(refuseFirstLogin: true)
        let model = AppModel()
        model.setClientForTesting(DaemonClient(daemon: daemon))
        var opened = 0
        model.openBrowser = { _ in
            opened += 1
            daemon.finishBrowserSignIn(cancelled: opened == 2)
        }
        let runner = FirstRunRunner(state: try joinState(), daemon: model)
        runner.state = JoinScreenLayout.chooseNearAI(runner.state)
        await runner.commit(.signIn)
        XCTAssertEqual(runner.failure, .nearAIEnrollFailed(label: "near_ai_enroll_token_unavailable"))
        XCTAssertEqual(opened, 1)
        XCTAssertFalse(runner.state.signedIn)

        runner.state = JoinScreenLayout.chooseNearAI(runner.state)
        await runner.commit(.signIn)
        XCTAssertEqual(opened, 2)
        XCTAssertFalse(runner.state.signedIn, "Cancelling leaves the old session in storage")
        XCTAssertEqual(daemon.calls.filter { $0 == "near_ai_account_enroll" }.count, 1)

        runner.state = JoinScreenLayout.chooseNearAI(runner.state)
        await runner.commit(.signIn)
        XCTAssertEqual(opened, 3)
        XCTAssertTrue(runner.state.signedIn)
        XCTAssertTrue(runner.state.nearAIEnrolled)
    }

    func testConfirmedJoinReleasesSetupEvenWhenTheFollowingStatusReadFails() async throws {
        try await exerciseJoin(multipleOrganizations: false)
    }

    func testSignedInWithMultipleOrganizationsShowsThePickerAndWaitsForAChoice() async throws {
        try await exerciseJoin(multipleOrganizations: true)
    }

    func testEnrollmentReportedDuringSignInIsRestoredAfterALostReply() async throws {
        try await exerciseJoin(multipleOrganizations: true, enrollmentDuringSignIn: true)
    }

    private func exerciseJoin(multipleOrganizations: Bool, enrollmentDuringSignIn: Bool = false) async throws {
        _ = NSApplication.shared
        let daemon = JoinDaemon(multipleOrganizations: multipleOrganizations)
        let model = AppModel()
        let config = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: config, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: config) }
        model.setConfigDirectoryForTesting(config.path)
        model.setClientForTesting(DaemonClient(daemon: daemon))
        model.setStartupForTesting(.running)
        model.openBrowser = { [weak model] _ in
            daemon.finishBrowserSignIn(alreadyEnrolled: enrollmentDuringSignIn)
            if enrollmentDuringSignIn { model?.refreshStatus() }
        }
        let runner = FirstRunRunner(state: try joinState(), daemon: model)
        let copy = try XCTUnwrap(TCCoreCopy.firstRunCopyJSON().flatMap(FirstRunCopy.decode))
        let size = FirstRunProgress.minimumSize
        let content = FirstRunSteps(copy: copy, runner: runner, onStep: nil, takesInvites: false, onComplete: {})
            .environmentObject(model)
            .frame(width: size.width, height: size.height)
        let host = NSHostingView(rootView: content)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        for _ in 0..<500 where model.consentScopes.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertFalse(model.consentScopes.isEmpty)
        runner.state = JoinScreenLayout.chooseNearAI(runner.state)
        await runner.commit(.signIn)
        for _ in 0..<500 {
            host.layoutSubtreeIfNeeded()
            if multipleOrganizations {
                if runner.state.signedIn && daemon.calls.contains("payout_link_orgs") { break }
            } else if runner.completed && model.statusReadFailed {
                break
            }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertTrue(runner.state.signedIn, "\(String(describing: runner.failure))")
        XCTAssertNil(runner.failure)
        if enrollmentDuringSignIn { XCTAssertTrue(daemon.calls.contains("account_session_status")) }
        if multipleOrganizations {
            XCTAssertTrue(daemon.calls.contains("payout_link_orgs"))
            XCTAssertFalse(daemon.calls.contains("near_ai_spend_organization_select"))
            XCTAssertFalse(daemon.calls.contains("complete_setup"))
            XCTAssertTrue(model.requiresOnboarding)
            if !enrollmentDuringSignIn, let destination = ProcessInfo.processInfo.environment["TRACE_COMMONS_SCREENSHOT_DIR"] {
                try await Task.sleep(for: .milliseconds(300))
                host.layoutSubtreeIfNeeded()
                window.displayIfNeeded()
                let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
                host.cacheDisplay(in: host.bounds, to: bitmap)
                let png = try XCTUnwrap(bitmap.representation(using: .png, properties: [:]))
                try png.write(to: URL(fileURLWithPath: destination).appendingPathComponent("signed-in.png"))
            }
            return
        }
        XCTAssertTrue(runner.completed)
        XCTAssertTrue(model.statusReadFailed)
        XCTAssertFalse(model.requiresOnboarding, "\(String(describing: runner.failure)), \(daemon.calls)")
        XCTAssertEqual(daemon.calls.filter { $0 == "complete_setup" }.count, 1)
    }
}
