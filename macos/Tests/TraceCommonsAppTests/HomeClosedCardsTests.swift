#if DEBUG
import TCShellCore
import XCTest
@testable import TraceCommonsApp

/// Home's campaign card closes with a small X (owner, 2026-10-27; kept by
/// the product owner, 2026-11-09). A closed campaign comes back when what
/// the feed says changes, and Settings can turn the campaign card off
/// altogether. The Insights card has an X again (Ron, 2026-12-22), under a
/// key of its own, so a close saved by an earlier build still does not hide
/// it. The Traces walkthrough keeps its own X.
@MainActor
final class HomeClosedCardsTests: XCTestCase {
    private func campaign(id: String = "kimi-k3", title: String = "Kimi K3.1 Pro",
                          body: String = "Try Kimi with Private AI.", action: String = "Try Kimi",
                          url: String = "https://near.ai/models/kimi", symbol: String = "cpu",
                          image: String? = "https://assets.example/native/kimi.png") throws -> PrivateAICampaign {
        var json: [String: Any] = [
            "schema_version": 1, "id": id, "title": title, "body": body,
            "action_title": action, "action_url": url, "symbol": symbol,
        ]
        if let image { json["image_url"] = image }
        return try JSONDecoder().decode(PrivateAICampaign.self, from: JSONSerialization.data(withJSONObject: json))
    }

    /// Closed, it stays closed while the feed says the same thing; any
    /// change to what the card shows, under the same id or a new one,
    /// brings it back once.
    func testAClosedCampaignComesBackWhenItsContentChanges() throws {
        let shown = try campaign()
        let closed = HomeClosedCards.fingerprint(shown)
        XCTAssertTrue(HomeClosedCards.showsCampaign(HomeClosedCards.fingerprint(shown), closed: "", promotionsOn: true))
        XCTAssertFalse(HomeClosedCards.showsCampaign(HomeClosedCards.fingerprint(try campaign()), closed: closed,
                                                     promotionsOn: true), "unchanged: still closed")
        for changed in [
            try campaign(id: "kimi-k4"), try campaign(title: "Kimi K3.2"), try campaign(body: "Now faster."),
            try campaign(action: "Open Kimi"), try campaign(url: "https://near.ai/models/kimi-k3"),
            try campaign(symbol: "bolt"), try campaign(image: "https://assets.example/native/kimi-2.png"),
            try campaign(image: nil),
        ] {
            XCTAssertTrue(HomeClosedCards.showsCampaign(HomeClosedCards.fingerprint(changed), closed: closed,
                                                        promotionsOn: true), "\(changed) shows again")
        }
    }

    /// Settings' switch off hides the campaign card whatever the feed says,
    /// closed or not.
    func testPromotionsOffHidesTheCampaignCard() throws {
        let print = HomeClosedCards.fingerprint(try campaign())
        XCTAssertFalse(HomeClosedCards.showsCampaign(print, closed: "", promotionsOn: false))
        XCTAssertFalse(HomeClosedCards.showsCampaign(print, closed: "something-else", promotionsOn: false))
    }

    /// The Insights card closes with its X and stays closed on this Mac,
    /// whatever an earlier build saved about closing it.
    func testTheInsightsCardStaysClosedOnceClosed() throws {
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        XCTAssertTrue(home.contains("if let insightsHeading, !insightsCardClosed {\n                    GlassHeroCard("))
        XCTAssertTrue(home.contains("closeLabel: MonitorWords.close, onClose: { insightsCardClosed = true }"))
        for gone in ["insightsClosedOn", "home.insightsCardClosedOn", "showsInsights("] {
            XCTAssertFalse(home.contains(gone), gone)
        }
    }

    func testHomeAndSettingsReadTheSameKeys() throws {
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        XCTAssertTrue(home.contains("@AppStorage(HomeClosedCards.campaignKey) private var closedCampaign = \"\""))
        XCTAssertTrue(home.contains("@AppStorage(HomeClosedCards.promotionsKey) private var promotionsOn = true"))
        XCTAssertTrue(home.contains("onClose: { closedCampaign = HomeClosedCards.fingerprint(campaign) }"))
        XCTAssertTrue(home.contains("@AppStorage(HomeClosedCards.tracesHeroKey) private var tracesHeroClosed = false"))
        XCTAssertTrue(home.contains("@AppStorage(HomeClosedCards.insightsCardKey) private var insightsCardClosed = false"))
        XCTAssertTrue(home.contains("close: GetStartedCard.Close(label: MonitorWords.close) { tracesHeroClosed = true },"))
        let general = try HistoryParityTests.text("Views/Settings/GeneralSection.swift")
        XCTAssertTrue(general.contains("@AppStorage(HomeClosedCards.promotionsKey) private var promotionsOn = true"))
        XCTAssertTrue(general.contains("Toggle(words.promotionsToggle, isOn: $promotionsOn)"))
        XCTAssertEqual(Set([HomeClosedCards.campaignKey, HomeClosedCards.promotionsKey,
                            HomeClosedCards.tracesHeroKey, HomeClosedCards.insightsCardKey]).count, 4)
    }

    /// The switch's words are the core's, and say what it does.
    func testThePromotionsSwitchSpeaksTheCoresWords() throws {
        let words = try XCTUnwrap(MonitorWords.table?.homeHistory)
        XCTAssertEqual(words.promotionsToggle, "Show promotions")
        XCTAssertFalse(words.promotionsTitle.isEmpty)
        XCTAssertFalse(words.promotionsCaption.isEmpty)
    }

    /// The hero card has an X only when given one: on Home, the campaign
    /// (product owner, 2026-11-09) and Insights (Ron, 2026-12-22). It is
    /// drawn while the pointer is over the card or the keyboard is on it,
    /// and is always there for assistive tech. The Traces walkthrough is
    /// the getting-started card, with its own X.
    func testOnlyCardsGivenACloseDrawAnX() throws {
        let hero = try String(contentsOf: Self.packageRoot
            .appendingPathComponent("Sources/TCDesign/Components/HeroCard.swift"), encoding: .utf8)
        XCTAssertTrue(hero.contains("if let onClose {\n                GlassHeroClose(label: closeLabel ?? \"\", shown: pointerOver, action: onClose)"))
        XCTAssertTrue(hero.contains(".opacity(shown || focused ? 1 : 0)"))
        XCTAssertTrue(hero.contains(".foregroundStyle(GlassTokens.Color.heroInk.color"))
        let home = try HistoryParityTests.text("Views/Monitor/HomeViews.swift")
        XCTAssertEqual(home.components(separatedBy: "onClose:").count - 1, 2)
        XCTAssertEqual(home.components(separatedBy: "closeLabel:").count - 1, 2)
        XCTAssertEqual(home.components(separatedBy: "GetStartedCard.Close(").count - 1, 1)
    }

    private static var packageRoot: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    }
}
#endif
