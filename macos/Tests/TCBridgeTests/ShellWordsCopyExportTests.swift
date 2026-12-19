import TCBridge
import TCShellCore
import XCTest

/// The words this shell used to write itself cross the ABI whole
/// (`tc_shell_words_copy_json`, #1146 parity 2026-10-07), and this shell
/// decodes exactly the fields the core exports: a word added in the core is
/// one a screen can read, and a field this shell expects is one the core
/// sends.
final class ShellWordsCopyExportTests: XCTestCase {
    private static func camel(_ snake: String) -> String {
        let parts = snake.split(separator: "_")
        return ([String(parts[0])] + parts.dropFirst().map { $0.prefix(1).uppercased() + $0.dropFirst() }).joined()
    }

    private static func labels(_ value: Any) -> [String] {
        Mirror(reflecting: value).children.compactMap(\.label).sorted()
    }

    func testTheExportCarriesExactlyTheFieldsThisShellDecodes() throws {
        let json = try XCTUnwrap(TCCoreCopy.shellWordsCopyJSON())
        let copy = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: json))
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(object.keys.map(Self.camel).sorted(), Self.labels(copy))
        let tables: [(String, Any)] = [
            ("withdrawal", copy.withdrawal), ("public_profile", copy.publicProfile), ("queue", copy.queue),
            ("history", copy.history), ("scrubbing", copy.scrubbing), ("settings", copy.settings),
            ("paused_notice", copy.pausedNotice),
            ("projects_manager", copy.projectsManager),
            ("action_failed", copy.actionFailed),
        ]
        for (name, decoded) in tables {
            let nested = try XCTUnwrap(object[name] as? [String: Any], name)
            XCTAssertEqual(nested.keys.map(Self.camel).sorted(), Self.labels(decoded), name)
        }
    }

    /// The canonical withdrawal bodies arrive verbatim, and the label maps
    /// keep their hyphenated keys through the snake-case decoder.
    func testTheWithdrawalAndProfileTablesDecodeWhole() throws {
        let copy = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: TCCoreCopy.shellWordsCopyJSON()))
        XCTAssertTrue(copy.withdrawal.commonsDistributed.contains("cannot be recalled"))
        XCTAssertEqual(copy.withdrawal.confirmTitle, "Confirm withdrawal")
        XCTAssertNotNil(copy.publicProfile.failureReasons["handle-too-short"])
        XCTAssertNotNil(copy.settings.auditActions["armed-auto-upload"])
    }

    /// Settings > Projects' Manage sheet words arrive, and a bulk Never
    /// is titled through the one Never confirmation's words.
    /// Each action's line is found by the call's own snake-case name (the
    /// decoder keeps the map's keys); any other call gets the general line,
    /// and an unreachable daemon adds its sentence.
    func testTheActionFailedLinesAreFoundByCallName() throws {
        let words = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: TCCoreCopy.shellWordsCopyJSON())).actionFailed
        XCTAssertEqual(words.line(for: "set_settings"), "Couldn't save your Private AI settings.")
        XCTAssertEqual(words.line(for: "decline_arming"), "Couldn't dismiss this suggestion.")
        XCTAssertEqual(words.line(for: "pause"), "Couldn't pause watching.")
        XCTAssertEqual(words.line(for: "list_audit"), words.other)
        XCTAssertEqual(
            words.banner(for: "resume", daemonAway: true),
            "Couldn't resume watching. Gateway isn't running right now. Try again in a moment.")
    }

    func testTheProjectsManagerWordsDecode() throws {
        let copy = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: TCCoreCopy.shellWordsCopyJSON()))
        let words = copy.projectsManager
        XCTAssertEqual(words.manage, "Manage\u{2026}")
        XCTAssertEqual(ShellWordsCopy.fill(words.changedSome, ["count": "3", "total": "5"]), "3 of 5 changed.")
        XCTAssertEqual(
            ShellWordsCopy.fill(words.bulkMenuAccessibility, ["count": "4"]), "Set 4 selected projects")
        XCTAssertNotEqual(words.searchPrompt, words.search)
        XCTAssertEqual(ShellWordsCopy.fill(words.selected, ["count": "2"]), "2 selected")
        let many = ShellWordsCopy.fill(words.projectsCount, ["count": "3"])
        let ignore = try XCTUnwrap(ProjectIgnoreCopy.decode(fromJSON: TCCoreCopy.projectIgnoreCopyJSON(project: many, pending: 4)))
        XCTAssertEqual(ignore.title, "Set 3 projects to Never?")
    }

    /// The Traces tab's resume notice says Settings' own paused sentence.
    func testThePausedNoticeReusesTheSettingsSentence() throws {
        let copy = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: TCCoreCopy.shellWordsCopyJSON()))
        XCTAssertEqual(copy.pausedNotice.body, copy.settings.pausedNothingSent)
        XCTAssertEqual(copy.pausedNotice.resume, "Resume")
        XCTAssertEqual(copy.pausedNotice.notNow, "Not now")
    }

    /// The lines the owner cut 2026-11-04 (Settings copy pass 2) arrive ""
    /// and still decode; every other string stays non-empty.
    func testTheOwnerCutLinesDecodeEmpty() throws {
        let copy = try XCTUnwrap(ShellWordsCopy.decode(fromJSON: TCCoreCopy.shellWordsCopyJSON()))
        XCTAssertEqual(copy.publicProfile.footnote, "")
        XCTAssertEqual(copy.publicProfile.goPublicFootnote, "")
        XCTAssertEqual(copy.settings.atMostOneNotification, "")
        XCTAssertEqual(copy.settings.atMostOneNotificationOne, "")
        XCTAssertEqual(copy.settings.notificationsRenderedHere, "")
        XCTAssertEqual(copy.settings.projectModeFailed, "Couldn't change this folder's setting.")
    }

    /// A table with an empty string is refused whole.
    func testAnEmptyStringRefusesTheTable() throws {
        let json = try XCTUnwrap(TCCoreCopy.shellWordsCopyJSON())
        let blanked = json.replacingOccurrences(of: "\"Confirm withdrawal\"", with: "\"\"")
        XCTAssertNotEqual(blanked, json)
        XCTAssertNil(ShellWordsCopy.decode(fromJSON: blanked))
    }
}
