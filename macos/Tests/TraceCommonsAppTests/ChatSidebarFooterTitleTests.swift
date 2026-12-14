import XCTest
@testable import TraceCommonsApp

/// Owner, 2026-12-07: the Chat sidebar footer's title reads "NEAR AI balance"
/// above the balance, never the sign-in method tag (`account_login`, which
/// is only for Settings' "Connected with ...").
@MainActor
final class ChatSidebarFooterTitleTests: XCTestCase {
    func test_footerTitleIsTheCoresBalanceTitleNotTheSignInMethod() throws {
        XCTAssertEqual(ChatWords.accountFooterTitle, "NEAR AI balance")
        let view = try String(
            contentsOf: GlassSurfaceRulesTests.root.appendingPathComponent("Views/Chat/ChatSidebarView.swift"),
            encoding: .utf8)
        XCTAssertFalse(view.contains("accountLogin"), "the footer title reads the sign-in method tag again")
        XCTAssertFalse(view.contains("privateInferenceCopy?.destination"), "the footer title falls back to the destination again")
    }
}
