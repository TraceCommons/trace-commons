import Foundation
import TCShellCore

/// The host-side rules for the animated first run: where a host starts it,
/// when a window shows it, and what an invite link does to it. The rules
/// between its steps are `FirstRunNavigation`'s; the daemon calls are
/// `FirstRunPlan`'s, run by `FirstRunRunner`.
enum OnboardingNavigation {
    /// The first run's steps, under the name the hosts use.
    typealias Step = FirstRunStep

    /// The state a host starts the first run in: at `startAt`.
    ///
    /// A daemon already running (a returning person whose first run did not
    /// finish) is recorded as started, so it is not started again; what it
    /// holds is unknown here, so `startedSettingsJSON` stays nil and the
    /// whole declaration is re-sent. A daemon already enrolled is recorded
    /// too (`recordEnrolment`).
    ///
    /// Sharing starts on Automatic, picked for the person, with Ask each
    /// time as the careful choice on Uses (owner, 2026-12-21, replacing the
    /// 2026-10-27 "neither is chosen"). Start still grants it only after
    /// both disclosures, and only with an enrollment the daemon holds.
    static func initialState(startAt: Step, daemonRunning: Bool, enrolled: Bool) -> FirstRunState {
        var state = FirstRunState(step: startAt, daemonStarted: daemonRunning)
        state.sharing = defaultSharing
        state.sharingChosen = true
        return enrolled ? recordEnrolment(state) : state
    }

    /// The Sharing choice a first run starts on (owner, 2026-12-21).
    static let defaultSharing: SharingPath = .automatic

    /// The daemon holds an enrollment this first run did not make: an
    /// earlier first run joined and was quit before Start. Its invite (whose
    /// last use may be spent) is recorded as enrolled, so it is neither
    /// looked up nor joined again and Join's field is read-only, and with no
    /// account chosen here (or watch only) the account is the enrollment, so
    /// Join reads Continue and Automatic is offered. An account Join chose is
    /// kept, as is an enrollment this first run made.
    ///
    /// An invite Join holds when the enrollment is reported (a parked link
    /// applied before the daemon's first status) is dropped with its host:
    /// the daemon never joined it, so Join's line does not name it, and it
    /// is not looked up or joined over the enrollment.
    static func recordEnrolment(_ state: FirstRunState) -> FirstRunState {
        // An enrollment the person signed out of on Join is not their
        // account again just because the daemon still reports it.
        guard state.enrolledInvite == nil, !state.nearAIEnrolled, !state.signedOutOfEnrolment else { return state }
        var recorded = state
        recorded.enrolledInvite = ""
        recorded.invite = ""
        recorded.issuerHost = nil
        if recorded.account == .none || recorded.account == .watchOnly {
            recorded.account = .enrolled
        }
        return recorded
    }

    /// Replace the unknown enrollment placeholder after the daemon
    /// confirms a connected NEAR AI account.
    static func recordConnectedNearAI(_ state: FirstRunState, session: NativeAccountSession) -> FirstRunState {
        guard session.signsInWithNearAI, session.signedIn == true,
              state.enrolledInvite == "", !state.signedOutOfEnrolment else { return state }
        var recorded = state
        recorded.enrolledInvite = nil
        recorded.account = .nearAI
        recorded.nearAIEnrolled = true
        recorded.signedIn = true
        return recorded
    }

    /// Whether a window shows the first run rather than the core's startup
    /// notice or its own content.
    ///
    /// While the core is still starting at launch, the notice. A refusal at
    /// launch, before the first run was shown, is the notice's too. A refusal
    /// from inside the first run (Folders or Tools started the daemon and it
    /// failed) keeps the first run on screen: that step shows the core's
    /// watcher line and keeps every answer, the invite included. So does a
    /// core that starts again under it (`CoreHandover`): the window covers it
    /// meanwhile, and the person goes on from the same step.
    static func hostsFirstRun(startup: AppModel.Startup, requiresOnboarding: Bool, entered: Bool) -> Bool {
        guard requiresOnboarding else { return false }
        switch startup {
        case .needsRoots, .running: return true
        case .starting, .refused: return entered
        }
    }

    /// The first run's state once the core that was running is gone and the
    /// one started in its place holds no folders: they are declared again,
    /// and that core started, by the next step that needs it. Every answer
    /// and the step are kept.
    static func coreNeedsRoots(_ state: FirstRunState) -> FirstRunState {
        var kept = state
        kept.daemonStarted = false
        kept.startedSettingsJSON = nil
        return kept
    }

    /// What a host does with an invite link (`PendingInvite`).
    enum InviteLinkAction: Equatable {
        /// Leave it parked, for a later moment or another host.
        case leaveParked
        /// Take it and apply nothing: it is not an invite, or the daemon
        /// enrolled one already.
        case discard
        /// Take it and put this state and failure on the runner.
        case apply(FirstRunState, FirstRunFailure?)
    }

    /// An invite link received while the first run is up: Join's Look up
    /// applied to it, every other answer kept, and the step left where it
    /// is. Join is the last step and the daemon starts on Tools, so jumping
    /// to Join would skip the tools it needs. The invite waits on Join's
    /// card; joining stays the person's decision, made when they sign in.
    ///
    /// Left parked while a commit runs (the runner moves the step on from
    /// wherever the state is when its calls end), and by a host that does
    /// not take links at all (`hostTakesInvites` false: Private AI's
    /// Tools step, whose runner is thrown away when the person leaves
    /// that section, so a link it took would never reach the first run).
    /// Discarded once the daemon enrolled an invite (Join's field is then
    /// read-only), and when it is not an invite.
    static func receive(
        invite: String, in state: FirstRunState, failure: FirstRunFailure?, isCommitting: Bool,
        hostTakesInvites: Bool = true, host: (String) -> String?
    ) -> InviteLinkAction {
        guard hostTakesInvites, !isCommitting else { return .leaveParked }
        guard JoinScreenLayout.inviteIsEditable(state) else { return .discard }
        let looked = JoinScreenLayout.lookUp(invite, in: state, failure: failure, host: host)
        guard looked.outcome == .found else { return .discard }
        return .apply(looked.state, looked.failure)
    }
}
