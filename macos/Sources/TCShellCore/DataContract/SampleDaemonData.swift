#if DEBUG
import Foundation

/// The JSON `SampleDaemonClient` serves. DEBUG ONLY.
///
/// Eleven methods (`status`, `list_pending`, `list_kept`, `list_projects`,
/// `harness_list`, `get_settings`, `list_history`, `history_rollup`,
/// `commons_credit_summary`, `tool_destinations`, `inference_calls`) and four
/// more whose reply never depends on the sample set (`approve`, `keep`,
/// `undo_keep`, `set_project_mode`) answer from `RecordedSamples/`: real
/// replies from the real daemon (`daemon::ipc::{bind, serve}`) on a
/// throwaway store, captured by
/// `crates/trace-commons-contributor/tests/k2_sample_recorder.rs` (K2 of
/// #1173). See that file's module doc for exactly how each sample set is
/// built and how to re-record.
///
/// To re-record: `cargo test -p trace-commons-contributor --test
/// k2_sample_recorder -- --ignored record_samples_to_disk` from the repo
/// root, then `swift test` here, and commit both the regenerated
/// `RecordedSamples/` files and whatever Rust change prompted the
/// re-recording.
///
/// The network methods (C3, #1187) -- `inference_summary`,
/// `inference_call_proof`, `model_spend`, `private_ai`, `mission_catalogue`,
/// `invite_lookup`, `account_session_status` and
/// `activity_missions_catalogue` -- are hand-written below in the shapes the
/// daemon serves, each reply marked `"_sample":"hand-written"`. They are
/// synthetic, never pilot observations: K2's recorder runs a temp store with
/// no network behind it, so it cannot capture them (see
/// `k2_sample_recorder.rs`), and Rust-emitted fixtures for them are a
/// follow-up. The PROVISIONAL shapes the Inference and Missions screens
/// still read (`provisional(_:in:)`) are hand-written too, marked
/// `"no source yet"`. So are `preview` / `preview_unsure_spans` (per-entry
/// templates, not a fixed shape -- see `previewCard(for:withEntry:)`) and
/// the write acknowledgements that carry a caller's own parameters
/// (`approvedGroup`, `approveSkipped`), which carry no marker. The marker
/// key is ignored by every decoder.
///
/// Three more files under `RecordedSamples/` carry a `"_sample"` marker of
/// their own for the same reason: a temp store's real daemon cannot exhibit
/// the state the screen needs to draw. `unknownCounts/status.json` is the
/// real `status` recording with `decisions_owed` and `unpurposed_traces`
/// removed by hand (the badge
/// draws "—" for an older daemon or an unreachable one, and the real
/// `status_value` always computes a concrete count); `normalDay/` and
/// `busyQueue/inference_calls.json` are hand-written `readable: true` pages
/// shaped exactly like the real reply `calls_page` builds
/// (`daemon/inference_map.rs`), because `readable` needs a live IronWire
/// proxy answering and no temp store runs one. All three are listed in
/// `k2_sample_recorder.rs`'s `HAND_WRITTEN_OVERRIDES`: re-recording still
/// regenerates them (`apply_hand_written_overrides` runs after the real
/// capture, before the write), but its drift test excludes them, since a
/// fresh real capture can never equal a value it was deliberately edited
/// away from.
///
/// `inference_activity` is hand-written for the same reason, and drawn
/// against the clock: its steps end at the moment of the read, so the
/// menu-bar item's Private AI bars show in a preview at any date.
enum SampleDaemonData {
    typealias Sample = SampleDaemonClient.SampleSet

    static func reply(_ method: String, in set: Sample) -> String? {
        switch method {
        case "status": return recorded("status", in: set)
        case "list_pending": return #"{"pending":\#(pending(set))}"#
        case "list_kept": return #"{"kept":\#(kept(set))}"#
        case "list_projects": return recorded("list_projects", in: set)
        case "harness_list": return recorded("harness_list", in: set)
        case "get_settings": return recorded("get_settings", in: set)
        case "list_history": return recorded("list_history", in: set)
        case "history_rollup": return recorded("history_rollup", in: set)
        case "commons_credit_summary": return recorded("commons_credit_summary", in: set)
        case "tool_destinations": return recorded("tool_destinations", in: set)
        case "inference_calls": return recorded("inference_calls", in: set)
        case "approve": return approved
        case "keep": return recordedShared("keep")
        case "undo_keep": return recordedShared("undo_keep")
        case "set_project_mode": return recordedShared("set_project_mode")
        // Hand-written, see above: `readable` needs a live IronWire proxy.
        case "inference_activity": return inferenceActivity(set)
        // Network methods (C3, #1187): hand-written, see above.
        case "inference_summary": return inferenceSummary(set)
        case "inference_call_proof": return proofDetail(set)
        case "model_spend": return modelSpend(set)
        case "private_ai": return privateAI(set)
        case "mission_catalogue": return missionCatalogue
        case "invite_lookup": return inviteLookup
        case "account_session_status": return accountState(set)
        case "activity_missions_catalogue":
            guard set != .unknownCounts else { return nil }
            return activityMissionsCatalogue
        // Insights feed T: hand-written, see `modelAnswers(_:)`.
        case "insights_model_answers": return modelAnswers(set)
        // Gateway Chat: 3-tier catalog and grouped sample threads.
        case "chat_list_models": return chatModels(set)
        case "chat_list_threads": return chatThreads(set)
        default: return nil
        }
    }

    /// The PROVISIONAL shapes the Inference and Missions screens still read
    /// through `inferenceSummary()` and `missionCatalogue()`. The wire's own
    /// replies for those methods are in `reply(_:in:)`.
    static func provisional(_ method: String, in set: Sample) -> String? {
        switch method {
        case "inference_summary": return provisionalInferenceSummary(set)
        case "mission_catalogue": return provisionalMissionCatalogue
        default: return nil
        }
    }

    // MARK: - approve, keep, undo_keep, set_project_mode (recorded once: K2)

    /// One entry approved against the real daemon, in `k2_sample_recorder`'s
    /// `normal_day` build: what the real redaction pipeline found, nothing
    /// skipped. `SampleDaemonData.reply` never reads `set` for this method,
    /// so one recording covers every sample set.
    static let approved: String = recordedShared("approve")

    /// A folder approve: a group call always carries `excluded_held`. Kept
    /// hand-written, unlike the single-entry `approved` above -- its shape
    /// is fixed, but its *values* (`approved`, `excludedHeld`) are exactly
    /// the caller's own count of what this folder held back, not something
    /// a single recording could stand in for.
    static func approvedGroup(approvedIds: [String], excludedHeld: Int) -> String {
        let approved = approvedIds.count
        let ids = approvedIds.map { "\"\($0)\"" }.joined(separator: ",")
        let holdUntil = approved > 0 ? #""2026-09-30T09:20:10Z""# : "null"
        return #"{"approved":\#(approved),"hold_secs":10,"hold_until":\#(holdUntil),"flagged":0,"redactions":{},"skipped":[],"excluded_held":\#(excludedHeld),"approved_ids":[\#(ids)]}"#
    }

    /// The daemon's OK-but-skipped answer for a single entry it did not act
    /// on. Hand-written like `approvedGroup`, for the same reason: the
    /// entry id is the caller's own.
    static func approveSkipped(entryId: String, reason: String) -> String {
        #"{"approved":0,"hold_secs":10,"hold_until":null,"flagged":0,"redactions":{},"skipped":[{"entry_id":"\#(entryId)","reason_label":"\#(reason)"}]}"#
    }

    // MARK: - Recorded replies (K2 of #1173)

    /// `list_pending`'s bare `pending` array, read back out of the recorded
    /// `{"pending":[...]}` file. `reply`'s own `list_pending` case re-wraps
    /// it under that same key; `SampleDaemonClient.events()` needs the array
    /// on its own, for a snapshot event's `data.pending`.
    static func pending(_ set: Sample) -> String {
        recordedArray("list_pending", key: "pending", in: set)
    }

    /// `list_kept`'s bare `kept` array -- see `pending(_:)`.
    static func kept(_ set: Sample) -> String {
        recordedArray("list_kept", key: "kept", in: set)
    }

    private static func recorded(_ method: String, in set: Sample) -> String {
        recordedFile(method, directory: directory(for: set))
    }

    private static func recordedShared(_ method: String) -> String {
        recordedFile(method, directory: "shared")
    }

    /// `coreDown` never reaches here: `SampleDaemonClient.json(for:)` answers
    /// `nil` for it before calling `reply`, by construction. It folds to
    /// `empty`'s files only so this switch can stay exhaustive.
    private static func directory(for set: Sample) -> String {
        switch set {
        case .empty, .coreDown: return "empty"
        case .normalDay: return "normalDay"
        case .busyQueue: return "busyQueue"
        case .unknownCounts: return "unknownCounts"
        case .heldSessions: return "heldSessions"
        case .armedFolder: return "armedFolder"
        }
    }

    private static func recordedArray(_ method: String, key: String, in set: Sample) -> String {
        let full = recorded(method, in: set)
        guard
            let data = full.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let array = object[key],
            let arrayData = try? JSONSerialization.data(withJSONObject: array)
        else {
            fatalError("K2 recording malformed: \(method)/\(key) in \(set)")
        }
        return String(decoding: arrayData, as: UTF8.self)
    }

    /// The raw text of one K2 recording,
    /// `RecordedSamples/<directory>/<method>.json`, bundled as a `TCShellCore`
    /// resource (`Package.swift`) and read through `Bundle.module`.
    private static func recordedFile(_ method: String, directory: String) -> String {
        guard
            let url = Bundle.module.url(
                forResource: method, withExtension: "json",
                subdirectory: "RecordedSamples/\(directory)"),
            let text = try? String(contentsOf: url, encoding: .utf8)
        else {
            fatalError("K2 recording missing: RecordedSamples/\(directory)/\(method).json -- re-record with " +
                "`cargo test -p trace-commons-contributor --test k2_sample_recorder -- --ignored record_samples_to_disk`")
        }
        return text
    }

    // MARK: - preview, preview_unsure_spans
    //
    // Per-entry templates, not a fixed shape: a card is built from whatever
    // entry a caller names, so there is nothing here a single recording
    // could replace. Both stay hand-written.

    /// The daemon's preview card (`preview_card_value`) for one sample
    /// entry: a title and counts that agree with the entry's scrub fields.
    /// A card is a scrub, not a build, so it has no `envelope_digest`, no
    /// `redactions_distinct` and no `subagent_count`. `preview` adds the
    /// entry; a scheduled card does not.
    static func previewCard(for entry: DaemonData.QueueEntry, withEntry: Bool) -> String {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let entryJSON = (try? String(decoding: encoder.encode(entry), as: UTF8.self)) ?? "null"
        let marks = entry.marks ?? 4
        let content = entry.contentMarks ?? 2
        let unsure = entry.unsureSpans ?? 0
        let reasons = (entry.secondLook ?? []).map { "\"\($0)\"" }.joined(separator: ",")
        let titles = [
            "Flaky retry test, upload pass",
            "History endpoint pagination",
            "Watcher re-reads unchanged files",
            "Settings validation refactor",
        ]
        let title = titles[entry.entryId.unicodeScalars.reduce(0) { $0 + Int($1.value) } % titles.count]
        let entryField = withEntry ? #""entry":\#(entryJSON),"# : ""
        return #"{\#(entryField)"title":"\#(title)","would_send_bytes":\#((entry.sizeBytes ?? 40000) + 2545),"raw_session_bytes":\#(entry.sizeBytes ?? 40000),"event_count":\#((entry.userTurns ?? 3) * 6),"opening_prompt":"\#(title)","redactions":{"local_path":\#(marks - content),"email":\#(content)},"pii_labels_present":["email"],"consent_scopes":["debugging_evaluation"],"residual_risk":"pattern-based","input_fingerprint":"sha256:sample-input","enrolled":true,"subagents_dropped":\#(entry.subagentsDropped ?? 0),"scrub":"scrubbed","marks":\#(marks),"content_marks":\#(content),"unsure_spans":\#(unsure),"second_look":[\#(reasons)]}"#
    }

    static func unsureSpans(entryId: String, bodyDigest: String) -> String {
        #"{"entry_id":"\#(entryId)","body_digest":"\#(bodyDigest)","envelope_digest":"sha256:sample-envelope","span_count":2,"spans":[{"label":"looks-like-email","byte_offset":1408,"byte_len":11},{"label":"looks-like-phone","byte_offset":2210,"byte_len":12}],"spans_truncated":false}"#
    }

    // MARK: - inference_activity: hand-written, against the clock

    /// Six four-hour steps ending at `now`, shaped as `activity_steps`
    /// builds them (`daemon/inference_map.rs`), for the two sets with a
    /// readable calls page; every other set's ledger has not answered.
    static func inferenceActivity(_ set: Sample, now: Date = Date()) -> String {
        let counts: [(calls: Int, verified: Int)]
        switch set {
        case .normalDay:
            counts = [(2, 2), (1, 1), (13, 11), (19, 17), (9, 7), (16, 14)]
        case .busyQueue:
            counts = [(13, 11), (5, 4), (27, 22), (40, 36), (32, 27), (41, 35)]
        default:
            return #"{"_sample":"hand-written","readable":false,"window_hours":24,"step_hours":4,"steps":[]}"#
        }
        let formatter = ISO8601DateFormatter()
        let first = now.addingTimeInterval(-24 * 3600)
        let steps = counts.enumerated().map { index, step in
            let start = formatter.string(from: first.addingTimeInterval(Double(index) * 4 * 3600))
            return #"{"start":"\#(start)","calls":\#(step.calls),"verified":\#(step.verified)}"#
        }
        return #"{"_sample":"hand-written","readable":true,"window_hours":24,"step_hours":4,"steps":[\#(steps.joined(separator: ","))]}"#
    }

    // MARK: - Network methods (C3, #1187): hand-written, marked per reply

    static func inferenceSummary(_ set: Sample) -> String {
        guard set == .normalDay || set == .busyQueue else {
            return #"{"_sample":"hand-written","readable":false,"window_hours":24,"observed_at":null,"summary":null}"#
        }
        // SAMPLE: registry-priced cost is incomplete and never billed spend.
        return #"{"_sample":"hand-written","readable":true,"window_hours":24,"observed_at":"2026-10-01T00:00:00Z","summary":{"enabled":true,"receipts":true,"since":"2026-09-30T00:00:00Z","groups":[{"group_id":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","model":"example-model","backend":"nearai","route":"routed","work_kind":null,"calls":3,"priced_calls":2,"cost_usd":0.02,"proof":{"verified":1,"gateway_only":0,"unattested":0,"pending":1,"unavailable":0,"failed":1,"outside":0,"unrecorded":0}},{"group_id":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","model":"example-model","backend":"sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","route":"outside","work_kind":null,"calls":1,"priced_calls":1,"cost_usd":0.01,"proof":{"verified":0,"gateway_only":0,"unattested":0,"pending":0,"unavailable":0,"failed":0,"outside":1,"unrecorded":0}}],"routed":{"calls":3,"priced_calls":2,"cost_usd":0.02,"proof":{"verified":1,"gateway_only":0,"unattested":0,"pending":1,"unavailable":0,"failed":1,"outside":0,"unrecorded":0}},"outside":{"calls":1,"priced_calls":1,"cost_usd":0.01,"proof":{"verified":0,"gateway_only":0,"unattested":0,"pending":0,"unavailable":0,"failed":0,"outside":1,"unrecorded":0}},"unknown":{"calls":0,"priced_calls":0,"cost_usd":0.0,"proof":{"verified":0,"gateway_only":0,"unattested":0,"pending":0,"unavailable":0,"failed":0,"outside":0,"unrecorded":0}}}}"#
    }

    static func proofDetail(_ set: Sample) -> String {
        set == .normalDay || set == .busyQueue
            ? #"{"_sample":"hand-written","call_id":414,"proof":"verified","checked_at":null,"checks":null,"readable":true,"found":true}"#
            : #"{"_sample":"hand-written","call_id":414,"proof":"unrecorded","checked_at":null,"checks":null,"readable":false,"found":false}"#
    }

    static func modelSpend(_ set: Sample) -> String {
        // SAMPLE: default previews have no authoritative organization billing recording.
        #"{"_sample":"hand-written","known":false,"since":null,"models":[],"reason_label":"billed-model-spend-unavailable"}"#
    }

    static func privateAI(_ set: Sample) -> String {
        if set == .unknownCounts {
            return #"{"_sample":"hand-written","on":null,"state":null,"port":null,"disclosure":"SAMPLE: exposure disclosure from the Rust core"}"#
        }
        let on = set == .normalDay || set == .busyQueue
        return #"{"_sample":"hand-written","on":\#(on),"state":"\#(on ? "running" : "off")","port":\#(on ? "3128" : "null"),"disclosure":"SAMPLE: exposure disclosure from the Rust core"}"#
    }

    // SAMPLE: public skill-evaluation catalogue, no daily assignments or credits.
    static let missionCatalogue =
        #"{"_sample":"hand-written","kind":"skill_evaluation","disclosure":"SAMPLE: catalogue consent disclosure from the Rust core","catalogue":{"schema_version":1,"entries":[{"mission_id":"00000000-0000-4000-8000-000000000001","program_id":"00000000-0000-4000-8000-000000000002","package_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","offer_version_hash":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","task_preview":"SAMPLE: evaluate a reviewed skill package against its controls.","published_at":"2026-10-01T00:00:00Z"}],"next_cursor":null}}"#

    static let inviteLookup =
        #"{"_sample":"hand-written","valid":true,"issuer_display_name":"SAMPLE Pilot","credit_range":{"min":1,"max":5,"unit":"points_per_accepted_trace"}}"#

    static func accountState(_ set: Sample) -> String {
        switch set {
        case .empty:
            return #"{"_sample":"hand-written","state":"known","signed_in":false,"account_id":null,"expires_at":null}"#
        case .unknownCounts:
            return #"{"_sample":"hand-written","state":"unknown","signed_in":null,"account_id":null,"expires_at":null}"#
        default:
            return #"{"_sample":"hand-written","state":"known","signed_in":true,"account_id":"00000000-0000-4000-8000-000000000003","expires_at":"2026-10-02T00:00:00Z"}"#
        }
    }

    static let activityMissionsCatalogue =
        #"{"_sample":"hand-written","catalogue":{"schema_version":1,"kind":"trace_activity","state":"unconfigured","policy_sha256":null,"policy":null,"rewards_enabled":false,"credit_points_pending":null,"credit_condition":"mission_credit_ledger_unavailable"},"disclosure":"SAMPLE: activity mission consent disclosure from the Rust core"}"#

    // MARK: - Insights feed T: hand-written, marked per reply

    /// `insights_model_answers` in the shape the daemon serves
    /// (`daemon/insights_model_answers.rs`; its recorded answer is
    /// `tests/fixtures/insights-analytics/insights_model_answers.json`). A
    /// temp store holds too few traces to answer a row, so the answered
    /// rows are written by hand: every state but `not_priced` on one card,
    /// both bases, a NEAR AI charge beside the API-price figure, the
    /// person's kept shares on two rejection rows, and traces left out. Off for a fresh install, unreadable where counts are
    /// unknown. SAMPLE labels and figures, never a pilot observation.
    static func modelAnswers(_ set: Sample) -> String {
        switch set {
        case .normalDay, .busyQueue:
            return modelAnswersSample
        case .unknownCounts:
            return #"{"_sample":"hand-written","enabled":true,"feed":"counter_pass","readable":false,"reason":"store_unreadable"}"#
        default:
            return #"{"_sample":"hand-written","enabled":false,"feed":"counter_pass"}"#
        }
    }

    static let modelAnswersSample = #"""
        {"_sample":"hand-written","enabled":true,"feed":"counter_pass","readable":true,\#
        "updated_at":"2026-10-21T09:12:00+00:00","window_start":"2026-07-22T09:12:30+00:00",\#
        "window_end":"2026-10-21T09:12:30+00:00",\#
        "pricing":{"basis":"api_list","tables":[{"table_id":"sha256:sample-anthropic-table","version":1}]},\#
        "rows":[\#
        {"question":"bug_fix_rejected","state":"answered","basis":"undone","edit_mode":null,\#
        "leader":{"label":"claude-opus-4-7","sessions":31,"edits":412,"figure":{"kind":"rate_permille","value":42},\#
        "interrupts_per_session_permille":180,"near_ai_charge":null,\#
        "kept":{"labelled":10,"kept":7,"partly_kept":2,"thrown_away":1,"kept_permille":700}},\#
        "next":{"label":"claude-sonnet-4-6","sessions":14,"edits":160,"figure":{"kind":"rate_permille","value":91},\#
        "interrupts_per_session_permille":360,"near_ai_charge":null,\#
        "kept":{"labelled":4,"kept":2,"partly_kept":0,"thrown_away":2,"kept_permille":500}},\#
        "sessions_by_model":[["claude-opus-4-7",31],["claude-sonnet-4-6",14],["gpt-5.3-codex",3]],\#
        "left_out":{"unknown_facts":2,"automated":4,"delegated":1,"capped":0,"routed":0,"reviewer":0,\#
        "no_majority":1,"unpriced":0,"too_few_sessions":0,"too_few_edits":3,"mix_too_different":0},\#
        "near_ai_charge":null,"kept_by_model":[\#
        ["claude-opus-4-7",{"labelled":10,"kept":7,"partly_kept":2,"thrown_away":1,"kept_permille":700}],\#
        ["claude-sonnet-4-6",{"labelled":4,"kept":2,"partly_kept":0,"thrown_away":2,"kept_permille":500}]]},\#
        {"question":"refactor_rejected","state":"no_clear_difference","basis":"undone","edit_mode":null,\#
        "leader":{"label":"claude-opus-4-7","sessions":9,"edits":120,"figure":{"kind":"rate_permille","value":30},\#
        "interrupts_per_session_permille":110,"near_ai_charge":null},\#
        "next":{"label":"claude-sonnet-4-6","sessions":7,"edits":64,"figure":{"kind":"rate_permille","value":38},\#
        "interrupts_per_session_permille":290,"near_ai_charge":null},\#
        "sessions_by_model":[["claude-opus-4-7",9],["claude-sonnet-4-6",7]],\#
        "left_out":{"unknown_facts":2,"automated":4,"delegated":0,"capped":0,"routed":0,"reviewer":0,\#
        "no_majority":0,"unpriced":0,"too_few_edits":0,"mix_too_different":0},"near_ai_charge":null},\#
        {"question":"tests_rejected","state":"not_enough_sessions","basis":null,"edit_mode":null,\#
        "leader":null,"next":null,"sessions_by_model":[["claude-opus-4-7",4],["gpt-5.3-codex",1]],\#
        "left_out":{"unknown_facts":2,"automated":4,"delegated":0,"capped":0,"routed":0,"reviewer":0,\#
        "no_majority":0,"unpriced":0,"too_few_edits":0,"mix_too_different":0},"near_ai_charge":null,\#
        "kept_by_model":[["claude-opus-4-7",{"labelled":1,"kept":1,"partly_kept":0,"thrown_away":0,\#
        "kept_permille":1000}]]},\#
        {"question":"docs_cost","state":"answered","basis":null,"edit_mode":null,\#
        "leader":{"label":"claude-sonnet-4-6","sessions":6,"edits":18,"figure":{"kind":"usd_micros","value":41200},\#
        "interrupts_per_session_permille":0,"near_ai_charge":{"basis":"near_ai_ledger",\#
        "median":{"kind":"usd_micros","value":25000},"routed_sessions":3,"charge_unknown":1}},\#
        "next":{"label":"claude-opus-4-7","sessions":5,"edits":11,"figure":{"kind":"usd_micros","value":186500},\#
        "interrupts_per_session_permille":200,"near_ai_charge":null},\#
        "sessions_by_model":[["claude-sonnet-4-6",9],["claude-opus-4-7",5]],\#
        "left_out":{"unknown_facts":2,"automated":4,"delegated":0,"capped":0,"routed":3,"reviewer":0,\#
        "no_majority":0,"unpriced":1,"too_few_edits":0,"mix_too_different":0},\#
        "near_ai_charge":{"basis":"near_ai_ledger","median":{"kind":"usd_micros","value":25000},\#
        "routed_sessions":3,"charge_unknown":1}},\#
        {"question":"rejected_across_tasks","state":"answered","basis":"rejected","edit_mode":null,\#
        "leader":{"label":"claude-opus-4-7","sessions":44,"edits":596,"figure":{"kind":"rate_permille","value":51},\#
        "interrupts_per_session_permille":160,"near_ai_charge":null},\#
        "next":{"label":"claude-sonnet-4-6","sessions":23,"edits":242,"figure":{"kind":"rate_permille","value":87},\#
        "interrupts_per_session_permille":310,"near_ai_charge":null},\#
        "sessions_by_model":[["claude-opus-4-7",44],["claude-sonnet-4-6",23],["gpt-5.3-codex",4]],\#
        "left_out":{"unknown_facts":2,"automated":4,"delegated":1,"capped":1,"routed":0,"reviewer":1,\#
        "no_majority":1,"unpriced":0,"too_few_edits":0,"mix_too_different":4},"near_ai_charge":null},\#
        {"question":"finish_time","state":"answered","basis":null,"edit_mode":"not_prompting",\#
        "leader":{"label":"claude-sonnet-4-6","sessions":12,"edits":96,\#
        "figure":{"kind":"finish_time","median_active_secs":312,"median_user_turns":3},\#
        "interrupts_per_session_permille":null,"near_ai_charge":null},\#
        "next":{"label":"claude-opus-4-7","sessions":19,"edits":233,\#
        "figure":{"kind":"finish_time","median_active_secs":498,"median_user_turns":4},\#
        "interrupts_per_session_permille":null,"near_ai_charge":null},\#
        "sessions_by_model":[["claude-sonnet-4-6",21],["claude-opus-4-7",38]],\#
        "left_out":{"unknown_facts":5,"automated":4,"delegated":0,"capped":1,"routed":0,"reviewer":1,\#
        "no_majority":1,"unpriced":0,"too_few_edits":0,"mix_too_different":0},"near_ai_charge":null}]}
        """#

    // MARK: - PROVISIONAL shapes the screens still read (no source)

    static func provisionalInferenceSummary(_ set: Sample) -> String {
        guard set == .normalDay || set == .busyQueue else {
            return #"{"_sample":"no source yet","readable":false,"window_hours":24,"models":[]}"#
        }
        return #"{"_sample":"no source yet","readable":true,"window_hours":24,"models":[{"model":"zai-org/GLM-4.6","family":"anthropic","calls":9,"priced_micros":61200,"proof_counts":{"verified":7,"pending":1,"failed":1}},{"model":"Qwen/Qwen3.6-27B-FP8","family":"openai","calls":3,"priced_micros":36900,"proof_counts":{"gateway_only":3}}]}"#
    }

    static let provisionalMissionCatalogue =
        #"{"_sample":"no source yet","fetched_at":"2026-09-30T06:00:00Z","posture":{"settlement":"disabled","graded":false,"explanation":"Sample settlement explanation, supplied by the commons"},"missions":[{"id":"mission-sample-1","title":"Debug a failing test","summary":"Failing test found, then fixed","credit_range":{"min":5,"max":20,"unit":"points"}},{"id":"mission-sample-2","title":"Review a pull request","summary":null,"credit_range":null}]}"#

    // MARK: - Gateway Chat: 3-tier catalog, grouped threads & receipts (§3.3)

    static let sampleChatThreadTeeId = "00000000-0000-4000-8000-000000000101"
    static let sampleChatThreadIncognitoId = "00000000-0000-4000-8000-000000000102"
    static let sampleChatMessageTeeId = "00000000-0000-4000-8000-000000000202"
    static let sampleChatMessageIncognitoId = "00000000-0000-4000-8000-000000000204"

    static func chatModels(_ set: Sample) -> String {
        #"{"_sample":"hand-written","models":[{"id":"Qwen/Qwen3.8-27B","name":"Qwen 3.8 27B","tier":"near_ai","context_length":131072,"max_output_length":16384},{"id":"z-ai/glm-5.3","name":"GLM 5.3","tier":"near_ai","context_length":131072,"max_output_length":16384},{"id":"moonshotai/kimi-k3","name":"Kimi K3","tier":"external","context_length":131072,"max_output_length":16384},{"id":"openai/gpt-6-sol","name":"GPT-6 Sol","tier":"incognito","context_length":200000,"max_output_length":32768}],"default":"Qwen/Qwen3.8-27B","tier_order":["near_ai","external","incognito"],"favorites":["Qwen/Qwen3.8-27B"]}"#
    }

    static func chatThreads(_ set: Sample, now: Date = Date()) -> String {
        guard set != .empty else {
            return #"{"_sample":"hand-written","threads":[],"next_cursor":null}"#
        }
        let formatter = ISO8601DateFormatter()
        let today = formatter.string(from: now.addingTimeInterval(-600))
        let yesterday = formatter.string(from: now.addingTimeInterval(-90_000))
        return #"{"_sample":"hand-written","threads":[{"id":"\#(sampleChatThreadTeeId)","title":"Audit webhook idempotency handler","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","pinned":true,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"\#(today)","updated_at":"\#(today)","last_proof":"verified"},{"id":"\#(sampleChatThreadIncognitoId)","title":"Compare SQLite WAL checkpoint modes","model_id":"openai/gpt-6-sol","tier":"incognito","pinned":false,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"\#(yesterday)","updated_at":"\#(yesterday)","last_proof":"gateway_only"}],"next_cursor":null}"#
    }

    static func chatThreadDetail(_ threadId: String, in set: Sample, now: Date = Date()) -> String? {
        guard set != .empty else { return nil }
        let formatter = ISO8601DateFormatter()
        let today = formatter.string(from: now.addingTimeInterval(-600))
        let yesterday = formatter.string(from: now.addingTimeInterval(-90_000))
        switch threadId {
        case sampleChatThreadTeeId:
            return #"{"_sample":"hand-written","thread":{"id":"\#(sampleChatThreadTeeId)","title":"Audit webhook idempotency handler","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","pinned":true,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"\#(today)","updated_at":"\#(today)","last_proof":"verified"},"messages":[{"id":"00000000-0000-4000-8000-000000000201","seq":1,"role":"user","content":"Check webhook_handler.rs for idempotency race conditions.","model_id":null,"tier":null,"status":"complete","error_label":null,"created_at":"\#(today)","attachments":[{"id":"00000000-0000-4000-8000-000000000301","display_name":"webhook_handler.rs","media_type":"text/plain","byte_len":1420,"content_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}],"receipt_summary":null},{"id":"\#(sampleChatMessageTeeId)","seq":2,"role":"assistant","content":"Insert the idempotency key inside the same transaction using INSERT OR IGNORE:\n\n```rust\nlet inserted = tx.execute(\n    'INSERT OR IGNORE INTO processed_events (id) VALUES (?1)',\n    [event_id],\n)?;\nif inserted == 0 {\n    return Ok(());\n}\n```","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","status":"complete","error_label":null,"created_at":"\#(today)","attachments":[],"receipt_summary":{"proof":"verified","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","priced_micros":1840,"input_tokens":412,"output_tokens":136}}]}"#
        case sampleChatThreadIncognitoId:
            return #"{"_sample":"hand-written","thread":{"id":"\#(sampleChatThreadIncognitoId)","title":"Compare SQLite WAL checkpoint modes","model_id":"openai/gpt-6-sol","tier":"incognito","pinned":false,"collect_trace":false,"temporary":false,"message_count":2,"created_at":"\#(yesterday)","updated_at":"\#(yesterday)","last_proof":"gateway_only"},"messages":[{"id":"00000000-0000-4000-8000-000000000203","seq":1,"role":"user","content":"Summarize PASSIVE versus TRUNCATE checkpoints in SQLite WAL.","model_id":null,"tier":null,"status":"complete","error_label":null,"created_at":"\#(yesterday)","attachments":[],"receipt_summary":null},{"id":"\#(sampleChatMessageIncognitoId)","seq":2,"role":"assistant","content":"PASSIVE checkpoints frames without blocking readers; TRUNCATE waits for readers and resets the WAL file to zero bytes.","model_id":"openai/gpt-6-sol","tier":"incognito","status":"complete","error_label":null,"created_at":"\#(yesterday)","attachments":[],"receipt_summary":{"proof":"gateway_only","model_id":"openai/gpt-6-sol","tier":"incognito","priced_micros":2400,"input_tokens":84,"output_tokens":38}}]}"#
        default:
            return nil
        }
    }

    static func chatReceipt(_ messageId: String, in set: Sample, now: Date = Date()) -> String {
        guard set != .empty else {
            return #"{"_sample":"hand-written","found":false,"receipt":null}"#
        }
        let formatter = ISO8601DateFormatter()
        let today = formatter.string(from: now.addingTimeInterval(-595))
        switch messageId {
        case sampleChatMessageTeeId:
            return #"{"_sample":"hand-written","found":true,"receipt":{"message_id":"\#(sampleChatMessageTeeId)","chat_id":"chatcmpl-sample-tee-01","ledger_row_id":281474976710657,"model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","proof":"verified","signature_kind":"provider_tee","signing_algo":"ed25519","signing_address":"0xSAMPLE0000000000000000000000000000000101","quote_sha256":"a9f3c1e8b4d2076f5123456789abcdef0123456789abcdef0123456789abcdef","mrtd":"4b8e2f0a19c7d361e804f2a5b6c7d8e9f0123456789abcdef0123456789abcd1","request_sha256":"1111111111111111111111111111111111111111111111111111111111111111","response_sha256":"2222222222222222222222222222222222222222222222222222222222222222","input_tokens":412,"output_tokens":136,"priced_micros":1840,"verified_at":"\#(today)"}}"#
        case sampleChatMessageIncognitoId:
            return #"{"_sample":"hand-written","found":true,"receipt":{"message_id":"\#(sampleChatMessageIncognitoId)","chat_id":"chatcmpl-sample-incog-02","ledger_row_id":281474976710658,"model_id":"openai/gpt-6-sol","tier":"incognito","proof":"gateway_only","signature_kind":"gateway","signing_algo":"ed25519","signing_address":"0xSAMPLE0000000000000000000000000000000102","quote_sha256":null,"mrtd":null,"request_sha256":"3333333333333333333333333333333333333333333333333333333333333333","response_sha256":"4444444444444444444444444444444444444444444444444444444444444444","input_tokens":84,"output_tokens":38,"priced_micros":2400,"verified_at":null}}"#
        default:
            return #"{"_sample":"hand-written","found":false,"receipt":null}"#
        }
    }
}
#endif
