import XCTest

@testable import TCDesign

/// The strip leaves its graph out while it has no bar to draw: a centre line
/// alone says nothing (owner, 2026-12-01).
@MainActor
final class MenuBarStripGraphTests: XCTestCase {
    private static let quiet = (0..<6).map { GlassDayColumn(id: "q\($0)", up: 0, down: 0) }
    private static let one = (0..<6).map { GlassDayColumn(id: "o\($0)", up: $0 == 5 ? 1 : 0, down: 0) }
    private static let calls = (0..<6).map { GlassDayColumn(id: "c\($0)", up: 0, down: $0 == 2 ? 3 : 0) }

    private func draws(
        _ traces: [GlassDayColumn], _ privateAI: [GlassDayColumn]?, _ condition: GlassMenuBarStrip.Condition,
        graph: Bool = true
    ) -> Bool {
        GlassMenuBarStrip.drawsGraph(
            graph, steps: GlassMenuBarStrip.steps(traces: traces, privateAI: privateAI, condition: condition))
    }

    func testAQuietSpanDrawsNoGraph() {
        XCTAssertFalse(draws(Self.quiet, nil, .live))
        XCTAssertFalse(draws(Self.quiet, Self.quiet, .live))
        XCTAssertFalse(draws([], nil, .live))
    }

    func testOneBarOfEitherKindDrawsTheGraph() {
        XCTAssertTrue(draws(Self.one, nil, .live))
        XCTAssertTrue(draws(Self.quiet, Self.calls, .live), "Private AI calls alone are activity")
        XCTAssertTrue(draws(Self.one, nil, .paused), "paused draws grey bars, still bars")
    }

    func testLoadingAndUnavailableDrawNoGraph() {
        XCTAssertFalse(draws(Self.one, Self.calls, .loading))
        XCTAssertFalse(draws(Self.one, Self.calls, .unavailable))
    }

    func testNotAskedForDrawsNoGraph() {
        XCTAssertFalse(draws(Self.one, Self.calls, .live, graph: false))
    }
}
