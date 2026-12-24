import Foundation
import os
import TCBridge
@testable import TCShellCore
import XCTest

/// C1 of #1173: every key the real daemon sends is declared by the Swift
/// model that reads it.
///
/// The direction matters. A test that checks fixture keys against the model
/// can never notice a field the daemon sends and Swift drops, which is how
/// `skipped`, `grant_voids` and `attested_inference` slipped through. This
/// starts the daemon from this branch's dylib on a throwaway store, puts one
/// real session in its queue, calls every live `DaemonDataClient` method
/// over `tc_call`, and decodes each reply with `KeyRecorder`, which records
/// every key the model ASKS for (present, null or absent). A key in the
/// reply that the model never asked for fails here, by path.
///
/// What it cannot see: a key the daemon only sends in a state this store
/// never reaches (an attested-inference record, a grant void, a migration
/// notice). Those fields are pinned by decode tests beside the model in
/// `DaemonDataContractWireTests`.
final class DaemonDataKeyCoverageTests: XCTestCase {
    /// Keys the contract deliberately does not model, per method, with the
    /// reason. Every other key must be declared. Adding a key here is a
    /// decision to drop it; say why.
    private let notModeled: [String: Set<String>] = {
        let settings: Set<String> = [
            // Daemon tuning, never drawn: no screen sets or shows these.
            "schema_version", "poll_interval_secs", "canary_interval_secs", "community_poll_secs",
            "history_poll_secs", "growth_factor", "growth_min_new_bytes", "max_queue_entries", "max_reuploads",
            "queue_ttl_days",
            // Read by the app's existing settings model
            // (`DaemonSettingsView` in `TraceCommonsApp/Models.swift`), which
            // owns those screens; C1's screens do not draw them. The
            // `private_inference_*` keys are modelled by the contract now
            // (the Private AI switch); `DaemonSettingsView` still reads them
            // for the legacy screens.
            "admission_evidence_required", "claude_root_configured", "codex_root_configured",
            "near_ai_configured", "near_ai_inference_configured", "near_ai_session_retained",
            // Token capture and its storage notice: `TokenStorageView` owns
            // them, with copy from the core.
            "token_capture_enabled", "token_distributions_contribution", "token_storage",
            "token_storage.cancel_label", "token_storage.capture_confirmation",
            "token_storage.capture_confirm_label", "token_storage.capture_confirm_title", "token_storage.capture_enabled",
            "token_storage.capture_label", "token_storage.capture_notice", "token_storage.cleanup_label",
            "token_storage.cleanup_tooltip",
            "token_storage.cleanup_pending", "token_storage.confirm_label", "token_storage.discard_confirmation",
            "token_storage.discard_label", "token_storage.discard_title", "token_storage.failure_line",
            "token_storage.lease_expires_at_unix", "token_storage.oldest_pending_seconds", "token_storage.renewal_failures", "token_storage.retained_bytes",
            "token_storage.scope_note", "token_storage.state_line", "token_storage.unsubmitted_reviews",
            // The managed-session terminal: the picker reads it from the
            // managed snapshot (`capabilities.terminal_current`), with the
            // installed choices beside it, and writes it with
            // `set_managed_terminal`. Whether it was chosen is read the same
            // way (`capabilities.terminal_chosen`).
            "managed_terminal", "managed_terminal_chosen",
            // "Group sessions in herdr": read from the managed snapshot
            // (`capabilities.herdr_grouping`) and written with
            // `set_managed_herdr`.
            "managed_herdr",
            // Favorite models: the Launch sheet's picker reads them from
            // `managed_model_catalogue`'s `favorites` and writes them with
            // `managed_model_favorite_set`.
            "managed_favorite_models",
            // A count of each declaration's writes. The Linux Tools screen
            // reads it to tell that a folder declared from a terminal landed
            // for a tool already watched; the Mac declares from its own
            // window and reads the reply.
            "source_revisions", "source_revisions.claude_source", "source_revisions.codex_source",
            "source_revisions.gemini_source", "source_revisions.cline_source",
            "source_revisions.opencode_source", "source_revisions.trajectory_source",
            // Whether the user ever declared a session folder. The Windows
            // shell reads it from get_settings; the Mac applies the same
            // rule through `SessionRoots`.
            "roots_declared",
        ]
        // Staging builds only: where the signed NEAR AI pin set stands, and
        // the last attestation outcome under it (owner decision S16):
        // labels no screen draws yet. A production daemon never sends them.
        let status: Set<String> = [
            "near_ai_pins", "near_ai_attestation",
        ]
        return ["get_settings": settings, "set_settings": settings, "status": status]
    }()

    private struct Owned: @unchecked Sendable {
        let daemon: TCDaemon
    }

    private var directory: URL!

    private func startDaemonWithOneSession() throws -> TCDaemon {
        // Short enough for the daemon's Unix socket path on macOS.
        directory = URL(fileURLWithPath: "/private/tmp/tc-c1-\(UUID().uuidString.prefix(8))")
        let claudeRoot = directory.appendingPathComponent("claude")
        let codexRoot = directory.appendingPathComponent("codex")
        let project = claudeRoot.appendingPathComponent("-Users-testuser-code-project1")
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: codexRoot, withIntermediateDirectories: true)
        // The on-disk shape `ClaudeCodeSource::discover` reads, as the ABI
        // tests write it (`contributor-ffi/tests/abi.rs`).
        let line = #"{"type":"user","message":{"role":"user","content":"Fix the flaky retry test"},"cwd":"/Users/testuser/code/project1","timestamp":"2026-08-08T10:00:00Z","version":"2.0.1","sessionId":"s1","uuid":"a1"}"#
        try Data((line + "\n").utf8).write(to: project.appendingPathComponent("s1.jsonl"))
        let settings: [String: Any] = [
            "claude_root": claudeRoot.path,
            "codex_root": codexRoot.path,
            "quiescence_secs": 0,
        ]
        let settingsJSON = String(decoding: try JSONSerialization.data(withJSONObject: settings), as: UTF8.self)
        // The supervisor ticks once at start. A first sighting waits one
        // poll for its size to settle (`eligibility::evaluate`), so the
        // first start only records the session; the second start's opening
        // tick finds it stable and queues it, with no poll interval to wait
        // out.
        let first = try TCDaemon(configDir: directory.path, settingsJSON: settingsJSON)
        try waitForFile(named: "daemon-state.json")
        _ = first.shutdown()
        let daemon = try TCDaemon(configDir: directory.path, settingsJSON: settingsJSON)
        let owned = Owned(daemon: daemon)
        let dir = directory!
        addTeardownBlock {
            _ = owned.daemon.shutdown()
            try? FileManager.default.removeItem(at: dir)
        }
        return daemon
    }

    private func waitForFile(named name: String) throws {
        for _ in 0..<600 {
            let found = FileManager.default.enumerator(atPath: directory.path)?
                .contains { ($0 as? String)?.hasSuffix(name) == true } ?? false
            if found { return }
            Thread.sleep(forTimeInterval: 0.05)
        }
        // A failure, not a skip: a daemon that stopped saving would
        // otherwise pass this suite as skipped.
        throw DaemonWaitTimedOut(what: "the first tick never saved \(name)")
    }

    /// The `result` of one `tc_call`, as a JSON value; fails on an error frame.
    private func result(_ daemon: TCDaemon, _ method: String, _ params: [String: Any] = [:]) throws -> Any {
        let paramsJSON = String(decoding: try JSONSerialization.data(withJSONObject: params), as: UTF8.self)
        let frame = daemon.call(method, params: paramsJSON)
        let object = try XCTUnwrap(
            try JSONSerialization.jsonObject(with: Data(frame.utf8)) as? [String: Any], "\(method): not a frame")
        if let error = object["error"], !(error is NSNull) {
            throw NSError(domain: "tc_call", code: 1, userInfo: [NSLocalizedDescriptionKey: "\(method): \(error)"])
        }
        return try XCTUnwrap(object["result"], "\(method): no result")
    }

    private var checked: [String: Int] = [:]

    /// Decodes `json` as `T` and fails for every key `T` does not declare.
    private func assertDeclared<T: Decodable>(
        _ type: T.Type, _ json: Any, method: String, file: StaticString = #filePath, line: UInt = #line
    ) {
        let recorder = KeyRecorder()
        do {
            _ = try KeyRecorder.decode(type, from: json, recorder: recorder)
        } catch {
            XCTFail("\(method) does not decode as \(T.self): \(error)", file: file, line: line)
            return
        }
        let missing = recorder.undeclared(in: json).filter { !(notModeled[method]?.contains($0) ?? false) }
        XCTAssertEqual(missing, [], "\(method): the daemon sends keys \(T.self) does not declare", file: file, line: line)
        checked[method, default: 0] += KeyRecorder.keyPaths(in: json).count
    }

    private func waitForPending(_ daemon: TCDaemon) throws -> [String: Any] {
        for _ in 0..<600 {
            let pending = try XCTUnwrap((try result(daemon, "list_pending") as? [String: Any])?["pending"] as? [Any])
            if let entry = pending.first as? [String: Any] { return entry }
            Thread.sleep(forTimeInterval: 0.05)
        }
        throw DaemonWaitTimedOut(what: "the watcher never queued the session")
    }

    /// The Models card's answered shape, which the throwaway store above
    /// never reaches (counting is off there): the daemon's own recorded
    /// answer, and the sample's hand-written one, whose rejection rows
    /// carry the person's kept shares (`kept_by_model`, each figure's
    /// `kept`) that the recorded answer has only empty. A key the model
    /// drops fails here, by path.
    func testEveryModelAnswersKeyIsDeclared() throws {
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/insights-analytics/insights_model_answers.json")
        let recorded = try JSONSerialization.jsonObject(with: Data(contentsOf: fixture))
        assertDeclared(DaemonData.InsightsModelAnswers.self, recorded, method: "insights_model_answers")
        var sample = try XCTUnwrap(try JSONSerialization.jsonObject(
            with: Data(SampleDaemonData.modelAnswersSample.utf8)) as? [String: Any])
        sample["_sample"] = nil
        assertDeclared(DaemonData.InsightsModelAnswers.self, sample, method: "insights_model_answers")
        let paths = KeyRecorder.keyPaths(in: sample)
        for path in ["rows[].kept_by_model", "rows[].leader.kept.kept_permille", "rows[].next.kept.thrown_away",
                     "rows[].kept_by_model[][].partly_kept"] {
            XCTAssertTrue(paths.contains(path), "the sample carries \(path)")
        }
    }

    /// `insights_submitted` (product owner, 2026-10-29), from the daemon's
    /// own recorded answer. A key the model drops fails here, by path.
    func testEverySubmittedKeyIsDeclared() throws {
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/insights-analytics/insights_submitted.json")
        let recorded = try JSONSerialization.jsonObject(with: Data(contentsOf: fixture))
        assertDeclared(DaemonData.InsightsSubmitted.self, recorded, method: "insights_submitted")
        let paths = KeyRecorder.keyPaths(in: recorded)
        for path in ["by_model[].edits_denied_partial", "by_model[].usd_micros_known", "code.files.config",
                     "traces[].unmatched_reason", "totals.by_status.withdrawn"] {
            XCTAssertTrue(paths.contains(path), "the recorded answer carries \(path): \(paths)")
        }
    }

    /// `insights_week`'s `near_ai_credit` (product owner, 2026-10-28),
    /// which the throwaway store above never reaches: the daemon's own
    /// recorded routed answer. A key the model drops fails here, by path.
    func testEveryNearAiCreditKeyIsDeclared() throws {
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/insights-analytics/insights_week_routed.json")
        let recorded = try XCTUnwrap(
            try JSONSerialization.jsonObject(with: Data(contentsOf: fixture)) as? [String: Any])
        let credit = try XCTUnwrap(recorded["near_ai_credit"] as? [String: Any])
        assertDeclared(DaemonData.InsightsNearAiCredit.self, credit, method: "insights_week.near_ai_credit")
        let paths = KeyRecorder.keyPaths(in: credit)
        for path in ["week.by_folder[].key", "week.by_folder[].usd_micros", "week.by_model[].usd_micros_known",
                     "last_31_days.calls_without_charge"] {
            XCTAssertTrue(paths.contains(path), "the recorded answer carries \(path): \(paths)")
        }
    }

    func testEveryKeyTheDaemonSendsIsDeclared() throws {
        let daemon = try startDaemonWithOneSession()
        let frames = OSAllocatedUnfairLock(initialState: [String]())
        let subscription = try XCTUnwrap(daemon.subscribe { json in
            frames.withLock { $0.append(json) }
        })
        defer { _ = daemon.unsubscribe(subscription) }

        let entry = try waitForPending(daemon)
        let entryId = try XCTUnwrap(entry["entry_id"] as? String)
        let projectId = try XCTUnwrap(entry["project_id"] as? String)

        // Status and the queue.
        assertDeclared(DaemonData.Status.self, try result(daemon, "status"), method: "status")
        assertDeclared(DaemonData.PendingList.self, try result(daemon, "list_pending"), method: "list_pending")
        assertDeclared(
            DaemonData.PendingList.self, try result(daemon, "list_pending", ["project_id": projectId]),
            method: "list_pending")

        // Previews: the scheduler, until it answers, then the sheet's.
        var outcome = try result(daemon, "preview_request", ["entry_id": entryId])
        assertDeclared(DaemonData.PreviewRequestOutcome.self, outcome, method: "preview_request")
        for _ in 0..<200 where ["queued", "running"].contains((outcome as? [String: Any])?["state"] as? String) {
            Thread.sleep(forTimeInterval: 0.05)
            outcome = try result(daemon, "preview_request", ["entry_id": entryId])
        }
        XCTAssertEqual((outcome as? [String: Any])?["state"] as? String, "ready")
        assertDeclared(DaemonData.PreviewRequestOutcome.self, outcome, method: "preview_request")
        assertDeclared(
            DaemonData.PreviewVisibleResult.self, try result(daemon, "preview_visible", ["entry_ids": [entryId]]),
            method: "preview_visible")
        assertDeclared(
            DaemonData.PreviewCancelResult.self, try result(daemon, "preview_cancel", ["entry_id": entryId]),
            method: "preview_cancel")
        assertDeclared(DaemonData.PreviewSummary.self, try result(daemon, "preview", ["entry_id": entryId]), method: "preview")
        let body = try XCTUnwrap(try result(daemon, "preview_body", ["entry_id": entryId]) as? [String: Any])
        let digest = try XCTUnwrap(body["body_digest"] as? String)
        // Served by `tc_call` (the async dispatcher), never refused as
        // `preview-unsure-spans-requires-async`. On a store that is not
        // enrolled no envelope is kept, so each call rebuilds the body and
        // the digest can move between `preview_body` and this call; that
        // refusal still proves the method was served.
        do {
            assertDeclared(
                DaemonData.UnsureSpans.self,
                try result(daemon, "preview_unsure_spans", ["entry_id": entryId, "body_digest": digest]),
                method: "preview_unsure_spans")
        } catch {
            XCTAssertTrue("\(error)".contains("preview-body-changed"), "\(error)")
        }

        // Keep, then back.
        assertDeclared(DaemonData.KeepResult.self, try result(daemon, "keep", ["entry_id": entryId]), method: "keep")
        assertDeclared(DaemonData.KeptList.self, try result(daemon, "list_kept"), method: "list_kept")
        assertDeclared(DaemonData.KeepResult.self, try result(daemon, "undo_keep", ["entry_id": entryId]), method: "undo_keep")

        // Projects and tools.
        assertDeclared(DaemonData.ProjectList.self, try result(daemon, "list_projects"), method: "list_projects")
        assertDeclared(
            DaemonData.ProjectModeResult.self,
            try result(daemon, "set_project_mode", ["project_id": projectId, "mode": ProjectMode.ask.rawValue]),
            method: "set_project_mode")
        assertDeclared(HarnessList.self, try result(daemon, "harness_list"), method: "harness_list")

        // Settings.
        assertDeclared(DaemonData.Settings.self, try result(daemon, "get_settings"), method: "get_settings")
        assertDeclared(
            DaemonData.Settings.self, try result(daemon, "set_settings", ["scrub_check": "manual"]),
            method: "set_settings")

        // History, credit, the map.
        assertDeclared(DaemonData.HistoryList.self, try result(daemon, "list_history", ["limit": 50]), method: "list_history")
        assertDeclared(DaemonData.HistoryRollup.self, try result(daemon, "history_rollup"), method: "history_rollup")
        assertDeclared(
            DaemonData.CommonsCreditSummary.self, try result(daemon, "commons_credit_summary"),
            method: "commons_credit_summary")
        assertDeclared(DaemonData.ToolDestinations.self, try result(daemon, "tool_destinations"), method: "tool_destinations")
        assertDeclared(
            DaemonData.InferenceCallPage.self, try result(daemon, "inference_calls", ["limit": 25]),
            method: "inference_calls")
        // A temp store runs no IronWire proxy, so the steps are unknown: no
        // ledger answered, and no steps, never six empty ones.
        let activity = try result(daemon, "inference_activity")
        XCTAssertEqual((activity as? [String: Any])?["readable"] as? Bool, false)
        XCTAssertEqual(((activity as? [String: Any])?["steps"] as? [Any])?.count, 0)
        assertDeclared(DaemonData.InferenceActivity.self, activity, method: "inference_activity")

        // The Insights glance: on by default (owner decision D3, settled
        // 2026-10-09), which a temp store with no IronWire proxy answers as
        // unreadable; then the ledger feed switched off. The readable shape
        // and per-call `tokens` need a live ledger;
        // `DaemonDataContractWireTests` pins those from the daemon's own
        // recorded replies.
        let unreadable = try result(daemon, "insights_glance", ["tz": 0])
        XCTAssertEqual((unreadable as? [String: Any])?["enabled"] as? Bool, true)
        XCTAssertEqual((unreadable as? [String: Any])?["readable"] as? Bool, false)
        assertDeclared(DaemonData.InsightsGlance.self, unreadable, method: "insights_glance")
        // The ledger feed's off switch in Settings moves only when the reply
        // echoes what was asked, so the real daemon's reply must carry it.
        let written = try result(daemon, "set_settings", ["insights_ledger_feed": false])
        XCTAssertEqual((written as? [String: Any])?["insights_ledger_feed"] as? Bool, false)
        assertDeclared(DaemonData.Settings.self, written, method: "set_settings")
        let off = try result(daemon, "insights_glance", ["tz": 0])
        XCTAssertEqual((off as? [String: Any])?["enabled"] as? Bool, false)
        assertDeclared(DaemonData.InsightsGlance.self, off, method: "insights_glance")

        // The Models card's answers: the counter pass is on by default
        // (product owner, 2026-10-29), so the real daemon answers enabled.
        // The answered shape is pinned by `InsightsModelAnswersWireTests`,
        // from the daemon's own recorded answer.
        let models = try result(daemon, "insights_model_answers")
        XCTAssertEqual((models as? [String: Any])?["enabled"] as? Bool, true)
        assertDeclared(DaemonData.InsightsModelAnswers.self, models, method: "insights_model_answers")

        // Approve last: it moves the entry out of the queue when it acts.
        assertDeclared(ApproveResponse.self, try result(daemon, "approve", ["entry_id": entryId]), method: "approve")

        // The events the calls above caused, as `tc_subscribe` delivered
        // them. `preview_ready` is published from the scheduler's thread, so
        // give it a moment to land.
        for _ in 0..<100 {
            let seen = frames.withLock { $0.contains { $0.contains(#""preview_ready""#) } }
            if seen { break }
            Thread.sleep(forTimeInterval: 0.05)
        }
        let delivered = frames.withLock { $0 }
        for frame in delivered {
            let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(frame.utf8)) as? [String: Any])
            let name = try XCTUnwrap(object["event"] as? String)
            let data = object["data"] ?? [String: Any]()
            switch name {
            case "preview_ready":
                assertDeclared(DaemonData.PreviewRequestOutcome.self, data, method: "event preview_ready")
            case "digest_due":
                assertDeclared(DaemonData.DigestDue.self, data, method: "event digest_due")
            case "queue_changed", "status_changed", "usage_changed":
                XCTAssertEqual(KeyRecorder.keyPaths(in: data), [], "\(name) carries no payload the contract reads")
            default:
                break
            }
        }

        XCTAssertGreaterThan(checked["event preview_ready"] ?? 0, 3, "no preview_ready frame was checked")

        // Proof the walk reached real content, not a set of empty replies.
        for method in ["status", "list_pending", "preview", "preview_request", "list_projects", "get_settings", "approve"] {
            XCTAssertGreaterThan(checked[method] ?? 0, 3, "\(method) was not checked against a real reply")
        }
    }

    /// The same daemon through `LiveDaemonClient`: the review fixes hold
    /// against real replies, not only canned frames.
    func testTheLiveClientAgainstTheRealDaemon() async throws {
        let daemon = try startDaemonWithOneSession()
        let client = LiveDaemonClient(transport: Pipe(daemon))
        let entry = try waitForPending(daemon)
        let entryId = try XCTUnwrap(entry["entry_id"] as? String)

        // An unknown project is the daemon's refusal, as the sample gives it.
        do {
            _ = try await client.listPending(projectId: "proj_does_not_exist")
            XCTFail("an unknown project answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "bad_params", message: "project-id-unrecognized"))
        }

        // The scheduler answers a card without blocking on the build.
        let requested = try await client.requestPreview(entryId: entryId)
        XCTAssertEqual(requested.entryID, entryId)
        _ = try await client.setVisiblePreviews(entryIds: [entryId])

        // `preview_unsure_spans` is served over `tc_call`: whatever it
        // answers, it is never the sync path's `*-requires-async` refusal.
        do {
            _ = try await client.previewUnsureSpans(entryId: entryId, bodyDigest: "sha256:00")
        } catch DaemonDataError.daemon(_, let message) {
            XCTAssertFalse(message.hasSuffix("requires-async"), message)
        }

        // A single-entry approve the daemon skips is never success. The
        // second approve of the same entry finds it no longer pending.
        do {
            _ = try await client.approve(entryId: entryId)
        } catch DaemonDataError.notApproved(let reason) {
            XCTAssertNotNil(reason)
        }
        do {
            let again = try await client.approve(entryId: entryId)
            XCTFail("a second approve of one entry was drawn as success: \(again)")
        } catch DaemonDataError.notApproved(let reason) {
            XCTAssertNotNil(reason, "the skip names its reason")
        }

        // A stopped daemon is the core-down state.
        _ = daemon.shutdown()
        do {
            _ = try await client.status()
            XCTFail("a stopped daemon answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .unreachable)
        }
    }

    /// #1208 against the real daemon on a temp store: Ask and Never set
    /// the override and `status` says so, clear restores it, every key of
    /// each reply (and of `status` while an override is in force) is
    /// declared, and Automatic on a store that is not enrolled is
    /// refused with the real label -- the fail-closed path.
    func testTheContributionOverrideAgainstTheRealDaemon() async throws {
        let daemon = try startDaemonWithOneSession()
        let client = LiveDaemonClient(transport: Pipe(daemon))
        _ = try waitForPending(daemon)
        let before = try await client.status()
        XCTAssertNil(before.contributionOverride)

        // Unconfirmed Automatic is refused before anything else.
        do {
            _ = try await client.setContributionOverride(mode: .autoUpload, confirm: false)
            XCTFail("an unconfirmed Auto answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "bad_params", message: "confirm-required"))
        }
        // Confirmed, it is still refused here: no grant terms in force.
        do {
            _ = try await client.setContributionOverride(mode: .autoUpload, confirm: true)
            XCTFail("Auto without grant terms answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "unavailable", message: "arming-terms-unavailable"))
        }
        let afterRefusal = try await client.status()
        XCTAssertNil(afterRefusal.contributionOverride, "a refusal changed nothing")

        let ask = try await client.setContributionOverride(mode: .ask, confirm: false)
        XCTAssertTrue(ask.changed)
        XCTAssertEqual(ask.contributionOverride?.mode, "notify_only")
        let underAsk = try await client.status()
        XCTAssertEqual(underAsk.contributionMode, "notify_only")

        assertDeclared(
            DaemonData.ContributionOverrideResult.self,
            try result(daemon, "set_contribution_override", ["mode": "ignore"]),
            method: "set_contribution_override")
        let never = try await client.status()
        XCTAssertEqual(never.contributionMode, "ignore")
        XCTAssertEqual(never.contributionOverride?.mode, "ignore")
        XCTAssertNotNil(never.contributionOverride?.since)
        assertDeclared(DaemonData.Status.self, try result(daemon, "status"), method: "status")
        let again = try await client.setContributionOverride(mode: .ignore, confirm: false)
        XCTAssertFalse(again.changed)

        let cleared = try await client.clearContributionOverride()
        XCTAssertTrue(cleared.cleared)
        let after = try await client.status()
        XCTAssertNil(after.contributionOverride)
        XCTAssertEqual(after.contributionMode, before.contributionMode)
        assertDeclared(
            DaemonData.ContributionOverrideClearResult.self, try result(daemon, "clear_contribution_override"),
            method: "clear_contribution_override")
        XCTAssertGreaterThan(checked["status"] ?? 0, 3)
        XCTAssertGreaterThanOrEqual(checked["set_contribution_override"] ?? 0, 3)
    }

    /// Z1.5 against the real daemon on a temp store: the switch is a
    /// settings write the core confirms by its own rule, every key of the
    /// reply is declared (the `private_inference_*` keys are modelled now,
    /// not dropped), and turning it off again is confirmed too. A listener
    /// that cannot start says so in `state`; it is never assumed running.
    func testThePrivateAISwitchAgainstTheRealDaemon() async throws {
        let daemon = try startDaemonWithOneSession()
        let client = LiveDaemonClient(transport: Pipe(daemon))
        let before = try await client.privateAI()
        XCTAssertEqual(before.on, false)
        XCTAssertNotNil(before.state, "the daemon always reports the listener's state")

        let on = try await client.setPrivateAI(on: true)
        XCTAssertEqual(on.on, true)
        XCTAssertEqual(on.offerSeen, true)
        XCTAssertTrue(TCPrivateInference.writeConfirmed(requestedOn: true, echoedSeen: on.offerSeen, echoedOn: on.on))
        XCTAssertFalse(on.state?.state.isEmpty ?? true, "a label, whatever the listener did")

        let off = try await client.setPrivateAI(on: false)
        XCTAssertEqual(off.on, false)
        XCTAssertTrue(TCPrivateInference.writeConfirmed(requestedOn: false, echoedSeen: off.offerSeen, echoedOn: off.on))
        assertDeclared(
            DaemonData.Settings.self,
            try result(daemon, "set_settings", ["private_inference": false, "private_inference_offer_seen": true]),
            method: "set_settings")
        assertDeclared(DaemonData.Settings.self, try result(daemon, "get_settings"), method: "get_settings")
        let after = try await client.privateAI()
        XCTAssertEqual(after.on, false)
        XCTAssertGreaterThanOrEqual(checked["set_settings"] ?? 0, 1)
    }

    /// R6 against the real daemon: the tool switch writes the declaration
    /// and reads back its mode, and a folder approve answers for the group.
    func testTheToolSwitchAndFolderApproveAgainstTheRealDaemon() async throws {
        let daemon = try startDaemonWithOneSession()
        let client = LiveDaemonClient(transport: Pipe(daemon))
        let entry = try waitForPending(daemon)
        let projectId = try XCTUnwrap(entry["project_id"] as? String)

        let off = try await client.setSource(.geminiCli, .off)
        XCTAssertEqual(off.geminiSourceMode, "off")
        assertDeclared(
            DaemonData.Settings.self, try result(daemon, "set_settings", ["cline_source": ["mode": "off"]]),
            method: "set_settings")
        let reread = try await client.settings()
        XCTAssertEqual(reread.clineSourceMode, "off")

        // A store that is not enrolled approves nothing; the group reply
        // still says so, with its group-only counts, and does not throw.
        let group = try await client.approveFolder(projectId: projectId)
        XCTAssertEqual(group.approved, 0)
        XCTAssertNotNil(group.excludedHeld, "a group call always reports what it held back")
        XCTAssertEqual(group.skipped.map(\.reasonLabel), ["not-enrolled"])
        assertDeclared(ApproveResponse.self, try result(daemon, "approve", ["project_id": projectId]), method: "approve")
        let withVerdict = try await client.approveFolder(projectId: projectId, verdict: .worked)
        XCTAssertEqual(withVerdict.approved, 0)
        XCTAssertEqual(withVerdict.skipped.map(\.reasonLabel), ["not-enrolled"])
        do {
            _ = try await client.approveFolder(projectId: "proj_does_not_exist")
            XCTFail("an unknown project answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "bad_params", message: "project-id-unrecognized"))
        }
    }

    /// R7 against the real daemon: the verdict and correction reach
    /// `approve` under the names it reads, Undo answers for an entry and a
    /// folder, and the enrolled check is in the summary.
    func testVerdictCorrectionUndoAndTheEnrolledCheckAgainstTheRealDaemon() async throws {
        let daemon = try startDaemonWithOneSession()
        let client = LiveDaemonClient(transport: Pipe(daemon))
        let entry = try waitForPending(daemon)
        let entryId = try XCTUnwrap(entry["entry_id"] as? String)
        let projectId = try XCTUnwrap(entry["project_id"] as? String)

        // The check before Contribute: this store is not enrolled, and the
        // summary says so rather than leaving it unknown.
        let summary = try await client.preview(entryId: entryId)
        XCTAssertEqual(summary.enrolled, false)

        // A correction needs a partly or failed verdict. The daemon refuses
        // one sent with `worked`, so the refusal proves it read both params.
        do {
            _ = try await client.approve(entryId: entryId, verdict: .worked, correction: "It missed the retry path")
            XCTFail("a correction with worked answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "bad_params", message: "correction-needs-outcome"))
        }
        // With `partly` it passes those checks and is skipped for the store
        // not being enrolled: a refusal with its reason, never success.
        do {
            _ = try await client.approve(entryId: entryId, verdict: .partly, correction: "It missed the retry path")
            XCTFail("an unenrolled approve was drawn as success")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .notApproved(reasonLabel: "not-enrolled"))
        }

        // Undo: nothing here was approved, so the entry is refused and the
        // folder has nothing to send back.
        do {
            try await client.cancel(entryId: entryId)
            XCTFail("an Undo of a waiting entry answered")
        } catch {
            XCTAssertEqual(error as? DaemonDataError, .daemon(code: "bad_params", message: "not-cancelable"))
        }
        let canceled = try await client.cancelFolder(projectId: projectId)
        XCTAssertEqual(canceled, 0)
        assertDeclared(
            DaemonData.CancelFolderResult.self, try result(daemon, "cancel", ["project_id": projectId]),
            method: "cancel")
        // By entry, as Undo asks: nothing came back and nothing was sent.
        let undone = try await client.cancel(entryIds: [entryId])
        XCTAssertEqual(undone, DaemonData.CancelResult(canceled: 0, sent: 0, unconfirmed: 0, message: nil))
        assertDeclared(
            DaemonData.CancelResult.self, try result(daemon, "cancel", ["entry_ids": [entryId]]),
            method: "cancel")
    }
}

/// `TCDaemon` as a `DaemonTransport`, by forwarding. The app target
/// declares that conformance on `TCDaemon` itself (`DaemonCalling.swift`);
/// declaring it again in this bundle would be a second conformance.
private final class Pipe: DaemonTransport, @unchecked Sendable {
    let daemon: TCDaemon
    init(_ daemon: TCDaemon) { self.daemon = daemon }
    func call(_ method: String, params paramsJSON: String) -> String {
        daemon.call(method, params: paramsJSON)
    }
}

/// A wait on the real daemon that ran out. Thrown, so the test fails.
private struct DaemonWaitTimedOut: Error, CustomStringConvertible {
    let what: String
    var description: String { "\(what) within 30 seconds" }
}
