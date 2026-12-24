import Foundation
import TCBridge
import TCShellCore

/// The typed layer over the daemon's JSON. Every method here is one
/// `trace_commons.daemon.v1_1` call, in and out of Swift types.
///
/// Deliberately free of pointers: `TCBridge` owns those. Deliberately free
/// of UI: the views own that. Calls block (the ABI is synchronous), so
/// callers run them off the main actor.
final class DaemonClient: Sendable {
    struct Failure: Error, CustomStringConvertible, Equatable {
        let code: String
        let message: String
        /// The sentence the daemon chose for this refusal, when it sent one.
        ///
        /// A refusal response carries `error` **and** a `result.view`: the
        /// daemon classifies the cause and picks the words once, so the three
        /// shells do not each keep a mapping that drifts. This bridge used to
        /// throw on `error` without looking at `result`, so that sentence was
        /// discarded before any view could read it and every refusal on such a
        /// path fell back to one generic line.
        ///
        /// `nil` for a response with no view -- a transport failure, or a
        /// daemon older than this shell -- and the caller keeps its own
        /// fallback for that case.
        var viewMessage: String? = nil
        /// The daemon's `view.state`, when it sent a view. `"Busy"` is a
        /// review a person asked for that met a busy witness: nothing was
        /// judged, and it may be tried again after `retryAt`.
        var viewState: String? = nil
        /// When a busy witness asked to be tried again, from `view.retry_at`.
        var retryAt: Date? = nil
        /// The label the daemon sent to show beside `retryAt`.
        var retryLabel: String? = nil
        var description: String { "\(code): \(message)" }
    }

    /// What a settings write refused to send, before anything left this
    /// process. Distinct from `Failure`, which is always the daemon's own
    /// answer: these never reach it.
    enum SettingsRefusal: Error, Equatable, CustomStringConvertible {
        /// No keys at all. The daemon refuses this too
        /// (`no-known-setting-supplied`); the point of refusing it here is
        /// that an empty object encodes to the same `{}` a no-parameter
        /// call sends, so a caller bug would otherwise look like a call.
        case nothingDeclared
        /// A key that is empty or only whitespace is not a settings key.
        case blankKey
        /// A value Foundation cannot encode as JSON. Named by key, and
        /// caught before encoding: `JSONSerialization` raises an ObjC
        /// exception for this rather than throwing a Swift error, which
        /// would end the process instead of the call.
        case valueNotEncodable(key: String)

        var description: String {
            switch self {
            case .nothingDeclared: return "nothing-declared"
            case .blankKey: return "blank-key"
            case .valueNotEncodable(let key): return "value-not-encodable: \(key)"
            }
        }
    }

    let daemon: any DaemonCalling

    init(daemon: any DaemonCalling) {
        self.daemon = daemon
    }

    func managedSnapshot() throws -> ManagedSnapshot {
        try call("managed_snapshot", as: ManagedSnapshot.self)
    }

    func managedAction(_ method: String, params: [String: Any]) throws -> [String: Any] {
        try resultObject(method, params: params)
    }

    /// NEAR AI's chat models and `tool`'s default, for the Launch sheet's
    /// model picker.
    func managedModelCatalogue(tool: String, cacheOnly: Bool = false) throws -> ManagedModelCatalogue {
        try call("managed_model_catalogue", params: ManagedSurface.catalogueParams(tool: tool, cacheOnly: cacheOnly), as: ManagedModelCatalogue.self)
    }

    // MARK: - Read

    func nativeWalletFlow(action: String, flowID: String, commons: String, account: String) throws -> NativeWalletView {
        try call("native_wallet_flow", params: ["action": action, "flow_id": flowID, "ingest_url": commons, "account_id": account], as: NativeWalletView.self)
    }

    /// Join a commons with the NEAR AI login this daemon already holds.
    ///
    /// Takes no account id and no token, deliberately: the account is
    /// whatever the commons resolves the daemon's own short-lived JWT to, and
    /// a client-asserted id would be worthless -- an attacker running a
    /// modified client would assert a fresh one per submission. There is no
    /// parameter for either and this shell must never invent one.
    func nearAiAccountEnroll(commons: String) throws -> NearAiEnrollment {
        try call("near_ai_account_enroll", params: ["ingest_url": commons], as: NearAiEnrollment.self)
    }

    /// The same, naming no commons: the daemon enrolls against the native
    /// account's commons (the first run's near.ai sign-in without an
    /// invite).
    func nearAiAccountEnroll() throws -> NearAiEnrollment {
        try call("near_ai_account_enroll", as: NearAiEnrollment.self)
    }

    /// The same, with the referral code typed beside the sign-in, if any
    /// (`referral_code`, referral spec section 6). The daemon normalizes it
    /// and sends only a well-formed code; one that does not apply is
    /// answered as `referral: not_applied` and never fails the enrolment.
    func nearAiAccountEnroll(referralCode: String?) throws -> NearAiEnrollment {
        guard let referralCode else { return try nearAiAccountEnroll() }
        return try call("near_ai_account_enroll", params: ["referral_code": referralCode],
                        as: NearAiEnrollment.self)
    }

    /// Sign in again on a NEAR AI account (`near_ai_account_sign_in`): the
    /// daemon runs the provisioning ceremony again with the NEAR AI login it
    /// holds. Refused with `near_ai_sign_in_required` when NEAR AI no longer
    /// accepts that login; the caller then signs in to NEAR AI first.
    func nearAiAccountSignIn() throws -> NativeAccountSession {
        try call("near_ai_account_sign_in", as: NativeAccountSession.self)
    }

    func prepareAdmissionSession(entryID: String, backend: String) throws -> AdmissionPreparation {
        try call("prepare_admission_session", params: ["entry_id": entryID, "backend": backend, "confirmed": true], as: AdmissionPreparation.self)
    }

    struct ContributionAccount: Decodable {
        struct Status: Decodable {
            let authority: String
            let ready: Bool
            let policyVersion: String?
            let refusalLabel: String?
            let retryAfterSeconds: Int?
            private enum CodingKeys: String, CodingKey {
                case authority, ready
                case policyVersion = "policy_version"
                case refusalLabel = "refusal_label"
                case retryAfterSeconds = "retry_after_seconds"
            }
        }
        let status: Status
        let line: String
        let accountScope: String
        private enum CodingKeys: String, CodingKey {
            case status, line
            case accountScope = "account_scope"
        }
    }
    func contributionStatus(scope: String) throws -> ContributionAccount {
        try call("account_contribution_status", params: ["account_scope":scope], as: ContributionAccount.self)
    }
    func redeemInvite(code: String, idempotencyKey: String, scope: String) throws -> ContributionAccount {
        try call("account_invite_redeem", params: ["invite_code": code, "idempotency_key": idempotencyKey, "account_scope":scope], as: ContributionAccount.self)
    }

    func status() throws -> DaemonStatus {
        try call("status", as: DaemonStatus.self)
    }

    func completeSetup(expectedScope: String) throws -> Bool {
        struct Completion: Decodable { let complete: Bool }
        return try call("complete_setup", params: ["expected_scope": expectedScope], as: Completion.self).complete
    }

    /// `terms_accept`: records that the person accepted `terms` and lifts
    /// the terms hold when it was the version owed. Returns whether a hold
    /// is still in force. Throws the daemon's `Failure`, whose `message` is
    /// `terms-version-stale` when the version read is no longer the one
    /// published.
    @discardableResult
    func termsAccept(_ terms: AcceptedTerms) throws -> Bool {
        let result = try resultObject("terms_accept", params: terms.ipcParams)
        return result["held"] as? Bool ?? false
    }

    func listPending() throws -> [QueueEntry] {
        try DaemonDecoding.pendingEntries(from: rawResult("list_pending"))
    }

    /// The socket `preview`: summary only. The redacted body is in-process
    /// only, via `openPreview` below.
    ///
    /// Kept for reference and for anything that still wants a blocking
    /// preview -- the queue's own cards no longer call this. It starts a
    /// full read-parse-redact-serialize pass on the connection's time with
    /// nothing bounding how many run at once, which is exactly the fan-out
    /// `requestPreview` below replaces; see the scheduler design doc.
    func previewSummary(entryID: String) throws -> PreviewSummary {
        let raw = try rawResult("preview", params: ["entry_id": entryID])
        return try DaemonDecoding.decoder().decode(PreviewSummary.self, from: raw)
    }

    /// The daemon's bounded preview scheduler: `preview_request`. Returns
    /// immediately, always -- `queued`/`running` mean a `preview_ready`
    /// event will follow; `ready` and `too_large` are answered here with no
    /// event to come. See `docs/contributor-daemon-ipc-v1_1.md`, "Scheduled
    /// previews".
    func supportsWitnessReview() throws -> Bool {
        let hello = try resultObject("hello")
        return (hello["methods"] as? [String])?.contains("witness_preview_request") == true
    }

    /// Starts a witness review in the background (`background: true`), so
    /// the call returns at once rather than holding the socket for the
    /// minutes the witness can take. Returns `true` when the review is
    /// still running and a `witness_review_ready` event will end it, and
    /// `false` when it already finished (an older daemon that ignores the
    /// flag answers synchronously with `ready`).
    func requestWitnessReview(entryID: String) throws -> Bool {
        let result = try resultObject("witness_preview_request", params: [
            "entry_id": entryID, "raw_session_confirmed": true, "background": true
        ])
        switch result["status"] as? String {
        case "in_progress": return true
        case "ready": return false
        default: throw Failure(code: "unavailable", message: "witness-review-incomplete")
        }
    }

    /// The `witness_review_ready` payload's outcome: `nil` when the review
    /// was pinned, else the failure a synchronous call would have thrown.
    static func witnessReviewFailure(from payload: [String: Any]) -> Failure? {
        if payload["status"] as? String == "ready" { return nil }
        return failure(
            code: payload["code"] as? String ?? "unavailable",
            message: payload["label"] as? String ?? "witness-review-failed",
            view: payload["view"] as? [String: Any]
        )
    }

    /// The daemon's sentence for a refused review, or `nil` if it sent none.
    ///
    /// Separate from [`requestWitnessReview`] rather than folded into it: that
    /// call's `Bool` answer is what several callers want, and widening it
    /// would make every one of them handle a sentence they do not render.
    static func refusalSentence(from error: Error) -> String? {
        (error as? Failure)?.viewMessage
    }

    /// "<label>: <local time>" for a review that met a busy witness, or
    /// `nil` for any other outcome, or a time or label the daemon did not
    /// send -- never a guessed time.
    static func busyRetryLine(
        from error: Error,
        format: (Date) -> String = {
            DateFormatter.localizedString(from: $0, dateStyle: .none, timeStyle: .short)
        }
    ) -> String? {
        guard let failure = error as? Failure, failure.viewState == "Busy",
              let at = failure.retryAt,
              let label = failure.retryLabel, !label.isEmpty
        else { return nil }
        return "\(label): \(format(at))"
    }

    /// The daemon's review `view`, read into a `Failure`'s fields.
    static func failure(code: String, message: String, view: [String: Any]?) -> Failure {
        let sentence = view?["message"] as? String
        let retryAt = (view?["retry_at"] as? String).flatMap { ISO8601DateFormatter().date(from: $0) }
        return Failure(
            code: code,
            message: message,
            viewMessage: sentence.flatMap { $0.isEmpty ? nil : $0 },
            viewState: view?["state"] as? String,
            retryAt: retryAt,
            retryLabel: view?["retry_label"] as? String
        )
    }

    func requestPreview(entryID: String) throws -> PreviewRequestResult {
        let raw = try rawResult("preview_request", params: ["entry_id": entryID])
        return try DaemonDecoding.decoder().decode(PreviewRequestResult.self, from: raw)
    }

    /// Replaces the daemon's on-screen set wholesale, deciding preview
    /// *order* -- never membership. Intended to be sent once a scroll
    /// settles, not on every frame; see `AppModel`'s debounce.
    func setVisiblePreviews(entryIDs: [String]) throws {
        _ = try rawResult("preview_visible", params: ["entry_ids": entryIDs])
    }

    /// Drops a queued preview, or discards a running one's result. A
    /// `dropped: false` response is a defined no-op (already finished,
    /// never requested, already cancelled), not an error -- callers here
    /// discard it rather than throw on it.
    func cancelPreview(entryID: String) throws {
        _ = try rawResult("preview_cancel", params: ["entry_id": entryID])
    }

    func listHistory(limit: Int = 200) throws -> [HistoryRecord] {
        struct Wrapper: Decodable { let history: [HistoryRecord] }
        return try call("list_history", params: ["limit": limit], as: Wrapper.self).history
    }

    func historyRollup() throws -> HistoryRollup {
        try call("history_rollup", as: HistoryRollup.self)
    }

    /// Asks the daemon's poller to check the server sooner. True when the
    /// daemon says the refresh was requested.
    func refreshHistory() throws -> Bool {
        struct Reply: Decodable { let requested: Bool? }
        return try call("refresh_history", as: Reply.self).requested == true
    }

    func sessionDetail(submissionID: String) throws -> SessionDetail {
        try call(
            "history_detail",
            params: ["submission_id": submissionID],
            as: SessionDetail.self
        )
    }

    func publishPublicRun(
        submissionID: String,
        draft: PublicRunDraftInput,
        taskSuccess: String,
        contributedVersion: String,
        expectedPublicationVersion: Int
    ) throws -> PublicRunPage {
        let encoded = try JSONEncoder().encode(draft)
        guard let draftObject = try JSONSerialization.jsonObject(with: encoded) as? [String: Any]
        else {
            throw Failure(code: "bad_params", message: "public-run-invalid")
        }
        return try call(
            "publish_public_run",
            params: [
                "submission_id": submissionID,
                "draft": draftObject,
                "task_success": taskSuccess,
                "contributed_version": contributedVersion,
                "expected_publication_version": expectedPublicationVersion,
            ],
            as: PublicRunPage.self
        )
    }

    func unpublishPublicRun(submissionID: String) throws -> PublicRunUnpublishResult {
        try call(
            "unpublish_public_run",
            params: ["submission_id": submissionID],
            as: PublicRunUnpublishResult.self
        )
    }

    /// The local change log, newest first. `limit` defaults to 20 here
    /// rather than the contract's 50 to match the Linux shell, which asks
    /// for 20 on the same screen -- this is a "what did I change lately"
    /// surface, not an archive, and the daemon caps the log independently
    /// of what any client asks for.
    func listAudit(limit: Int = 20) throws -> [AuditEntry] {
        struct Wrapper: Decodable { let entries: [AuditEntry] }
        return try call("list_audit", params: ["limit": limit], as: Wrapper.self).entries
    }

    /// "Ask each time", in setup or Settings: the standing Automatic grant
    /// is withdrawn and every folder it armed goes back to Ask. A folder's
    /// own rule still wins: one set to Automatic sends, one set to Never
    /// never does. It used to set a global Ask override instead, which no
    /// screen could clear and under which a folder set to Automatic kept
    /// asking with no error (#1753 A2). Returns whether a grant was in force.
    @discardableResult
    func setAskEachTime() throws -> Bool {
        struct Withdrawal: Decodable { let withdrawn: Bool }
        return try call("withdraw_automatic_grant", params: ["return_folders_to_ask": true],
                        as: Withdrawal.self).withdrawn
    }

    func consentOptions() throws -> [ConsentScope] {
        struct Wrapper: Decodable { let scopes: [ConsentScope] }
        return try call("consent_options", as: Wrapper.self).scopes
    }

    /// `includeFound` also lists the repos with a session on disk that no
    /// rule or queued trace has made known yet, which the first run's
    /// Customize needs seconds after the daemon started. It walks the
    /// sources, so only a screen that asks once sends it.
    func listProjects(includeFound: Bool = false) throws -> [ProjectRow] {
        struct Wrapper: Decodable { let projects: [ProjectRow] }
        let params: [String: Any] = includeFound ? ["include_found": true] : [:]
        return try call("list_projects", params: params, as: Wrapper.self).projects
    }

    /// Sets a project's mode, naming it by the opaque id `list_projects`
    /// gave us.
    ///
    /// The daemon accepts `project_id` OR `project_key`, and the id is the
    /// only one this app can honestly produce. A `project_key` is a full
    /// local path, and by the never-a-path rule neither `list_projects` nor
    /// `list_pending` ever puts one on the wire -- so this call used to send
    /// `project_label`, a final path segment, which the daemon refuses with
    /// `project-key-unrecognized` because it is not a key at all. The old
    /// doc comment said as much: the app had no source for a key that would
    /// satisfy the check. It had a source for an id all along.
    ///
    /// The daemon still accepts a `label` parameter from older clients and
    /// always ignores it -- labels are derived from the key inside the
    /// daemon, never accepted from a caller -- so this wrapper sends none.
    /// Returns how many waiting entries the daemon removed, which is only
    /// ever non-zero for `.ignore`. A daemon older than this field sends none
    /// and the answer is 0 — the caller must read that as "nothing to
    /// reconcile", never as "nothing was removed".
    @discardableResult
    func setProjectMode(projectID: String, mode: ProjectMode) throws -> Int {
        let data = try rawResult(
            "set_project_mode",
            params: ["project_id": projectID, "mode": mode.rawValue]
        )
        let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        return (object?["purged"] as? Int) ?? 0
    }

    /// What setting `projectIDs` to `mode` at once would do, planned by the
    /// daemon from its live policy and queue (`plan_project_modes`).
    /// Changes nothing.
    func planProjectModes(projectIDs: [String], mode: ProjectMode) throws -> ProjectsBulkPlan {
        try call(
            "plan_project_modes",
            params: ["project_ids": projectIDs, "mode": mode.rawValue],
            as: ProjectsBulkPlan.self)
    }

    /// Sets `projectIDs` to Ask or Never (`set_project_modes`). `agreed` is
    /// the plan whose confirmation the person accepted; the daemon refuses
    /// with `bulk-confirmation-stale` when its live counts grew past that
    /// plan's, or when the change asks and nothing was agreed.
    func setProjectModes(projectIDs: [String], mode: ProjectMode, agreed: ProjectsBulkPlan?) throws
        -> ProjectsBulkResult
    {
        var params: [String: Any] = ["project_ids": projectIDs, "mode": mode.rawValue]
        if let agreed {
            params["agreed"] = ["turns_off_automatic": agreed.turnsOffAutomatic, "pending": agreed.pending]
        }
        return try call("set_project_modes", params: params, as: ProjectsBulkResult.self)
    }

    /// The one project worth offering to arm right now, or nil.
    ///
    /// The daemon answers with an empty object when there is nothing to
    /// suggest, which decodes to nil here rather than to a zero-filled
    /// offer: a shell that receives no suggestion must draw no card.
    ///
    /// Asking does not consume the offer. This is called on every projects
    /// refresh, and an offer that vanished on being read would be a
    /// dismissal the contributor never made.
    func armingSuggestion() throws -> ArmingOffer? {
        let data = try rawResult("arming_suggestion", params: [:])
        return try? DaemonDecoding.decoder().decode(ArmingOffer.self, from: data)
    }

    /// "Not now" against one project's offer. The daemon silences it for
    /// thirty days; it does not forget it.
    func declineArming(projectID: String) throws {
        _ = try rawResult("decline_arming", params: ["project_id": projectID])
    }

    func settings() throws -> DaemonSettingsView {
        try call("get_settings", as: DaemonSettingsView.self)
    }

    // MARK: - Declare

    /// Changes settings on the daemon that is already running.
    ///
    /// The one write path this shell has. `tc_daemon_start_with_settings`
    /// applies a settings object *before* start and is what the roots
    /// screen uses; this applies one to a live daemon, which is the only
    /// form a contributor changing something on screen can use. The daemon
    /// saves the object and then applies it -- a changed proxy declaration
    /// is rebuilt on the running daemon (`shared.rebuild_routing`) -- so a
    /// caller has nothing to restart and must not say otherwise.
    ///
    /// `declarations` are the keys `set_settings` takes, and this method
    /// deliberately does not hold a second copy of that list: the daemon
    /// refuses a key it does not recognise outright, with a definite label,
    /// and a client-side allow-list is how a key the daemon gained becomes
    /// one this app cannot send. What is checked here is only shape -- the
    /// things that would produce a call nobody can answer, or no call at
    /// all. See `SettingsRefusal`.
    ///
    /// Answers with the daemon's own updated view, which is what a caller
    /// must render. Nothing here is applied optimistically: `set_settings`
    /// validates the whole object and changes nothing if any part of it is
    /// refused.
    @discardableResult
    func setSettings(_ declarations: [String: Any]) throws -> DaemonSettingsView {
        let params = try Self.settingsParams(declarations)
        return try call("set_settings", params: params, as: DaemonSettingsView.self)
    }

    /// Enabling requires a separate disclosure decision; disabling always works.
    func setInferenceEvidence(_ enabled: Bool, disclosureConfirmed: Bool) throws -> DaemonSettingsView {
        guard !enabled || disclosureConfirmed else { throw InferenceEvidenceRefusal.disclosureRequired }
        let settings = try setSettings(["ironwire_attested_bodies": enabled])
        guard settings.ironwireAttestedBodies == enabled else {
            throw InferenceEvidenceRefusal.unconfirmedWrite
        }
        return settings
    }

    func tokenStorageAction(discard: Bool) throws -> TokenStorageView {
        try call(discard ? "discard_token_reviews" : "remove_token_local_copies", params: ["confirmed": discard], as: TokenStorageView.self)
    }

    func setTokenContribution(_ enabled: Bool, disclosureConfirmed: Bool) throws -> DaemonSettingsView {
        guard !enabled || disclosureConfirmed else { throw InferenceEvidenceRefusal.disclosureRequired }
        let settings = try setSettings(["token_distributions_contribution": enabled])
        guard settings.tokenDistributionsContribution == enabled else {
            throw InferenceEvidenceRefusal.unconfirmedWrite
        }
        return settings
    }

    enum InferenceEvidenceRefusal: Error {
        case disclosureRequired
        case unconfirmedWrite
    }

    // MARK: - Answering model calls on this computer

    /// Records the contributor's answer to the offer, and starts the
    /// listener only if they said yes.
    ///
    /// Declining writes the marker alone; the object comes from
    /// `PrivateInferenceSurface.offerParams`, which is where that rule
    /// lives.
    ///
    /// The write is confirmed rather than assumed, the way
    /// `setInferenceEvidence` confirms its own: a shell that recorded an
    /// answer the daemon refused would stop asking about something that
    /// never happened.
    func answerPrivateInferenceOffer(accepted: Bool) throws -> DaemonSettingsView {
        let settings = try setSettings(PrivateInferenceSurface.offerParams(accepted: accepted))
        guard TCPrivateInference.writeConfirmed(requestedOn: accepted ? true : nil, echoedSeen: settings.privateInferenceOfferSeen, echoedOn: settings.privateInference) else {
            throw PrivateInferenceRefusal.unconfirmedWrite
        }
        return settings
    }

    /// Flips the switch on the settings card, and records that the question
    /// has been answered.
    ///
    /// The switch is confirmed; the listener's own outcome deliberately is
    /// NOT. `private_inference_state` may honestly come back `port_in_use`
    /// or `crashed`, and that is a sentence to render, not a failed write.
    func setPrivateInference(_ on: Bool) throws -> DaemonSettingsView {
        let settings = try setSettings(PrivateInferenceSurface.settingsParams(on: on))
        guard TCPrivateInference.writeConfirmed(requestedOn: on, echoedSeen: settings.privateInferenceOfferSeen, echoedOn: settings.privateInference) else {
            throw PrivateInferenceRefusal.unconfirmedWrite
        }
        return settings
    }

    enum PrivateInferenceRefusal: Error {
        case unconfirmedWrite
    }

    // MARK: - What leaves this machine (K11)

    /// The daemon's `route_disclosure` facts, as raw JSON for
    /// `TCConsentCopy.routeDisclosureJSON`, which words them.
    func routeDisclosureFactsJSON() throws -> String {
        try rawResultJSON("route_disclosure")
    }

    /// The held certificate's claims for one pending entry. The daemon
    /// refuses an entry without one; that refusal is thrown.
    func certificateDetailJSON(entryID: String) throws -> String {
        try rawResultJSON("certificate_detail", params: ["entry_id": entryID])
    }

    // MARK: - The tools on this computer

    /// Every tool this machine knows about, and its state.
    ///
    /// Re-read rather than cached: `connected` is a fact about somebody
    /// else's file, which they may change without this app, and the state
    /// above it turns on a ledger that moves on its own.
    func harnessList() throws -> HarnessList {
        HarnessSurface.list(fromJSON: try rawResultJSON("harness_list"))
    }

    /// Works out one tool's edit and writes nothing.
    ///
    /// The half of the pair that lets the contributor see the change first.
    /// It is never called back-to-back with `harnessCommit`.
    func harnessPlan(id: String, action: HarnessAction) throws -> HarnessPlan? {
        HarnessSurface.plan(
            fromJSON: try rawResultJSON(
                "harness_plan", params: HarnessSurface.planParams(id: id, action: action)))
    }

    /// Makes an edit that was already shown, naming only the plan the daemon
    /// minted.
    ///
    /// There is deliberately no other way in: this client cannot describe a
    /// change, only point at one the daemon worked out and the contributor
    /// confirmed.
    func harnessCommit(planID: String) throws -> HarnessCommit? {
        HarnessSurface.commit(
            fromJSON: try rawResultJSON(
                "harness_commit", params: HarnessSurface.commitParams(planID: planID)))
    }

    /// Inspects Hermes discovery, routing state, profiles, and NEAR AI plugin status.
    func hermesStatus(profile: String? = nil) throws -> HermesDaemonStatus {
        var params: [String: Any] = [:]
        if let profile { params["profile"] = profile }
        return try call("hermes_status", params: params, as: HermesDaemonStatus.self)
    }

    /// Installs the bundled NEAR AI Hermes plugin, skill, and optional SOUL.md starter.
    func hermesInstallPlugin(
        profile: String? = nil,
        withSoul: Bool = false,
        forceSoul: Bool = false
    ) throws -> HermesPluginInstallReport {
        var params: [String: Any] = [
            "with_soul": withSoul,
            "force_soul": forceSoul,
        ]
        if let profile { params["profile"] = profile }
        return try call("hermes_install_plugin", params: params, as: HermesPluginInstallReport.self)
    }

    // MARK: - The key this destination answers with

    /// What this machine holds, and -- when this shell can name the attempt
    /// -- how that attempt is going.
    ///
    /// Always ok by contract, so an unreadable answer degrades to the
    /// unreported state rather than throwing: a shell that turned a failed
    /// poll into a refusal would have to say something about what is kept
    /// here, and it does not know.
    func nearAiCredentialStatus(attemptID: String?) throws -> CredentialStatus {
        CredentialStatus.parse(
            fromJSON: try rawResultJSON(
                CredentialSurface.statusMethod,
                params: CredentialSurface.statusParams(attemptID: attemptID)))
    }

    /// What is left in the account behind that key.
    ///
    /// Always ok by contract for `nearAiCredentialStatus`'s reason, and more
    /// strongly here: the four ways a balance can fail to be read are four
    /// different sentences, and collapsing them into a thrown error would
    /// make all four read as the same shrug. An unreadable answer degrades to
    /// the unreported state, which says the question was not answered and
    /// claims nothing about the money.
    /// `fresh` is the refresh button's read: the daemon goes back to NEAR AI
    /// instead of serving the figure it read in the last minute.
    func nearAiBalance(fresh: Bool = false) throws -> BalanceStatus {
        BalanceStatus.parse(fromJSON: try rawResultJSON(
            BalanceSurface.statusMethod, params: fresh ? ["fresh": true] : [:]))
    }

    /// The account's active NEAR AI organizations and which one Private AI
    /// spends from. Always ok by contract; an unreadable answer degrades to
    /// `unreported`, which draws nothing -- an unknown count is never
    /// "several".
    func nearAiSpendOrganizations(fresh: Bool = false) throws -> SpendOrganizations {
        SpendOrganizations.parse(fromJSON: try rawResultJSON(
            "near_ai_spend_organizations", params: fresh ? ["fresh": true] : [:]))
    }

    /// Switches the organization Private AI spends from. Throws the daemon's
    /// `near_ai_spend_org_*` label on a refusal, and every refusal changed
    /// nothing.
    func nearAiSelectSpendOrganization(_ organizationID: String) throws {
        _ = try rawResultJSON(
            "near_ai_spend_organization_select", params: ["organization_id": organizationID])
    }

    func nearAiFunding(expected: FundingDestination?) throws -> FundingStatus {
        let params: [String: Any] = expected.map {
            ["expected_organization_id": $0.organizationID,
             "expected_connection_revision": $0.connectionRevision]
        } ?? [:]
        return try call("near_ai_funding", params: params, as: FundingStatus.self)
    }

    /// Begins the ceremony and hands back where to open the browser.
    ///
    /// The URL is served ONCE, here. Nothing re-serves it, so a caller that
    /// drops the returned attempt has to begin again -- which is why this
    /// returns the whole thing rather than just the id.
    ///
    /// It names no provider; the daemon's browser page lists the build's
    /// logins and the person picks one there (owner, 2026-11-02).
    func nearAiCredentialStart() throws -> CredentialAttempt? {
        CredentialAttempt.parse(fromJSON: try rawResultJSON(CredentialSurface.startMethod))
    }

    /// Stops waiting on the browser. The attempt id is optional: the daemon
    /// accepts an unnamed cancel and stops whatever it is running.
    func nearAiCredentialCancel(attemptID: String?) throws {
        _ = try rawResultJSON(
            CredentialSurface.cancelMethod,
            params: CredentialSurface.cancelParams(attemptID: attemptID))
    }

    /// Removes the stored key from this machine.
    ///
    /// Answers the result JSON, so the caller can tell a revoke at NEAR AI
    /// that did not happen (`CredentialSurface.forgetLeftKeyAtService`).
    func nearAiCredentialForget() throws -> String {
        try rawResultJSON(CredentialSurface.forgetMethod)
    }

    /// Copies the sign-in an earlier build kept in the login keychain into
    /// the store this build uses. The daemon's one read of the login
    /// keychain, so macOS may ask for the login password here -- which is why
    /// only a contributor's press of the button ever sends it.
    func nearAiCredentialMigrate() throws {
        _ = try rawResultJSON(CredentialSurface.migrateMethod)
    }

    /// Shape-checks a settings object, refusing rather than returning one
    /// that cannot honestly be sent.
    ///
    /// `static` for the reason `approveParams` is: the rules worth
    /// asserting here are about what does and does not leave, and a rule
    /// that can only be tested through a live socket does not get tested.
    static func settingsParams(_ declarations: [String: Any]) throws -> [String: Any] {
        guard !declarations.isEmpty else { throw SettingsRefusal.nothingDeclared }
        for (key, value) in declarations {
            guard !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw SettingsRefusal.blankKey
            }
            // Checked one key at a time so the refusal can name the key.
            // `NSNull` passes, and must: it is how `ironwire` is turned off
            // and how a root override is cleared, so treating it as an
            // absent value would send "unchanged" where the contributor
            // said "off".
            guard JSONSerialization.isValidJSONObject([key: value]) else {
                throw SettingsRefusal.valueNotEncodable(key: key)
            }
        }
        return declarations
    }

    // MARK: - The local proxy

    /// Writes the `ironwire` declaration, or clears it.
    ///
    /// The object comes from `RoutingSurface.settingsParams`, which spells
    /// off as `null` rather than omitting the key -- absence means off with
    /// no fallback, and a key that is not there is not a change.
    ///
    /// Nothing here waits on the app being started again: the daemon
    /// rebuilds its reader from the new declaration in the same call
    /// (`shared.rebuild_routing`), and the next poll reads it.
    func setIronWire(_ form: RoutingForm) throws -> DaemonSettingsView {
        try setSettings(RoutingSurface.settingsParams(form))
    }

    /// Asks what a running IronWire published about itself.
    ///
    /// Reads one file the daemon can see and this app cannot rely on
    /// finding: a GUI never inherits a login shell, so `$IRONWIRE_HOME`
    /// never reaches it -- and the pointer is written under the real home
    /// directory regardless of that variable, which is exactly why it is
    /// findable from here.
    ///
    /// **Opens no connection and returns no token.** The result carries a
    /// port and, when IronWire said so, the path it wrote its credential
    /// to. Nothing here declares anything or starts anything reading.
    ///
    /// Never throws for a machine without IronWire: that is a well-formed
    /// answer -- the ordinary one -- and not a failed call. What throws is
    /// the call not running at all, which reads the same way.
    func discoverRouting() throws -> RoutingDiscovery {
        RoutingDiscovery.parse(try resultObject("discover_routing", params: [:]))
    }

    /// Asks whether the declared proxy answers on that port with that
    /// credential. Answers in the three-outcome vocabulary
    /// `RoutingProbeOutcome` reads.
    ///
    /// Never throws for an unreachable proxy: that is a well-formed answer,
    /// not a failed call. What throws is the call not running at all.
    func probeRouting(_ form: RoutingForm) throws -> RoutingProbeOutcome {
        RoutingProbeOutcome.parse(try resultObject("probe_routing", params: RoutingSurface.probeParams(form)))
    }

    /// Asks IronWire which tools on this machine are pointed at it.
    ///
    /// The per-tool counterpart, and the reason it exists: declaring a proxy
    /// in *this* app says nothing about whether Codex is configured to send
    /// through it, so a shell that rendered one switch as three verdicts
    /// would be inventing two of them.
    func probeRoutedTools(_ form: RoutingForm) throws -> RoutingEvidence {
        RoutingEvidence.parse(try resultObject("probe_routed_tools", params: RoutingSurface.probeParams(form)))
    }

    /// Redeems `invite` for enrollment. Deliberately never sends
    /// `allowed_hosts` -- the contract's `enroll` entry says the daemon does
    /// not accept one from a socket caller at all (unlike the CLI's
    /// `--allowed-hosts` flag), so there is no parameter here to set one
    /// with.
    ///
    /// On failure this always throws the same `Failure` shape as every
    /// other call, but callers should not surface `failure.message` here:
    /// the contract only ever reports `unavailable` / `enroll-failed` for
    /// this method, on purpose, because the underlying issuer response can
    /// carry a URL or a response body that must never reach a UI. See
    /// `AppModel.enroll(invite:scopes:)` and `FoldersScreenLayout.notice`.
    func enroll(invite: String, scopes: [String] = []) throws -> EnrollResult {
        var params: [String: Any] = ["invite": invite]
        if !scopes.isEmpty { params["scopes"] = scopes }
        return try call("enroll", params: params, as: EnrollResult.self)
    }

    /// Records that the notice after a legacy invite identity moved to a
    /// NEAR AI account was shown. Callers call it only once that notice has
    /// been drawn and the person pressed its button.
    func acknowledgeLegacyInviteMigration() throws {
        _ = try rawResult("acknowledge_legacy_invite_migration", params: [:])
    }

    /// Moves this legacy invite identity to the contributor's NEAR AI
    /// account, because they pressed Move. Blocks for the whole move. A
    /// refusal throws a `Failure` whose message is a `legacy_migration_*`
    /// label; `invite` is sent only after `legacy_migration_invite_needed`.
    func migrateLegacyInvite(invite: String?) throws {
        var params: [String: Any] = [:]
        if let invite { params["invite"] = invite }
        _ = try rawResult("legacy_invite_migrate", params: params)
    }

    /// Records that the void notices with these ids were shown -- see "Void
    /// notices" in the contract. Only the ids actually drawn: there is no
    /// "all", so a void raised after the shell drew is never cleared unseen.
    /// Re-arms nothing.
    func acknowledgeGrantVoids(ids: [UInt64]) throws {
        _ = try rawResult("acknowledge_grant_voids", params: ["ids": ids])
    }

    /// Records that the rewording notices with these ids were shown (K5).
    /// Only the ids actually drawn, with no "all". Changes nothing about the
    /// folders.
    func acknowledgeArmingRewordings(ids: [UInt64]) throws {
        _ = try rawResult("acknowledge_arming_rewordings", params: ["ids": ids])
    }

    /// Replaces the enrolled device's consent scopes. Local config write
    /// only -- no network I/O -- and requires an existing enrollment
    /// (`unavailable` / `not-logged-in` otherwise, per the contract). Used
    /// by the first run's Start: `enroll` is always called with no scopes
    /// (floor scope only), and this call is what actually applies whatever
    /// the contributor ticked on the Uses screen, once they press Start --
    /// see "### `set_consent_scopes`" in the contract.
    @discardableResult
    func setConsentScopes(_ scopes: [String]) throws -> [String] {
        struct Wrapper: Decodable {
            let consentScopes: [String]
            enum CodingKeys: String, CodingKey { case consentScopes = "consent_scopes" }
        }
        let params: [String: Any] = scopes.isEmpty ? [:] : ["scopes": scopes]
        return try call("set_consent_scopes", params: params, as: Wrapper.self).consentScopes
    }

    /// Counts by `reason_label` across entries that ARE on the queue. It does
    /// not explain sessions the watcher never queued, and the UI must not
    /// claim it does.
    func queueOutcomeCounts() throws -> [String: Int] {
        struct Wrapper: Decodable { let reasons: [String: Int] }
        return try call("queue_outcome_counts", as: Wrapper.self).reasons
    }

    // MARK: - Decide

    /// What one `approve` call acts on. The three selectors are mutually
    /// exclusive on the wire, so they are mutually exclusive here too.
    ///
    /// `all` has no caller in this shell yet; it is modelled anyway because
    /// the contract has it and a caller that needs it should not have to
    /// reopen `approveParams` to get it.
    enum ApproveTarget {
        case all
        case project(String)
        case entry(String)
    }

    /// Builds the `approve` parameters.
    ///
    /// `static` and free of the socket on purpose: the one rule worth
    /// testing here -- that no answer means no key -- has no other seam it
    /// can be asserted at. A `nil` verdict OMITS `outcome` entirely; it must
    /// never become `NSNull` or `""`, both of which the daemon refuses with
    /// `bad_params` / `outcome-invalid` and approves nothing for. The Linux
    /// shell's equivalent is `approve_params` in
    /// `crates/trace-commons-contributor-gtk/src/ui/queue.rs`.
    static func approveParams(
        target: ApproveTarget,
        verdict: ContributorVerdict?,
        correction: String? = nil
    ) -> [String: Any] {
        var params: [String: Any]
        switch target {
        case .all:
            params = ["all": true]
        case .project(let projectID):
            params = ["project_id": projectID]
        case .entry(let entryID):
            params = ["entry_id": entryID]
        }
        if let verdict {
            params["outcome"] = verdict.rawValue
        }
        // Omitted on the same rule as `outcome`, and for a sharper reason:
        // an empty string is not the absence of a correction. Sending one
        // would declare `correction_included` on the envelope for content
        // that is not there, which is the declaration/payload disagreement
        // the consent flags exist to prevent. `CorrectionCopy.toSend`
        // trims and answers `nil` for a box that holds nothing.
        //
        // The daemon refuses a correction sent with anything but `partly`
        // or `failed`, and refuses one sent with `all` or `project_id`.
        // Neither rule is re-implemented here -- the sheet does not offer
        // the field in those cases -- so a correction arriving with the
        // wrong companions surfaces as a refusal rather than being dropped.
        if let correction, let text = CorrectionCopy.toSend(correction) {
            params["correction"] = text
        }
        return params
    }

    /// Approves exactly one entry, by the id `list_pending` gave the caller.
    ///
    /// One-click submit means this no longer requires a preview: where none
    /// was pinned, the daemon builds and pins the envelope itself before
    /// approving (see `docs/superpowers/specs/2026-08-20-one-click-submit-design.md`,
    /// "What this changes"). The full response is returned rather than just
    /// `approved` -- `ApproveResponse.toast` is how a caller renders it.
    ///
    /// `verdict` is the contributor's answer to the preview sheet's outcome
    /// question, and defaults to none: unanswered is the expected state and
    /// never an error.
    ///
    /// `correction` is what the contributor wrote in the correction box,
    /// which the sheet only offers under `partly` and `failed`. Blank or
    /// absent sends no key at all, and the call is then byte-identical to
    /// the one this shell made before the box existed.
    @discardableResult
    func approve(
        entryID: String,
        verdict: ContributorVerdict? = nil,
        correction: String? = nil
    ) throws -> ApproveResponse {
        try call(
            "approve",
            params: Self.approveParams(
                target: .entry(entryID),
                verdict: verdict,
                correction: correction
            ),
            as: ApproveResponse.self
        )
    }

    /// Approves every pending entry in one project, by the id `entry_value`
    /// publishes on each queue row (`project_id`) -- never `project_label`,
    /// which the daemon does not accept for this call and which is not
    /// guaranteed unique across projects in the first place. An id naming no
    /// project the daemon knows comes back as `bad_params` /
    /// `project-id-unrecognized`, thrown as a `Failure` like any other
    /// refusal -- a caller must not fold that into a skip.
    ///
    /// A `verdict` supplied here applies to every entry the approval covers,
    /// which is what `Submit all as...` means by answering once for a group.
    @discardableResult
    func approve(projectID: String, verdict: ContributorVerdict? = nil) throws -> ApproveResponse {
        try call(
            "approve",
            params: Self.approveParams(target: .project(projectID), verdict: verdict),
            as: ApproveResponse.self
        )
    }

    /// Returns an approved entry to `pending`. This is what the five-second
    /// undo is built on.
    func cancel(entryID: String) throws {
        _ = try rawResult("cancel", params: ["entry_id": entryID])
    }

    /// Undo for exactly these entries, with the core's sentence for any that
    /// had already been sent.
    func cancel(entryIDs: [String], approvedAt: String?) throws -> DaemonData.CancelResult {
        var params: [String: Any] = ["entry_ids": entryIDs]
        if let approvedAt { params["approved_at"] = approvedAt }
        return try call("cancel", params: params, as: DaemonData.CancelResult.self)
            .validated(for: entryIDs.count)
    }

    func dismiss(entryID: String) throws {
        _ = try rawResult("dismiss", params: ["entry_id": entryID])
    }

    // MARK: - Withdraw

    /// Withdraws one already-submitted trace. Real network I/O, and the one
    /// irreversible thing this app can ask the server to do.
    ///
    /// Returns the tier the server applied (`distribution_reach`), which is
    /// the whole point of the call: withdrawal means different things
    /// depending on how far a trace travelled, and a shell that reports a
    /// generic "withdrawn" lets a contributor believe in an erasure they did
    /// not get. See `WithdrawalReach`.
    ///
    /// **This always fails today**, with `unavailable` /
    /// `account-session-required`, before any request leaves the machine.
    /// Withdrawal is authenticated by an account session -- deliberately not
    /// the device key that authenticates every other call here, so that
    /// withdrawal survives losing the device that submitted the trace -- and
    /// the daemon only ever holds a device key
    /// (`crates/trace-commons-contributor/src/daemon/withdraw.rs`). That
    /// label is distinct on purpose so a shell can say what is missing
    /// instead of showing a bare failure; callers must route it separately
    /// rather than letting it read as "we tried and something went wrong".
    ///
    /// There is no bulk wrapper here. The contract's `withdraw_bulk` reports
    /// only `withdrawn`/`failed` counts and never a per-trace tier, and it
    /// selects its targets from the local history cache's status, which can
    /// be stale -- so it cannot support an honest confirmation. See
    /// `docs/superpowers/plans/macos-withdrawal-ui-report.md`.
    func withdraw(submissionID: String) throws -> WithdrawalOutcome {
        try call("withdraw", params: ["submission_id": submissionID], as: WithdrawalOutcome.self)
    }

    // MARK: - Public profile

    /// The daemon's answer to all three profile calls. They share one shape
    /// on purpose, so a client parses one thing whichever call it made.
    ///
    /// `handlePersisted` is present on `set` and `clear` only, and it is
    /// **not** whether the call worked -- see `AppModel.claimHandle`. It
    /// reports whether the daemon managed to write its local copy of a
    /// profile the server has already accepted.
    ///
    /// `publicURL` is null by contract today: the daemon knows the origin
    /// it uploads to, not the origin the community site serves profiles
    /// from, and will not invent a link that does not resolve.
    struct PublicProfile: Decodable {
        let onRoster: Bool
        let handle: String?
        let bio: String?
        let publicSince: Date?
        let publicURL: String?
        let handlePersisted: Bool?

        enum CodingKeys: String, CodingKey {
            case onRoster = "on_roster"
            case handle
            case bio
            case publicSince = "public_since"
            case publicURL = "public_url"
            case handlePersisted = "handle_persisted"
        }
    }

    /// The locally cached profile. No network I/O: there is no
    /// `GET /v1/community/profile` for a contributor's own row, so this is
    /// what this device last published rather than what the roster holds
    /// this second. Fails with `not-logged-in` on an unenrolled device.
    func publicProfile() throws -> PublicProfile {
        try call("get_public_profile", as: PublicProfile.self)
    }

    /// Claims or updates the public handle. Real network I/O.
    ///
    /// `bio` is sent explicitly as null when there is none: the `PUT`
    /// replaces the whole profile, so "leave the bio alone" is not
    /// something the server can be asked for, and the daemon refuses an
    /// omitted `bio` rather than guessing which was meant.
    ///
    /// The handle is not validated here. The daemon and the server share
    /// one copy of those rules; a second copy in this app is how a handle
    /// this app accepts becomes one the server refuses.
    func setPublicProfile(handle: String, bio: String?) throws -> PublicProfile {
        try call(
            "set_public_profile",
            params: ["handle": handle, "bio": bio ?? NSNull()],
            as: PublicProfile.self
        )
    }

    /// Withdraws the public handle from the roster. Real network I/O.
    func clearPublicProfile() throws -> PublicProfile {
        try call("clear_public_profile", as: PublicProfile.self)
    }

    // MARK: - Pause

    struct PauseResult: Decodable {
        let paused: Bool
        let pausedUntil: Date?

        enum CodingKeys: String, CodingKey {
            case paused
            case pausedUntil = "paused_until"
        }
    }

    @discardableResult
    func pause(until: Date? = nil) throws -> PauseResult {
        var params: [String: Any] = [:]
        if let until {
            let formatter = ISO8601DateFormatter()
            formatter.formatOptions = [.withInternetDateTime]
            params["until"] = formatter.string(from: until)
        }
        return try call("pause", params: params, as: PauseResult.self)
    }

    func resume() throws {
        _ = try rawResult("resume")
    }

    // MARK: - Preview body (in-process only)

    /// Opens the redacted body for `entryID`. Blocks for the redaction pass.
    /// How many times `needle` appears in the entry's PRE-redaction session
    /// text, or nil if that could not be checked.
    ///
    /// The one call in this client that reads unredacted bytes, and it is
    /// allowed to because it returns a number and nothing else. It is what
    /// tells "the scrubber took it out" apart from "it was never here",
    /// which the redacted-body search cannot.
    func searchOriginal(entryID: String, needle: String) -> Int? {
        daemon.searchOriginal(entryID: entryID, needle: needle)
    }

    func openPreview(entryID: String) throws -> TCPreview {
        try daemon.openPreview(entryID: entryID)
    }

    /// The turn index over the body whose digest is `bodyDigest`, or nil
    /// when the core refused (a changed body among them) or this client is
    /// not over a live daemon. Nil is never an empty index.
    func previewTurns(entryID: String, bodyDigest: String) -> PreviewTurns? {
        guard let live = daemon as? TCDaemon else { return nil }
        return PreviewTurns.decode(
            fromJSON: TCPreviewTurns.turnsJSON(daemon: live, entryID: entryID, bodyDigest: bodyDigest))
    }

    #if DEBUG
    /// K2 (#1173): whether this daemon is running a developer dry run, as
    /// its own `status` reports it. False when the call fails.
    func devDryRunActive() -> Bool {
        guard let data = try? rawResult("status") else { return false }
        return DaemonDataWiring.devDryRun(fromStatus: data)
    }
    #endif

    // MARK: - Plumbing

    /// Shared by focused protocol extensions while raw daemon framing stays
    /// centralized in this type.
    func call<T: Decodable>(
        _ method: String,
        params: [String: Any] = [:],
        as type: T.Type
    ) throws -> T {
        let raw = try rawResult(method, params: params)
        return try DaemonDecoding.decoder().decode(T.self, from: raw)
    }

    /// Issues one call and unwraps `{"id":..,"result":{..}}`, turning
    /// `{"error":{"code":..,"message":..}}` into a thrown `Failure`. The
    /// message is always a fixed label by contract, so it is safe to show.
    /// A call's result as an object, for the two probes -- whose answers are
    /// unions over three outcomes rather than one fixed shape, and whose
    /// unreadable cases are defined to degrade rather than to throw. Decoded
    /// once here so `RoutingProbeOutcome` and `RoutingEvidence` do the
    /// degrading, in the target where it is tested.
    private func resultObject(_ method: String, params: [String: Any] = [:]) throws -> [String: Any] {
        let data = try rawResult(method, params: params)
        guard let object = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw Failure(code: "unavailable", message: "unparseable-response")
        }
        return object
    }

    /// A call's result as raw JSON text, for the surfaces in `TCShellCore`
    /// that own their own decoding and their own degrading -- so the decoder
    /// the tests exercise is the decoder production runs.
    private func rawResultJSON(_ method: String, params: [String: Any] = [:]) throws -> String {
        String(decoding: try rawResult(method, params: params), as: UTF8.self)
    }

    private func rawResult(_ method: String, params: [String: Any] = [:]) throws -> Data {
        let paramsJSON: String
        if params.isEmpty {
            paramsJSON = "{}"
        } else {
            let data = try JSONSerialization.data(withJSONObject: params)
            paramsJSON = String(decoding: data, as: UTF8.self)
        }
        let response = daemon.call(method, params: paramsJSON)
        guard let data = response.data(using: .utf8),
              let object = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        else {
            throw Failure(code: "unavailable", message: "unparseable-response")
        }
        if let error = object["error"] as? [String: Any] {
            let view = (object["result"] as? [String: Any])?["view"] as? [String: Any]
            throw Self.failure(
                code: error["code"] as? String ?? "unavailable",
                message: error["message"] as? String ?? "unknown",
                view: view
            )
        }
        guard let result = object["result"] else {
            throw Failure(code: "unavailable", message: "missing-result")
        }
        return try JSONSerialization.data(withJSONObject: result)
    }
}

// MARK: - Event parsing

enum DaemonEventParser {
    static func parse(_ json: String) -> DaemonEvent {
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let name = object["event"] as? String
        else { return .unknown("unparseable") }
        let payload = object["data"] as? [String: Any] ?? [:]
        switch name {
        case "snapshot":
            guard let data = try? JSONSerialization.data(withJSONObject: payload),
                  let pending = try? DaemonDecoding.pendingEntries(from: data)
            else { return .queueChanged }
            struct StatusWrapper: Decodable { let status: DaemonStatus }
            let status = (try? DaemonDecoding.decoder().decode(StatusWrapper.self, from: data))?.status
            return .snapshot(pending: pending, status: status ?? .unknown)
        case "feature_flags_changed":
            return .featureFlagsChanged
        case "queue_changed":
            return .queueChanged
        case "status_changed":
            return .statusChanged
        case "digest_due":
            return .digestDue(
                pending: payload["pending"] as? Int ?? 0,
                contributed: payload["contributed"] as? Int ?? 0,
                contributedProjects: payload["contributed_projects"] as? [String] ?? [],
                creditPending: payload["credit_pending"] as? Double ?? 0,
                text: payload["text"] as? String ?? ""
            )
        case "reengage_due":
            guard let payloadData = try? JSONSerialization.data(withJSONObject: payload),
                  let due = try? DaemonDataDecoding.decoder().decode(DaemonData.ReengageDue.self, from: payloadData)
            else { return .unknown(name) }
            return .reengageDue(due)
        case "near_ai_balance_changed":
            return .nearAiBalanceChanged
        case "resync_required":
            return .resyncRequired
        case "lagged":
            return .lagged(skipped: payload["skipped"] as? Int ?? 0)
        case "preview_ready":
            guard let payloadData = try? JSONSerialization.data(withJSONObject: payload),
                  let result = try? DaemonDecoding.decoder()
                      .decode(PreviewRequestResult.self, from: payloadData)
            else { return .unknown(name) }
            return .previewReady(result)
        case "witness_review_ready":
            guard let entryID = payload["entry_id"] as? String else { return .unknown(name) }
            return .witnessReviewReady(
                entryID: entryID,
                failure: DaemonClient.witnessReviewFailure(from: payload)
            )
        default:
            return .unknown(name)
        }
    }
}
