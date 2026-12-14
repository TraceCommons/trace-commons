import Foundation
import TCBridge
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// A Gemini login the daemon finds but cannot read (Gemini CLI not signed
/// in): the exact `subscription_usage` reply seen on the owner's Mac on
/// 2026-12-07, through the live client's decoder, the shared model and the
/// usage cards' rows. The card must stay, and say why it has no figures.
final class GeminiSignInCardTests: XCTestCase {
    /// Codex observed, two Claude logins unknown, and Gemini found but not
    /// signed in, in the shapes the 1.0.32 daemon sent.
    static let reply = #"""
    {"id":1,"result":{"schema_version":"trace_commons.subscription_usage.v1","providers":[
    {"provider":"codex","enabled":true,"refreshing":false,"logins":[{"id":"codex-default","label":"Codex","default_login":true,"state":"observed","reason":null,"updated_at":"2026-12-08T00:33:04.789422Z","stale":false,"windows":[{"lane":"weekly","label":null,"used_permille":360,"remaining_text":"64%","resets_at":"2026-12-10T21:25:04Z","duration_mins":10080}],"refreshing":false,"banked_resets":2,"source":"api"}]},
    {"provider":"claude","enabled":true,"refreshing":false,"logins":[{"id":"claude-default","label":"Claude","default_login":true,"state":"unknown","reason":"not_checked","updated_at":null,"stale":false,"windows":[],"refreshing":false,"banked_resets":null,"source":null},{"id":"2617cd1a-922f-47cd-be07-e573288e396f","label":"Personal","default_login":false,"state":"unknown","reason":"keychain_needs_permission","updated_at":null,"stale":false,"windows":[],"refreshing":false,"banked_resets":null,"source":null}]},
    {"provider":"gemini","enabled":true,"refreshing":false,"logins":[{"id":"gemini-default","label":"Gemini","default_login":true,"state":"unknown","reason":"auth_missing","updated_at":null,"stale":false,"windows":[],"refreshing":false,"banked_resets":null,"source":null}]}
    ],"truncated":false}}
    """#

    @MainActor
    func testSignedOutGeminiKeepsItsCardWithTheSignInLine() async throws {
        let copy = try XCTUnwrap(TCInsights.copy())
        let client = LiveDaemonClient(transport: FixedUsageTransport(reply: Self.reply))
        let model = SubscriptionUsageModel(reader: { refresh, interactive, provider, login in
            try await client.subscriptionUsage(refresh: refresh, interactive: interactive, provider: provider, login: login)
        })
        await model.load()
        XCTAssertNil(model.failureKey)
        XCTAssertTrue(model.isVisible)
        XCTAssertEqual(model.supportedProviders.map(\.provider), ["codex", "claude", "gemini"])

        let now = ISO8601DateFormatter().date(from: "2026-12-08T00:40:00Z")!
        let rows = InsightsLimitsRows.rows(model.supportedProviders, now: now, copy: copy)
        let gemini = try XCTUnwrap(rows.first { $0.provider == "gemini" }, "no Gemini card")
        XCTAssertEqual(gemini.account, copy["analytics_subscriptions_provider_gemini"])
        XCTAssertFalse(gemini.measured)
        let signIn = InsightsOverviewWords.fill(try XCTUnwrap(copy["analytics_subscriptions_sign_in"]),
                                                ["harness": try XCTUnwrap(copy["analytics_subscriptions_provider_gemini"])])
        XCTAssertEqual(gemini.state, signIn)
        // The card says why it has no figures, not only "Refresh to see limits".
        XCTAssertEqual(InsightsUsageCards.unmeasuredLine(gemini, copy: copy), signIn)
        XCTAssertTrue(model.canRefresh(provider: "gemini", login: "gemini-default"))
        // Claude and Codex keep the approved line (owner, 2026-10-28).
        let claude = try XCTUnwrap(rows.first { $0.provider == "claude" })
        XCTAssertEqual(InsightsUsageCards.unmeasuredLine(claude, copy: copy), copy["analytics_limits_refresh_to_see"])
    }
}

private final class FixedUsageTransport: DaemonTransport, @unchecked Sendable {
    let reply: String
    init(reply: String) { self.reply = reply }
    func call(_ method: String, params paramsJSON: String) -> String {
        method == "subscription_usage" ? reply : #"{"id":1,"result":{}}"#
    }
}
