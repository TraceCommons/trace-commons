import XCTest

/// Wording authored in this shell, over the whole shell.
///
/// The mirror of `ShellWordingTests.cs` on Windows, for the same reason and
/// with the same shape: a sentence hand-written in one shell survives a
/// rename in the other two, and until this file existed nothing here
/// noticed. Every Swift source under `macos/Sources` is read and the
/// literals that read as a sentence a contributor would be shown are
/// counted, per file.
///
/// It is a ratchet, not a clean bill of health. This shell today authors
/// most of its own wording: `TCShellCore`'s `*Copy` types were transcribed
/// from the same shared design the Windows interop classes were, and the
/// SwiftUI views carry their own labels and help text. Moving all of that
/// behind the ABI is a project of its own -- see the migration spec. Every
/// file that authors wording is recorded below with the exact number it
/// holds today, so nothing new can be added to it and nothing new can start
/// doing it.
final class ShellWordingTests: XCTestCase {
    /// Files that author wording today, and exactly how much.
    ///
    /// TODO(shell-copy): every entry here is a file whose wording should be
    /// composed in the Rust contributor crate and read across the C ABI, the
    /// way `routing_copy.rs` and `witness_copy.rs` already are. Until then
    /// the number is a CEILING AND A FLOOR both: adding a sentence fails,
    /// and removing one fails too, so the entry has to be lowered
    /// deliberately as copy moves out. Never raise a number. A new file must
    /// never be added here.
    ///
    /// MEASURED, NOT ESTIMATED. Every number came from this file's own
    /// scanner via TC_WORDING_DUMP=1; none was typed by hand.
    private static let wordingBaseline: [String: Int] = [
        // The bridge. One error string apiece; nothing a contributor reads.
        "TCBridge/TCDaemon.swift": 2,

        // TCShellCore's copy types -- transcribed from the same shared design
        // the Windows interop classes were, and the first thing Slice 1 moves.
        "TCShellCore/ContributorVerdict.swift": 4,
        "TCShellCore/CorrectionCopy.swift": 4,
        "TCShellCore/MenuBarStatus.swift": 4,
        "TCShellCore/OriginalSearchOutcome.swift": 4,
        // Lowered from 2 (#1273 review): the line under the unresolved bucket
        // is the core's (`MonitorTreeCopy.unresolved_bucket_note`).
        "TCShellCore/ProjectRow.swift": 1,
        "TCShellCore/RedactionLabels.swift": 1,
        "TCShellCore/RedactionMarks.swift": 2,
        "TCShellCore/ScrubDetectors.swift": 2,
        "TCShellCore/StateDirectory.swift": 2,
        "TCShellCore/SubagentCopy.swift": 6,
        "TCShellCore/SubmitToast.swift": 10,

        // The app model and its non-view surfaces.
        "TraceCommonsApp/AppModel.swift": 8,
        // Lowered from 20: the label sentences moved to the core (`tc_health_copy_json`).
        // Lowered from 10 at R15: `QueueStateCopy` (8 sentences, no caller) was
        // deleted; the 2 left are the on-hold fallback's.
        "TraceCommonsApp/HealthCopy.swift": 1,
        // Lowered from 2: the digest posts the core's `digest_due.text`
        // unchanged, and its buttons are the core's; the counts' fallback
        // for a daemon that sends no text is what is left.
        "TraceCommonsApp/Notifier.swift": 1,
        "TraceCommonsApp/SelfTest.swift": 13,

        // The SwiftUI views, which carry their own labels and help text.
        // R15 deleted ActionMessageBanner.swift (2: its dismiss word moved to
        // SettingsView.swift; its help line left with the banner, the glass
        // notices dismiss with `MonitorTracesCopy.dismiss`), BrandMark.swift
        // (1), CreditRecordView.swift (9: the Home credit card carries the
        // credit record in the core's words) and MainWindowView.swift (14:
        // the Monitor's words are the core's `MonitorScreensCopy`).
        // HistoryView.swift: deleted at zero, 2026-10-07 -- `HistoryLegacyWords`
        // reads the core's `shell_words_copy` (#1146 parity).
        // MenuBarView.swift: deleted at zero, 2026-10-06 -- the pause words
        // left for the core's shell table (#1146 parity).
        // Lowered from 38: Look inside is read-only (#1241 Task 7) -- its
        // verdict, correction, Contribute and header lines left, and Ron's
        // words come from the core's `look_inside` table. Then 24 -> 14:
        // the What's in it and Permissions tabs, which nothing drew any
        // more, were deleted (their facts are the session card's). Then
        // 14 -> 13: Ron's glass search field states its prompt once.
        "TraceCommonsApp/Views/PreviewSheet.swift": 6,
        // Lowered from 46 at #1146 parity (2026-10-07): the profile's words are
        // the core's (`shell_words_copy`). What is left is
        // `PublicProfileCopyCheck`'s defect lines, which name a broken
        // property of the decoded table rather than say anything to a
        // contributor about their profile.
        "TraceCommonsApp/Views/PublicProfileCopy.swift": 14,
        // Back to 3: the withheld line briefly lived here and is now
        // `tc_contribution_withheld_line`, assembled in the Rust and shared
        // with the other two shells. Do not raise this again for it.
        // Lowered from 3 at R15: the row's Open help left with the row (the
        // glass folder row expands in place).
        "TraceCommonsApp/Views/QueueFolderRow.swift": 2,
        // QueueView.swift and ScrubbingCaveat.swift: deleted at zero,
        // 2026-10-07 -- `QueueLegacyWords` and `ScrubbingCaveat` read the
        // core's `shell_words_copy` (#1146 parity).
        // SettingsView.swift: deleted at zero, 2026-10-08 -- the Settings
        // sections' sentences are the core's (`shell_words_copy`, #1146
        // parity), and `ActionNoticeWords.dismissWord` reads the core's
        // `dismiss_action` rather than its own "Dismiss this message".
        // Lowered from 48 at #1146 parity (2026-10-07): the withdrawal words
        // are the core's (`shell_words_copy`). What is left is
        // `WithdrawalCopyCheck`'s defect lines.
        "TraceCommonsApp/Views/WithdrawalCopy.swift": 23,

        // Fork only (Ron, 2026-12-08): the NEAR AI Apps Manager, the suite
        // first run, the rail's mini chat and the proof seal carry draft
        // copy in Swift until Ron has confirmed the wording. It then moves
        // to the core's tables and these four entries are deleted. Do not
        // raise them; new wording for these surfaces goes to the core.
        // 13 -> 15 and the first run 18 -> 16 (Ron's string review,
        // 2026-12-08): the menu bar and edge rail's name and line are
        // written once, here, and Financial Agent has a line; the total
        // is unchanged.
        "TraceCommonsApp/Suite/AppsManagerCatalog.swift": 15,
        "TraceCommonsApp/Suite/EdgeRailMiniChat.swift": 2,
        "TraceCommonsApp/Suite/SuiteFirstRun.swift": 16,
        "TraceCommonsApp/Views/Chat/ChatProofViews.swift": 4,
    ]

    /// The surfaces whose wording already comes from Rust. Nothing may ever
    /// buy them an allowance in the baseline: they hold no sentence at all,
    /// and an entry here would be a quiet way of undoing that.
    private static let rustOwnedSurfaces = [
        "TCBridge/TCConsentCopy.swift",
        // K3 (#1173): the copy tables that used to be written here.
        "TCBridge/TCCoreCopy.swift",
        "TCShellCore/AutomaticGrantCopy.swift",
        "TCShellCore/ProjectArmingCopy.swift",
        "TCShellCore/ProjectIgnoreCopy.swift",
        "TCShellCore/QuitPrompt.swift",
        "TCShellCore/RedactionSummary.swift",
        "TCBridge/TCContributionEligibility.swift",
        "TCBridge/TCRoutingCopy.swift",
        "TCBridge/TCSkillLearning.swift",
        "TCShellCore/ConsentCopy.swift",
        "TCShellCore/EligibilitySurface.swift",
        "TCShellCore/FirstRunCopy.swift",
        "TCShellCore/ReadGate.swift",
        "TCShellCore/RoutingCopy.swift",
        "TCShellCore/RoutingSurface.swift",
        "TCShellCore/ChatCopy.swift",
        "TraceCommonsApp/SkillLearningModels.swift",
        "TraceCommonsApp/Views/SkillLearningView.swift",
        "TraceCommonsApp/Views/Chat/ChatWords.swift",
        "TraceCommonsApp/Views/Chat/ChatStore.swift",
        "TraceCommonsApp/Views/Chat/ChatWindowView.swift",
        "TraceCommonsApp/Views/Chat/ChatSidebarView.swift",
        "TraceCommonsApp/Views/Chat/ChatTopBarView.swift",
        "TraceCommonsApp/Views/Chat/ChatModelPickerView.swift",
        "TraceCommonsApp/Views/Chat/ChatEmptyStateView.swift",
        "TraceCommonsApp/Views/Chat/ChatThreadView.swift",
        "TraceCommonsApp/Views/Chat/AttestationReceiptDrawer.swift",
        "TraceCommonsApp/Views/Chat/ChatComposerView.swift",
        "TraceCommonsApp/Views/Chat/ChatToolApprovalCard.swift",
        "TraceCommonsApp/Views/Settings/ChatToolsSettingsSection.swift",
    ]

    /// Words a sentence has and an identifier, a wire key, a symbol name or
    /// a format pattern does not.
    ///
    /// The same list the Windows guard uses, deliberately: two shells
    /// counting the same corpus by different rules would produce two numbers
    /// nobody could compare. It is a function-word test rather than a "has a
    /// space" test, because `"chevron.right"`, `"MMMM d, yyyy"` and
    /// `"en_US_POSIX"` are not wording and `"Watch this folder"` is.
    private static let functionWords: Set<String> = Set(
        """
        a an and are as at be been being but by can cannot could did do does for from
        had has have how if in into is isn't it it's its just may never no not nothing of off on once only or
        so some still such than that the their them then there they this those to until up was we were what
        when where which while who will with would you your yours yet anything something everything already
        always about after again all any because before both each else ever every here more most much
        must need needs same see should since take takes tell these too under use used using very
        """
        .split(whereSeparator: { $0 == " " || $0 == "\n" })
        .map(String.init))

    /// No file in this shell authors more wording than it did when this
    /// guard was written, and no file starts authoring wording that did not.
    func testNoWordingIsAuthoredInThisShellBeyondTheRecordedBaseline() {
        let scanned = ShellSources.scan()

        // A scan that found nothing would turn this test into a pass over
        // nothing, which is the failure mode the Windows guard names
        // explicitly. There are 237 Swift sources under macos/Sources today;
        // the floor sits just under that, so a scan that loses part of the
        // tree fails rather than passing over less of it.
        XCTAssertGreaterThanOrEqual(
            scanned.count, 232,
            "only \(scanned.count) Swift sources were scanned under \(ShellSources.root().path); "
                + "the whole tree is expected")

        if ProcessInfo.processInfo.environment["TC_WORDING_DUMP"] == "1" {
            for path in scanned.keys.sorted() where !scanned[path]!.isEmpty {
                print("        \"\(path)\": \(scanned[path]!.count),")
            }
        }

        var failures: [String] = []
        for path in scanned.keys.sorted() {
            let wording = scanned[path]!
            let allowed = Self.wordingBaseline[path] ?? 0
            if wording.count == allowed { continue }
            if wording.count > allowed {
                failures.append(
                    "\(path): \(wording.count) authored sentences, baseline allows \(allowed). "
                        + "First one over the line: \"\(wording[allowed])\"")
            } else {
                failures.append(
                    "\(path): \(wording.count) authored sentences, baseline still allows "
                        + "\(allowed). Wording moved out -- lower the entry (or delete it at zero).")
            }
        }
        for recorded in Self.wordingBaseline.keys.sorted() where scanned[recorded] == nil {
            failures.append(
                "\(recorded): recorded in the baseline but no longer in the shell. Delete the entry.")
        }

        XCTAssertTrue(
            failures.isEmpty,
            "Wording on this shell's surfaces comes from the Rust contributor crate across the "
                + "ABI.\nA sentence written here is one the other two shells will not get, and one "
                + "a rename in the Rust will not reach.\n\n" + failures.joined(separator: "\n"))
    }

    /// A literal nested inside an interpolation does not end the literal
    /// that holds it.
    ///
    /// The line is the retired consent step's continue button, verbatim. A
    /// walker that steps over `\(` as a plain two-character escape runs on
    /// into the expression, meets the `"` that opens `"permission"`, and
    /// reads it as the close of the outer literal -- one sentence becomes
    /// several garbled fragments, and how many depends on how the quotes
    /// happen to pair up. It is one sentence.
    func testALiteralNestedInAnInterpolationDoesNotSplitTheSentence() {
        let source = """
            Button("Continue with \\(total) \\(total == 1 ? "permission" : "permissions")") {
            """
        XCTAssertEqual(ShellSources.authoredWording(in: source), ["Continue with  "])
    }

    /// The interpolation is skipped by balance, not by counting parentheses
    /// in the text, so a `)` written inside one does not end it early.
    func testAParenthesisInsideAnInterpolationDoesNotEndItEarly() {
        let source = """
            Text("Sent to \\(names.joined(separator: ", ")) already")
            """
        XCTAssertEqual(ShellSources.authoredWording(in: source), ["Sent to  already"])
    }

    /// The surfaces the Rust already owns hold no wording at all, and hold
    /// no baseline entry either.
    func testTheRustOwnedSurfacesAreNotGivenAWordingAllowance() {
        let scanned = ShellSources.scan()
        for surface in Self.rustOwnedSurfaces {
            XCTAssertNil(
                Self.wordingBaseline[surface],
                "\(surface) has a wording baseline entry. Its wording comes from Rust; an "
                    + "allowance here would quietly undo that.")
            guard let wording = scanned[surface] else {
                XCTFail("\(surface) was not among the scanned sources; the guard would pass over nothing.")
                continue
            }
            XCTAssertEqual(wording, [], "\(surface) authors wording: \(wording)")
        }
    }
}

/// Every Swift source of this shell, and the sentences each one authors.
private enum ShellSources {
    /// `.../macos/Tests/TCShellCoreTests/ShellWordingTests.swift` ->
    /// `.../macos/Sources`. Located from the source file's own path, the way
    /// `ScrubDetectorsTests` locates the shared scrub-label fixture: the
    /// working directory of `swift test` is not something to depend on.
    static func root() -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()  // TCShellCoreTests
            .deletingLastPathComponent()  // Tests
            .deletingLastPathComponent()  // macos
            .appendingPathComponent("Sources")
    }

    /// Keyed by path relative to `macos/Sources`, so an entry reads the way
    /// the Windows baseline's do.
    static func scan() -> [String: [String]] {
        let base = root()
        var scanned: [String: [String]] = [:]
        guard
            let walker = FileManager.default.enumerator(
                at: base, includingPropertiesForKeys: nil)
        else {
            return scanned
        }
        for case let url as URL in walker where url.pathExtension == "swift" {
            let relative = url.path
                .replacingOccurrences(of: base.path + "/", with: "")
            guard let text = try? String(contentsOf: url, encoding: .utf8) else { continue }
            scanned[relative] = authoredWording(in: text)
        }
        return scanned
    }

    /// The sentences a Swift source authors.
    ///
    /// A character walk rather than a regex, because this shell writes copy
    /// in `"""` blocks and a line-oriented scan reads one of those as three
    /// unterminated literals. Comments go first, for the reason the routing
    /// guard gives: prose about the wire may quote it, and nothing in a
    /// comment is rendered.
    ///
    /// An interpolation is skipped whole, parenthesis-balanced, so
    /// `"\(n) sessions"` is read as `" sessions"`. Balancing matters rather
    /// than costing two characters for the escape: an interpolation may hold
    /// a string literal of its own -- `"Continue with \(n) \(n == 1 ?
    /// "permission" : "permissions")"` is real code on this shell -- and a
    /// walker that steps over `\(` and keeps going meets that inner quote and
    /// reads it as the end of the outer literal, splitting one sentence into
    /// garbled fragments whose count depends on quote parity.
    ///
    /// Known and accepted limitation, one level in: the interpolation's own
    /// contents are dropped rather than counted, so prose written inside one
    /// -- `\(isOn ? "Watching this folder" : "Paused")` -- is not seen by
    /// this guard. That is deterministic, and the baseline is measured with
    /// it, so it ratchets correctly; it is not a claim that such a sentence
    /// is not wording. Counting it means parsing the expression, which is a
    /// different tool.
    static func authoredWording(in source: String) -> [String] {
        let chars = Array(source)
        var literals: [(text: String, line: String)] = []
        var i = 0
        var lineStart = 0

        func currentLine() -> String {
            var end = lineStart
            while end < chars.count && chars[end] != "\n" { end += 1 }
            return String(chars[lineStart..<end])
        }

        while i < chars.count {
            if chars[i] == "\n" {
                i += 1
                lineStart = i
                continue
            }
            // Line comment.
            if chars[i] == "/" && i + 1 < chars.count && chars[i + 1] == "/" {
                while i < chars.count && chars[i] != "\n" { i += 1 }
                continue
            }
            // Block comment, nested the way Swift allows.
            if chars[i] == "/" && i + 1 < chars.count && chars[i + 1] == "*" {
                var depth = 1
                i += 2
                while i + 1 < chars.count && depth > 0 {
                    if chars[i] == "/" && chars[i + 1] == "*" { depth += 1; i += 2; continue }
                    if chars[i] == "*" && chars[i + 1] == "/" { depth -= 1; i += 2; continue }
                    if chars[i] == "\n" { lineStart = i + 1 }
                    i += 1
                }
                continue
            }
            // Multiline literal.
            if chars[i] == "\"" && i + 2 < chars.count && chars[i + 1] == "\"" && chars[i + 2] == "\"" {
                let line = currentLine()
                i += 3
                var text = ""
                while i + 2 < chars.count
                    && !(chars[i] == "\"" && chars[i + 1] == "\"" && chars[i + 2] == "\"")
                {
                    if isInterpolation(chars, i) { i = endOfInterpolation(chars, i); continue }
                    if chars[i] == "\\" { i += 2; continue }
                    text.append(chars[i] == "\n" ? " " : chars[i])
                    i += 1
                }
                i += 3
                literals.append((text, line))
                continue
            }
            // Single-line literal.
            if chars[i] == "\"" {
                let line = currentLine()
                i += 1
                var text = ""
                while i < chars.count && chars[i] != "\"" {
                    if isInterpolation(chars, i) { i = endOfInterpolation(chars, i); continue }
                    if chars[i] == "\\" { i += 2; continue }
                    text.append(chars[i])
                    i += 1
                }
                i += 1
                literals.append((text, line))
                continue
            }
            i += 1
        }

        // A message handed to fatalError, an assertion or a log is read by
        // whoever is debugging this and by nobody else. Holding those to the
        // shared copy would be a refinement of nothing.
        let developerFacing = [
            "fatalError", "preconditionFailure", "assertionFailure", "precondition(",
            "assert(", "print(", "NSLog", "os_log", "Logger(", "logger.",
        ]
        return literals
            .filter { literal in !developerFacing.contains { literal.line.contains($0) } }
            .map(\.text)
            .filter(readsAsASentence)
    }

    /// `\(` at `i`, the opening of a string interpolation.
    static func isInterpolation(_ chars: [Character], _ i: Int) -> Bool {
        chars[i] == "\\" && i + 1 < chars.count && chars[i + 1] == "("
    }

    /// The index just past the `)` that closes the interpolation opening at
    /// `start`. Parentheses are balanced and a string literal inside the
    /// expression is stepped over whole, so neither a `)` nor a `"` written
    /// inside the interpolation can be mistaken for the end of it.
    static func endOfInterpolation(_ chars: [Character], _ start: Int) -> Int {
        var i = start + 2
        var depth = 1
        while i < chars.count && depth > 0 {
            if chars[i] == "\"" { i = endOfNestedLiteral(chars, i); continue }
            if chars[i] == "(" { depth += 1 }
            if chars[i] == ")" { depth -= 1 }
            i += 1
        }
        return i
    }

    /// The index just past the literal opening at `start`, which may itself
    /// hold an interpolation holding a literal. Only the extent is wanted --
    /// the text is dropped, because it is inside an interpolation.
    static func endOfNestedLiteral(_ chars: [Character], _ start: Int) -> Int {
        if start + 2 < chars.count && chars[start + 1] == "\"" && chars[start + 2] == "\"" {
            var i = start + 3
            while i + 2 < chars.count
                && !(chars[i] == "\"" && chars[i + 1] == "\"" && chars[i + 2] == "\"")
            {
                if isInterpolation(chars, i) { i = endOfInterpolation(chars, i); continue }
                if chars[i] == "\\" { i += 2; continue }
                i += 1
            }
            return min(i + 3, chars.count)
        }
        var i = start + 1
        while i < chars.count && chars[i] != "\"" {
            if isInterpolation(chars, i) { i = endOfInterpolation(chars, i); continue }
            if chars[i] == "\\" { i += 2; continue }
            i += 1
        }
        return min(i + 1, chars.count)
    }

    /// True where the literal reads as a sentence somebody wrote for a
    /// contributor to read.
    static func readsAsASentence(_ literal: String) -> Bool {
        let text = literal.replacingOccurrences(of: "\n", with: " ")
        guard text.contains(" ") else { return false }
        let words = text
            .split(separator: " ")
            .map { token in
                String(token.filter { $0.isLetter || $0 == "'" }).lowercased()
            }
            .filter { !$0.isEmpty }
        guard words.count >= 2 else { return false }
        return words.contains { ShellWordingTests.functionWordsContains($0) }
    }
}

extension ShellWordingTests {
    /// Exposed so `ShellSources` can reach the one list both shells share.
    fileprivate static func functionWordsContains(_ word: String) -> Bool {
        functionWords.contains(word)
    }
}
