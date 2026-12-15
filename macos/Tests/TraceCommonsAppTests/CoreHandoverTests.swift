import Foundation
import TCBridge
import XCTest
@testable import TraceCommonsApp

private final class Calls: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0

    func increment() {
        lock.lock()
        value += 1
        lock.unlock()
    }

    var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return value
    }
}

/// The shared core moves to the Gateway when it opens (fork, Ron 2026-12-11;
/// `CoreHandover`). What the core holds back is tested in the core
/// (`daemon::handover`).
final class CoreHandoverTests: XCTestCase {
    private let settings = #"{"claude_source":{"mode":"off"},"codex_source":{"mode":"off"}}"#

    private func directory() throws -> URL {
        // Short enough for the core's Unix socket.
        let directory = URL(fileURLWithPath: "/private/tmp/tc-hand-\(UUID().uuidString.prefix(8))")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: directory) }
        return directory
    }

    @MainActor
    private func waitUntilRunning(_ model: AppModel, timeout: Duration = .seconds(15)) async {
        let until = ContinuousClock.now + timeout
        while model.startup != .running, ContinuousClock.now < until {
            try? await Task.sleep(for: .milliseconds(50))
        }
    }

    /// The apps tell each other which state they mean by a digest, never by
    /// its path, which names the person.
    func testTheNotificationsNameTheStateByADigestOnly() {
        let path = "/Users/someone/Library/Application Support/Trace Commons"
        let key = CoreHandover.key(for: path)
        XCTAssertEqual(key.count, 16)
        XCTAssertTrue(key.allSatisfy(\.isHexDigit), key)
        XCTAssertFalse(key.contains("someone"))
        XCTAssertEqual(key, CoreHandover.key(for: path))
        XCTAssertNotEqual(key, CoreHandover.key(for: path + " Staging"))
    }

    /// The Gateway never waits for another app to host the core: it is the
    /// app the core goes to.
    @MainActor
    func testTheGatewayNeverWaitsForAnotherHost() {
        let handover = CoreHandover(model: AppModel(), role: .gateway)
        XCTAssertNil(handover.waitForHost())
    }

    /// An app that hands the core over, or lost its host while the Gateway
    /// runs, attaches to the core another app hosts and does not host one.
    @MainActor
    func testAStartThatWaitsAttachesToAnotherHost() async throws {
        let directory = try directory()
        let gateway = try TCDaemon(configDir: directory.path, settingsJSON: settings)
        defer { gateway.shutdown() }
        let hosted = Calls()
        let owner = DaemonStartup(construct: { _, _ in
            hosted.increment()
            throw TCDaemon.TCError.daemonGone
        })
        let model = AppModel(daemonStartup: owner)
        defer { model.shutdown() }
        let settled = expectation(description: "Attached to the running core")
        model.startDaemon(at: directory.path, settingsJSON: settings, preference: .attachFirst(5)) { state in
            XCTAssertEqual(state, .running)
            settled.fulfill()
        }
        await fulfillment(of: [settled], timeout: 10)
        XCTAssertTrue(model.isAttachedDaemon)
        XCTAssertFalse(model.hostsCore)
        XCTAssertEqual(hosted.count, 0, "it hosted a core while another app ran one")
        let ready = await model.coreHandoverReady()
        XCTAssertNil(ready, "only the app that runs the core is asked for it")
    }

    /// When no app takes the core in time, the app that waited hosts it, so
    /// a Gateway that never came leaves nobody without one.
    @MainActor
    func testAStartThatWaitsHostsTheCoreWhenNoOtherAppDoes() async throws {
        let directory = try directory()
        let model = AppModel()
        defer { model.shutdown() }
        let began = ContinuousClock.now
        let settled = expectation(description: "Hosted after the wait")
        model.startDaemon(at: directory.path, settingsJSON: settings, preference: .attachFirst(0.5)) { state in
            XCTAssertEqual(state, .running)
            settled.fulfill()
        }
        await fulfillment(of: [settled], timeout: 10)
        XCTAssertTrue(model.hostsCore)
        XCTAssertGreaterThanOrEqual(ContinuousClock.now - began, .milliseconds(500))
    }

    /// The Gateway taking a core that is still stopping runs its own once
    /// the lock is free and never attaches to the stopping one, however long
    /// that one keeps listening.
    @MainActor
    func testTheGatewayWaitsForAStoppingCoresLockAndDoesNotAttachToIt() async throws {
        let directory = try directory()
        let stopping = try TCDaemon(configDir: directory.path, settingsJSON: settings)
        let gateway = AppModel()
        defer { gateway.shutdown() }
        let settled = expectation(description: "Ran the core once it was free")
        gateway.startDaemon(at: directory.path, settingsJSON: settings, preference: .hostFirst(10)) { state in
            XCTAssertEqual(state, .running)
            settled.fulfill()
        }
        try await Task.sleep(for: .seconds(1))
        XCTAssertFalse(gateway.isAttachedDaemon, "it attached to the core that is stopping")
        stopping.shutdown()
        await fulfillment(of: [settled], timeout: 15)
        XCTAssertTrue(gateway.hostsCore)
    }

    /// The whole hand-over between two apps: the host stops its core, the
    /// Gateway lets go of it and runs its own, and the old host attaches to
    /// the Gateway's.
    @MainActor
    func testAnIdleHostHandsItsCoreToTheGatewayAndAttaches() async throws {
        let directory = try directory()
        // Declares the session folders, as first run does, so the apps' own
        // starts below (which send no settings) run the core.
        try TCDaemon(configDir: directory.path, settingsJSON: settings).shutdown()
        let host = AppModel()
        defer { host.shutdown() }
        host.start(configDirectory: directory.path)
        await waitUntilRunning(host)
        XCTAssertTrue(host.hostsCore)
        let gateway = AppModel()
        defer { gateway.shutdown() }
        gateway.start(configDirectory: directory.path)
        await waitUntilRunning(gateway)
        XCTAssertTrue(gateway.isAttachedDaemon)

        let ready = await host.coreHandoverReady()
        XCTAssertEqual(ready, true, "an idle core holds nothing back")
        XCTAssertTrue(host.stopCoreForHandover())
        XCTAssertFalse(host.hostsCore)
        gateway.dropAttachedCore()
        gateway.restartCore(preferring: .hostFirst(15))
        await waitUntilRunning(gateway)
        XCTAssertTrue(gateway.hostsCore, "the Gateway did not get the core")

        host.restartCore(preferring: .either)
        await waitUntilRunning(host)
        XCTAssertTrue(host.isAttachedDaemon, "the old host ran a core again instead of attaching")
    }
}
