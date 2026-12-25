import Foundation
import Observation
import TCBridge
import TCShellCore

/// The Traces tab's data (R6 of #1173), read through `DaemonDataClient`.
///
/// It reloads on every event that can change the tree. The tree is redrawn
/// only from a successful read: a failed refresh keeps the last tree and
/// says the core is not answering, rather than drawing an empty one.
@MainActor
@Observable
final class TracesStore {
    enum Phase: Equatable {
        case loading
        case loaded
        case failed(DaemonDataError)
    }

    private(set) var phase: Phase = .loading
    private(set) var tree = TracesTree(tools: [], unplaced: []) {
        didSet { narrow() }
    }
    /// Every folder of the last read, whatever the idle filter and "Show
    /// ignored folders" leave in `tree`. Home asks it whether any folder is
    /// watched (#1888 review): the filtered tree can be empty while folders
    /// are watched.
    private(set) var everyFolder: [TracesTree.FolderNode] = []
    /// Whether the tree draws folders set to ignore (the View menu's "Show
    /// ignored folders"; shown by default, as #1146). Changing it redraws
    /// the tree from the last read, without asking the core again.
    var showsIgnored = true {
        didSet {
            guard showsIgnored != oldValue, let read = lastRead else { return }
            tree = Self.build(read, showsIgnored: showsIgnored, keepsOrder: keepsOrder, idleOnly: idleOnly)
        }
    }

    /// The Traces search (owner, 2026-10-12): the tree narrows to the
    /// folders and sessions whose words contain it, on this Mac's last read;
    /// nothing is asked of the core. Empty shows the whole tree.
    ///
    /// This is what the field holds, keystroke by keystroke. The tree
    /// narrows to it `searchDelay` after the last keystroke
    /// (`appliedSearch`), so typing a word narrows once rather than once per
    /// letter; clearing it shows the whole tree at once.
    var searchText = "" {
        didSet {
            guard searchText != oldValue else { return }
            scheduleSearch()
        }
    }

    /// The search the tree is narrowed by: `searchText`, once typing paused.
    private(set) var appliedSearch = ""

    /// The tree as drawn: `tree` narrowed by `appliedSearch`. Stored, not
    /// computed: the view reads it several times a pass, and narrowing on
    /// every read redid the match each time.
    private(set) var shownTree = TracesTree(tools: [], unplaced: [])

    /// How long after the last keystroke the tree narrows.
    @ObservationIgnored var searchDelay: Duration = .milliseconds(150)
    @ObservationIgnored private var searchTask: Task<Void, Never>?
    /// How many times the tree has been narrowed. For tests.
    @ObservationIgnored private(set) var narrowings = 0

    private func narrow() {
        narrowings += 1
        shownTree = (arranged ? tree.arranged(by: folderOrder) : tree).matching(appliedSearch)
    }

    // MARK: The person's folder order

    /// The folders in the order the person dragged them into (owner,
    /// 2026-11-02), by folder id, kept on this Mac. Drawn while `arranged`;
    /// folders it does not name follow, in the order the core's answers.
    private(set) var folderOrder: [String] = []
    /// Whether the folders are drawn in `folderOrder`: from a drag or a
    /// move, or "Your order" in the order control, until another order is
    /// chosen there. The core's order still decides the sessions in a
    /// folder.
    private(set) var arranged = false
    /// Where both are kept; nil keeps them for this window only.
    @ObservationIgnored private let orderDefaults: UserDefaults?
    static let folderOrderKey = "traces.folderOrder"
    static let arrangedKey = "traces.folderOrderArranged"

    /// Moves `moved` onto `target`, and draws the folders in the person's
    /// order from now on. Against every folder, not only those a search
    /// leaves drawn, so a move made while searching keeps the others in
    /// place.
    func moveFolder(_ moved: String, onto target: String) {
        let shown = (arranged ? tree.arranged(by: folderOrder) : tree).folders.map(\.id)
        guard moved != target, shown.contains(moved), shown.contains(target) else { return }
        folderOrder = TracesTree.moving(moved, onto: target, shown: shown, order: folderOrder)
        arrange(true)
    }

    /// Moves a folder one place up (`by: -1`) or down (`by: 1`) in the
    /// folders as drawn: the row's Move up and Move down.
    func moveFolder(_ id: String, by step: Int) {
        let shown = shownTree.folders.map(\.id)
        guard let index = shown.firstIndex(of: id), shown.indices.contains(index + step) else { return }
        moveFolder(id, onto: shown[index + step])
    }

    /// Whether `id` can move one place `step` in the folders as drawn.
    func canMoveFolder(_ id: String, by step: Int) -> Bool {
        let shown = shownTree.folders.map(\.id)
        guard let index = shown.firstIndex(of: id) else { return false }
        return shown.indices.contains(index + step)
    }

    /// "Your order" in the order control: the arrangement last made, or,
    /// with none yet, the folders as drawn now.
    func showArranged() {
        if folderOrder.isEmpty { folderOrder = shownTree.folders.map(\.id) }
        arrange(true)
    }

    private func arrange(_ on: Bool) {
        arranged = on
        orderDefaults?.set(folderOrder, forKey: Self.folderOrderKey)
        orderDefaults?.set(on, forKey: Self.arrangedKey)
        narrow()
    }

    private func scheduleSearch() {
        searchTask?.cancel()
        searchTask = nil
        let query = searchText
        guard !query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            applySearch(query)
            return
        }
        let delay = searchDelay
        searchTask = Task { [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled else { return }
            self?.applySearch(query)
        }
    }

    private func applySearch(_ query: String) {
        searchTask = nil
        guard query != appliedSearch else { return }
        appliedSearch = query
        narrow()
    }

    /// Waits for a pending search to narrow the tree. For tests.
    func searchSettled() async {
        await searchTask?.value
    }

    // MARK: The nudge (re-engagement)

    /// The order chosen with the order control (`list_pending {order}`).
    /// Suggested first until another is chosen (Ron, 2026-10-09): a
    /// segmented control always shows which order the list is in.
    private(set) var order: DaemonData.PendingOrder? = .suggested
    /// Narrowed to the idle sessions the idle card named
    /// (`list_pending {filter: "idle_sessions"}`), by its Review.
    private(set) var idleOnly = false
    /// An idle filter requested before any client was attached
    /// (`requestIdleOnly`), applied by the first attach to one.
    private var idleRequested = false
    /// A row's tags in the core's words (`tc_nudge_entry_tags_json`), by
    /// entry id; rows with nothing to draw are absent.
    private(set) var rowTags: [String: NudgeEntryTags] = [:]
    /// A nudge request in flight.
    private(set) var nudgeBusy = false
    /// The last nudge request the core refused, until the next one.
    private(set) var nudgeError: DaemonDataError?
    /// The core's fixed nudge words, decoded once.
    let nudgeCopy: NudgeCopy? = NudgeCopy.decode(fromJSON: TCCoreCopy.nudgeCopyJSON())

    /// Whether the tree keeps the core's order: whenever an order is set.
    var keepsOrder: Bool { order != nil }

    /// The idle or backlog card, in the daemon's words; nil when it has
    /// none to show here. The idle card is not drawn while its own Review
    /// has the list narrowed to the traces it named: the list is already
    /// the answer to it, and its Show all is the way back.
    var nudgeCard: NudgeSurface.Card? {
        guard let card = NudgeSurface.card(status?.nudge, on: .traces) else { return nil }
        return idleOnly && card.kind == .idleSessions ? nil : card
    }

    typealias Read = (entries: [DaemonData.QueueEntry], projects: [ProjectRow], settings: DaemonData.Settings?)

    nonisolated static func build(
        _ read: Read, showsIgnored: Bool, keepsOrder: Bool, idleOnly: Bool
    ) -> TracesTree {
        TracesTree.build(
            entries: read.entries, projects: read.projects, settings: read.settings,
            scansWhenUnset: Self.scansWhenUnset, showsIgnored: showsIgnored,
            keepsOrder: keepsOrder, onlyWithSessions: idleOnly)
    }

    /// A session row's lines in the core's words, worked out once per read
    /// rather than on every redraw: each is a call into the core, and a
    /// row is redrawn on every change anywhere in the tree.
    struct RowLines: Equatable, Sendable {
        let ineligible: String?
        let attestation: String?
        let tone: PrivateInferenceTone
    }

    /// One read, made ready to draw: the tree, each row's tags and lines,
    /// and each folder's Submit all offer.
    struct Derived: Sendable {
        let tree: TracesTree
        let tags: [String: NudgeEntryTags]
        let lines: [String: RowLines]
        let offers: [OfferInput: GroupSubmitOffer]
    }

    /// Everything a read is turned into before it is drawn. Off the main
    /// thread: with a few hundred sessions waiting this is hundreds of calls
    /// into the core, and it used to run on the main thread on every event.
    nonisolated static func derive(
        _ read: Read, showsIgnored: Bool, keepsOrder: Bool, idleOnly: Bool, copy: PrivateInferenceCopy?
    ) -> Derived {
        var lines: [String: RowLines] = [:]
        for entry in read.entries {
            lines[entry.entryId] = rowLines(entry, copy: copy)
        }
        let tree = build(read, showsIgnored: showsIgnored, keepsOrder: keepsOrder, idleOnly: idleOnly)
        var offers: [OfferInput: GroupSubmitOffer] = [:]
        for folder in tree.folders {
            let input = offerInput(folder, idleOnly: idleOnly)
            if offers[input] == nil { offers[input] = offer(input) }
        }
        return Derived(tree: tree, tags: rowTags(read.entries), lines: lines, offers: offers)
    }

    nonisolated static func rowLines(_ entry: DaemonData.QueueEntry, copy: PrivateInferenceCopy?) -> RowLines {
        RowLines(
            ineligible: ineligibleLine(entry, copy: copy),
            attestation: attestationLine(entry, copy: copy),
            tone: attestationTone(entry))
    }

    /// Each row's lines from the last read, by entry id.
    private(set) var rowLines: [String: RowLines] = [:]

    /// A row's lines: from the last read, or worked out now for a row that
    /// read did not hold.
    func lines(_ entry: DaemonData.QueueEntry) -> RowLines {
        rowLines[entry.entryId] ?? Self.rowLines(entry, copy: inferenceCopy)
    }

    /// Asks the core for the list in `order`.
    func setOrder(_ order: DaemonData.PendingOrder) async {
        let wasArranged = arranged
        if arranged { arrange(false) }
        guard order != self.order || !wasArranged else { return }
        self.order = order
        await load()
    }

    /// Narrows the list to the idle sessions, or leaves the filter.
    func showIdleOnly(_ on: Bool) async {
        idleOnly = on
        await load()
    }

    /// The idle filter asked for from outside the list -- a notification's
    /// Review, or the menu-bar panel row -- which can arrive before a
    /// freshly opened window has attached its client. With no client yet it
    /// is held, and the first attach to a client applies it instead of
    /// clearing it.
    func requestIdleOnly() async {
        guard client != nil else {
            idleRequested = true
            return
        }
        await showIdleOnly(true)
    }

    /// A card button: its request, then its place. Review narrows (or, on
    /// the backlog card, widens) the list here; Not now goes nowhere. A
    /// refusal is kept and said by the card; a Review still opens its list,
    /// since looking changes nothing.
    func perform(_ intent: NudgeSurface.Intent) async {
        guard !nudgeBusy else { return }
        let effect = NudgeSurface.effect(intent)
        let mine = attachment
        nudgeBusy = true
        defer { if mine == attachment { nudgeBusy = false } }
        nudgeError = nil
        do {
            try await NudgeSurface.send(effect, through: try attached())
        } catch {
            guard mine == attachment else { return }
            nudgeError = error as? DaemonDataError ?? .undecodable(method: "nudge")
            guard case .traces? = effect.destination else { return }
        }
        guard mine == attachment else { return }
        if case .traces(let idle)? = effect.destination { idleOnly = idle }
        await load()
    }

    /// Each row's tags, in the core's words, by entry id.
    nonisolated static func rowTags(_ entries: [DaemonData.QueueEntry]) -> [String: NudgeEntryTags] {
        var tags: [String: NudgeEntryTags] = [:]
        for entry in entries {
            guard let input = NudgeEntryTags.input(for: entry),
                  let decoded = NudgeEntryTags.decode(fromJSON: TCCoreCopy.nudgeEntryTagsJSON(entryJSON: input)),
                  !decoded.isEmpty
            else { continue }
            tags[entry.entryId] = decoded
        }
        return tags
    }
    /// The last successful read the tree was built from.
    @ObservationIgnored private var lastRead: (entries: [DaemonData.QueueEntry], projects: [ProjectRow], settings: DaemonData.Settings?)?
    /// The `set_project_mode` write in flight, by folder id.
    private(set) var writing: Set<String> = []
    /// The last `status` read; nil when it has not been read or failed. The
    /// badge is its `decisions_owed`, never `queue_depth`.
    private(set) var status: DaemonData.Status?
    /// The last `tool_destinations` read: the core's verdict on where each
    /// tool's sessions go. Nil when unread or unreadable, and then the map
    /// draws no session flow at all.
    private(set) var destinations: DaemonData.ToolDestinations?
    /// A review action (R7) in flight, by entry id.
    private(set) var acting: Set<String> = []
    /// The session last kept on this Mac, while its undo is offered.
    private(set) var lastKept: String?
    /// The entry the window last dismissed, for its card on the Traces
    /// map and tab (`MapTransferFeed`); nil until one is.
    private(set) var lastDismissed: String?
    /// The last review action the core refused, by entry id.
    private(set) var actionError: (entryId: String, error: DaemonDataError, action: ReviewAction)?

    /// The Traces badge: decisions owed, unknown (a dash) when the core did
    /// not say, never a count derived from the queue.
    var decisionsOwed: Int? { status?.decisionsOwed }
    /// The last write the core refused, by folder id (or tool id for a
    /// source declaration). It stays beside that row until the next write to
    /// it: a reload does not clear it, and it never stands in for the core
    /// being down.
    private(set) var writeErrors: [String: DaemonDataError] = [:]

    /// The app's live client (`AppModel.daemonData`), attached by the
    /// window when the daemon starts; nil while it is not running.
    private(set) var client: (any DaemonDataClient)?
    /// The last folder change whose result differed from what the
    /// confirmation promised, in the core's words
    /// (`tc_project_ignore_reconciled_text`).
    private(set) var folderNotice: String?
    /// Each load's number; a load that finishes after a newer one started is
    /// dropped, so an older read never overwrites a newer tree.
    private var generation = 0
    /// Bumped only by `attach`, not by a load: a write that started against
    /// an older client is dropped when it answers, whatever it says, so its
    /// refusal, notice or undo is never drawn on the new client's tab. (A
    /// load on the same client must not drop a write's answer.)
    private var attachment = 0
    /// True while no client is attached because the daemon is still
    /// starting (set by `attach`). `run` then reads nothing and the screen
    /// stays loading: start-up is not the core being down. Any other nil
    /// client fails as an unreachable core.
    private(set) var awaiting = false

    /// The tab's words, from the core (`tc_monitor_traces_copy_json`),
    /// decoded once rather than on every redraw. Nil leaves a label out
    /// rather than writing one here.
    let words: MonitorTracesCopy? = MonitorTracesCopy.decode(fromJSON: TCCoreCopy.monitorTracesCopyJSON())
    /// The consent gate's words, from the core, decoded once rather than on
    /// every redraw. Without them Contribute stays disarmed: the shell never
    /// words consent itself.
    let consent: ConsentCopy? = TCConsentCopy.copyJSON().flatMap(ConsentCopy.decode(fromJSON:))
    /// The core's disclosure bundle (`tc_contributor_disclosure_copy_json`),
    /// decoded once for the whole app: the review card's verdict and
    /// correction words and the longest correction the daemon accepts, the
    /// folder inspector's and the tree's folder mode names, Submit all as's
    /// outcome words, and History's filter labels. Every one of those reads
    /// this copy, so no two can hold different words. Without it the card
    /// draws no verdict and Contribute stays disarmed.
    nonisolated static let disclosureCopy: ContributorDisclosureCopy? =
        ContributorDisclosureCopy.decode(fromJSON: TCCoreCopy.contributorDisclosureCopyJSON())
    /// `disclosureCopy`, for a view that holds this store.
    var disclosure: ContributorDisclosureCopy? { Self.disclosureCopy }
    /// The session whose last Contribute the daemon refused because its
    /// correction looked like it held a credential. Nothing was sent; the
    /// card says the core's headline and body for it, in place of the
    /// generic refusal, until the next action on that session.
    private(set) var correctionRefused: String?

    /// A Contribute the core took, while its hold lets it be taken back:
    /// the core's toast for it, and whether Undo (`cancel`) is offered.
    struct Contributed: Equatable {
        let entryId: String
        let toast: SubmitToast
        /// The session's folder name, for #1146's "{label} approved"; nil
        /// when the tree no longer lists the session.
        var label: String? = nil
        /// When the core took it, on this machine's clock: the card counts
        /// up from here (the accepted count-up, never a countdown).
        var at = Date()
        /// "Data redaction has begun.", on the first Submit of this app run
        /// that went to the privacy witness; nil on every other.
        var redactionBegun: String? = nil
    }

    /// When to say "Data redaction has begun.": once per app run, over the
    /// person's own Submits. Injectable for tests.
    var redactionNotice: RedactionBegunNotice = .appRun

    /// The last contribution, until it is undone or another is made.
    private(set) var lastContributed: Contributed?

    /// A folder's Submit all the core took, while its hold lets it be taken
    /// back (`cancel` with the entries that Submit approved).
    struct ContributedFolder: Equatable {
        let projectId: String
        /// How many traces the Submit approved.
        let approved: UInt64
        /// The traces the Submit approved; nil from an older core.
        let approvedIds: [String]?
        let approvedAt: String?
        let toast: SubmitToast
        var label: String? = nil
        var at = Date()
        /// See `Contributed.redactionBegun`.
        var redactionBegun: String? = nil
    }

    private(set) var lastContributedFolder: ContributedFolder?
    /// The folder whose Submit all is in flight, apart from `writing`,
    /// which a mode change also holds: only a bulk approve is a demand on
    /// the inspector (Ron's `submit:` key in `useInspectorDemand`).
    private(set) var submittingFolder: String?

    /// The sample set drawn, in a debug build over sample data; nil over
    /// the daemon. `sampleUnknown` is a `TRACE_COMMONS_SAMPLE` that named no
    /// set, so the fallback is never silent.
    private(set) var sample: String?
    private(set) var sampleUnknown: Bool

    init(
        client: (any DaemonDataClient)?, sample: String? = nil, sampleUnknown: Bool = false,
        orderDefaults: UserDefaults? = .standard
    ) {
        self.client = client
        self.sample = sample
        self.sampleUnknown = sampleUnknown
        self.orderDefaults = orderDefaults
        folderOrder = orderDefaults?.stringArray(forKey: Self.folderOrderKey) ?? []
        arranged = orderDefaults?.bool(forKey: Self.arrangedKey) ?? false
    }

    /// Follows a new client (or none). Nothing the old one reported is
    /// drawn or acted on: the tree empties, the badge and routes read
    /// unknown, and the tab is loading until the new client answers; a load
    /// or write still in flight from the old one is dropped. Its refusals,
    /// notices and undo offers go too: Undo would otherwise send `cancel` to
    /// the new daemon. (A failed read from the same client still keeps the
    /// last tree.)
    func attach(_ client: (any DaemonDataClient)?, awaiting: Bool = false) {
        self.client = client
        self.awaiting = awaiting && client == nil
        generation += 1
        attachment += 1
        phase = .loading
        tree = TracesTree(tools: [], unplaced: [])
        everyFolder = []
        lastRead = nil
        status = nil
        destinations = nil
        acting = []
        writing = []
        lastKept = nil
        lastContributed = nil
        lastContributedFolder = nil
        submittingFolder = nil
        correctionRefused = nil
        actionError = nil
        writeErrors = [:]
        folderNotice = nil
        // A new daemon starts unfiltered, unless the filter was asked for
        // before any client was here to load it.
        idleOnly = client != nil && idleRequested
        if client != nil { idleRequested = false }
        rowTags = [:]
        rowLines = [:]
        offers = [:]
        nudgeBusy = false
        nudgeError = nil
        // A new client is a new daemon: no undo, toast or refusal from the
        // old one survives into it.
        lastKept = nil
        lastContributed = nil
        actionError = nil
        writeErrors = [:]
    }

    /// Marks the data as a sample set in a debug build; nil over the daemon.
    func markSample(_ sample: String?, unknown: Bool) {
        self.sample = sample
        sampleUnknown = unknown
    }

    /// The attached client, or the core-down error when there is none, so
    /// every read and write without a daemon fails as an unreachable core.
    func attached() throws -> any DaemonDataClient {
        guard let client else { throw DaemonDataError.unreachable }
        return client
    }

    // MARK: The core's words for a row

    /// The core's words for an armed folder's disclosure, by the name the
    /// daemon chose (`automatic_disclosure`). Empty for a folder that is not
    /// armed, or a name the core does not know: nothing is said rather than
    /// a guess at which wording is true.
    func disclosureLines(_ disclosure: String?) -> [String] {
        armedDisclosure(disclosure)?.lines ?? []
    }

    /// The whole copy for an armed folder's disclosure: the one sentence a
    /// card shows, and the long form behind it. Nil on the same terms as
    /// `disclosureLines` being empty.
    func armedDisclosure(_ disclosure: String?) -> AutomaticGrantCopy? {
        guard let disclosure else { return nil }
        if let known = disclosureCopies[disclosure] { return known }
        let copy = AutomaticGrantCopy.decode(
            fromJSON: TCCoreCopy.automaticGrantCopyJSON(disclosure: disclosure))
        disclosureCopies[disclosure] = copy
        return copy
    }

    @ObservationIgnored private var disclosureCopies: [String: AutomaticGrantCopy?] = [:]

    /// The eligibility and attestation sentences' fallbacks, from the core.
    let inferenceCopy: PrivateInferenceCopy? = PrivateInferenceCopy.decode(fromJSON: TCPrivateInference.copyJSON() ?? "")

    /// The shared eligibility table, as `AppModel` wires it.
    nonisolated static let eligibilityCalls = EligibilityCalls(
        stateLine: { TCContributionEligibility.stateLine(state: $0) },
        stateTone: { TCContributionEligibility.stateTone(state: $0) },
        control: { TCContributionEligibility.control(state: $0) },
        reasonLine: { TCContributionEligibility.reasonLine(reason: $0) },
        withheldLine: { TCContributionEligibility.withheldLine(withheld: $0) },
        groupControl: { TCContributionEligibility.groupControl(pending: $0, contributable: $1) }
    )

    /// The shared attestation table, as `AppModel` wires it.
    nonisolated static let attestationCalls = AttestationCalls(
        markLine: { TCAttestation.markLine(mark: $0) },
        markTone: { TCAttestation.markTone(mark: $0) },
        reasonLine: { TCAttestation.reasonLine(reason: $0) }
    )

    /// A queue entry's eligibility, as the shared table reads it; nil when
    /// the daemon sent none (eligibility does not apply).
    nonisolated static func eligibility(_ entry: DaemonData.QueueEntry) -> ContributionEligibility? {
        entry.eligibility.map { ContributionEligibility(state: $0, reason: entry.eligibilityReason) }
    }

    /// Secrets the scan found and left in what would be sent, in the core's
    /// words (`tc_residual_secret_line_text`), as the queue card said them.
    /// Counted by detection site, never by secret, and the sites are named.
    /// Nil before the preview is in, and when nothing survived.
    static func survivorLine(_ summary: DaemonData.PreviewSummary?) -> String? {
        guard let redactions = summary?.redactions else { return nil }
        let total = RedactionLabels.survivorTotal(redactions)
        guard total > 0 else { return nil }
        return TCCoreCopy.residualSecretLine(count: total, sites: RedactionLabels.survivors(redactions).map(\.site))
    }

    /// The core's sentence for a session that cannot be contributed as it
    /// stands, with its reason; nil when it can, or eligibility does not
    /// apply. A row says this so an ineligible session never looks like one
    /// that can go.
    func ineligibleLine(_ entry: DaemonData.QueueEntry) -> String? {
        Self.ineligibleLine(entry, copy: inferenceCopy)
    }

    nonisolated static func ineligibleLine(_ entry: DaemonData.QueueEntry, copy: PrivateInferenceCopy?) -> String? {
        let eligibility = Self.eligibility(entry)
        guard eligibility != nil, !EligibilitySurface.offersContribute(eligibility, calls: Self.eligibilityCalls),
              let copy
        else { return nil }
        return EligibilitySurface.stateLine(eligibility, copy: copy, calls: Self.eligibilityCalls)
    }

    /// The inspector's eligibility value: the core's state sentence and its
    /// reason. Nil when eligibility does not apply, so no row is drawn.
    func eligibilityValue(_ entry: DaemonData.QueueEntry) -> String? {
        let eligibility = Self.eligibility(entry)
        guard let copy = inferenceCopy,
              let state = EligibilitySurface.stateLine(eligibility, copy: copy, calls: Self.eligibilityCalls)
        else { return nil }
        return [state, EligibilitySurface.reasonLine(eligibility, calls: Self.eligibilityCalls)]
            .compactMap { $0 }.joined(separator: " ")
    }

    /// The inspector's attestation value: the core's sentence for the mark
    /// and its reason. Every entry carries a mark, so this is nil only when
    /// the copy would not decode.
    func attestationValue(_ entry: DaemonData.QueueEntry) -> String? {
        guard let copy = inferenceCopy else { return nil }
        let mark = Self.attestationMark(entry)
        return [
            AttestationSurface.markLine(mark, copy: copy, calls: Self.attestationCalls),
            AttestationSurface.reasonLine(mark, calls: Self.attestationCalls),
        ].compactMap { $0 }.joined(separator: " ")
    }

    /// A queue entry's attestation mark, as the shared table reads it.
    nonisolated static func attestationMark(_ entry: DaemonData.QueueEntry) -> AttestationMark {
        AttestationMark(
            mark: entry.attestation ?? "",
            reason: (entry.attestationReason?.isEmpty ?? true) ? nil : entry.attestationReason)
    }

    /// The session row's attestation sentence (#1146's
    /// `attestation_copy.state_line`): the core's sentence for the mark,
    /// without its reason. Nil only when the copy would not decode.
    func attestationLine(_ entry: DaemonData.QueueEntry) -> String? {
        Self.attestationLine(entry, copy: inferenceCopy)
    }

    nonisolated static func attestationLine(_ entry: DaemonData.QueueEntry, copy: PrivateInferenceCopy?) -> String? {
        guard let copy else { return nil }
        return AttestationSurface.markLine(Self.attestationMark(entry), copy: copy, calls: Self.attestationCalls)
    }

    /// The tone the core gives a session's attestation mark. A mark this
    /// build cannot read is `.neutral`, never `.clear`.
    nonisolated static func attestationTone(_ entry: DaemonData.QueueEntry) -> PrivateInferenceTone {
        AttestationSurface.tone(attestationMark(entry), calls: attestationCalls)
    }

    /// The tools the core reads from their usual folder while unset, from
    /// its source copy. Empty if the copy is unavailable: then only tools
    /// with a declaration or something waiting are drawn.
    nonisolated static let scansWhenUnset: Set<SourceKind> = {
        guard let copy = TCSourceChecks.settingsCopy() else { return [] }
        return Set(SourceKind.allCases.filter { copy.tools[$0.rawValue]?.unsetScansConventional == true })
    }()

    /// A tool row's sub-line: the core's sentence for its declaration, or
    /// its "could not be confirmed" sentence when settings were unreadable.
    static func sourceLine(_ tool: TracesTree.ToolNode) -> String? {
        guard let copy = TCSourceChecks.settingsCopy(), let entry = copy.tools[tool.kind.rawValue] else { return nil }
        guard let wire = tool.mode.wire else { return copy.unavailable }
        return TCSourceChecks.checkLine(tool: entry.key, sourceMode: wire)
    }

    /// Loads, then follows the event stream for as long as the calling task
    /// runs. Call it from a view's `.task`: when the view goes, the task is
    /// cancelled and the stream with it. With no client the load fails as
    /// an unreachable core, and there is no stream to follow -- unless the
    /// daemon is still starting (`awaiting`), when the tab stays loading.
    ///
    /// Events do not each reload: a Submit all over a hundred traces is
    /// hundreds of `queue_changed`, and one reload per event kept the main
    /// thread busy for as long as they kept coming. A burst becomes one
    /// reload after `reloadDelay`, and at most one more if events arrived
    /// while it ran, so the last change is always read.
    func run() async {
        guard !awaiting else { return }
        await load()
        guard let client else { return }
        let reloads = RefreshCoalescer(delay: reloadDelay) { [weak self] in
            await self?.load()
        }
        self.reloads = reloads
        defer {
            reloads.cancel()
            if self.reloads === reloads { self.reloads = nil }
        }
        for await event in client.events() {
            if Task.isCancelled { return }
            switch event {
            case .snapshot, .queueChanged, .statusChanged, .resyncRequired:
                reloads.request()
            case .digestDue, .reengageDue, .previewReady, .inferenceCallAdded, .usageChanged,
                 .chatStreamDelta, .chatStreamDone, .chatStreamError, .chatReceiptUpdated,
                 .chatThreadsChanged, .chatToolCallStarted, .chatToolApprovalRequested,
                 .chatToolCallFinished, .unknown:
                break
            }
        }
        guard !Task.isCancelled else { return }
        lost()
    }

    /// How long the first event of a burst waits before the reload it asks
    /// for, so the rest of the burst lands in the same one.
    @ObservationIgnored var reloadDelay: Duration = .milliseconds(100)
    /// The running `run`'s reloads. For tests.
    @ObservationIgnored private(set) var reloads: RefreshCoalescer?

    /// The event stream ended without this view going: the core went away
    /// (`LiveDaemonClient.finishEvents()`). The badge reads unknown rather
    /// than keeping its last count, and the tab says the core is not
    /// answering over the last tree it reported.
    func lost() {
        generation += 1
        status = nil
        destinations = nil
        phase = .failed(.unreachable)
    }

    func load() async {
        generation += 1
        let mine = generation
        do {
            let client = try attached()
            async let entries = client.listPending(
                projectId: nil, filter: idleOnly ? .idleSessions : nil, order: order)
            async let projects = client.listProjects()
            // Settings only decide the tool switches. Unreadable settings
            // are unknown: no switch, never off, and the row says so.
            async let settings = try? client.settings()
            async let status = try? client.status()
            async let destinations = try? client.toolDestinations()
            let read: Read = (entries: try await entries, projects: try await projects.projects, settings: await settings)
            let options = (showsIgnored: showsIgnored, keepsOrder: keepsOrder, idleOnly: idleOnly, copy: inferenceCopy)
            let (derived, every) = await Task.detached(priority: .userInitiated) {
                (Self.derive(
                    read, showsIgnored: options.showsIgnored, keepsOrder: options.keepsOrder,
                    idleOnly: options.idleOnly, copy: options.copy),
                 Self.build(read, showsIgnored: true, keepsOrder: false, idleOnly: false).folders)
            }.value
            let statusRead = await status
            let routes = await destinations
            guard mine == generation else { return }
            // "Show ignored folders" may have changed while the tree was
            // built off the main thread; draw what the menu now says.
            tree = showsIgnored == options.showsIgnored
                ? derived.tree
                : Self.build(read, showsIgnored: showsIgnored, keepsOrder: keepsOrder, idleOnly: idleOnly)
            rowTags = derived.tags
            rowLines = derived.lines
            offers = derived.offers
            everyFolder = every
            lastRead = read
            self.status = statusRead
            self.destinations = routes
            phase = .loaded
        } catch {
            // An older failure never overwrites a newer read either.
            guard mine == generation else { return }
            phase = .failed(error as? DaemonDataError ?? .undecodable(method: "list_pending"))
            status = nil
            destinations = nil
        }
    }

    // MARK: Selection

    /// The selection while it names something in the current tree; nil
    /// otherwise, and then the inspector shows the Summary. While a new
    /// client's tree loads nothing resolves, and the stored selection is
    /// kept for when it does.
    func resolve(_ selection: MonitorSelection?) -> MonitorSelection? {
        tree.resolve(selection)
    }

    /// The selected session's queue entry while it is still waiting; nil for
    /// a folder, for nothing, and for a session that has gone. Its card and
    /// Contribute are drawn only from this.
    func selectedSession(_ selection: MonitorSelection?) -> DaemonData.QueueEntry? {
        guard let entryID = resolve(selection)?.entryID else { return nil }
        return tree.allSessions.first { $0.entryId == entryID }
    }

    /// The selected folder while it is still in the tree; nil for a
    /// session, for nothing, and for a folder that has gone. Its inspector
    /// is drawn only from this.
    func selectedFolder(_ selection: MonitorSelection?) -> TracesTree.FolderNode? {
        guard let projectID = resolve(selection)?.projectID else { return nil }
        return tree.folders.first { $0.id == projectID }
    }

    // MARK: Review (R7)

    enum ReviewAction: Equatable {
        case contribute, undoContribute, keep, undoKeep, dismiss
    }

    /// Whether Contribute is armed, as the review sheet decides it: the
    /// preview pinned an enrollment (`enrolled`, not merely a summary --
    /// and the caller passes the summary asked for THIS session), the core's
    /// consent words are in hand, and the session is one the shared table
    /// offers Contribute for. Asked again when it is pressed.
    static func contributeArmed(
        enrolled: Bool?, consent: ConsentCopy?, eligibility: ContributionEligibility?, calls: EligibilityCalls
    ) -> Bool {
        consent != nil && ReadGate.canContribute(hasPinnedPreview: enrolled == true)
            && EligibilitySurface.offersContribute(eligibility, calls: calls)
    }

    /// Whether a session's row Submit sends it (owner, 2026-10-22: a row's
    /// Submit sends the trace at once, without its preview, as a folder's
    /// Submit sends its traces). The review card's gate without the
    /// preview: a core that answers, the consent words read, the daemon
    /// holding an enrollment, the trace eligible by the shared table, and
    /// its folder not ignored. A trace held as worth a second look is not
    /// sent from its row: its look comes first, in its review.
    func maySubmitSession(_ entry: DaemonData.QueueEntry, folderIgnored: Bool) -> Bool {
        guard client != nil, consent != nil, status?.loggedIn == true, !folderIgnored, !entry.heldForReview
        else { return false }
        if case .failed = phase { return false }
        return EligibilitySurface.offersContribute(Self.eligibility(entry), calls: Self.eligibilityCalls)
    }

    /// A row's Submit: the session sent with no verdict, as a folder's
    /// Submit sends its traces, asked again at the press.
    func submitSession(_ entry: DaemonData.QueueEntry, folderIgnored: Bool) async {
        guard let live = tree.allSessions.first(where: { $0.entryId == entry.entryId }),
              maySubmitSession(live, folderIgnored: folderIgnored)
        else { return }
        await perform(.contribute, on: live.entryId)
    }

    /// The line under a session row for its refused Submit, or nil. Only
    /// a refused Submit: a refused Keep or Dismiss is said where it was
    /// pressed (the inspector, the Dismiss confirmation).
    static func rowRefusal(_ store: TracesStore, entryId: String) -> String? {
        guard let refused = store.actionError, refused.entryId == entryId,
              refused.action == .contribute
        else { return nil }
        return store.message(for: refused.error)
    }

    /// What the tab says for a refused action: a skipped approve in the
    /// submit toast's words, anything else in the core's line. Never the
    /// error's fixed label.
    func message(for error: DaemonDataError) -> String? {
        // A refusal with a line of its own -- the trace needs the privacy
        // check first, or the check did not answer -- says that line rather
        // than the toast's least specific reason.
        if let line = words?.failureLine(for: error) { return line }
        if case .notApproved(let reason) = error {
            return SubmitToast.render(
                approved: 0, redactions: 0, flagged: 0, skipped: reason.map { [$0] } ?? []
            ).line
        }
        return words?.line(for: error)
    }

    /// One review action on one session, then a reload. Nothing is applied
    /// optimistically: the tree redraws from the core's answer. An answer
    /// from a client that has since been replaced changes nothing.
    ///
    /// `verdict` and `correction` go with `.contribute` only: the review
    /// card's answer to the outcome question, and what it wrote under
    /// Partly or Failed (nil sends no key, never an empty one).
    func perform(
        _ action: ReviewAction, on entryId: String, verdict: ContributorVerdict? = nil, correction: String? = nil
    ) async {
        guard !acting.contains(entryId) else { return }
        let mine = attachment
        acting.insert(entryId)
        defer { if mine == attachment { acting.remove(entryId) } }
        actionError = nil
        if correctionRefused == entryId { correctionRefused = nil }
        do {
            let client = try attached()
            switch action {
            case .contribute:
                // The core's answer is kept, not thrown away: its toast, and
                // the hold Undo can still reach. A skipped approve throws
                // `notApproved` and is said as a refusal, never as success.
                let response = try await client.approve(entryId: entryId, verdict: verdict, correction: correction)
                guard mine == attachment else { return }
                lastContributed = Contributed(
                    entryId: entryId, toast: response.toast,
                    label: tree.allSessions.first { $0.entryId == entryId }?.projectLabel,
                    // A person pressed Submit: a foreground submission.
                    redactionBegun: redactionNotice.line(
                        .foreground, witnessReview: response.witnessReview == true, words: words?.undo))
                // One undo slot: a single-session contribute ends the folder's undo.
                lastContributedFolder = nil
                // A newer decision ends the older Keep's undo.
                lastKept = nil
            case .undoContribute:
                try await client.cancel(entryId: entryId)
                guard mine == attachment else { return }
                lastContributed = nil
            case .keep:
                _ = try await client.keep(entryId: entryId)
                guard mine == attachment else { return }
                lastKept = entryId
            case .undoKeep:
                _ = try await client.undoKeep(entryId: entryId)
                guard mine == attachment else { return }
                lastKept = nil
            case .dismiss:
                try await client.dismiss(entryId: entryId)
                guard mine == attachment else { return }
                lastKept = nil
                lastDismissed = entryId
            }
        } catch {
            guard mine == attachment else { return }
            let error = error as? DaemonDataError ?? .undecodable(method: "\(action)")
            // A core that did not answer is the tab's state, and its last
            // count is no longer known.
            if case .unreachable = error { lost() }
            // A credential in the correction is the one refusal the
            // contributor caused and can fix: said in its own words, not
            // as the generic refusal.
            if action == .contribute, error == .notApproved(reasonLabel: CorrectionCopy.credentialRefusalLabel) {
                correctionRefused = entryId
                return
            }
            actionError = (entryId, error, action)
            return
        }
        await load()
    }

    // MARK: Queue safeguards

    /// A reason approved sessions are not moving, in the words the main
    /// window shows for the same status.
    struct Safeguard: Equatable {
        let title: String
        let body: String?
        /// The core's severity for a label line; budget, witness and
        /// gate-held lines are `.waiting`.
        let severity: HealthCopy.Severity
        let condition: String?

        init(title: String, body: String?, severity: HealthCopy.Severity, condition: String? = nil) {
            self.title = title
            self.body = body
            self.severity = severity
            self.condition = condition
        }
    }

    /// What the queue's safeguards say right now: a spent daily budget, a
    /// busy privacy witness, folders the automatic gate is holding, and the
    /// daemon's health label when none of those already says it. Each is
    /// drawn independently, as the main window draws them, because the
    /// daemon's one health slot can hide the others.
    var safeguards: [Safeguard] { Self.safeguards(status) }

    /// `maxQueueEntries` is the daemon's configured queue limit, which only
    /// the queue-full line counts from (`HealthCopy.core`).
    ///
    /// `capacityUnreadable` is the screens table's line for a capacity this
    /// build cannot read; without it the core's witness-saturated line says
    /// the capacity instead, never nothing.
    static func safeguards(
        _ status: DaemonData.Status?, maxQueueEntries: Int? = nil,
        capacityUnreadable: String? = MonitorWords.table?.safeguards.capacityUnreadable
    ) -> [Safeguard] {
        guard let status else { return [] }
        var out: [Safeguard] = []
        var said: Set<String> = []
        // The health slot may retain an earlier watcher failure after the
        // queue has room. Only the authoritative capacity read clears it.
        if status.queueAtCapacity == false { said.insert("queue-full") }
        if let capacity = status.witnessCapacity {
            // Reported but not readable (no count, a negative one, or one
            // the core could not word) is never "none waiting" (Ron's
            // `QueueStatusPanel`): sessions may be held, so it is said.
            let waiting = capacity.waitingSessions
            if let waiting, waiting == 0 {
                // An explicit clear outranks a stale single-slot health label.
                said.insert("witness-saturated")
            } else if let waiting, waiting > 0, let wire = Self.wire(capacity),
                let notice = TCConsentCopy.witnessCapacityNoticeJSON(forCapacity: wire)
                    .flatMap(WitnessCapacityNotice.decode(fromJSON:))
            {
                out.append(Safeguard(title: notice.title, body: notice.body, severity: .waiting, condition: "witness-saturated"))
                said.insert("witness-saturated")
            } else {
                if let unreadable = capacityUnreadable {
                    out.append(Safeguard(title: unreadable, body: nil, severity: .waiting))
                } else {
                    // No screens table: the core's saturated line, which is
                    // always there, rather than a silence read as "none
                    // waiting".
                    let saturated = HealthCopy.core(label: "witness-saturated", maxQueueEntries: maxQueueEntries)
                    out.append(Safeguard(title: saturated.title, body: saturated.detail, severity: .waiting))
                }
                // It says what the saturated label would; that line steps
                // aside for it (Ron's `saturatedShownByNotice`).
                said.insert("witness-saturated")
            }
        }
        if status.automaticContributionHeld?.heldSessions == 0 { said.insert(GateHeld.label) }
        if let held = status.automaticContributionHeld, (held.heldSessions ?? 0) > 0,
            let wire = Self.wire(held),
            let notice = TCConsentCopy.gateHeldNoticeJSON(forHeld: wire).flatMap(GateHeldNotice.decode(fromJSON:))
        {
            out.append(Safeguard(title: notice.title, body: notice.body, severity: .waiting, condition: GateHeld.label))
            said.insert(GateHeld.label)
        }
        if let label = status.health?.lastErrorLabel, !said.contains(label) {
            let health = HealthCopy.core(label: label, maxQueueEntries: maxQueueEntries)
            out.insert(Safeguard(title: health.title, body: health.detail, severity: health.severity, condition: label), at: 0)
        }
        return out
    }

    /// A status part as the wire JSON the core's notice functions read.
    static func wire(_ value: some Encodable) -> String? {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        return (try? encoder.encode(value)).map { String(decoding: $0, as: UTF8.self) }
    }

    /// A tool's source declaration, from its switch after the core's
    /// explanation was shown: `.off` is "I do not use this tool", `.watch`
    /// names the folder chosen for it. The core's answer is reloaded.
    func setSource(_ kind: SourceKind, _ choice: SourceChoice) async {
        guard !writing.contains(kind.rawValue) else { return }
        let mine = attachment
        writing.insert(kind.rawValue)
        defer { if mine == attachment { writing.remove(kind.rawValue) } }
        writeErrors[kind.rawValue] = nil
        do {
            _ = try await attached().setSource(kind, choice)
        } catch {
            guard mine == attachment else { return }
            refused(kind.rawValue, error, method: "set_settings")
            return
        }
        guard mine == attachment else { return }
        await load()
    }

    /// A folder's mode, chosen from its three-way picker after any
    /// confirmation the view showed (arming, or ignoring a folder with
    /// sessions waiting). `promised` is the waiting count that confirmation
    /// named; the core's `purged` is the authority, and a difference is said.
    /// A line for the tab's folder notice that no write produced: why a
    /// switch did not move.
    func say(_ line: String) {
        folderNotice = line
    }

    func setFolderMode(_ folder: TracesTree.FolderNode, _ mode: ProjectMode, promised: Int) async {
        guard !writing.contains(folder.id) else { return }
        let mine = attachment
        writing.insert(folder.id)
        defer { if mine == attachment { writing.remove(folder.id) } }
        folderNotice = nil
        writeErrors[folder.id] = nil
        do {
            let result = try await attached().setProjectMode(projectId: folder.id, mode: mode, includeBacklog: nil)
            guard mine == attachment else { return }
            if mode == .ignore {
                folderNotice = TCCoreCopy.projectIgnoreReconciled(
                    project: folder.label, promised: promised, purged: result.purged ?? promised)
            }
        } catch {
            // The picker redraws from the core's answer, so a refused write
            // shows the folder as it still is; the error is kept beside it.
            guard mine == attachment else { return }
            refused(folder.id, error, method: "set_project_mode")
            return
        }
        await load()
    }

    // MARK: Submit all

    /// What the folder's group control offers, from the daemon's counts on
    /// its `list_projects` row and the shared table (`groupSubmit`); never a
    /// count compared to zero here. Under the idle filter those counts are
    /// the whole folder's, so the offer counts the traces drawn under it
    /// instead -- less any held for a person, which no group sends -- and
    /// Submit sends only those (`approveFolder(filter:)`); what the daemon
    /// then leaves out as ineligible is said after, in its own line.
    ///
    /// Worked out off the main thread with the read (`derive`), by what it
    /// is asked of the table, so a redraw makes no call into the core; a
    /// folder that read did not hold is asked now.
    func groupOffer(_ folder: TracesTree.FolderNode) -> GroupSubmitOffer {
        let input = Self.offerInput(folder, idleOnly: idleOnly)
        return offers[input] ?? Self.offer(input)
    }

    /// What a folder's offer asks of the shared table: everything the
    /// answer depends on, so two folders that ask the same share it.
    struct OfferInput: Hashable, Sendable {
        let pending: Int?
        let contributable: Int?
        let fallback: Int
    }

    nonisolated static func offerInput(_ folder: TracesTree.FolderNode, idleOnly: Bool) -> OfferInput {
        if idleOnly {
            return OfferInput(
                pending: folder.sessions.filter { !$0.heldForReview }.count,
                contributable: nil,
                fallback: folder.sessions.count)
        }
        return OfferInput(
            pending: folder.pendingCount, contributable: folder.contributableCount, fallback: folder.sessions.count)
    }

    nonisolated static func offer(_ input: OfferInput) -> GroupSubmitOffer {
        EligibilitySurface.groupSubmit(
            pendingCount: input.pending,
            contributableCount: input.contributable,
            fallbackPending: input.fallback,
            calls: Self.eligibilityCalls)
    }

    /// The offers the last read worked out, by what each asked.
    @ObservationIgnored private(set) var offers: [OfferInput: GroupSubmitOffer] = [:]

    /// Whether Submit all may be drawn at all, besides the table's answer:
    /// the core is attached, and the folder is not one that is never sent.
    func mayContributeFolder(_ folder: TracesTree.FolderNode) -> Bool {
        client != nil && folder.mode != .ignore
    }

    /// Contribute for a whole folder, optionally with one verdict for every
    /// session ("Submit all as"); under the idle filter, only the folder's
    /// traces the filter shows. The core's toast is kept for its Undo, and
    /// what it left out as ineligible is said in the core's words.
    func contributeFolder(_ folder: TracesTree.FolderNode, verdict: ContributorVerdict?) async {
        guard !writing.contains(folder.id), mayContributeFolder(folder), let client else { return }
        let mine = attachment
        writing.insert(folder.id)
        submittingFolder = folder.id
        defer {
            if mine == attachment {
                writing.remove(folder.id)
                submittingFolder = nil
            }
        }
        folderNotice = nil
        writeErrors[folder.id] = nil
        do {
            let response = try await client.approveFolder(
                projectId: folder.id, verdict: verdict, filter: idleOnly ? .idleSessions : nil)
            guard mine == attachment else { return }
            lastContributedFolder = ContributedFolder(
                projectId: folder.id, approved: response.approved, approvedIds: response.approvedIDs,
                approvedAt: response.approvedAt,
                toast: response.toast(undoCopy: words?.undo), label: folder.label,
                // A person pressed the folder's Submit: a foreground submission.
                redactionBegun: redactionNotice.line(
                    .foreground, witnessReview: response.witnessReview == true, words: words?.undo))
            lastContributed = nil
            folderNotice = Self.eligibilityCalls
                .withheldLine(Int64(clamping: response.excludedIneligible ?? 0))
                .flatMap { $0.isEmpty ? nil : $0 }
        } catch {
            guard mine == attachment else { return }
            refused(folder.id, error, method: "approve")
            return
        }
        await load()
    }

    /// Takes a folder's Submit all back inside its hold: only the traces
    /// that Submit approved, and what had already been sent is said in the
    /// core's sentence. A refusal is kept beside the folder and the
    /// contribution stands. With no answer nothing is known, which is said,
    /// and the card stays so Undo can be pressed again.
    func undoFolder(_ projectId: String) async {
        guard !writing.contains(projectId), let client,
              let undone = lastContributedFolder, undone.projectId == projectId
        else { return }
        let mine = attachment
        writing.insert(projectId)
        defer { if mine == attachment { writing.remove(projectId) } }
        writeErrors[projectId] = nil
        folderNotice = nil
        do {
            let notice: String?
            if let ids = undone.approvedIds {
                let result = try await client.cancel(entryIds: ids, approvedAt: undone.approvedAt)
                guard mine == attachment, lastContributedFolder == undone else { return }
                if (result.unconfirmed ?? 0) > 0 {
                    // A claimed upload can still fail. Keep Undo available
                    // until the service knows whether it left the device.
                    folderNotice = words?.undo.unconfirmed ?? result.message
                    await load()
                    return
                }
                notice = result.message
            } else {
                // An older core counts what came back and cannot say what
                // became of the rest.
                let canceled = try await client.cancelFolder(projectId: projectId)
                notice = canceled < undone.approved ? words?.undo.unconfirmed : nil
            }
            guard mine == attachment, lastContributedFolder == undone else { return }
            folderNotice = notice
            lastContributedFolder = nil
        } catch {
            guard mine == attachment, lastContributedFolder == undone else { return }
            folderNotice = words?.undo.unconfirmed
            refused(projectId, error, method: "cancel")
            return
        }
        await load()
    }

    /// Closes the contribution's undo card (Ron's `UndoBar` Dismiss). The
    /// contribution stands; only the offer to take it back goes.
    func dismissContributed() {
        lastContributed = nil
    }

    /// Closes the folder's Submit all undo card. The contribution stands.
    func dismissContributedFolder() {
        lastContributedFolder = nil
    }

    /// A refused write is said beside its row. A core that did not answer
    /// at all is the whole tab's state, as a failed load is.
    private func refused(_ id: String, _ error: any Error, method: String) {
        let error = error as? DaemonDataError ?? .undecodable(method: method)
        if case .unreachable = error {
            phase = .failed(error)
        } else {
            writeErrors[id] = error
        }
    }
}
