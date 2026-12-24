#if DEBUG
import Foundation

/// C1 of #1173: a `DaemonDataClient` that needs no daemon, for building and
/// previewing screens. DEBUG ONLY: this file and `SampleDaemonData.swift`
/// compile to nothing in a Release build.
///
/// It serves recorded-shape JSON through the same decoders the live client
/// uses, so a screen that renders a sample renders the real reply. One
/// named set per state a screen must draw:
///
/// ```swift
/// MyScreen(data: SampleDaemonClient(.heldSessions))
/// ```
///
/// Writes (`keep`, `approve`, settings) answer with the daemon's reply
/// shape and change nothing: the sets are fixtures, not a simulator. The
/// one exception is the contribution override, which `status` reflects
/// until it is cleared, so the menu-bar pill can be driven end to end.
/// `emit(_:)` pushes an event to every open `events()` stream, so a preview
/// can show a live update.
public final class SampleDaemonClient: DaemonDataClient, @unchecked Sendable {
    public enum SampleSet: String, CaseIterable, Sendable {
        /// A fresh install: nothing found, nothing decided.
        case empty
        /// A few sessions waiting, some history, Private AI running.
        case normalDay
        /// Many sessions waiting across folders.
        case busyQueue
        /// Every call throws `DaemonDataError.unreachable`.
        case coreDown
        /// `decisions_owed` absent, and every other figure the daemon may
        /// not know reported as unknown.
        case unknownCounts
        /// Sessions held for `second-look-review-required` and `scrub-check-manual`.
        case heldSessions
        /// A folder armed from now: its new sessions go on their own and its
        /// backlog waits.
        case armedFolder
    }

    public let set: SampleSet
    private let paceChatChunk: @Sendable (UInt64) async -> Void
    private let lock = NSLock()
    private var continuations: [UUID: AsyncStream<DaemonDataEvent>.Continuation] = [:]

    public init(
        _ set: SampleSet,
        paceChatChunk: @escaping @Sendable (UInt64) async -> Void = { _ in
            try? await Task.sleep(for: .milliseconds(25))
        }
    ) {
        self.set = set
        self.paceChatChunk = paceChatChunk
    }

    /// The contribution override in force, as the daemon keeps it: the one
    /// piece of state a sample set holds, so the pill can be driven end to
    /// end (`set_contribution_override` / `clear_contribution_override`).
    private var contributionOverride: (mode: ProjectMode, since: String)?

    /// Every override write this client answered, as `method params`, in
    /// order, refusals included. Tests read it to prove what was (and was
    /// not) sent.
    public var overrideCalls: [String] { lock.withLock { recordedOverrideCalls } }
    private var recordedOverrideCalls: [String] = []

    /// Replies a test put in place of the recorded ones, by method.
    private var replacedReplies: [String: String] = [:]

    /// Answers `method` with `json` from now on, in place of the recorded
    /// reply, so a test can show the daemon changing what it sends (a
    /// ledger feed turned off). A test seam: no screen calls it.
    public func replaceReply(_ method: String, with json: String) {
        lock.withLock { replacedReplies[method] = json }
    }

    /// The raw JSON this set answers `method` with: the IPC `result`
    /// object, or `nil` for a set where the core is down. `status` carries
    /// the override in force, as the daemon's `status_value` does.
    public func json(for method: String) -> String? {
        guard set != .coreDown else { return nil }
        let replaced = lock.withLock { replacedReplies[method] }
        guard let reply = replaced ?? SampleDaemonData.reply(method, in: set) else { return nil }
        guard method == "status" else { return reply }
        lock.lock()
        let active = contributionOverride
        lock.unlock()
        guard let active else { return reply }
        return statusWithOverride(reply, mode: active.mode, since: active.since)
    }

    /// The recorded `status` with the override's three fields, as the
    /// daemon sets them: `contribution_override: {mode, since}`, the roll-up
    /// is the override's mode, and partial is true only for Automatic
    /// beside a folder set to Never. (The daemon also counts the unresolved
    /// bucket; no sample set queues a session there.)
    private func statusWithOverride(_ status: String, mode: ProjectMode, since: String) -> String {
        guard var object = (try? JSONSerialization.jsonObject(with: Data(status.utf8))) as? [String: Any] else {
            return status
        }
        object["contribution_override"] = ["mode": mode.rawValue, "since": since]
        object["contribution_mode"] = mode.rawValue
        object["contribution_mode_partial"] = mode == .autoUpload && hasNeverFolder()
        guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]) else {
            return status
        }
        return String(decoding: data, as: UTF8.self)
    }

    private func hasNeverFolder() -> Bool {
        guard let json = SampleDaemonData.reply("list_projects", in: set),
            let object = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any],
            let rows = object["projects"] as? [[String: Any]]
        else { return false }
        return rows.contains { (($0["folder_mode"] ?? $0["mode"]) as? String) == ProjectMode.ignore.rawValue }
    }

    private func serve<T: Decodable>(_ method: String, as type: T.Type) throws -> T {
        guard let json = json(for: method) else { throw DaemonDataError.unreachable }
        return try decode(json, method: method, as: T.self)
    }

    private func decode<T: Decodable>(_ json: String, method: String, as type: T.Type) throws -> T {
        do {
            return try DaemonDataDecoding.decoder().decode(T.self, from: Data(json.utf8))
        } catch {
            throw DaemonDataError.undecodable(method: method, from: error)
        }
    }

    /// Every pending and kept entry in this set.
    private func allEntries() throws -> [DaemonData.QueueEntry] {
        try serve("list_pending", as: DaemonData.PendingList.self).pending
            + serve("list_kept", as: DaemonData.KeptList.self).kept
    }

    /// The card `preview` and a ready `preview_request` share, as the
    /// daemon's `preview_card_value` does. Only `preview` adds the entry.
    private func summary(for entryId: String, method: String, withEntry: Bool) throws -> DaemonData.PreviewSummary {
        guard let entry = try allEntries().first(where: { $0.entryId == entryId }) else {
            throw DaemonDataError.daemon(code: "bad_params", message: "unknown-entry-id")
        }
        let json = SampleDaemonData.previewCard(for: entry, withEntry: withEntry)
        return try decode(json, method: method, as: DaemonData.PreviewSummary.self)
    }

    // MARK: Status and the queue

    public func status() async throws -> DaemonData.Status {
        try serve("status", as: DaemonData.Status.self)
    }

    public func listPending(
        projectId: String?, filter: DaemonData.PendingFilter?, order: DaemonData.PendingOrder?
    ) async throws -> [DaemonData.QueueEntry] {
        var all = try serve("list_pending", as: DaemonData.PendingList.self).pending
        if filter == .idleSessions {
            // The recorded replies do not say which entries are idle; the
            // set's own `idle_sessions.count` waiting entries stand in, so a
            // preview of the filtered list shows as many rows as the card
            // named. A fixture, not the daemon's rule.
            let idle = try serve("status", as: DaemonData.Status.self).idleSessions?.count ?? 0
            all = Array(all.filter { $0.state == "pending" && !$0.heldForReview }.prefix(idle))
        }
        if order == .suggested {
            // Mission fit first, as the daemon sorts; ties keep queue order.
            all = all.enumerated().sorted { a, b in
                let (x, y) = (a.element.missionFit ?? 0, b.element.missionFit ?? 0)
                return x != y ? x > y : a.offset < b.offset
            }.map(\.element)
        }
        guard let projectId else { return all }
        // The daemon knows a project from its policy (the `list_projects`
        // rows) and from the queue; anything else it refuses, as here.
        let known = Set(try serve("list_projects", as: DaemonData.ProjectList.self).projects.map(\.projectId))
            .union(try allEntries().map(\.projectId))
        guard known.contains(projectId) else {
            throw DaemonDataError.daemon(code: "bad_params", message: "project-id-unrecognized")
        }
        return all.filter { $0.projectId == projectId }
    }

    // MARK: Nudges

    /// Every nudge write this client answered, as `method params`, in
    /// order. The sets are fixtures: none of them changes a reply.
    public var nudgeCalls: [String] { lock.withLock { recordedNudgeCalls } }
    private var recordedNudgeCalls: [String] = []

    private func recordNudge(_ call: String) throws {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        lock.withLock { recordedNudgeCalls.append(call) }
    }

    public func nudgeOpened(_ kind: NudgeSurface.Kind) async throws {
        try recordNudge("nudge_opened \(kind.rawValue)")
    }

    public func nudgeDecline(_ kind: NudgeSurface.Kind) async throws {
        guard kind != .verdictsLanded else {
            throw DaemonDataError.daemon(code: "bad_params", message: "nudge-kind-not-declinable")
        }
        try recordNudge("nudge_decline \(kind.rawValue)")
    }

    public func setSuggestionsEnabled(_ on: Bool) async throws {
        try recordNudge("set_suggestions_enabled \(on)")
    }

    public func setMenuBarMarkEnabled(_ on: Bool) async throws {
        try recordNudge("set_menu_bar_mark_enabled \(on)")
    }

    public func setNotificationsEnabled(_ on: Bool) async throws {
        try recordNudge("set_notifications_enabled \(on)")
    }

    public func setSettlementEstimateEnabled(_ on: Bool) async throws {
        try recordNudge("set_settings settlement_estimate_enabled \(on)")
    }

    public func setNotifyKind(_ kind: String, on: Bool) async throws {
        try recordNudge("set_notify_kind \(kind) \(on)")
    }

    public func dismissNotifyOffer(kind: String) async throws {
        guard let key = NudgeSettings.offerMarker(kind: kind) else { throw NudgeSettings.noOfferForKind }
        try recordNudge("set_settings \(key) false")
    }

    public func listKept() async throws -> [DaemonData.QueueEntry] {
        try serve("list_kept", as: DaemonData.KeptList.self).kept
    }

    // MARK: Previews

    /// Every sample preview is already built: `ready`, from cache, so no
    /// `previewReady` event follows (as the daemon does for a cached one).
    public func requestPreview(entryId: String) async throws -> DaemonData.PreviewRequestOutcome {
        PreviewRequestResult(
            entryID: entryId, state: .ready, summary: try summary(for: entryId, method: "preview_request", withEntry: false))
    }

    public func setVisiblePreviews(entryIds: [String]) async throws -> Int {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        return entryIds.count
    }

    /// Nothing is ever scheduled, so there is never anything to drop.
    public func cancelPreview(entryId: String) async throws -> DaemonData.PreviewCancelResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        return DaemonData.PreviewCancelResult(entryId: entryId, dropped: false)
    }

    public func preview(entryId: String) async throws -> DaemonData.PreviewSummary {
        try summary(for: entryId, method: "preview", withEntry: true)
    }

    public func previewUnsureSpans(entryId: String, bodyDigest: String) async throws -> DaemonData.UnsureSpans {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let json = SampleDaemonData.unsureSpans(entryId: entryId, bodyDigest: bodyDigest)
        return try decode(json, method: "preview_unsure_spans", as: DaemonData.UnsureSpans.self)
    }

    // MARK: Queue actions

    /// Approves a pending entry of this set. A kept entry answers the way
    /// the daemon answers an entry it holds but cannot act on: OK,
    /// `approved: 0`, and a `not-pending` skip, which `approve(entryId:)`
    /// throws as `notApproved`. An id this set never held is refused up
    /// front with `unknown-entry-id`, as the daemon refuses it.
    public func approve(entryId: String, verdict: ContributorVerdict?, correction: String?) async throws
        -> ApproveResponse
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        // The daemon's own checks, in its order: a correction needs a
        // `partly` or `failed` verdict.
        if let correction, !correction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
            verdict != .partly, verdict != .failed
        {
            throw DaemonDataError.daemon(code: "bad_params", message: "correction-needs-outcome")
        }
        guard try allEntries().contains(where: { $0.entryId == entryId }) else {
            throw DaemonDataError.daemon(code: "bad_params", message: "unknown-entry-id")
        }
        let pending = try serve("list_pending", as: DaemonData.PendingList.self).pending
        let json = pending.contains(where: { $0.entryId == entryId })
            ? SampleDaemonData.approved
            : SampleDaemonData.approveSkipped(entryId: entryId, reason: "not-pending")
        return try decode(json, method: "approve", as: ApproveResponse.self).requireApproved(entryId: entryId)
    }

    /// Nothing is ever held in a sample set, so an Undo is always refused
    /// the way the daemon refuses an entry that is not approved.
    public func cancel(entryId: String) async throws {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        throw DaemonDataError.daemon(code: "bad_params", message: "not-cancelable")
    }

    public func cancelFolder(projectId: String) async throws -> Int {
        _ = try await listPending(projectId: projectId)
        return 0
    }

    /// Nothing leaves a sample set, so everything asked for comes back.
    public func cancel(entryIds: [String], approvedAt: String? = nil) async throws -> DaemonData.CancelResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        return DaemonData.CancelResult(canceled: entryIds.count, sent: 0, message: nil)
    }

    /// Approves every pending entry of that folder in this set, except
    /// those held for a person (`heldForReview`), as the daemon's group
    /// selector does. A Manual Scrub check hold is approved with the rest.
    /// A `filter` narrows the folder as `listPending` does.
    public func approveFolder(
        projectId: String, verdict: ContributorVerdict?, filter: DaemonData.PendingFilter?
    ) async throws -> ApproveResponse {
        let pending = try await listPending(projectId: projectId, filter: filter, order: nil)
        let approved = pending.filter { !$0.heldForReview }.map(\.entryId)
        let json = SampleDaemonData.approvedGroup(
            approvedIds: approved, excludedHeld: pending.count - approved.count)
        return try decode(json, method: "approve", as: ApproveResponse.self)
    }

    public func keep(entryId: String) async throws -> DaemonData.KeepResult {
        try serve("keep", as: DaemonData.KeepResult.self)
    }

    public func undoKeep(entryId: String) async throws -> DaemonData.KeepResult {
        try serve("undo_keep", as: DaemonData.KeepResult.self)
    }

    public func dismiss(entryId: String) async throws {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
    }

    // MARK: Projects and tools

    public func listProjects() async throws -> DaemonData.ProjectList {
        try serve("list_projects", as: DaemonData.ProjectList.self)
    }

    public func setProjectMode(projectId: String, mode: ProjectMode, includeBacklog: Bool?) async throws
        -> DaemonData.ProjectModeResult
    {
        try serve("set_project_mode", as: DaemonData.ProjectModeResult.self)
    }

    /// Answers as `handle_set_contribution_override` does, in its order:
    /// Automatic without `confirm` is `bad_params` /
    /// `confirm-required`; without grant terms -- a set that is not
    /// enrolled (`status.logged_in` false: `empty`, whose store has no
    /// contributor configuration) -- it is `unavailable` /
    /// `arming-terms-unavailable`, and nothing changes; the override already
    /// in force answers `changed: false`. Nothing is ever returned to
    /// waiting, since no sample entry was approved unattended.
    public func setContributionOverride(mode: ProjectMode, confirm: Bool) async throws
        -> DaemonData.ContributionOverrideResult
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        record("set_contribution_override \(mode.rawValue)\(mode == .autoUpload && confirm ? " confirm" : "")")
        guard mode != .autoUpload || confirm else {
            throw DaemonDataError.daemon(code: "bad_params", message: "confirm-required")
        }
        if mode == .autoUpload, try serve("status", as: DaemonData.Status.self).loggedIn != true {
            throw DaemonDataError.daemon(code: "unavailable", message: "arming-terms-unavailable")
        }
        let (changed, since) = lock.withLock {
            let changed = contributionOverride?.mode != mode
            if changed {
                contributionOverride = (mode, ISO8601DateFormatter().string(from: Date()))
            }
            return (changed, contributionOverride?.since)
        }
        let value = #"{"mode":"\#(mode.rawValue)","since":"\#(since ?? "")"}"#
        let current = try decode(value, method: "set_contribution_override", as: DaemonData.ContributionOverride.self)
        if changed { emit(.statusChanged) }
        return DaemonData.ContributionOverrideResult(changed: changed, contributionOverride: current, returned: 0)
    }

    /// Answers as `handle_clear_contribution_override` does: the recorded
    /// status comes back exactly, and `cleared: false` when none was in force.
    public func clearContributionOverride() async throws -> DaemonData.ContributionOverrideClearResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        record("clear_contribution_override")
        let cleared = lock.withLock {
            defer { contributionOverride = nil }
            return contributionOverride != nil
        }
        if cleared { emit(.statusChanged) }
        return DaemonData.ContributionOverrideClearResult(cleared: cleared, returned: 0)
    }

    private func record(_ call: String) {
        lock.withLock { recordedOverrideCalls.append(call) }
    }

    public func harnessList() async throws -> HarnessList {
        try serve("harness_list", as: HarnessList.self)
    }

    public func setSource(_ kind: SourceKind, _ choice: SourceChoice) async throws -> DaemonData.Settings {
        guard choice.settingsParams(for: kind) != nil else { throw DaemonData.unansweredSource }
        return try serve("get_settings", as: DaemonData.Settings.self)
    }

    // MARK: Settings

    public func settings() async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    /// The Private AI value last written, as the daemon keeps it; `nil` is
    /// the recorded `get_settings` value.
    private var privateAIOn: Bool?

    /// Every Private AI write this client answered, in order. Tests read it
    /// to prove what was (and was not) sent.
    public var privateAICalls: [Bool] { lock.withLock { recordedPrivateAICalls } }
    private var recordedPrivateAICalls: [Bool] = []

    public func privateAI() async throws -> DaemonData.PrivateAISwitch {
        let recorded = DaemonData.PrivateAISwitch(settings: try serve("get_settings", as: DaemonData.Settings.self))
        guard let written = lock.withLock({ privateAIOn }) else { return recorded }
        return DaemonData.PrivateAISwitch(on: written, offerSeen: true, state: recorded.state)
    }

    public func setPrivateAI(on: Bool) async throws -> DaemonData.PrivateAISwitch {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        lock.withLock {
            recordedPrivateAICalls.append(on)
            privateAIOn = on
        }
        let answer = try await privateAI()
        emit(.statusChanged)
        return answer
    }

    public func setScrubCheck(_ mode: DaemonData.ScrubCheckMode) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    public func setLocalNotifications(_ on: Bool) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    public func setDigestSchedule(_ schedule: DaemonData.DigestSchedule) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    public func setInsightsRecapCard(_ on: Bool) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    public func setInsightsLedgerFeed(_ on: Bool) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    // MARK: History and credit

    public func listHistory(limit: Int) async throws -> [DaemonData.HistoryRow] {
        Array(try serve("list_history", as: DaemonData.HistoryList.self).history.prefix(limit))
    }

    public func historyRollup() async throws -> DaemonData.HistoryRollup {
        try serve("history_rollup", as: DaemonData.HistoryRollup.self)
    }

    public func commonsCreditSummary() async throws -> DaemonData.CommonsCreditSummary {
        try serve("commons_credit_summary", as: DaemonData.CommonsCreditSummary.self)
    }

    // MARK: The map and the Inference tab

    public func toolDestinations() async throws -> DaemonData.ToolDestinations {
        try serve("tool_destinations", as: DaemonData.ToolDestinations.self)
    }

    public func inferenceCalls(limit: Int, cursor: String?) async throws -> DaemonData.InferenceCallPage {
        try serve("inference_calls", as: DaemonData.InferenceCallPage.self)
    }

    public func inferenceActivity() async throws -> DaemonData.InferenceActivity {
        try serve("inference_activity", as: DaemonData.InferenceActivity.self)
    }

    // MARK: Insights

    public func insightsWeek(isoWeek: String?) async throws -> DaemonData.InsightsWeek {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        // SAMPLE: no counter pass is recorded, so the window shows the
        // saved-imports feed, as it would against a daemon that predates it.
        throw DaemonDataError.notAvailableYet(method: "insights_week")
    }

    public func insightsModelAnswers() async throws -> DaemonData.InsightsModelAnswers {
        try serve("insights_model_answers", as: DaemonData.InsightsModelAnswers.self)
    }

    public func insightsGlance(tzSeconds: Int) async throws -> DaemonData.InsightsGlance {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        // SAMPLE: no glance is recorded (it needs a live IronWire ledger), so
        // the popover draws none, as against a daemon that predates it.
        throw DaemonDataError.notAvailableYet(method: "insights_glance")
    }

    // MARK: Network methods (C3, #1187): hand-written samples

    public func networkInferenceSummary() async throws -> DaemonData.NetworkInferenceSummary {
        try serve("inference_summary", as: DaemonData.NetworkInferenceSummary.self)
    }

    public func inferenceCallProof(callId: Int64) async throws -> DaemonData.InferenceProofDetail {
        try serve("inference_call_proof", as: DaemonData.InferenceProofDetail.self)
    }

    public func modelSpend() async throws -> DaemonData.ModelSpend {
        try serve("model_spend", as: DaemonData.ModelSpend.self)
    }

    public func networkPrivateAI() async throws -> DaemonData.NetworkPrivateAISwitch {
        try serve("private_ai", as: DaemonData.NetworkPrivateAISwitch.self)
    }

    /// Answers the switch as asked -- off with no port, or running on the
    /// sample port -- keeping the set's disclosure. Not remembered: a later
    /// `networkPrivateAI()` still reads the set's own state.
    public func setNetworkPrivateAI(on: Bool, consent: DaemonData.PrivateAIConsent?) async throws
        -> DaemonData.NetworkPrivateAISwitch
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        guard !on || consent != nil else {
            throw DaemonDataError.daemon(code: "bad_params", message: "confirmation-required")
        }
        let shown = try serve("private_ai", as: DaemonData.NetworkPrivateAISwitch.self)
        let answer: [String: Any] = [
            "on": on, "state": on ? "running" : "off", "port": on ? 3128 : NSNull(), "disclosure": shown.disclosure,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: answer) else {
            throw DaemonDataError.undecodable(method: "set_private_ai")
        }
        return try decode(String(decoding: data, as: UTF8.self), method: "set_private_ai",
                          as: DaemonData.NetworkPrivateAISwitch.self)
    }

    /// One fixed page: the sample has no second page to ask for.
    public func networkMissionCatalogue(limit: Int?, before: String?) async throws
        -> DaemonData.NetworkMissionCatalogue
    {
        try serve("mission_catalogue", as: DaemonData.NetworkMissionCatalogue.self)
    }

    public func lookupInvite(code: String) async throws -> DaemonData.InviteLookup {
        try serve("invite_lookup", as: DaemonData.InviteLookup.self)
    }

    public func accountState() async throws -> DaemonData.AccountState {
        try serve("account_session_status", as: DaemonData.AccountState.self)
    }

    public func activityMissionsCatalogue() async throws -> DaemonData.ActivityMissionsCatalogue {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        guard set != .unknownCounts else {
            throw DaemonDataError.daemon(code: "unavailable", message: "activity-missions-unavailable")
        }
        return try serve("activity_missions_catalogue", as: DaemonData.ActivityMissionsCatalogue.self)
    }

    public func activityMissionsStatus() async throws -> DaemonData.ActivityMissionsStatus {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        // SAMPLE: no official configured policy or authoritative progress recording yet.
        throw DaemonDataError.daemon(code: "unavailable", message: "activity-missions-unavailable")
    }

    // MARK: Gateway Chat (§2.3 & §3.3)

    /// The rest of a thread from a regenerated reply on, with the versions
    /// that belong to it.
    private struct SampleChatTail {
        var messages: [DaemonData.ChatMessage]
        var versions: [Int: SampleChatVersions]
    }

    /// Every version of one regenerated part. The current one's slot is stale
    /// while it shows; its messages are the thread's own.
    private struct SampleChatVersions {
        var tails: [SampleChatTail]
        var current: Int
    }

    private struct SampleRegeneration {
        let start: Int
        let previous: Int
    }

    private struct SampleChatState {
        var seeded = false
        var threads: [String: DaemonData.ChatThreadSummary] = [:]
        var messages: [String: [DaemonData.ChatMessage]] = [:]
        var receipts: [String: DaemonData.ChatReceipt] = [:]
        var cancelledStreams: Set<String> = []
        var activeStreamByThread: [String: String] = [:]
        /// By thread, then by the position the regenerated part starts at.
        var versions: [String: [Int: SampleChatVersions]] = [:]
        var regenerations: [String: SampleRegeneration] = [:]
        var nextLedgerRowId: Int64 = (Int64(1) << 48) + 100
    }

    private var chatState = SampleChatState()

    /// The thread from `start` on, and drops it from the thread.
    private func takeTailLocked(_ threadId: String, from start: Int) -> SampleChatTail {
        var messages = chatState.messages[threadId] ?? []
        let all = chatState.versions[threadId] ?? [:]
        let tail = SampleChatTail(messages: Array(messages[start...]), versions: all.filter { $0.key > start })
        messages.removeSubrange(start...)
        chatState.messages[threadId] = messages
        chatState.versions[threadId] = all.filter { $0.key <= start }
        return tail
    }

    /// Puts version `index` of the part at `start` at the end of the thread.
    private func showTailLocked(_ threadId: String, start: Int, index: Int) {
        guard let tail = chatState.versions[threadId]?[start]?.tails[index] else { return }
        chatState.versions[threadId]?[start]?.current = index
        chatState.messages[threadId]?.append(contentsOf: tail.messages)
        chatState.versions[threadId]?.merge(tail.versions) { _, new in new }
        let count = chatState.messages[threadId]?.count ?? 0
        chatState.threads[threadId]?.messageCount = count
    }

    private func ensureChatSeededLocked() {
        guard !chatState.seeded else { return }
        chatState.seeded = true
        let decoder = DaemonDataDecoding.decoder()
        if let listJSON = SampleDaemonData.chatThreads(set).data(using: .utf8),
           let list = try? decoder.decode(DaemonData.ChatThreadList.self, from: listJSON)
        {
            for summary in list.threads {
                chatState.threads[summary.id] = summary
                if let detailJSON = SampleDaemonData.chatThreadDetail(summary.id, in: set)?.data(using: .utf8),
                   let detail = try? decoder.decode(DaemonData.ChatThread.self, from: detailJSON)
                {
                    chatState.messages[summary.id] = detail.messages
                    for msg in detail.messages where msg.role == "assistant" {
                        if let receiptJSON = SampleDaemonData.chatReceipt(msg.id, in: set).data(using: .utf8),
                           let lookup = try? decoder.decode(DaemonData.ChatReceiptLookup.self, from: receiptJSON),
                           let receipt = lookup.receipt
                        {
                            chatState.receipts[msg.id] = receipt
                        }
                    }
                }
            }
        }
    }

    private func sampleCatalog() throws -> DaemonData.ChatModelCatalog {
        try serve("chat_list_models", as: DaemonData.ChatModelCatalog.self)
    }

    private func resolveSampleModel(_ requested: String?, catalog: DaemonData.ChatModelCatalog) throws
        -> (id: String, tier: String)
    {
        if let requested {
            guard let found = catalog.models.first(where: { $0.id == requested }) else {
                throw DaemonDataError.daemon(code: "unavailable", message: "chat-model-unavailable")
            }
            return (found.id, found.tierLabel)
        }
        let fallbackId = catalog.defaultModelId ?? catalog.models.first?.id
        guard let id = fallbackId, let found = catalog.models.first(where: { $0.id == id }) else {
            throw DaemonDataError.daemon(code: "unavailable", message: "chat-model-unavailable")
        }
        return (found.id, found.tierLabel)
    }

    public func chatListModels(cacheOnly: Bool) async throws -> DaemonData.ChatModelCatalog {
        try sampleCatalog()
    }

    public func chatListThreads(query: String?, limit: Int?, cursor: String?) async throws
        -> DaemonData.ChatThreadList
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let items: [DaemonData.ChatThreadSummary] = lock.withLock {
            ensureChatSeededLocked()
            return chatState.threads.values
                .filter { !$0.temporary }
                .sorted { lhs, rhs in
                    if lhs.pinned != rhs.pinned { return lhs.pinned && !rhs.pinned }
                    if lhs.updatedAt != rhs.updatedAt { return lhs.updatedAt > rhs.updatedAt }
                    return lhs.id < rhs.id
                }
        }
        let needle = query?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let filtered = needle.isEmpty
            ? items
            : items.filter { $0.title.localizedCaseInsensitiveContains(needle) }
        let capped = limit.map { Array(filtered.prefix(max(1, $0))) } ?? filtered
        return DaemonData.ChatThreadList(threads: capped, nextCursor: nil)
    }

    public func chatGetThread(threadId: String) async throws -> DaemonData.ChatThread {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let found: DaemonData.ChatThread? = lock.withLock {
            ensureChatSeededLocked()
            guard let summary = chatState.threads[threadId] else { return nil }
            let messages = chatState.messages[threadId] ?? []
            let versions = (chatState.versions[threadId] ?? [:]).sorted { $0.key < $1.key }
                .compactMap { start, group -> DaemonData.ChatMessageVersion? in
                    guard group.tails.count > 1, messages.indices.contains(start) else { return nil }
                    return DaemonData.ChatMessageVersion(
                        messageId: messages[start].id, index: group.current + 1, count: group.tails.count)
                }
            return DaemonData.ChatThread(thread: summary, messages: messages, versions: versions)
        }
        guard let found else {
            throw DaemonDataError.daemon(code: "bad_params", message: "chat-thread-not-found")
        }
        return found
    }

    public func chatSelectVersion(threadId: String, messageId: String, index: Int) async throws
        -> DaemonData.ChatVersionSelection
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let refusal: DaemonDataError? = lock.withLock {
            ensureChatSeededLocked()
            guard chatState.activeStreamByThread[threadId] == nil else {
                return .daemon(code: "busy", message: "chat-stream-already-active")
            }
            guard let start = chatState.messages[threadId]?.firstIndex(where: { $0.id == messageId }),
                  let group = chatState.versions[threadId]?[start], group.tails.indices.contains(index - 1)
            else { return .daemon(code: "bad_params", message: "chat-params-invalid") }
            if group.current != index - 1 {
                let tail = takeTailLocked(threadId, from: start)
                chatState.versions[threadId]?[start]?.tails[group.current] = tail
                showTailLocked(threadId, start: start, index: index - 1)
            }
            return nil
        }
        if let refusal { throw refusal }
        emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(threadId: threadId, reason: "updated")))
        return DaemonData.ChatVersionSelection(selected: true)
    }

    public func chatCreateThread(modelId: String?, temporary: Bool, collectTrace: Bool) async throws
        -> DaemonData.ChatThreadSummary
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        if temporary && collectTrace {
            throw DaemonDataError.daemon(code: "bad_params", message: "chat-temporary-cannot-collect")
        }
        let catalog = try sampleCatalog()
        let resolved = try resolveSampleModel(modelId, catalog: catalog)
        let now = Date()
        let summary = DaemonData.ChatThreadSummary(
            id: UUID().uuidString.lowercased(),
            title: "Chat",
            modelId: resolved.id,
            tier: resolved.tier,
            pinned: false,
            collectTrace: collectTrace,
            temporary: temporary,
            messageCount: 0,
            createdAt: now,
            updatedAt: now,
            lastProof: nil)
        lock.withLock {
            ensureChatSeededLocked()
            chatState.threads[summary.id] = summary
            chatState.messages[summary.id] = []
        }
        emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(threadId: summary.id, reason: "created")))
        return summary
    }

    public func chatUpdateThread(
        threadId: String,
        title: String?,
        modelId: String?,
        pinned: Bool?,
        collectTrace: Bool?
    ) async throws -> DaemonData.ChatThreadSummary {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let resolvedModel: (id: String, tier: String)?
        if let modelId {
            resolvedModel = try resolveSampleModel(modelId, catalog: try sampleCatalog())
        } else {
            resolvedModel = nil
        }
        let updated: Result<DaemonData.ChatThreadSummary, DaemonDataError> = lock.withLock {
            ensureChatSeededLocked()
            guard var existing = chatState.threads[threadId] else {
                return .failure(.daemon(code: "bad_params", message: "chat-thread-not-found"))
            }
            if existing.temporary && collectTrace == true {
                return .failure(.daemon(code: "bad_params", message: "chat-temporary-cannot-collect"))
            }
            if let title {
                let cleaned = title.trimmingCharacters(in: .whitespacesAndNewlines)
                if !cleaned.isEmpty { existing.title = cleaned }
            }
            if let resolvedModel {
                existing.modelId = resolvedModel.id
                existing.tier = resolvedModel.tier
            }
            if let pinned { existing.pinned = pinned }
            if let collectTrace { existing.collectTrace = collectTrace }
            existing.updatedAt = Date()
            chatState.threads[threadId] = existing
            return .success(existing)
        }
        let summary = try updated.get()
        emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(threadId: summary.id, reason: "updated")))
        return summary
    }

    public func chatSendMessage(
        threadId: String?,
        modelId: String?,
        temporary: Bool?,
        collectTrace: Bool?,
        content: String,
        attachments: [DaemonData.ChatAttachmentInput],
        regenerateMessageId: String?
    ) async throws -> DaemonData.ChatSendAck {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let catalog = try sampleCatalog()
        let now = Date()
        let streamId = UUID().uuidString.lowercased()
        let userMessageId = UUID().uuidString.lowercased()
        let assistantMessageId = UUID().uuidString.lowercased()

        let existingModelId: String? = lock.withLock {
            ensureChatSeededLocked()
            return threadId.flatMap { chatState.threads[$0]?.modelId }
        }
        let resolved = try resolveSampleModel(modelId ?? existingModelId, catalog: catalog)

        let outcome: Result<(threadId: String, created: Bool), DaemonDataError> = lock.withLock {
            ensureChatSeededLocked()
            var targetThread: DaemonData.ChatThreadSummary
            var created = false
            if let threadId {
                guard let existing = chatState.threads[threadId] else {
                    return .failure(.daemon(code: "bad_params", message: "chat-thread-not-found"))
                }
                if let temporary, temporary != existing.temporary {
                    return .failure(.daemon(code: "bad_params", message: "chat-params-invalid"))
                }
                if existing.temporary && collectTrace == true {
                    return .failure(.daemon(code: "bad_params", message: "chat-temporary-cannot-collect"))
                }
                targetThread = existing
            } else {
                let isTemp = temporary ?? false
                let isCollect = collectTrace ?? false
                if isTemp && isCollect {
                    return .failure(.daemon(code: "bad_params", message: "chat-temporary-cannot-collect"))
                }
                let firstLine = content
                    .split(whereSeparator: \.isNewline)
                    .first
                    .map { String($0).trimmingCharacters(in: .whitespaces) } ?? ""
                let derivedTitle = firstLine.isEmpty ? "Chat" : String(firstLine.prefix(120))
                targetThread = DaemonData.ChatThreadSummary(
                    id: UUID().uuidString.lowercased(),
                    title: derivedTitle,
                    modelId: resolved.id,
                    tier: resolved.tier,
                    pinned: false,
                    collectTrace: isCollect,
                    temporary: isTemp,
                    messageCount: 0,
                    createdAt: now,
                    updatedAt: now,
                    lastProof: nil)
                created = true
            }

            if chatState.activeStreamByThread[targetThread.id] != nil {
                return .failure(.daemon(code: "busy", message: "chat-stream-already-active"))
            }

            var threadMessages = chatState.messages[targetThread.id] ?? []
            if let regenerateMessageId, let idx = threadMessages.firstIndex(where: { $0.id == regenerateMessageId }) {
                // The replaced part becomes an earlier version.
                let id = targetThread.id
                let tail = takeTailLocked(id, from: idx)
                var group = chatState.versions[id]?[idx] ?? SampleChatVersions(tails: [tail], current: 0)
                group.tails[group.current] = tail
                chatState.regenerations[streamId] = SampleRegeneration(start: idx, previous: group.current)
                group.current = group.tails.count
                group.tails.append(SampleChatTail(messages: [], versions: [:]))
                chatState.versions[id, default: [:]][idx] = group
                threadMessages.removeSubrange(idx...)
            } else {
                let nextSeq = (threadMessages.last?.seq ?? 0) + 1
                let mappedAttachments = attachments.map { item in
                    DaemonData.ChatAttachment(
                        id: UUID().uuidString.lowercased(),
                        displayName: item.displayName,
                        mediaType: item.mediaType,
                        byteLen: Int64(item.contentText?.utf8.count ?? 0),
                        contentSha256: nil)
                }
                threadMessages.append(DaemonData.ChatMessage(
                    id: userMessageId,
                    seq: nextSeq,
                    role: "user",
                    content: content,
                    modelId: nil,
                    tier: nil,
                    status: .complete,
                    errorLabel: nil,
                    createdAt: now,
                    attachments: mappedAttachments,
                    receiptSummary: nil))
            }

            let assistantSeq = (threadMessages.last?.seq ?? 0) + 1
            threadMessages.append(DaemonData.ChatMessage(
                id: assistantMessageId,
                seq: assistantSeq,
                role: "assistant",
                content: "",
                modelId: resolved.id,
                tier: resolved.tier,
                status: .streaming,
                errorLabel: nil,
                createdAt: now,
                attachments: [],
                receiptSummary: nil))

            if let collectTrace, !targetThread.temporary {
                targetThread.collectTrace = collectTrace
            }
            targetThread.modelId = resolved.id
            targetThread.tier = resolved.tier
            targetThread.messageCount = threadMessages.count
            targetThread.updatedAt = now

            chatState.threads[targetThread.id] = targetThread
            chatState.messages[targetThread.id] = threadMessages
            chatState.activeStreamByThread[targetThread.id] = streamId
            return .success((targetThread.id, created))
        }

        let (resolvedThreadId, created) = try outcome.get()
        emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(
            threadId: resolvedThreadId,
            reason: created ? "created" : "updated")))

        let ack = DaemonData.ChatSendAck(
            threadId: resolvedThreadId,
            userMessageId: userMessageId,
            assistantMessageId: assistantMessageId,
            streamId: streamId,
            modelId: resolved.id,
            tier: resolved.tier)
        scheduleSampleStream(ack: ack)
        return ack
    }

    private func scheduleSampleStream(ack: DaemonData.ChatSendAck) {
        let chunks = [
            "Verified ",
            "TEE ",
            "reply.\n\n```rust\n",
            "fn ok() -> bool { true }\n",
            "```",
        ]
        Task { [weak self] in
            var accumulated = ""
            var seq: UInt64 = 0
            for chunk in chunks {
                guard let pace = self?.paceChatChunk else { return }
                await pace(seq)
                guard let self else { return }
                let cancelled = self.lock.withLock { self.chatState.cancelledStreams.contains(ack.streamId) }
                if cancelled {
                    self.finalizeSampleStream(ack: ack, content: accumulated, cancelled: true)
                    return
                }
                seq += 1
                accumulated += chunk
                self.emit(.chatStreamDelta(DaemonData.ChatStreamDelta(
                    streamId: ack.streamId,
                    threadId: ack.threadId,
                    messageId: ack.assistantMessageId,
                    seq: seq,
                    delta: chunk)))
            }
            guard let self else { return }
            self.finalizeSampleStream(ack: ack, content: accumulated, cancelled: false)
        }
    }

    private func finalizeSampleStream(ack: DaemonData.ChatSendAck, content: String, cancelled: Bool) {
        let isTee = ack.tier == "near_ai" || ack.tier == "external"
        let settledProof = isTee ? "verified" : "gateway_only"
        let quoteHash: String? = isTee
            ? "a9f3c1e8b4d2076f5123456789abcdef0123456789abcdef0123456789abcdef"
            : nil
        let mrtd: String? = isTee
            ? "4b8e2f0a19c7d361e804f2a5b6c7d8e9f0123456789abcdef0123456789abcd1"
            : nil

        let (ledgerRowId, receipt, restored): (Int64, DaemonData.ChatReceipt?, Bool) = lock.withLock {
            if chatState.activeStreamByThread[ack.threadId] == ack.streamId {
                chatState.activeStreamByThread.removeValue(forKey: ack.threadId)
            }
            let rowId = chatState.nextLedgerRowId
            chatState.nextLedgerRowId += 1
            if var msgs = chatState.messages[ack.threadId],
               let idx = msgs.firstIndex(where: { $0.id == ack.assistantMessageId })
            {
                msgs[idx].content = content
                msgs[idx].status = cancelled ? .cancelled : .complete
                if !cancelled {
                    msgs[idx].receiptSummary = DaemonData.ChatReceiptSummary(
                        proof: settledProof,
                        modelId: ack.modelId,
                        tier: ack.tier,
                        pricedMicros: 1200,
                        inputTokens: 128,
                        outputTokens: 42)
                }
                chatState.messages[ack.threadId] = msgs
            }
            if !cancelled {
                chatState.threads[ack.threadId]?.lastProof = settledProof
                chatState.threads[ack.threadId]?.updatedAt = Date()
                let built = DaemonData.ChatReceipt(
                    messageId: ack.assistantMessageId,
                    chatId: "chatcmpl-sample-\(ack.assistantMessageId.prefix(8))",
                    ledgerRowId: rowId,
                    modelId: ack.modelId,
                    tier: ack.tier,
                    proof: settledProof,
                    signatureKind: isTee ? "provider_tee" : "gateway",
                    signingAlgo: "ed25519",
                    signingAddress: "0xSAMPLE0000000000000000000000000000000001",
                    quoteSha256: quoteHash,
                    mrtd: mrtd,
                    requestSha256: "1111111111111111111111111111111111111111111111111111111111111111",
                    responseSha256: "2222222222222222222222222222222222222222222222222222222222222222",
                    inputTokens: 128,
                    outputTokens: 42,
                    pricedMicros: 1200,
                    verifiedAt: isTee ? Date() : nil)
                chatState.receipts[ack.assistantMessageId] = built
                chatState.regenerations[ack.streamId] = nil
                return (rowId, built, false)
            }
            // A regenerate that did not complete puts the earlier version back.
            if let regeneration = chatState.regenerations.removeValue(forKey: ack.streamId) {
                _ = takeTailLocked(ack.threadId, from: regeneration.start)
                chatState.versions[ack.threadId]?[regeneration.start]?.tails.removeLast()
                showTailLocked(ack.threadId, start: regeneration.start, index: regeneration.previous)
                return (rowId, nil, true)
            }
            return (rowId, nil, false)
        }

        emit(.chatStreamDone(DaemonData.ChatStreamDone(
            streamId: ack.streamId,
            threadId: ack.threadId,
            messageId: ack.assistantMessageId,
            status: cancelled ? .cancelled : .complete,
            modelId: ack.modelId,
            tier: ack.tier,
            proof: cancelled ? "unrecorded" : "pending",
            inputTokens: cancelled ? nil : 128,
            outputTokens: cancelled ? nil : 42,
            pricedMicros: cancelled ? nil : 1200,
            restored: restored ? true : nil)))

        if let receipt {
            emit(.chatReceiptUpdated(DaemonData.ChatReceiptUpdated(
                threadId: ack.threadId,
                messageId: ack.assistantMessageId,
                proof: receipt.proof,
                tier: receipt.tier,
                modelId: receipt.modelId,
                ledgerRowId: ledgerRowId,
                quoteSha256: receipt.quoteSha256,
                mrtd: receipt.mrtd)))
            emit(.inferenceCallAdded(DaemonData.InferenceCallAdded(
                id: ledgerRowId,
                tool: "gateway-chat",
                model: ack.modelId,
                proof: receipt.proof)))
        }
    }

    public func chatCancelStream(streamId: String) async throws -> DaemonData.ChatCancelResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let active = lock.withLock {
            let found = chatState.activeStreamByThread.values.contains(streamId)
            chatState.cancelledStreams.insert(streamId)
            return found
        }
        return DaemonData.ChatCancelResult(cancelled: active)
    }

    public func chatDeleteThread(threadId: String) async throws -> DaemonData.ChatDeleteResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let deleted: Bool = lock.withLock {
            ensureChatSeededLocked()
            if let activeStream = chatState.activeStreamByThread.removeValue(forKey: threadId) {
                chatState.cancelledStreams.insert(activeStream)
            }
            let existed = chatState.threads.removeValue(forKey: threadId) != nil
            if let removed = chatState.messages.removeValue(forKey: threadId) {
                for msg in removed { chatState.receipts.removeValue(forKey: msg.id) }
            }
            return existed
        }
        if deleted {
            emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(threadId: threadId, reason: "deleted")))
        }
        return DaemonData.ChatDeleteResult(deleted: deleted)
    }

    public func chatGetReceipt(messageId: String) async throws -> DaemonData.ChatReceiptLookup {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let receipt: DaemonData.ChatReceipt? = lock.withLock {
            ensureChatSeededLocked()
            return chatState.receipts[messageId]
        }
        return DaemonData.ChatReceiptLookup(found: receipt != nil, receipt: receipt)
    }

    public func chatListTools(threadId: String?, modelId: String?) async throws -> DaemonData.ChatToolList {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let enabled: Set<String> = lock.withLock {
            ensureChatSeededLocked()
            guard let threadId, let thread = chatState.threads[threadId] else { return [] }
            return Set(thread.enabledTools)
        }
        return DaemonData.ChatToolList(
            groups: [
                DaemonData.ChatToolGroupStatus(
                    group: "files",
                    enabled: enabled.contains("files"),
                    ready: false,
                    needs: "folder",
                    tools: ["list_files", "read_file", "search_text", "find_files", "write_file", "edit_file", "make_dir", "move_file"]
                ),
                DaemonData.ChatToolGroupStatus(
                    group: "web",
                    enabled: enabled.contains("web"),
                    ready: false,
                    needs: "brave_key",
                    tools: ["web_search", "fetch_page"]
                ),
                DaemonData.ChatToolGroupStatus(
                    group: "github",
                    enabled: enabled.contains("github"),
                    ready: false,
                    needs: "github_token",
                    tools: ["get_me", "list_issues", "issue_write"]
                ),
            ],
            modelSupportsTools: true,
            folders: []
        )
    }

    public func chatSetToolEnabled(threadId: String, group: String, enabled: Bool) async throws
        -> DaemonData.ChatToolSetEnabledResult
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let updated: [String]? = lock.withLock {
            ensureChatSeededLocked()
            guard var thread = chatState.threads[threadId] else { return nil }
            var tools = thread.enabledTools
            if enabled {
                if !tools.contains(group) { tools.append(group) }
            } else {
                tools.removeAll { $0 == group }
            }
            thread.enabledTools = tools
            chatState.threads[threadId] = thread
            return tools
        }
        guard let updated else {
            throw DaemonDataError.daemon(code: "bad_params", message: "chat-thread-not-found")
        }
        emit(.chatThreadsChanged(DaemonData.ChatThreadsChanged(threadId: threadId, reason: "updated")))
        return DaemonData.ChatToolSetEnabledResult(enabledTools: updated)
    }

    public func chatResolveToolCall(callId: String, decision: DaemonData.ChatToolDecision) async throws
        -> DaemonData.ChatToolResolveResult
    {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        return DaemonData.ChatToolResolveResult(resolved: true)
    }

    public func chatSetToolCredential(kind: String, value: String?) async throws -> DaemonData.ChatToolCredentialResult {
        guard set != .coreDown else { throw DaemonDataError.unreachable }
        let stored = !(value?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
        return DaemonData.ChatToolCredentialResult(stored: stored)
    }

    public func setChatToolFolders(add: [String], remove: [String]) async throws -> DaemonData.Settings {
        try serve("get_settings", as: DaemonData.Settings.self)
    }

    // MARK: PROVISIONAL shapes the screens still read

    /// The Inference screen's earlier shape, from `SampleDaemonData.provisional`;
    /// the wire's `inference_summary` is `networkInferenceSummary()`.
    public func inferenceSummary() async throws -> DaemonData.InferenceSummary {
        try serveProvisional("inference_summary", as: DaemonData.InferenceSummary.self)
    }

    /// The Missions screen's earlier shape, from `SampleDaemonData.provisional`;
    /// the wire's `mission_catalogue` is `networkMissionCatalogue(limit:before:)`.
    public func missionCatalogue() async throws -> DaemonData.MissionCatalogue {
        try serveProvisional("mission_catalogue", as: DaemonData.MissionCatalogue.self)
    }

    private func serveProvisional<T: Decodable>(_ method: String, as type: T.Type) throws -> T {
        guard set != .coreDown, let json = SampleDaemonData.provisional(method, in: set) else {
            throw DaemonDataError.unreachable
        }
        return try decode(json, method: method, as: T.self)
    }

    // MARK: Live updates

    /// Opens with a `snapshot` of this set, as `subscribe` does; a core-down
    /// set's stream finishes at once.
    public func events() -> AsyncStream<DaemonDataEvent> {
        let id = UUID()
        let opening: DaemonDataEvent? = json(for: "status").map { status in
            DaemonDataEventParser.parse(
                #"{"event":"snapshot","data":{"pending":\#(SampleDaemonData.pending(set)),"status":\#(status)}}"#)
        }
        return AsyncStream { continuation in
            guard let opening else {
                continuation.finish()
                return
            }
            continuation.yield(opening)
            lock.lock()
            continuations[id] = continuation
            lock.unlock()
            continuation.onTermination = { [weak self] _ in
                guard let self else { return }
                self.lock.lock()
                self.continuations[id] = nil
                self.lock.unlock()
            }
        }
    }

    /// Pushes `event` to every open `events()` stream, for previews.
    public func emit(_ event: DaemonDataEvent) {
        lock.lock()
        let targets = Array(continuations.values)
        lock.unlock()
        for continuation in targets { continuation.yield(event) }
    }
}
#endif
