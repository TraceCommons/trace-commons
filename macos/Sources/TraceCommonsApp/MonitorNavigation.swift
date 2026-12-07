import TCShellCore

/// Home's pages. Top-level rather than nested in `HomeTabView` (which names
/// it `HomeTabView.Page`), so `MonitorDestination` can name one without
/// reaching into a view.
enum HomePage: String {
    case overview
    case history
    case missions
    case missionDrafts

    /// Whether this page is one of the two mission screens.
    var isMission: Bool { self == .missions || self == .missionDrafts }

    /// This page, or Home's overview when it is a mission screen and
    /// missions are hidden: a restored scene, a deep link or a stale
    /// destination cannot open what the owner hid.
    func shown(missions enabled: Bool) -> HomePage {
        isMission && !enabled ? .overview : self
    }
}

/// The Traces tab's pages: the tree, or History, opened from the History
/// button beside the order control (owner, 2026-10-12: History moved here
/// from Home), with a breadcrumb back to the tree.
enum TracesPage: String {
    case tree
    case history
}

/// Where an outside caller wants the Monitor to go. Nothing here sends.
enum MonitorDestination: Equatable, Sendable {
    case chat(threadId: String?)
    case home(HomePage)
    /// The Insights tab (2026-10-15: its own tab, no longer a Home page).
    case insights
    case inference
    case traces(entryId: String?)
    /// Traces narrowed to the idle sessions a nudge named
    /// (`list_pending {filter: "idle_sessions"}`).
    case idleSessions
    case settings(SettingsSection)

    /// True when this destination targets Gateway Chat rather than Monitor.
    var isChat: Bool {
        if case .chat = self { return true }
        return false
    }

    /// The thread id carried by a `.chat` destination, if any.
    var chatThreadId: String? {
        if case .chat(let threadId) = self { return threadId }
        return nil
    }

    /// The Settings section this destination opens, nil for a Monitor or Chat destination.
    var settingsSection: SettingsSection? {
        if case .settings(let section) = self { return section }
        return nil
    }
}

extension MonitorDestination {
    /// Where a nudge action opens the Monitor.
    init(nudge destination: NudgeSurface.Destination) {
        switch destination {
        case .traces(let idleOnly): self = idleOnly ? .idleSessions : .traces(entryId: nil)
        case .history: self = .home(.history)
        case .privateAI: self = .inference
        }
    }
}

/// Opening the Monitor from outside a SwiftUI view: a notification action,
/// a Dock click, an invite link, a quit refusal, `TRACE_COMMONS_SHOW_WINDOW`.
///
/// Requests that arrive before the handler exists are held rather than
/// dropped, and replayed once when it is installed; the last destination
/// wins. That is not defensive coding: the handler is installed from a
/// `.task` on the menu-bar label, and `applicationDidFinishLaunching` and a
/// `tracecommons://` link that launches the app can both beat it. Dropping
/// those would make exactly the cold-start cases fail while every warm test
/// passed.
enum OpenMonitor {
    /// Opens a destination; the flag says whether to activate the app.
    @MainActor static var handler: ((MonitorDestination?, Bool) -> Void)? {
        didSet { replayIfPending() }
    }

    /// Whether a request is held, its destination, and whether it
    /// activates. A held request with no destination (a Dock click) is
    /// still a request.
    @MainActor private static var pending: (held: Bool, destination: MonitorDestination?, activate: Bool) = (false, nil, true)

    /// An explicit opener can cause the first activation itself. Record its
    /// delivery before calling the handler, which may reenter the delegate.
    @MainActor private static var deliveredActivatingRequest = false

    /// Every opener activates the app, as a click does; only the launch's
    /// own request may stay quiet (R-44).
    @MainActor
    static func request(_ destination: MonitorDestination? = nil, activate: Bool = true) {
        guard let handler else {
            pending = (true, destination, activate)
            return
        }
        if activate { deliveredActivatingRequest = true }
        handler(destination, activate)
    }

    /// The first foreground activation opens the app without needing a
    /// Dock click. A notification or deep link may already be waiting for
    /// the launcher; keep its destination instead of replacing it with nil.
    @MainActor
    static func requestForInitialActivation() {
        guard !deliveredActivatingRequest else { return }
        if pending.held {
            pending.activate = true
        } else {
            request()
        }
    }

    /// Tests only: no handler and nothing held.
    @MainActor
    static func reset() {
        pending = (false, nil, true)
        deliveredActivatingRequest = false
        handler = nil
    }

    @MainActor
    private static func replayIfPending() {
        guard let handler, pending.held else { return }
        let held = pending
        pending = (false, nil, true)
        if held.activate { deliveredActivatingRequest = true }
        handler(held.destination, held.activate)
    }
}

/// Which window a request opens: first run while onboarding is required,
/// Chat (when `chatPrimary` is enabled for generic / `.chat` destinations) or
/// the Monitor otherwise -- except Inference, which opens the Monitor even
/// while onboarding is required, so Private AI sign-in is reachable before
/// Commons enrollment (R-38), and a daemon that refused to start, which
/// opens the Monitor at the core's refusal: a refused daemon has no status
/// and no feature flags, so the placeholder's "onboarding required" says
/// nothing about the person, first run cannot be finished without the
/// daemon anyway, and Chat cannot be known to be on. Pure.
enum LaunchRouting {
    enum Window: Equatable { case firstRun, chat, monitor }

    /// Before the core has said whether onboarding is required, the active
    /// primary window (or Monitor for explicit Monitor tabs): it waits on the
    /// core and then applies its own gate, so a cold-start request is never
    /// routed from the placeholder status. The Launcher holds most such
    /// requests first (`holdsForCore`), so this answer reaches the screen for
    /// Inference alone.
    static func window(
        for destination: MonitorDestination?, startup: AppModel.Startup, requiresOnboarding: Bool, onboardingKnown: Bool,
        chatPrimary: Bool = false
    ) -> Window {
        if case .refused = startup { return .monitor }
        if onboardingKnown && requiresOnboarding {
            return destination == .inference ? .monitor : .firstRun
        }
        if destination == nil || destination?.isChat == true {
            return chatPrimary ? .chat : .monitor
        }
        return .monitor
    }

    /// Where finishing first run goes: the destination an earlier opener
    /// left waiting, else Chat when `chatPrimary` is enabled, or Home.
    static func handOff(pending: MonitorDestination?, chatPrimary: Bool = false) -> MonitorDestination {
        pending ?? (chatPrimary ? .chat(threadId: nil) : .home(.overview))
    }

    /// What the launch's own request opens (R-44). A quiet launch (at
    /// login, `open -g`, or one the person has already left) opens nothing
    /// for an onboarded install, and the menu-bar item and the Dock are the
    /// way in. A launch the person started and is still looking at (Finder,
    /// the Dock, Spotlight, `open`) opens the primary window in front
    /// (`focusedChat` when `chatPrimary`, else `focusedMonitor`), so a cold
    /// launch never leaves them with only a menu-bar item. First run opens,
    /// activated, while onboarding is required; the Monitor opens, without
    /// taking focus, over a daemon that refused to start, so a watcher that is
    /// not running is not silent (a refused daemon has no flags, so Chat is
    /// never primary there). Until a running daemon's status has answered, the
    /// launch waits: a failed read is retried by the next status event, and is
    /// not taken as "onboarding required" for an install that may have
    /// finished it long ago. It also waits while the flags have not settled
    /// (`chatPrimary` nil), since Chat and the Monitor differ there.
    enum LaunchOpening: Equatable { case wait, nothing, firstRun, focusedChat, monitor, focusedMonitor }

    /// Who started this launch, as far as macOS lets the app tell.
    enum LaunchKind: Equatable {
        /// The person started it and the app is frontmost.
        case foreground
        /// A login item, `open -g`, or a launch the person switched away
        /// from before the core answered: stay in the menu bar.
        case quiet
        /// The CLI's `--background-launch`: no window at all, first run's
        /// included.
        case background
    }

    /// The launch's kind. The CLI's argument wins; a login-item launch is
    /// quiet even if macOS brings it forward; otherwise the launch is the
    /// person's when the app is active.
    static func launchKind(arguments: [String], launchedAsLoginItem: Bool, active: Bool) -> LaunchKind {
        if isBackgroundLaunch(arguments) { return .background }
        if launchedAsLoginItem { return .quiet }
        return active ? .foreground : .quiet
    }

    /// Whether this process was started as a login item, read once by
    /// `AppDelegate` from the launch's Apple event.
    @MainActor static var launchedAsLoginItem = false

    /// Whether the launch's open-application Apple event says macOS started
    /// the app as a login item (`keyAELaunchedAsLogInItem` in its
    /// `keyAEPropData`). Takes the event's codes so it is testable without
    /// a real event.
    static func isLoginItemLaunch(eventClass: UInt32?, eventID: UInt32?, propData: UInt32?) -> Bool {
        eventClass == kCoreEventClassCode && eventID == kAEOpenApplicationCode && propData == keyAELaunchedAsLogInItemCode
    }

    /// The four-character codes `isLoginItemLaunch` compares, spelled here
    /// so this file needs no Carbon import: 'aevt', 'oapp', 'prdt', 'lgit'.
    static let kCoreEventClassCode: UInt32 = 0x6165_7674
    static let kAEOpenApplicationCode: UInt32 = 0x6F61_7070
    static let keyAEPropDataCode: UInt32 = 0x7072_6474
    static let keyAELaunchedAsLogInItemCode: UInt32 = 0x6C67_6974

    /// The argument `near-ai login` launches the app with
    /// (`BACKGROUND_LAUNCH_ARG` in near_ai_login.rs).
    static let backgroundLaunchArgument = "--background-launch"

    /// Whether this launch is the CLI's background one.
    static func isBackgroundLaunch(_ arguments: [String]) -> Bool {
        arguments.dropFirst().contains(backgroundLaunchArgument)
    }

    /// A `.background` launch opens nothing at all: the CLI started the app
    /// to answer its sign-in (`near_ai_login::hand_off_to_app`), and a
    /// window, first run's included, would take the person out of the
    /// terminal they are working in.
    ///
    /// `chatPrimary` is nil while a running daemon's feature flags have not
    /// settled (`AppModel.launchChatPrimary`); the launch then waits, bounded
    /// by `coreAnswerDeadline`, after which the flags count as off.
    static func launchOpening(startup: AppModel.Startup, statusAnswered: Bool, requiresOnboarding: Bool,
                              kind: LaunchKind = .quiet, chatPrimary: Bool? = false) -> LaunchOpening {
        if kind == .background { return .nothing }
        return switch startup {
        case .starting: .wait
        case .refused: .monitor
        case .needsRoots: .firstRun
        case .running:
            if !statusAnswered {
                .wait
            } else if requiresOnboarding {
                .firstRun
            } else if let chatPrimary {
                kind == .foreground ? (chatPrimary ? .focusedChat : .focusedMonitor) : .nothing
            } else {
                .wait
            }
        }
    }

    /// Label-order convenience overload (`chatPrimary` before `kind`).
    static func launchOpening(startup: AppModel.Startup, statusAnswered: Bool, requiresOnboarding: Bool,
                              chatPrimary: Bool?, kind: LaunchKind) -> LaunchOpening {
        launchOpening(startup: startup, statusAnswered: statusAnswered, requiresOnboarding: requiresOnboarding,
                      kind: kind, chatPrimary: chatPrimary)
    }

    /// What one request opens: its window, and the Settings section it
    /// opens. A Settings destination (a quit refusal's Compute, "Manage
    /// rules") opens Settings alone, whatever onboarding says: no tab or
    /// first run behind it. The Launcher raises the Monitor for Ron's
    /// Settings modal over it (#1241 Task 10).
    struct Opening: Equatable {
        let window: Window?
        let settings: SettingsSection?
    }

    static func opening(
        _ destination: MonitorDestination?, startup: AppModel.Startup, requiresOnboarding: Bool, onboardingKnown: Bool,
        chatPrimary: Bool = false
    ) -> Opening {
        if let section = destination?.settingsSection { return Opening(window: nil, settings: section) }
        return Opening(
            window: window(for: destination, startup: startup, requiresOnboarding: requiresOnboarding,
                           onboardingKnown: onboardingKnown, chatPrimary: chatPrimary),
            settings: nil)
    }

    /// How long a held request waits for the core before the primary window
    /// opens in its waiting state, so a slow daemon never leaves a launch with
    /// no window.
    static let coreAnswerDeadline: Duration = .seconds(2)

    /// Whether a request waits for the core before opening a window, so a
    /// person who still needs first run does not see the primary window open
    /// and close. Inference and Settings are open before onboarding and go at
    /// once. A plain or Chat request also waits while the flags have not
    /// settled (`chatPrimaryKnown` false), since it opens Chat or the Monitor
    /// by them; Monitor tabs do not depend on the flags.
    static func holdsForCore(
        _ destination: MonitorDestination?, onboardingKnown: Bool, chatPrimaryKnown: Bool = true
    ) -> Bool {
        if !onboardingKnown && destination != .inference && destination?.settingsSection == nil { return true }
        return !chatPrimaryKnown && (destination == nil || destination?.isChat == true)
    }

    /// The window a held request opens once the core has said. A failed
    /// status read counts as known for the gates, but its status is still
    /// the placeholder, so it opens the primary window rather than sending
    /// someone who may have finished onboarding to first run.
    static func windowAfterHold(
        startup: AppModel.Startup, statusAnswered: Bool, requiresOnboarding: Bool,
        destination: MonitorDestination? = nil, chatPrimary: Bool = false
    ) -> Window {
        let fallback: Window = (destination == nil || destination?.isChat == true)
            ? (chatPrimary ? .chat : .monitor)
            : .monitor
        return switch startup {
        case .needsRoots: .firstRun
        case .running: statusAnswered && requiresOnboarding ? .firstRun : fallback
        // No running daemon, so no flags: the Monitor, the flag-off default.
        case .starting, .refused: .monitor
        }
    }

    /// Whether the Monitor takes a pending destination now. Only one it can
    /// show: before the core has said, or while onboarding is required, a
    /// Home or Traces destination stays pending for first run to hand off
    /// (`handOff`), rather than being consumed by a Monitor that draws
    /// Inference alone. Inference is shown either way; a Settings destination
    /// is the Settings modal's and a Chat destination is Chat's, so Monitor
    /// never consumes `.chat`.
    static func monitorConsumes(_ destination: MonitorDestination, requiresOnboarding: Bool, onboardingKnown: Bool) -> Bool {
        if destination.isChat { return false }
        if destination.settingsSection != nil || destination == .inference { return true }
        return onboardingKnown && !requiresOnboarding
    }

    /// Whether the core has said enough to know if onboarding is required:
    /// once its startup is known and, over a running daemon, once its status
    /// has answered, so the Monitor's gate is never chosen from the
    /// placeholder status. A daemon that needs its folders has no status
    /// to wait for, and onboarding is required. A daemon that refused has
    /// none either; the Monitor draws the refusal (`MonitorGate`), not
    /// "onboarding required", and a request goes to the Monitor (`window`).
    /// A status read that failed is known too, for the gates: the status is
    /// still the placeholder, which requires onboarding, so a write surface
    /// stays closed (fail closed). The launch does not open first run on it
    /// (`launchOpening`).
    static func onboardingKnown(startup: AppModel.Startup, statusAnswered: Bool, statusFailed: Bool) -> Bool {
        switch startup {
        case .starting: false
        case .running: statusAnswered || statusFailed
        case .needsRoots, .refused: true
        }
    }
}

/// What the Monitor's main pane, and a Settings section that writes what
/// first run asks, draw in place of their content. Pure.
enum MonitorGate: Equatable {
    /// The core has not said whether onboarding is required.
    case awaiting
    /// The daemon refused to start: the core's down title over the
    /// refusal's sentence, for anyone, onboarded or not.
    case down(String)
    /// Onboarding is required: the onboarding notice, whose button opens
    /// first run.
    case signedOut
    /// Nothing in the way.
    case open

    static func of(startup: AppModel.Startup, onboardingKnown: Bool, requiresOnboarding: Bool) -> MonitorGate {
        if case .refused(let sentence) = startup { return .down(sentence) }
        guard onboardingKnown else { return .awaiting }
        return requiresOnboarding ? .signedOut : .open
    }

    /// The gate for one Settings section: a section available before
    /// onboarding (R-43) is never gated.
    func forSettings(availableBeforeOnboarding: Bool) -> MonitorGate {
        availableBeforeOnboarding ? .open : self
    }
}
