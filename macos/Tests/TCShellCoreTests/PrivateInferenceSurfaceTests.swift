import XCTest

@testable import TCShellCore

/// The surface's logic, without the dylib.
///
/// The fixture's sentences are sentinels rather than the real words, and the
/// injected calls deliberately do NOT reimplement the Rust's branch tables:
/// a fake that reproduced the real mapping would let this suite pass while
/// the shell had stopped asking the shared table at all.
final class PrivateInferenceSurfaceTests: XCTestCase {
    /// The shared complete payload; see `PrivateInferenceCopyFixture`.
    /// A new required property is one edit there, not five here.
    private let payload = PrivateInferenceCopyFixture.complete

    /// Decoded once, in `setUpWithError`, so a fixture that stops decoding
    /// fails THIS TEST and lets the rest of the bundle run.
    ///
    /// It used to be `XCTFail` followed by `fatalError("unreachable")`, which
    /// aborted the whole XCTest process at the first fixture failure: every
    /// remaining test in every target simply never ran, no total was printed,
    /// and the log carried one error line no matter how much was broken. A
    /// red `macOS app tests` job was unreadable for that reason -- it looked
    /// far emptier than a normal failing run, and its failure count was
    /// always about one.
    ///
    /// A throw from `setUpWithError` is reported against each test in this
    /// class in turn, which is honest: every one of them needs this payload.
    private var decodedCopy: PrivateInferenceCopy!

    override func setUpWithError() throws {
        try super.setUpWithError()
        decodedCopy = try XCTUnwrap(
            PrivateInferenceCopy.decode(fromJSON: payload),
            "the fixture payload must decode")
    }

    private func copy() -> PrivateInferenceCopy { decodedCopy }

    private func calls(
        line: @escaping @Sendable (String) -> String? = { "LINE:\($0)" },
        tone: @escaping @Sendable (String) -> Int32 = { _ in 24 },
        serving: @escaping @Sendable (UInt16?) -> String? = { $0.map { "PORT:\($0)" } ?? "" },
        offer: @escaping @Sendable (Bool, Bool) -> Bool = { !$0 && !$1 }
    ) -> PrivateInferenceCalls {
        PrivateInferenceCalls(
            stateLine: line, stateTone: tone, servingLine: serving, shouldOffer: offer, quitNeedsNotice: { on, _ in on })
    }

    func testAPayloadMissingASentenceIsRefusedRatherThanRenderedBlank() {
        XCTAssertNil(
            PrivateInferenceCopy.decode(
                fromJSON: payload.replacingOccurrences(
                    of: "\"offer_exposure\":\"EXPOSURE\",", with: "")),
            "the sentence saying what the switch exposes is not optional")
    }

    /// The amount is worthless without the sentence saying what it covers,
    /// so a payload without that sentence is refused rather than rendered as
    /// a bare figure.
    func testAPayloadMissingTheAmountsScopeIsRefused() {
        XCTAssertNil(
            PrivateInferenceCopy.decode(
                fromJSON: payload.replacingOccurrences(
                    of: "\"harnesses_spend_scope\":\"H-SPEND-SCOPE\",", with: "")),
            "an amount without its scope is a lie of omission")
    }

    func testTheSentenceComesFromTheSharedTableAndNotFromThisShell() {
        let state = PrivateInferenceState(label: "running_no_backends", port: 8463)
        XCTAssertEqual(
            PrivateInferenceSurface.stateLine(state, copy: copy(), calls: calls()),
            "LINE:running_no_backends")
    }

    /// A caught panic on the far side falls back to the sentence that claims
    /// nothing -- never to one that says it is running.
    func testASilentExportFallsBackToTheUnavailableSentence() {
        let state = PrivateInferenceState(label: "running", port: 8463)
        XCTAssertEqual(
            PrivateInferenceSurface.stateLine(
                state, copy: copy(), calls: calls(line: { _ in nil })),
            copy().stateUnknown)
    }

    /// The ABI decoder is spelled out, and anything unknown is neutral --
    /// the value that claims nothing, never the working light.
    func testAnUnknownToneIsNeutralAndNeverClear() {
        XCTAssertEqual(PrivateInferenceTone.fromABI(21), .held)
        XCTAssertEqual(PrivateInferenceTone.fromABI(22), .clear)
        XCTAssertEqual(PrivateInferenceTone.fromABI(23), .attention)
        XCTAssertEqual(PrivateInferenceTone.fromABI(24), .refused)
        for stranger: Int32 in [0, 1, 2, 3, 10, 14, 20, 25, -1, 99] {
            XCTAssertEqual(
                PrivateInferenceTone.fromABI(stranger), .neutral,
                "\(stranger) must claim nothing")
        }
    }

    /// The routing surface's numbering must not decode here. Feeding a
    /// private-inference tone to `RoutingTone` is the cross-wiring the
    /// disjoint ranges exist to make wrong for every value.
    func testTheRoutingDecoderCannotStandInForThisOne() {
        for value: Int32 in [21, 22, 23, 24] {
            XCTAssertEqual(
                RoutingTone.fromABI(value), .neutral,
                "the routing decoder must not give \(value) a meaning")
        }
    }

    func testTheServingLineIsNothingWhenThereIsNoPort() {
        let none = PrivateInferenceState(label: "port_in_use", port: nil)
        XCTAssertNil(PrivateInferenceSurface.servingLine(none, calls: calls()))
        let some = PrivateInferenceState(label: "running", port: 8463)
        XCTAssertEqual(PrivateInferenceSurface.servingLine(some, calls: calls()), "PORT:8463")
    }

    /// Declining writes the marker ALONE. Writing the switch as `false`
    /// would make a refusal indistinguishable from a change.
    func testDecliningRecordsTheAnswerAndTouchesNoSwitch() {
        let declined = PrivateInferenceSurface.offerParams(accepted: false)
        XCTAssertEqual(declined.count, 1)
        XCTAssertEqual(declined[PrivateInferenceSurface.offerSeenKey] as? Bool, true)
        XCTAssertNil(declined[PrivateInferenceSurface.settingsKey])

        let accepted = PrivateInferenceSurface.offerParams(accepted: true)
        XCTAssertEqual(accepted[PrivateInferenceSurface.settingsKey] as? Bool, true)
        XCTAssertEqual(accepted[PrivateInferenceSurface.offerSeenKey] as? Bool, true)
    }

    /// A contributor who found the switch themselves has answered the
    /// question, and must not be asked it on the next launch.
    func testTheSettingsSwitchAlsoRecordsThatTheQuestionIsAnswered() {
        for on in [true, false] {
            let params = PrivateInferenceSurface.settingsParams(on: on)
            XCTAssertEqual(params[PrivateInferenceSurface.settingsKey] as? Bool, on)
            XCTAssertEqual(params[PrivateInferenceSurface.offerSeenKey] as? Bool, true)
        }
    }

    /// Whether to ask is the shared table's answer, asked through the
    /// injected call rather than decided here.
    func testWhetherToOfferIsAskedAndNotDecided() {
        // The fake answers the opposite of the real table for every input,
        // so a surface that decided for itself could not agree with it.
        let inverted = calls(offer: { answered, on in answered || on })
        XCTAssertFalse(
            PrivateInferenceSurface.shouldOffer(answered: false, on: false, calls: inverted))
        XCTAssertTrue(
            PrivateInferenceSurface.shouldOffer(answered: true, on: true, calls: inverted))
    }

    /// A daemon that never heard of the field reads as the empty label,
    /// which the shared table answers as unavailable -- never as a
    /// missing state a screen would draw as nothing at all.
    func testAnAbsentStateObjectReadsAsTheEmptyLabel() {
        XCTAssertEqual(PrivateInferenceState.parse(nil).label, "")
        XCTAssertNil(PrivateInferenceState.parse(nil).port)
        let parsed = PrivateInferenceState.parse(["state": "running", "port": NSNumber(value: 8463)])
        XCTAssertEqual(parsed.label, "running")
        XCTAssertEqual(parsed.port, 8463)
    }

    /// Quitting asks about Private AI only when the core says quitting
    /// would stop it, and only in the app that runs the daemon. An app
    /// attached to another NEAR AI app's daemon cannot stop it, so quitting
    /// it stops nothing: quitting the Gateway, Chat and the Apps Manager
    /// asked three times (owner, 2026-12-09).
    func testQuitStopsPrivateAIOnlyWhenTheCoreSaysSoAndThisAppRunsTheDaemon() {
        let state = PrivateInferenceState(label: "", port: nil)
        for (on, attached, stops) in [(false, false, false), (true, false, true), (true, true, false), (false, true, false)] {
            XCTAssertEqual(
                PrivateInferenceSurface.quitStops(on: on, attached: attached, state: state, calls: calls()), stops,
                "on \(on), attached \(attached)")
        }
    }
}
