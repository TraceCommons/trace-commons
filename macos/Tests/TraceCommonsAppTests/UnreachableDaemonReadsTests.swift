import TCBridge
import XCTest

@testable import TraceCommonsApp

/// Answers every call the way `tc_call` does while the daemon is not there
/// (for example in the first seconds after launch).
private final class DisconnectedDaemon: DaemonCalling, @unchecked Sendable {
    func call(_ method: String, params paramsJSON: String) -> String {
        #"{"id":1,"error":{"code":"unavailable","message":"daemon-disconnected"}}"#
    }

    func searchOriginal(entryID: String, needle: String) -> Int? { nil }
    func openPreview(entryID: String) throws -> TCPreview {
        throw TCDaemon.TCError.daemonGone
    }
}

/// A background read that finds the daemon away is retried on the next
/// refresh and shown as unavailable where its data goes. It must not raise
/// the action banner ("queue_outcome_counts: daemon-disconnected" at launch).
/// An action the person took still reports its failure.
final class UnreachableDaemonReadsTests: XCTestCase {
    @MainActor
    func testUnreachableReadsRaiseNoBannerButActionsDo() async throws {
        let model = AppModel()
        model.setClientForTesting(DaemonClient(daemon: DisconnectedDaemon()))

        model.refreshOutcomeCounts()
        model.refreshQueue()
        try await waitUntil {
            model.failedReads.isSuperset(of: ["queue_outcome_counts", "list_pending"])
        }
        XCTAssertNil(model.lastActionError)

        model.resume()
        try await waitUntil { model.lastActionError != nil }
        XCTAssertEqual(
            model.lastActionError,
            "Couldn't resume watching. Gateway isn't running right now. Try again in a moment.")
    }

    @MainActor
    private func waitUntil(
        timeout: Duration = .seconds(3),
        condition: @escaping @MainActor () -> Bool
    ) async throws {
        let deadline = ContinuousClock.now + timeout
        while !condition() {
            if ContinuousClock.now >= deadline {
                XCTFail("condition not met within \(timeout)")
                return
            }
            try await Task.sleep(for: .milliseconds(10))
        }
    }
}
