import Foundation
import XCTest
@testable import TraceCommonsApp

/// Quitting the Gateway never cuts off Chat (docs/flows/gateway-chat,
/// promise 4): what makes a quit wait, and how the wait ends.
@MainActor
final class QuitWaitTests: XCTestCase {
    private final class Log {
        var holds: Bool
        var asked = 0
        var hidden = 0
        var finished = 0
        /// Lets a held answer go.
        var released = false
        init(holds: Bool) { self.holds = holds }
    }

    private func begin(_ wait: QuitWait, _ log: Log) {
        wait.begin(
            holds: { log.asked += 1; return log.holds },
            hide: { log.hidden += 1 },
            finish: { log.finished += 1 })
    }

    private func waitUntil(_ condition: () -> Bool, line: UInt = #line) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while !condition(), ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertTrue(condition(), line: line)
    }

    func test_aQuitWithNothingToCutOffFinishesWithoutHiding() async throws {
        let wait = QuitWait(checkEvery: .milliseconds(2))
        let log = Log(holds: false)
        begin(wait, log)
        XCTAssertTrue(wait.isWaiting)
        try await waitUntil { log.finished == 1 }
        XCTAssertEqual(log.hidden, 0)
        XCTAssertFalse(wait.isWaiting)
    }

    func test_aQuitHidesOnceAndFinishesWhenChatIsDone() async throws {
        let wait = QuitWait(checkEvery: .milliseconds(2))
        let log = Log(holds: true)
        begin(wait, log)
        begin(wait, log)
        try await waitUntil { log.asked > 3 }
        XCTAssertEqual(log.hidden, 1)
        XCTAssertEqual(log.finished, 0)
        log.holds = false
        try await waitUntil { log.finished == 1 }
        try await Task.sleep(for: .milliseconds(20))
        XCTAssertEqual(log.finished, 1)
        XCTAssertEqual(log.hidden, 1)
    }

    func test_openingTheGatewayAgainGivesTheQuitUp() async throws {
        let wait = QuitWait(checkEvery: .milliseconds(2))
        let log = Log(holds: true)
        begin(wait, log)
        try await waitUntil { log.hidden == 1 }
        wait.cancel()
        XCTAssertFalse(wait.isWaiting)
        log.holds = false
        try await Task.sleep(for: .milliseconds(20))
        XCTAssertEqual(log.finished, 0)
        // A later quit is asked afresh.
        begin(wait, log)
        try await waitUntil { log.finished == 1 }
    }

    /// Given up while the core is still answering: neither the late answer
    /// hides the app nor does it finish the quit.
    func test_anAnswerAfterTheQuitWasGivenUpDoesNothing() async throws {
        for answer in [true, false] {
            let wait = QuitWait(checkEvery: .milliseconds(2))
            let log = Log(holds: answer)
            wait.begin(
                holds: {
                    log.asked += 1
                    while !log.released { try? await Task.sleep(for: .milliseconds(1)); await Task.yield() }
                    return answer
                },
                hide: { log.hidden += 1 }, finish: { log.finished += 1 })
            try await waitUntil { log.asked == 1 }
            wait.cancel()
            log.released = true
            try await Task.sleep(for: .milliseconds(20))
            XCTAssertEqual(log.hidden, 0)
            XCTAssertEqual(log.finished, 0)
        }
    }

    func test_onlyAPersonsQuitOfAHostingGatewayBesideChatWaits() {
        func applies(
            isGateway: Bool = true, hostsCore: Bool = true, chatIsRunning: Bool = true,
            bySignal: Bool = false, endsSession: Bool = false
        ) -> Bool {
            QuitWait.applies(
                isGateway: isGateway, hostsCore: hostsCore, chatIsRunning: chatIsRunning,
                bySignal: bySignal, endsSession: endsSession)
        }
        XCTAssertTrue(applies())
        XCTAssertFalse(applies(isGateway: false))
        XCTAssertFalse(applies(hostsCore: false))
        XCTAssertFalse(applies(chatIsRunning: false))
        XCTAssertFalse(applies(bySignal: true))
        XCTAssertFalse(applies(endsSession: true))
    }

    /// The four-character codes of AERegistry.h.
    func test_logOutRestartAndShutdownAreToldFromAnOrdinaryQuit() {
        XCTAssertFalse(QuitWait.endsSession(reason: nil))
        XCTAssertFalse(QuitWait.endsSession(reason: 0))
        for code: UInt32 in [0x726C_676F /* rlgo */, 0x7265_7374 /* rest */, 0x7368_7574 /* shut */] {
            XCTAssertTrue(QuitWait.endsSession(reason: code))
        }
    }

    func test_aCodingSessionAloneDoesNotHoldAQuit() throws {
        func holding(_ json: String) throws -> CoreHolding {
            try DaemonDecoding.decoder().decode(CoreHolding.self, from: Data(json.utf8))
        }
        let coding = try holding(
            #"{"ready":false,"streaming_replies":false,"temporary_chats":0,"coding_sessions":1,"sign_ins":0}"#)
        XCTAssertFalse(coding.ready)
        XCTAssertFalse(coding.holdsQuit)
        for held in [#""streaming_replies":true"#, #""temporary_chats":1"#, #""sign_ins":1"#] {
            XCTAssertTrue(try holding(#"{"ready":false,\#(held)}"#).holdsQuit, held)
        }
        XCTAssertFalse(try holding(#"{"ready":true}"#).holdsQuit)
    }
}
