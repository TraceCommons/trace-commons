import Foundation
import TCDesign
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// The NEAR AI first run in each app that shows it (Zaki, 2026-12-21): which
/// steps, when it ends early, and what Ready says.
@MainActor
final class SuiteFirstRunTests: XCTestCase {
    func testEachHostShowsOnlyTheStepsThatHoldForIt() {
        XCTAssertEqual(SuiteFirstRunStep.steps(for: .appsManager), SuiteFirstRunStep.allCases)
        // Chat draws no menu-bar item or rail, so no Apps step.
        XCTAssertEqual(SuiteFirstRunStep.steps(for: .chat), [.welcome, .gateway, .terms, .join, .ready])
        // The Gateway's own first run read the terms and signed in.
        XCTAssertEqual(SuiteFirstRunStep.steps(for: .gateway), [.ready])
    }

    func testTheThreadNamesTheMiddleStepsWithOneLabelEach() {
        XCTAssertEqual(SuiteFirstRunStep.threadSteps(for: .chat), [.gateway, .terms, .join])
        XCTAssertEqual(SuiteFirstRunStep.threadLabels(for: .chat).count, 3)
        XCTAssertEqual(SuiteFirstRunStep.threadLabels(for: .chat).first, SuiteFirstRunWords.stepGateway)
        XCTAssertEqual(SuiteFirstRunStep.threadSteps(for: .appsManager), [.apps, .gateway, .terms, .join])
        XCTAssertEqual(SuiteFirstRunStep.threadSteps(for: .gateway), [])
    }

    func testMovingFollowsTheHostsStepsAndStopsAtEitherEnd() {
        XCTAssertEqual(SuiteFirstRunStep.welcome.moved(by: 1, for: .chat), .gateway)
        XCTAssertEqual(SuiteFirstRunStep.gateway.moved(by: -1, for: .chat), .welcome)
        XCTAssertEqual(SuiteFirstRunStep.welcome.moved(by: 1, for: .appsManager), .apps)
        XCTAssertNil(SuiteFirstRunStep.welcome.moved(by: -1, for: .chat))
        XCTAssertNil(SuiteFirstRunStep.ready.moved(by: 1, for: .chat))
        XCTAssertNil(SuiteFirstRunStep.ready.moved(by: 1, for: .gateway))
        // A step the host does not show goes nowhere.
        XCTAssertNil(SuiteFirstRunStep.apps.moved(by: 1, for: .chat))
    }

    func testSomeoneAlreadySignedInSkipsChatsFirstRunAtWelcomeOnly() {
        XCTAssertTrue(SuiteFirstRunGate.endsAtWelcome(host: .chat, loggedIn: true, step: .welcome, forcedForReview: false))
        XCTAssertFalse(SuiteFirstRunGate.endsAtWelcome(host: .chat, loggedIn: false, step: .welcome, forcedForReview: false))
        // A sign-in made on Join still ends on Ready.
        XCTAssertFalse(SuiteFirstRunGate.endsAtWelcome(host: .chat, loggedIn: true, step: .join, forcedForReview: false))
        XCTAssertFalse(SuiteFirstRunGate.endsAtWelcome(host: .chat, loggedIn: true, step: .welcome, forcedForReview: true))
        // The Gateway's Ready always follows a first run that signed in.
        XCTAssertFalse(SuiteFirstRunGate.endsAtWelcome(host: .gateway, loggedIn: true, step: .ready, forcedForReview: false))
    }

    func testTheGatewayEndsOnReadyOnlyAfterItsOwnFirstRunAndOnce() {
        XCTAssertTrue(SuiteFirstRunGate.showsAfterGatewayFirstRun(entered: true, needed: true, chatInstalled: false))
        // An onboarded person opening the first-run window never sees it.
        XCTAssertFalse(SuiteFirstRunGate.showsAfterGatewayFirstRun(entered: false, needed: true, chatInstalled: false))
        XCTAssertFalse(SuiteFirstRunGate.showsAfterGatewayFirstRun(entered: true, needed: false, chatInstalled: false))
        // Started in Chat, then added the Gateway: Chat's Ready was enough.
        XCTAssertFalse(SuiteFirstRunGate.showsAfterGatewayFirstRun(entered: true, needed: true, chatInstalled: true))
    }

    func testReadySaysOnlyWhatHoldsOnThisMac() {
        typealias W = SuiteFirstRunWords
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .gateway, addGateway: false, gatewayInstalled: false, edgeRail: false),
            [W.readyBodyMenuBar])
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .gateway, addGateway: false, gatewayInstalled: false, edgeRail: true),
            [W.readyBody])
        // Chat draws no menu-bar item: it says nothing of one without the Gateway.
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .chat, addGateway: false, gatewayInstalled: false, edgeRail: true), [])
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .chat, addGateway: true, gatewayInstalled: false, edgeRail: true),
            [W.readyGatewayMissing])
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .chat, addGateway: true, gatewayInstalled: true, edgeRail: false),
            [W.readyBodyMenuBar, W.readyGatewayInstalled])
        XCTAssertEqual(
            SuiteFirstRunReady.lines(host: .appsManager, addGateway: true, gatewayInstalled: false, edgeRail: false),
            [W.readyBody, W.readyGatewayMissing])
    }

    /// Chat signs in with its own near.ai login, which needs no Gateway
    /// enrollment, and reads it as its composer does.
    func testChatCountsItsOwnLoginAsSignedInOnceReported() {
        for state in ["", "absent", "cancelled", "failed", "obtaining"] {
            XCTAssertFalse(SuiteFirstRunSignIn.chatSignedIn(CredentialStatus(state: state)), state)
        }
        XCTAssertFalse(SuiteFirstRunSignIn.chatSignedIn(.unreported))
        XCTAssertTrue(SuiteFirstRunSignIn.chatSignedIn(CredentialStatus(state: "present")))
    }

    /// The Gateway's account sign-in is refused on a Mac it never enrolled,
    /// so Chat's Join must not use it.
    func testChatsJoinUsesTheNearAILoginNotTheGatewaysAccountSignIn() throws {
        let source = try String(
            contentsOf: URL(fileURLWithPath: #filePath)
                .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
                .appendingPathComponent("Sources/TraceCommonsApp/Suite/SuiteFirstRun.swift"),
            encoding: .utf8)
        XCTAssertTrue(source.contains("""
                    if host == .chat {
                        await signInChat()
                    } else if await model.signInNearAI() {
        """))
        XCTAssertTrue(source.contains("await model.signInToNearAI()"))
    }

    /// Chat's window is the Gateway first run's size while its first run is
    /// up, then goes back to the chat's own size about the same centre, kept
    /// on screen (Ron's run of #2423).
    func testChatsFirstRunWindowReturnsToTheChatsSizeOnScreen() {
        let stage = CGSize(width: 760, height: 668)
        let chat = CGSize(width: 1200, height: 800)
        XCTAssertEqual(SuiteFirstRunWindowSize.chatSize(from: chat, stage: stage), chat)
        // A first run left part way saved the small size: the chat's default.
        XCTAssertEqual(
            SuiteFirstRunWindowSize.chatSize(from: stage, stage: stage),
            CGSize(width: GlassTokens.Size.chatWindowWidth, height: GlassTokens.Size.chatWindowHeight))
        let visible = CGRect(x: 0, y: 0, width: 1440, height: 900)
        let centred = SuiteFirstRunWindowSize.frame(
            from: CGRect(x: 340, y: 116, width: 760, height: 668), size: CGSize(width: 1160, height: 760),
            visible: visible)
        XCTAssertEqual(centred, CGRect(x: 140, y: 70, width: 1160, height: 760))
        // Near an edge it stays on screen, and never outgrows it.
        let kept = SuiteFirstRunWindowSize.frame(
            from: CGRect(x: 0, y: 0, width: 760, height: 668), size: CGSize(width: 1600, height: 760),
            visible: visible)
        XCTAssertEqual(kept, CGRect(x: 0, y: 0, width: 1440, height: 760))
    }

    func testNoWordPointsAtTheRetiredAppsManager() {
        XCTAssertFalse(SuiteFirstRunWords.gatewayNote.contains("Apps Manager"))
    }
}
