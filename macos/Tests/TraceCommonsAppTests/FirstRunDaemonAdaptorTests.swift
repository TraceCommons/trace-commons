import Combine
import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// Answers each method with a scripted reply, or a transport-shaped error.
private final class ScriptedDaemon: DaemonCalling, @unchecked Sendable {
    private let lock = NSLock()
    private var answers: [String: [String]]
    init(_ answers: [String: String], sequences: [String: [String]] = [:]) {
        self.answers = answers.mapValues { [$0] }
        self.answers.merge(sequences, uniquingKeysWith: { _, sequence in sequence })
    }
    func call(_ method: String, params paramsJSON: String) -> String {
        lock.lock()
        defer { lock.unlock() }
        guard let answer = answers[method]?.first else {
            return #"{"error":{"code":"unknown_method","message":"unscripted"}}"#
        }
        if let count = answers[method]?.count, count > 1 { answers[method]?.removeFirst() }
        return answer
    }
    func searchOriginal(entryID: String, needle: String) -> Int? { nil }
    func openPreview(entryID: String) throws -> TCPreview { throw TCDaemon.TCError.daemonGone }
}

/// The live `FirstRunDaemon` answers: what `AppModel` tells the runner for
/// each daemon reply.
@MainActor
final class FirstRunDaemonAdaptorTests: XCTestCase {
    private func model(_ answers: [String: String]) -> AppModel {
        let model = AppModel()
        model.setClientForTesting(DaemonClient(daemon: ScriptedDaemon(answers)))
        return model
    }

    func test_resumedSetupWaitsForBackgroundAccountRenewal() async {
        let model = AppModel()
        let daemon = ScriptedDaemon(
            ["hello": #"{"result":{"methods":["account_session_status"]}}"#],
            sequences: ["account_session_status": [
                #"{"result":{"signed_in":false,"sign_in":"near_ai","renewal":"renewing"}}"#,
                #"{"result":{"signed_in":true,"sign_in":"near_ai"}}"#,
            ]])
        model.setClientForTesting(DaemonClient(daemon: daemon))

        let session = await model.resumedFirstRunAccountSession()

        XCTAssertEqual(session?.signedIn, true)
    }

    func test_signInReusesTheConnectedNearAIAccount() async {
        let enrolled = model([
            "hello": #"{"result":{"methods":["account_session_status","account_sign_in"]}}"#,
            "account_session_status": #"{"result":{"signed_in":true,"sign_in":"near_ai"}}"#,
            "account_sign_in": #"{"error":{"code":"unavailable","message":"account-sign-in-refused"}}"#,
        ])
        let signedIn = await enrolled.signInNearAI()
        XCTAssertTrue(signedIn)
    }

    func test_enrolledSetupFinishesThroughTheDaemon() async {
        let enrolled = model([
            "status": #"{"result":{"logged_in":true,"tenant_id":"test-daemon-setup","setup_scope":"scope"}}"#,
            "complete_setup": #"{"result":{"complete":true}}"#,
        ])
        let done = await enrolled.markComplete()
        XCTAssertTrue(done)
        XCTAssertTrue(enrolled.finishedFirstRunThisLaunch)
    }

    func test_refusedSetupDoesNotReleaseTheOnboardingWindow() async {
        let enrolled = model([
            "status": #"{"result":{"logged_in":true,"tenant_id":"test-refused-setup","setup_scope":"scope","setup_complete":false}}"#,
            "complete_setup": #"{"result":{"complete":false}}"#,
        ])
        let done = await enrolled.markComplete()
        XCTAssertFalse(done)
        XCTAssertFalse(enrolled.finishedFirstRunThisLaunch)
        XCTAssertTrue(enrolled.requiresOnboarding)
    }

    func test_completeWithNoTenantIsNotReportedAsDone() async {
        let noClient = AppModel()
        let done = await noClient.markComplete()
        XCTAssertFalse(done, "nothing to key the marker to")

        let watching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        let watchingDone = await watching.markComplete()
        XCTAssertFalse(watchingDone, "no tenant, so the tenant's marker is not written (watching only has its own)")
        XCTAssertFalse(watching.isOnboardingComplete)
    }

    /// A watch-only Start has no tenant, so its marker is keyed by the
    /// config directory the daemon runs from. The marker no longer opens
    /// the app (owner, 2026-10-12: sign-in required): with no enrollment
    /// the first run stays required, and an enrolled person must still
    /// confirm on Start, whatever an earlier watch-only run wrote.
    func test_aWatchOnlyCompleteIsKeyedByTheConfigDirectory() async {
        let directory = "/tmp/first-run-adaptor-\(UUID().uuidString)"
        let watching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        watching.setStartupForTesting(.running)
        defer { watching.clearWatchOnlyMarkerForTesting() }

        let noDirectory = await watching.markWatchOnlyComplete()
        XCTAssertFalse(noDirectory, "nothing to key the marker to")
        XCTAssertTrue(watching.requiresOnboarding)

        watching.setConfigDirectoryForTesting(directory)
        var notifications = 0
        let observing = watching.objectWillChange.sink { _ in notifications += 1 }
        let done = await watching.markWatchOnlyComplete()
        observing.cancel()
        XCTAssertGreaterThan(notifications, 0, "the hosts re-read requiresOnboarding only when told")
        XCTAssertTrue(done)
        XCTAssertTrue(watching.requiresOnboarding, "owner, 2026-10-12: sign-in required")
        XCTAssertFalse(watching.traceNavigationReady, "a finished watch-only run no longer opens the app")

        let tenant = "first-run-adaptor-\(UUID().uuidString)"
        watching.setStatusForTesting(DaemonStatus(
            schemaVersion: "1.1", loggedIn: true, tenantID: tenant, consentScopes: [], paused: false,
            queueDepth: 0, nextDigestAt: nil, health: DaemonHealth(lastErrorLabel: nil, since: nil)))
        XCTAssertTrue(watching.requiresOnboarding, "an enrolment needs its own Start")
    }

    /// A finished watcher can still join: an invite link opened later takes
    /// back the watch-only marker while the daemon holds no enrollment, so
    /// the main window hosts the first run again and the coordinator applies
    /// the parked link to Join.
    func test_anInviteLinkReopensAFinishedWatchOnlyRun() async {
        let watching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        watching.setStartupForTesting(.running)
        watching.setConfigDirectoryForTesting("/tmp/first-run-adaptor-\(UUID().uuidString)")
        defer {
            watching.clearWatchOnlyMarkerForTesting()
            _ = PendingInvite.shared.take()
        }
        let done = await watching.markWatchOnlyComplete()
        XCTAssertTrue(done)
        // Owner, 2026-10-12: sign-in required, so the first run is required
        // with or without the marker; the link still takes it back.
        XCTAssertTrue(watching.requiresOnboarding)

        var notifications = 0
        let observing = watching.objectWillChange.sink { _ in notifications += 1 }
        PendingInvite.shared.set("https://issuer.example/i#CODE")
        observing.cancel()

        XCTAssertGreaterThan(notifications, 0, "the hosts re-read requiresOnboarding only when told")
        XCTAssertFalse(watching.isWatchOnlyComplete)
        XCTAssertTrue(watching.requiresOnboarding)
        XCTAssertTrue(OnboardingNavigation.hostsFirstRun(
            startup: watching.startup, requiresOnboarding: watching.requiresOnboarding, entered: false))
        XCTAssertEqual(PendingInvite.shared.value, "https://issuer.example/i#CODE",
                       "the link stays parked for the coordinator to take")
    }

    /// A link that arrives before the config directory is known (at launch,
    /// before services start) still takes back the marker once it is.
    func test_anInviteLinkBeforeTheConfigDirectoryReopensOnceItIsKnown() async {
        let directory = "/tmp/first-run-adaptor-\(UUID().uuidString)"
        // An earlier run's marker, written by a model released before the
        // link arrives: only `launching` may clear it.
        do {
            let earlier = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
            earlier.setStartupForTesting(.running)
            earlier.setConfigDirectoryForTesting(directory)
            let done = await earlier.markWatchOnlyComplete()
            XCTAssertTrue(done)
        }

        let launching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        launching.setStartupForTesting(.running)
        defer {
            launching.clearWatchOnlyMarkerForTesting()
            _ = PendingInvite.shared.take()
        }
        PendingInvite.shared.set("https://issuer.example/i#CODE")
        launching.setConfigDirectoryForTesting(directory)

        XCTAssertFalse(launching.isWatchOnlyComplete)
        XCTAssertTrue(launching.requiresOnboarding)
    }

    /// Only an invite takes back the marker: `DeepLink` parks any
    /// `tracecommons://enroll?invite=` value, and the coordinator discards
    /// one the core does not accept as an invite (`TCInvite.issuerHost`),
    /// so clearing on it would drop a finished watcher back into a first
    /// run with nothing to apply. Applies to a link parked before the
    /// config directory is known too.
    func test_aLinkThatIsNotAnInviteLeavesAFinishedWatchOnlyRunAlone() async {
        let watching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        watching.setStartupForTesting(.running)
        watching.setConfigDirectoryForTesting("/tmp/first-run-adaptor-\(UUID().uuidString)")
        defer {
            watching.clearWatchOnlyMarkerForTesting()
            _ = PendingInvite.shared.take()
        }
        let done = await watching.markWatchOnlyComplete()
        XCTAssertTrue(done)

        PendingInvite.shared.set("not-an-invite")

        XCTAssertNil(TCInvite.issuerHost("not-an-invite"))
        XCTAssertTrue(watching.isWatchOnlyComplete)
        // Owner, 2026-10-12: sign-in required, marker or not.
        XCTAssertTrue(watching.requiresOnboarding)
    }

    func test_aLinkThatIsNotAnInviteBeforeTheConfigDirectoryLeavesTheMarker() async {
        let directory = "/tmp/first-run-adaptor-\(UUID().uuidString)"
        do {
            let earlier = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
            earlier.setStartupForTesting(.running)
            earlier.setConfigDirectoryForTesting(directory)
            let done = await earlier.markWatchOnlyComplete()
            XCTAssertTrue(done)
        }

        let launching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        launching.setStartupForTesting(.running)
        defer {
            launching.clearWatchOnlyMarkerForTesting()
            _ = PendingInvite.shared.take()
        }
        PendingInvite.shared.set("https://example.com/not-an-invite")
        launching.setConfigDirectoryForTesting(directory)

        XCTAssertTrue(launching.isWatchOnlyComplete)
        // Owner, 2026-10-12: sign-in required, marker or not.
        XCTAssertTrue(launching.requiresOnboarding)
    }

    /// An enrolled daemon's marker is the tenant's; a link leaves the
    /// watch-only one alone.
    func test_anInviteLinkLeavesAnEnrolledDaemonsMarkersAlone() async {
        let watching = model(["status": #"{"result":{"logged_in":false,"consent_scopes":[],"health":{}}}"#])
        watching.setStartupForTesting(.running)
        watching.setConfigDirectoryForTesting("/tmp/first-run-adaptor-\(UUID().uuidString)")
        defer {
            watching.clearWatchOnlyMarkerForTesting()
            _ = PendingInvite.shared.take()
        }
        let done = await watching.markWatchOnlyComplete()
        XCTAssertTrue(done)
        watching.setStatusForTesting(DaemonStatus(
            schemaVersion: "1.1", loggedIn: true, tenantID: "first-run-adaptor-\(UUID().uuidString)",
            consentScopes: [], paused: false, queueDepth: 0, nextDigestAt: nil,
            health: DaemonHealth(lastErrorLabel: nil, since: nil)))

        PendingInvite.shared.set("https://issuer.example/i#CODE")

        XCTAssertTrue(watching.isWatchOnlyComplete)
    }

    func test_completeReadsTheTenantBeforeMarking() async {
        let tenant = "first-run-adaptor-\(UUID().uuidString)"
        let key = "trace_commons.onboarding_complete.\(tenant)"
        defer { UserDefaults.standard.removeObject(forKey: key) }
        // The status a refresh has not delivered yet: enrolled, with a tenant.
        let enrolled = model([
            "status": #"{"result":{"logged_in":true,"tenant_id":"\#(tenant)","consent_scopes":[],"health":{}}}"#,
        ])
        XCTAssertNil(enrolled.status.tenantID)

        let done = await enrolled.markComplete()

        XCTAssertTrue(done)
        XCTAssertTrue(enrolled.isOnboardingComplete)
    }

    func test_aLookupThatDidNotReachTheIssuerIsUnavailableNotDead() async {
        let noClient = await AppModel().lookupInvite("INVITE-1")
        XCTAssertEqual(noClient, .unavailable)

        for reply in [
            #"{"error":{"code":"unavailable","message":"invite-lookup-unavailable"}}"#,
            #"not json"#,
            #"{"id":1}"#,
        ] {
            let answer = await model(["invite_lookup": reply]).lookupInvite("INVITE-1")
            XCTAssertEqual(answer, .unavailable, reply)
        }
    }

    /// Cancel during the first run's near.ai browser wait: true only once
    /// the daemon took `near_ai_credential_cancel`; no client, an error, or
    /// an unreadable reply answers false, which the runner words as the
    /// sign-in that did not finish.
    func test_aCancelledLoginIsConfirmedOnlyByTheDaemon() async {
        let noClient = await AppModel().cancelNearAILogin()
        XCTAssertFalse(noClient)

        let taken = await model([CredentialSurface.cancelMethod: #"{"result":{}}"#]).cancelNearAILogin()
        XCTAssertTrue(taken)

        for reply in [#"{"error":{"code":"unavailable","message":"nope"}}"#, #"not json"#] {
            let answer = await model([CredentialSurface.cancelMethod: reply]).cancelNearAILogin()
            XCTAssertFalse(answer, reply)
        }
    }

    func test_aRefusedInviteIsDeadWithTheDaemonsLabel() async {
        let cases: [(String, String)] = [
            (#"{"result":{"valid":false,"reason_label":"invite-exhausted"}}"#, "invite-exhausted"),
            (#"{"result":{"valid":false}}"#, "invite-invalid"),
            (#"{"error":{"code":"bad_params","message":"invite-invalid"}}"#, "invite-invalid"),
            // Unavailable by code, but permanent for this invite: retrying
            // cannot help, so the person goes back to Join.
            (#"{"error":{"code":"unavailable","message":"invite-host-not-allowed"}}"#, "invite-host-not-allowed"),
        ]
        for (reply, label) in cases {
            let answer = await model(["invite_lookup": reply]).lookupInvite("INVITE-1")
            XCTAssertEqual(answer, .refused(label: label), reply)
        }
    }

    func test_anUnconfirmedGrantCarriesALabelTheCoreKnows() async {
        let noClient = await AppModel().grantAutomatic(witness: nil)
        XCTAssertEqual(noClient, .refused(label: "automatic-grant-unavailable"))

        let ungranted = await model([
            "status": #"{"result":{"logged_in":true,"account_scope":"synthetic"}}"#,
            "grant_automatic_including_existing": #"{"result":{"granted":false}}"#,
        ])
            .grantAutomatic(witness: nil)
        XCTAssertEqual(ungranted, .refused(label: "automatic-grant-unavailable"))

        let refused = await model([
            "status": #"{"result":{"logged_in":true,"account_scope":"synthetic"}}"#,
            "grant_automatic_including_existing": #"{"error":{"code":"unavailable","message":"arming-terms-unavailable"}}"#,
        ]).grantAutomatic(witness: nil)
        XCTAssertEqual(refused, .refused(label: "arming-terms-unavailable"))
    }
}
