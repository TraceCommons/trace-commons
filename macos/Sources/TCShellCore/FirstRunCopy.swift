import Foundation

/// The #1030 first run's words (`tc_first_run_copy_json`,
/// `first_run_copy::first_run_copy`), grouped by screen. Every field is the
/// core's; a shell fills the `{...}` placeholders and adds nothing.
///
/// Keys arrive in snake case and decode by the converting strategy, so this
/// file names no wire key. Decoding is here so it is testable without the
/// dylib; `TCBridgeTests` checks it against the real export.
public struct FirstRunCopy: Decodable, Equatable, Sendable {
    public struct AgentConfiguration: Decodable, Equatable, Sendable {
        public let action: String
        public let title: String
        public let body: String
        public let prerequisite: String
        public let prompt: String
        public let copy: String
        public let copied: String
        public let close: String
    }

    /// Older core exports can still show the normal first-run flow.
    public let agentConfiguration: AgentConfiguration?

    public struct Frame: Decodable, Equatable, Sendable {
        public let quickSetup: String
        public let customSetup: String
        public let stepJoin: String
        public let stepFolders: String
        public let stepTools: String
        public let stepRules: String
        public let stepUses: String
        /// The animated first run's Traces and Private AI steps.
        public let stepTraces: String
        public let stepPrivateAi: String
        /// The Terms step, before Join.
        public let stepTerms: String
        public let customSetupInstead: String
        public let continueButton: String
        public let answerEveryTool: String
        /// `{count}`: a tool's or a repo's sessions.
        public let sessionCount: String
        /// The same for exactly one session.
        public let sessionCountOne: String

        /// A tool's or a repo's trace count line, singular for one.
        public func sessionCountLine(_ count: UInt64) -> String {
            count == 1 ? sessionCountOne : FirstRunCopy.fill(sessionCount, ["count": count.formatted()])
        }
        /// Takes back a choice not yet acted on.
        public let undo: String
        /// What an unanswered picker reads (Ron's `Picker` placeholder).
        public let choose: String
        /// The footer's Back on every step after Join.
        public let back: String
        /// Cancel on a wait or a confirmation (the near.ai sign-in on Join,
        /// the sharing disclosures).
        public let cancel: String
        /// Close on a sheet.
        public let close: String
    }

    /// Welcome, the animated first run's splash.
    public struct Welcome: Decodable, Equatable, Sendable {
        public let title: String
        public let body: String
        public let start: String
        /// Absent in older core exports; those retain their existing Welcome.
        public let legal: Legal?

        public struct Legal: Decodable, Equatable, Sendable {
            /// The Terms step's title, before `terms` in bold.
            public let titleLight: String
            public let accept: String
            public let terms: String
            public let privacy: String
            public let termsUrl: URL
            public let privacyUrl: URL
            /// The terms reader's words (terms read-through, 2026-11-09):
            /// the disabled checkbox's hint, the loading and failed lines,
            /// Try again, the not-in-effect line and the sheet's Accept.
            public let scrollHint: String
            public let loading: String
            public let failed: String
            public let retry: String
            public let notInEffect: String
            public let acceptButton: String
        }
    }

    /// New Terms of Service after onboarding: the Home notice, its button
    /// and the menu bar row.
    public struct TermsHold: Decodable, Equatable, Sendable {
        public let noticeTitle: String
        public let noticeBody: String
        public let review: String
        public let menuRow: String
    }

    public struct Join: Decodable, Equatable, Sendable {
        public let titleLight: String
        public let titleBold: String
        public let body: String
        public let inviteEyebrow: String
        public let invitePlaceholder: String
        public let lookUp: String
        /// `{host}` and `{pay_range}`.
        public let inviteJoined: String
        public let inviteError: String
        /// The daemon refused a real invite.
        public let inviteDead: String
        /// `{min}`, `{max}`, in the unit `points_per_accepted_trace`.
        public let payRangePoints: String
        /// `{min}`.
        public let payRangePointsOne: String
        public let nearAiEyebrow: String
        public let nearAiText: String
        public let nearAiSignIn: String
        /// near.ai chosen, signed in once the daemon starts.
        public let nearAiChosen: String
        /// An invite host or pay range not known, in place of a dash.
        public let unknown: String
        public let signedIn: String
        public let noSharing: String
        public let skipNote: String
        public let skip: String
    }

    public struct Folders: Decodable, Equatable, Sendable {
        public let titleLight: String
        public let titleBold: String
        public let body: String
        public let loading: String
        public let watch: String
        public let dontUse: String
        /// `{tool}` in each of the next four.
        public let watchQuestion: String
        public let chooseFolder: String
        /// An installed tool with no folder found: the button where the
        /// picker would be, and (`{tool}`) its accessible name.
        public let chooseToolFolder: String
        public let chooseToolFolderAccessibility: String
        /// A tool that is not installed; where it leads is `InstallGuides`.
        public let getTool: String
        public let downloadTool: String

        /// Discovery returned no row the shell could read.
        public let discoveryFailed: String
        public let retry: String
        /// Enroll was refused after the invite's lookup accepted it.
        public let enrollRefused: String
        /// The invite could not be looked up just now.
        public let lookupUnavailable: String
        /// The near.ai sign-in did not finish.
        public let signInFailed: String
        /// A changed folder declaration the running daemon refused.
        public let settingsFailed: String
    }

    public struct Tools: Decodable, Equatable, Sendable {
        public let titleLight: String
        public let titleBold: String
        public let addTool: String
        public let addToolCaption: String
        public let addToolRefused: String
        public let addedByYou: String
        /// `{folder}`: a picked folder matching more than one kind.
        public let whichKind: String
        /// A folder of exported traces, as an option and as its row's name.
        public let trajectoryLabel: String
        /// The ambiguous folder's last option: neither kind.
        public let neither: String
        /// `{tool}`: a tool watched in two rows.
        public let oneFolderPerTool: String
    }

    public struct Rules: Decodable, Equatable, Sendable {
        public let titleLight: String
        public let titleBold: String
        public let loading: String
        public let empty: String
        /// `{tools}`.
        public let reposFound: String
        /// `{folder}`.
        public let ruleFor: String
        public let pastSessions: String
        /// `{selected}` and `{total}`.
        public let selectedSummary: String
        public let folderSelected: String
        /// `{folder}`.
        public let includeEvery: String
        /// `{count}`.
        public let showAll: String
        public let showFewer: String
        /// `{count}`.
        public let neverCount: String
        /// `{folder}`.
        public let neverLabel: String
        /// The folders could not be read.
        public let unavailable: String
        /// Reads the folders again after `unavailable`.
        public let retry: String
        /// One folder's past sessions could not be read.
        public let sessionsUnavailable: String
        /// Watching only: picked past sessions wait on this Mac.
        public let pastSessionsWatchOnly: String
        /// `{count}`: older sessions beyond the newest the picker lists.
        public let notListed: String
        /// A session's weekday names, Sunday first, and month names,
        /// January first.
        public let weekdays: [String]
        public let months: [String]
        /// `{weekday}`, `{day}`, `{month}`.
        public let sessionDate: String
        /// `{minutes}`; then `{hours}` and `{minutes}`.
        public let durationMinutes: String
        public let durationHours: String
    }

    public struct Uses: Decodable, Equatable, Sendable {
        public let titleLight: String
        public let titleBold: String
        public let eyebrow: String
        public let required: String
        public let allOptional: String
        public let rewardOpportunities: String?
        public let automaticScope: String?
        public let askEachTime: String?
        /// Settings > Projects' sharing choice: its note, and the question
        /// Automatic asks when folders are set to Ask (`{count}`).
        public let settingsSharingNote: String?
        public let keepAsksTitle: String?
        public let keepAsksBody: String?
        public let keepAsksKeep: String?
        public let keepAsksAll: String?
        /// `{count}`, and `{selected}` in the third.
        public let optionalAllOn: String
        public let optionalAllOff: String
        public let optionalSomeOn: String
        public let sharing: String
        public let sharingLoading: String
        public let sharingUnavailable: String
        /// `{title}`: the info button's accessible name.
        public let moreAbout: String
        public let start: String
        /// Start's failures, one per call that can stop it, and the refused
        /// grant, which finishes on Ask.
        public let sharingRefused: String
        public let sharingSaveFailed: String?
        /// Settings > Projects' own lines for the same failures: setup's
        /// name setup and its Start sharing button.
        public let settingsSharingRefused: String
        public let settingsSharingSaveFailed: String
        public let scopesFailed: String
        public let rulesFailed: String
        public let privateAiFailed: String
        /// Every call succeeded but setup could not be marked finished.
        public let completeFailed: String
        /// The Uses graphic's labels.
        public let thisMac: String
        public let youReview: String
        public let theCommons: String
        /// Under Automatic before sign-in.
        public let automaticAfterSignIn: String
        /// The collapsed section holding the required use; `{title}` is its
        /// title.
        public let alwaysOn: String
        /// The optional use that earns credit, shown first, with
        /// `creditRequired` under it.
        public let creditScope: String
        public let creditRequired: String
    }

    /// Traces: what the watched tools' traces could earn.
    public struct Traces: Decodable, Equatable, Sendable {
        /// While the use that earns credit is off, and the link to Uses.
        public let noCredit: String
        public let backToUses: String
        public let titleLight: String
        public let titleBold: String
        public let onThisMac: String
        /// `onThisMac` under a count of 1; absent from an older core.
        public let onThisMacOne: String?
        /// The line under the count, with no amount (owner, 2026-11-04).
        /// The core picks it (`tc_first_run_estimate_line`); a screen shows
        /// its answer.
        public let foundCredit: String
        public let foundCouldCredit: String
        /// Under the line while the use that earns credit is on.
        public let creditDepends: String

        /// The words after a count of traces. Chosen from the final count,
        /// so they hold still while the number counts up to it.
        public func onThisMac(total: Int) -> String {
            total == 1 ? onThisMacOne ?? onThisMac : onThisMac
        }
    }

    public struct PrivateAi: Decodable, Equatable, Sendable {
        public let loading: String
        public let unavailable: String
        /// The offer's first two sentences, shown before "Learn more".
        public let offerLead: String
        /// The rest of the offer's first paragraph, disclosed by "Learn more".
        public let offerMore: String
        public let learnMore: String
        public let titleLight: String
        public let titleBold: String
        /// `{total}`: after the figure of tools Private AI can route.
        public let canConnect: String
        public let canConnectOne: String
    }

    public let frame: Frame
    public let welcome: Welcome
    public let join: Join
    public let folders: Folders
    public let tools: Tools
    public let rules: Rules
    public let uses: Uses
    public let traces: Traces
    public let privateAi: PrivateAi
    public let termsHold: TermsHold

    /// Fill a string's `{name}` placeholders, each with its value. The one
    /// filler every first-run screen uses; it adds nothing to the template.
    public static func fill(_ template: String, _ values: [String: String]) -> String {
        values.reduce(template) { text, pair in
            text.replacingOccurrences(of: "{" + pair.key + "}", with: pair.value)
        }
    }

    /// Decode the table, or nil if it will not parse or any string in it is
    /// empty: a first run with a blank control is refused, not shown.
    public static func decode(_ json: String) -> FirstRunCopy? {
        guard let data = json.data(using: .utf8),
            let tree = try? JSONSerialization.jsonObject(with: data),
            !hasEmptyString(tree)
        else {
            return nil
        }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try? decoder.decode(FirstRunCopy.self, from: data)
    }

    private static func hasEmptyString(_ node: Any) -> Bool {
        switch node {
        case let text as String:
            return text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        case let map as [String: Any]:
            return map.values.contains(where: hasEmptyString)
        case let list as [Any]:
            return list.contains(where: hasEmptyString)
        default:
            return false
        }
    }
}
