import AppKit
import SwiftUI
import TCDesign
import TCShellCore

// The first run for the new install (Ron's concept canvas,
// `design/refs/near-ai-hub-concept/FirstRun.dc.html`). It was the Apps
// Manager's, and left no shipped app with a first run when the Apps Manager
// was retired (Ron, 2026-12-14). It now belongs to both apps (Zaki,
// 2026-12-21), each showing the steps that hold for it
// (`SuiteFirstRunStep.steps(for:)`):
//
// - Chat, on its first launch: Welcome, the offer to add the Gateway,
//   Terms, Join and Ready, where the Gateway installs. Chat draws no menu-bar
//   item or edge rail, so the Apps step, which promises them, is left out.
// - The Gateway, after its own first run (Tools, Private AI, Traces, Uses,
//   Terms, Join), which already read the terms and signed in: Ready alone,
//   with Chat's card and its install.
//
// Signing in once is enough: Chat's first run ends at Welcome for someone
// the Gateway already signed in, and the Gateway's Join finds the session
// Chat left.
//
// Every string here is a draft from the concept canvas, for Ron's walk
// through; none is in the core's copy tables yet.

enum SuiteFirstRunWords {
    static let welcomeTitle = "Welcome to NEAR AI"
    /// The Gateway's welcome line, read from the core as its own first run
    /// reads it.
    static var welcomeBody: String { TermsWords.table?.welcome.body ?? "" }
    static let next = "Continue"
    static let back = "Back"
    static let skip = "Skip"

    static let stepApps = "Apps"
    static let stepGateway = "Gateway"
    static let stepJoin = "Join"

    static let appsTitleLight = "NEAR AI stays in "
    static let appsTitleBold = "your menu bar"
    static let appsNote = "Included with NEAR AI."

    static let gatewayTitleLight = "Use coding tools? "
    static let gatewayTitleBold = "Add Gateway"
    static let gatewaySwitch = "Add Gateway"
    static let gatewayBody =
        "Connect Claude Code, Codex and other coding tools to Private AI, and choose which traces to share for credit."
    static let gatewayNote = "A separate app with its own short setup. You can add it later from Explore."

    static let joinTitleLight = "Sign in "
    static let joinTitleBold = "to start"
    static func joinBody(gateway: Bool) -> String {
        "One near.ai account signs you in to Chat\(gateway ? ", Gateway" : "") and every NEAR AI app you add later."
    }
    static let joinNote = "Your browser opens to sign in, then brings you back here."
    static let signIn = "Sign in"

    static let readyTitleLight = "NEAR AI "
    static let readyTitleBold = "is ready"
    static let readyBody = "Select the icon in your menu bar, or move the pointer to the right edge of the screen."
    /// Ready's line where the edge rail is off, as it is in a Gateway
    /// until Settings turns it on, or out of this app's sight (Chat). New
    /// wording, so the core's (`apps_manager_copy`).
    static var readyBodyMenuBar: String { AppsManagerWords.menuBarReady }
    /// The Apps step's second card: the menu bar and the edge rail are
    /// shared by every NEAR AI app and come with the install (Ron,
    /// 2026-12-08).
    static var sharedName: String { AppsManagerWords.menuBarName }
    static var sharedLine: String { AppsManagerWords.menuBarLine }
    static let readyGatewayInstalled = "Gateway is installed. Open it to connect your coding tools."
    static let readyGatewayMissing = "Install Gateway to connect your coding tools."
    static let openGateway = "Open Gateway"
    static let installGateway = "Install Gateway"
    static let startChatting = "Start chatting"
}

enum SuiteFirstRunStep: Int, CaseIterable {
    case welcome, apps, gateway, terms, join, ready

    /// The steps `host` shows, in order. The terms are read before the
    /// sign-in (Ron, 2026-12-08).
    static func steps(for host: AppRole) -> [SuiteFirstRunStep] {
        switch host {
        case .appsManager: allCases
        // No Apps step: it promises the menu-bar item and the edge rail,
        // which only the Gateway draws (`NearAISuite.drawsSharedSurfaces`).
        case .chat: [.welcome, .gateway, .terms, .join, .ready]
        // Reached after the Gateway's own first run, which read the terms
        // and signed in.
        case .gateway: [.ready]
        }
    }

    /// The steps the thread names: those between Welcome and Ready.
    static func threadSteps(for host: AppRole) -> [SuiteFirstRunStep] {
        steps(for: host).filter { $0 != .welcome && $0 != .ready }
    }

    static func threadLabels(for host: AppRole) -> [String] {
        threadSteps(for: host).map(\.threadLabel)
    }

    var threadLabel: String {
        switch self {
        case .apps: SuiteFirstRunWords.stepApps
        case .gateway: SuiteFirstRunWords.stepGateway
        case .terms: TermsWords.table?.frame.stepTerms ?? ""
        case .join: SuiteFirstRunWords.stepJoin
        case .welcome, .ready: ""
        }
    }

    /// The step after (or before, for a negative `offset`) this one in
    /// `host`'s steps; nil past either end.
    func moved(by offset: Int, for host: AppRole) -> SuiteFirstRunStep? {
        let steps = Self.steps(for: host)
        guard let index = steps.firstIndex(of: self), steps.indices.contains(index + offset) else { return nil }
        return steps[index + offset]
    }
}

/// Whether the new first run shows, and remembering that it finished.
@MainActor
enum SuiteFirstRunGate {
    static let doneKey = "NearAISuiteFirstRunDone"

    /// Shown until it has been finished once on this Mac. A debug build
    /// shows it whenever `TC_REVIEW_SUITE_FIRST_RUN=1` asks, and never under
    /// `TC_REVIEW_SKIP_SIGN_IN=1` alone, so a design review reaches either
    /// the first run or the window behind it.
    static var needed: Bool {
        if forcedForReview { return true }
        if AppModel.reviewSkipsSignIn { return false }
        return !UserDefaults.standard.bool(forKey: doneKey)
    }

    static var forcedForReview: Bool {
        #if DEBUG
        ProcessInfo.processInfo.environment["TC_REVIEW_SUITE_FIRST_RUN"] == "1"
        #else
        false
        #endif
    }

    /// Debug builds only: `TC_REVIEW_SUITE_FIRST_RUN_STEP` (0 to 5) opens
    /// the first run on that step, for a capture of each screen.
    static var reviewStep: SuiteFirstRunStep? {
        #if DEBUG
        ProcessInfo.processInfo.environment["TC_REVIEW_SUITE_FIRST_RUN_STEP"]
            .flatMap(Int.init).flatMap(SuiteFirstRunStep.init(rawValue:))
        #else
        nil
        #endif
    }

    static func finish() {
        UserDefaults.standard.set(true, forKey: doneKey)
    }
    /// Whether the Gateway's first-run window ends on Ready rather than
    /// closing: only when its own first run was on screen (`entered`), this
    /// Gateway has not shown Ready before, and Chat is not on this Mac.
    /// Each app keeps its own `doneKey`, so a person who started in Chat
    /// and then added the Gateway would otherwise see Ready twice (Ron's
    /// review of #2423); Ready's offer is Chat, which they already have.
    static func showsAfterGatewayFirstRun(entered: Bool, needed: Bool, chatInstalled: Bool) -> Bool {
        entered && needed && !chatInstalled
    }

    /// Whether a first run still on Welcome ends at once: someone already
    /// signed in (through the other app, say) has set up what it would ask
    /// (Ron, 2026-12-08). Only from Welcome: a sign-in made on Join still
    /// ends on Ready. The Gateway's has no Welcome; it follows a first run
    /// that signed in.
    static func endsAtWelcome(host: AppRole, loggedIn: Bool, step: SuiteFirstRunStep, forcedForReview: Bool) -> Bool {
        host != .gateway && loggedIn && step == .welcome && !forcedForReview
    }
}

/// Whether Chat holds a near.ai login, read as Chat's composer reads it
/// (`ChatStore.needsSignIn`): an unreported status is not one.
enum SuiteFirstRunSignIn {
    static let notSignedIn: Set<String> = ["", "absent", "cancelled", "failed", "obtaining"]

    static func chatSignedIn(_ credential: CredentialStatus) -> Bool {
        !notSignedIn.contains(credential.state)
    }
}

/// What Ready says, apart from the view so each host's lines are tested:
/// only what holds on this Mac.
enum SuiteFirstRunReady {
    static func lines(host: AppRole, addGateway: Bool, gatewayInstalled: Bool, edgeRail: Bool) -> [String] {
        switch host {
        case .appsManager:
            var lines = [SuiteFirstRunWords.readyBody]
            if addGateway {
                lines.append(gatewayInstalled
                    ? SuiteFirstRunWords.readyGatewayInstalled : SuiteFirstRunWords.readyGatewayMissing)
            }
            return lines
        case .gateway:
            // The Gateway draws the menu-bar item; the rail only once
            // Settings turned it on.
            return [edgeRail ? SuiteFirstRunWords.readyBody : SuiteFirstRunWords.readyBodyMenuBar]
        case .chat:
            // Chat draws neither; the Gateway brings the menu-bar item.
            guard addGateway else { return [] }
            return gatewayInstalled
                ? [SuiteFirstRunWords.readyBodyMenuBar, SuiteFirstRunWords.readyGatewayInstalled]
                : [SuiteFirstRunWords.readyGatewayMissing]
        }
    }
}

/// Sizes the new steps share with the Gateway's first run, named where
/// they come from; nothing here is a new value.
private enum SuiteFirstRunLayout {
    /// Welcome's mark (`WelcomeScreen`).
    static let heroMark: CGFloat = 132
    /// The mark over a step's title (`JoinScreen`, `TermsScreen`).
    static let stepMark: CGFloat = 56
    /// A step's card (`PrivateAIScreen`).
    static let cardWidth: CGFloat = 460
    static let cardPadding = EdgeInsets(top: 14, leading: 20, bottom: 16, trailing: 20)
    /// The thread's distance from the top (`OnboardingCoordinatorView`).
    static let threadTop: CGFloat = GlassTokens.Space.s7
}

struct SuiteFirstRunView: View {
    @EnvironmentObject private var model: AppModel
    /// The app showing it, which decides its steps and its Ready.
    let host: AppRole
    /// Leaves the first run for the host's own window.
    let onFinish: () -> Void

    @State private var step: SuiteFirstRunStep
    @State private var addGateway: Bool
    /// Chat: the person answered the Gateway step, so the Chat window's
    /// own one-time offer (`GatewayOffer`) is not asked again.
    @State private var answeredGateway = false
    @State private var signInFailed = false
    /// The published terms and the acceptance of the ones on screen, as the
    /// Gateway's Terms step keeps them (`TermsScreen`).
    @StateObject private var termsLoader = TermsLoader()
    @State private var acceptedTerms: AcceptedTerms?
    /// `acceptedTerms` went to the core (taken or not), so it is not sent
    /// again in this first run.
    @State private var termsHandedOver = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    init(host: AppRole = AppRole.current, onFinish: @escaping () -> Void) {
        self.host = host
        self.onFinish = onFinish
        let steps = SuiteFirstRunStep.steps(for: host)
        let review = SuiteFirstRunGate.reviewStep.flatMap { steps.contains($0) ? $0 : nil }
        _step = State(initialValue: review ?? steps.first ?? .ready)
        _addGateway = State(initialValue: review == .ready)
    }

    /// The other app this host offers, and its install.
    private var companion: CompanionInstallModel { host == .gateway ? .chat : .gateway }

    var body: some View {
        ZStack(alignment: .top) {
            FirstRunBackdrop()
            screen
                .transition(.opacity)
                .id(step)
            if let index = SuiteFirstRunStep.threadSteps(for: host).firstIndex(of: step) {
                FirstRunStepThread(
                    labels: SuiteFirstRunStep.threadLabels(for: host), current: index,
                    enabled: !model.nearAiSigningIn
                ) { picked in
                    let steps = SuiteFirstRunStep.threadSteps(for: host)
                    guard steps.indices.contains(picked) else { return }
                    go(to: steps[picked])
                }
                .padding(.top, SuiteFirstRunLayout.threadTop)
                // Clear of the close, minimise and zoom buttons.
                .padding(.top, GlassTokens.Space.windowControlsInset)
                .transition(.opacity)
            }
        }
        .frame(
            minWidth: GlassTokens.Size.chatWindowMinWidth,
            minHeight: GlassTokens.Size.chatWindowMinHeight)
        .ignoresSafeArea(.container, edges: .top)
        // First run is dark whatever the app's appearance (Ron, 2026-11-05).
        .preferredColorScheme(.dark)
        // A manual or Homebrew install of the other app, made while this
        // was in the background.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            companion.refresh()
        }
        .onChange(of: signedIn, initial: true) { _, signedIn in
            if SuiteFirstRunGate.endsAtWelcome(
                host: host, loggedIn: signedIn, step: step, forcedForReview: SuiteFirstRunGate.forcedForReview)
            {
                finish {}
            }
        }
        // The credential is refreshed after the browser login returns, so
        // Join moves on when it arrives.
        .onChange(of: model.credentialStatus) { _, _ in
            Task { await advanceOnceChatSignedIn() }
        }
    }

    /// Signed in for this host: Chat counts its own near.ai login, which
    /// an existing Chat user already has, as well as a Gateway enrollment.
    private var signedIn: Bool {
        host == .chat
            ? model.status.loggedIn || SuiteFirstRunSignIn.chatSignedIn(model.credentialStatus)
            : model.status.loggedIn
    }

    private func go(to next: SuiteFirstRunStep) {
        withAnimation(GlassMotion.spatial(reduceMotion, duration: 0.4)) { step = next }
    }

    private func move(by offset: Int) {
        if step == .gateway, offset > 0 { answeredGateway = true }
        guard let next = step.moved(by: offset, for: host) else { return }
        go(to: next)
    }

    @ViewBuilder private var screen: some View {
        switch step {
        case .welcome: welcome
        case .apps: apps
        case .gateway: gateway
        case .terms: terms
        case .join: join
        case .ready: ready
        }
    }

    // MARK: Welcome

    private var welcome: some View {
        VStack(spacing: GlassTokens.Space.s10) {
            Spacer(minLength: 0)
            FirstRunHub(showsTip: true)
                .frame(width: SuiteFirstRunLayout.heroMark, height: SuiteFirstRunLayout.heroMark)
                .accessibilityHidden(true)
            Text(SuiteFirstRunWords.welcomeTitle)
                .glassType(GlassTokens.TypeScale.number)
                .foregroundStyle(GlassColor.textPrimary)
                .accessibilityAddTraits(.isHeader)
            Text(SuiteFirstRunWords.welcomeBody)
                .glassType(GlassTokens.TypeScale.title.weight(.regular))
                .foregroundStyle(GlassColor.textSecondary)
                .multilineTextAlignment(.center)
            Button(SuiteFirstRunWords.next) { move(by: 1) }
                .buttonStyle(GlassButtonStyle(.primary, size: .stage))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, FirstRunFrameLayout.barInset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: Apps

    private var apps: some View {
        stepFrame(
            light: SuiteFirstRunWords.appsTitleLight, bold: SuiteFirstRunWords.appsTitleBold,
            primary: SuiteFirstRunWords.next, action: { move(by: 1) }
        ) {
            VStack(spacing: GlassTokens.Space.cardGap) {
                appCard(systemImage: "bubble.left", name: AppsManagerWords.chatName, line: AppsManagerWords.chatLine)
                appCard(
                    systemImage: "menubar.rectangle", name: SuiteFirstRunWords.sharedName,
                    line: SuiteFirstRunWords.sharedLine)
                Text(SuiteFirstRunWords.appsNote)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .padding(.top, GlassTokens.Space.s2)
            }
        }
    }

    private func appCard(systemImage: String, name: String, line: String) -> some View {
        HStack(alignment: .top, spacing: GlassTokens.Space.s6) {
            Image(systemName: systemImage)
                .glassGlyph(GlassTokens.Space.s8, weight: .regular)
                .foregroundStyle(GlassColor.accentText)
                .frame(width: GlassTokens.Space.s10)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                Text(name)
                    .glassType(GlassTokens.TypeScale.bodyStrong)
                    .foregroundStyle(GlassColor.textPrimary)
                Text(line)
                    .glassType(GlassTokens.TypeScale.label.weight(.regular))
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .frame(width: SuiteFirstRunLayout.cardWidth, alignment: .leading)
        .firstRunCard(padding: SuiteFirstRunLayout.cardPadding)
        .accessibilityElement(children: .combine)
    }

    // MARK: Gateway

    private var gateway: some View {
        stepFrame(
            light: SuiteFirstRunWords.gatewayTitleLight, bold: SuiteFirstRunWords.gatewayTitleBold,
            // Skip until the switch is on, then Continue (concept canvas).
            primary: addGateway ? SuiteFirstRunWords.next : SuiteFirstRunWords.skip, action: { move(by: 1) }
        ) {
            VStack(spacing: GlassTokens.Space.cardGap) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                    Toggle(SuiteFirstRunWords.gatewaySwitch, isOn: $addGateway)
                        .toggleStyle(FirstRunSwitchStyle())
                        .glassType(GlassTokens.TypeScale.bodyStrong)
                        .foregroundStyle(GlassColor.textPrimary)
                    Text(SuiteFirstRunWords.gatewayBody)
                        .glassType(GlassTokens.TypeScale.label.weight(.regular))
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .frame(width: SuiteFirstRunLayout.cardWidth, alignment: .leading)
                .firstRunCard(padding: SuiteFirstRunLayout.cardPadding)
                Text(SuiteFirstRunWords.gatewayNote)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .multilineTextAlignment(.center)
                    .frame(width: SuiteFirstRunLayout.cardWidth)
                    .padding(.top, GlassTokens.Space.s2)
            }
        }
    }

    // MARK: Terms

    /// The Gateway first run's reader. Continue stays off until the terms
    /// on screen are accepted; without the terms copy it never opens.
    private var terms: some View {
        let legal = TermsWords.legal
        return stepFrame(
            light: legal?.titleLight ?? "", bold: legal?.terms ?? "",
            primary: SuiteFirstRunWords.next, enabled: hasAcceptedTerms, action: { move(by: 1) }
        ) {
            if let legal {
                TermsReader(copy: legal, loader: termsLoader, accepted: acceptedTerms) { acceptedTerms = $0 }
                    .frame(maxWidth: .infinity)
            }
        }
    }

    private var hasAcceptedTerms: Bool {
        guard TermsWords.legal != nil, let acceptedTerms, let terms = termsLoader.terms else { return false }
        return acceptedTerms.version == terms.document.version
            && acceptedTerms.contentSHA256 == terms.contentSHA256
    }

    // MARK: Join

    private var join: some View {
        stepFrame(
            light: SuiteFirstRunWords.joinTitleLight, bold: SuiteFirstRunWords.joinTitleBold,
            primary: SuiteFirstRunWords.signIn, busy: model.nearAiSigningIn,
            notice: signInFailed ? TermsWords.table?.folders.signInFailed : nil,
            action: signIn
        ) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                Text(SuiteFirstRunWords.joinBody(gateway: addGateway))
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
                Text(SuiteFirstRunWords.joinNote)
                    .glassType(GlassTokens.TypeScale.label.weight(.regular))
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: SuiteFirstRunLayout.cardWidth, alignment: .leading)
            .firstRunCard(padding: SuiteFirstRunLayout.cardPadding)
        }
    }

    private func signIn() {
        // A review build passes the sign-in, as the Gateway's does.
        if AppModel.reviewSkipsSignIn {
            move(by: 1)
            return
        }
        signInFailed = false
        Task {
            if host == .chat {
                await signInChat()
            } else if await model.signInNearAI() {
                await handOverTerms()
                move(by: 1)
            } else {
                signInFailed = true
            }
        }
    }

    /// Chat's sign-in: the near.ai login Chat's own composer offers
    /// (`signInToNearAI`), which needs no enrollment. The Gateway's
    /// account sign-in (`signInNearAI`) is refused on a Mac the Gateway
    /// never enrolled (`account-enrollment-required`). Ready follows once
    /// the credential reads signed in (`advanceOnceChatSignedIn`); a
    /// cancelled login stays on Join with nothing to report.
    private func signInChat() async {
        if !SuiteFirstRunSignIn.chatSignedIn(model.credentialStatus) {
            await model.signInToNearAI()
            if model.nearAiSignInFailed {
                signInFailed = true
                return
            }
        }
        await advanceOnceChatSignedIn()
    }

    private func advanceOnceChatSignedIn() async {
        guard host == .chat, step == .join, SuiteFirstRunSignIn.chatSignedIn(model.credentialStatus) else { return }
        await handOverTerms()
        if step == .join { move(by: 1) }
    }

    /// Hand the terms read and accepted on Terms to the core, as the
    /// Gateway's first run does (`FirstRunRunner.handOverTerms`): once, and
    /// after the sign-in, which reached the core. A refusal does not stop
    /// the first run; the core's terms hold asks again when it matters.
    private func handOverTerms() async {
        guard !termsHandedOver, hasAcceptedTerms, let acceptedTerms else { return }
        termsHandedOver = true
        if !(await model.recordTermsAcceptance(acceptedTerms)) {
            NSLog("trace-commons: terms-handoff-refused")
        }
    }

    // MARK: Ready

    private var ready: some View {
        VStack(spacing: GlassTokens.Space.s10) {
            Spacer(minLength: 0)
            FirstRunHub(charged: true)
                .frame(width: SuiteFirstRunLayout.stepMark, height: SuiteFirstRunLayout.stepMark)
                .accessibilityHidden(true)
            FirstRunTitle(light: SuiteFirstRunWords.readyTitleLight, bold: SuiteFirstRunWords.readyTitleBold)
            VStack(spacing: GlassTokens.Space.s4) {
                ForEach(SuiteFirstRunReady.lines(
                    host: host, addGateway: addGateway, gatewayInstalled: companion.isInstalled,
                    edgeRail: EdgeRailPreference.isEnabled()), id: \.self
                ) { line in
                    Text(line)
                        .glassType(GlassTokens.TypeScale.body)
                        .foregroundStyle(GlassColor.textSecondary)
                }
            }
            .multilineTextAlignment(.center)
            if host == .gateway {
                chatCard
            } else if host == .chat, addGateway, companion.state != .idle, !companion.isInstalled {
                // The install's progress, Homebrew's command, or its failure.
                CompanionInstallControl(model: companion)
                    .frame(width: SuiteFirstRunLayout.cardWidth)
            }
            HStack(spacing: GlassTokens.Space.s4) {
                readyButtons
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, FirstRunFrameLayout.barInset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The Gateway's Ready: Chat's card, with its install or Open.
    private var chatCard: some View {
        HStack(alignment: .center, spacing: GlassTokens.Space.s6) {
            Image(systemName: "bubble.left")
                .glassGlyph(GlassTokens.Space.s8, weight: .regular)
                .foregroundStyle(GlassColor.accentText)
                .frame(width: GlassTokens.Space.s10)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                Text(AppsManagerWords.chatName)
                    .glassType(GlassTokens.TypeScale.bodyStrong)
                    .foregroundStyle(GlassColor.textPrimary)
                Text(AppsManagerWords.chatLine)
                    .glassType(GlassTokens.TypeScale.label.weight(.regular))
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
            // Once Chat is installed, Start chatting below opens it: one
            // control for it, not two (Ron's review of #2423).
            if !companion.isInstalled {
                CompanionInstallControl(model: companion)
            }
        }
        .frame(width: SuiteFirstRunLayout.cardWidth, alignment: .leading)
        .firstRunCard(padding: SuiteFirstRunLayout.cardPadding)
    }

    @ViewBuilder private var readyButtons: some View {
        switch host {
        case .gateway:
            if companion.isInstalled {
                Button(SuiteFirstRunWords.openGateway) { finish {} }
                    .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                Button(SuiteFirstRunWords.startChatting) { finish { NearAISuite.open(.chat) } }
                    .buttonStyle(GlassButtonStyle(.primary, size: .stage))
            } else {
                Button(SuiteFirstRunWords.openGateway) { finish {} }
                    .buttonStyle(GlassButtonStyle(.primary, size: .stage))
            }
        case .chat:
            if addGateway {
                if companion.isInstalled {
                    Button(SuiteFirstRunWords.openGateway) { finish { NearAISuite.open(.gateway) } }
                        .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                } else if companion.state == .idle {
                    // Stays on Ready while it installs; the installed
                    // Gateway opens itself (`CompanionInstallModel`).
                    Button(SuiteFirstRunWords.installGateway) { companion.start() }
                        .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                }
            }
            Button(SuiteFirstRunWords.startChatting) { finish {} }
                .buttonStyle(GlassButtonStyle(.primary, size: .stage))
        case .appsManager:
            if addGateway {
                if companion.isInstalled {
                    Button(SuiteFirstRunWords.openGateway) { finish { NearAISuite.open(.gateway) } }
                        .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                } else if let download = AppsManagerEntry.gatewayDownload {
                    // Stays on Ready: the install happens in the browser.
                    Button(SuiteFirstRunWords.installGateway) { NSWorkspace.shared.open(download) }
                        .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                }
            }
            Button(AppsManagerWords.open) { finish {} }
                .buttonStyle(GlassButtonStyle(.glass, size: .stage))
            if NearAISuite.isInstalled(.chat) {
                Button(SuiteFirstRunWords.startChatting) { finish { NearAISuite.open(.chat) } }
                    .buttonStyle(GlassButtonStyle(.primary, size: .stage))
            }
        }
    }

    private func finish(then open: () -> Void) {
        SuiteFirstRunGate.finish()
        if host == .chat, answeredGateway { GatewayOffer.markDone() }
        onFinish()
        open()
    }

    // MARK: The frame of a middle step

    /// The Gateway first run's frame (`FirstRunFrame`): the mark, the title
    /// and the card spaced in the free height, then Back on the left and
    /// the step's action on the right.
    private func stepFrame<Content: View>(
        light: String, bold: String, primary: String, enabled: Bool = true, busy: Bool = false,
        notice: String? = nil,
        action: @escaping () -> Void, @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(spacing: 0) {
            Spacer(minLength: FirstRunFrameLayout.minimumGap)
            FirstRunHub()
                .frame(width: SuiteFirstRunLayout.stepMark, height: SuiteFirstRunLayout.stepMark)
                .accessibilityHidden(true)
            Spacer(minLength: FirstRunFrameLayout.minimumGap)
            FirstRunTitle(light: light, bold: bold)
                .padding(.horizontal, FirstRunFrameLayout.barInset)
            Color.clear.frame(height: FirstRunFrameLayout.titleGap)
            content()
            if let notice {
                GlassAlert(notice)
                    .frame(maxWidth: SuiteFirstRunLayout.cardWidth)
                    .padding(.top, GlassTokens.Space.s6)
            }
            Spacer(minLength: FirstRunFrameLayout.minimumGap)
            HStack(spacing: GlassTokens.Space.s4) {
                Button(SuiteFirstRunWords.back) { move(by: -1) }
                    .buttonStyle(GlassButtonStyle(.glass, size: .stage))
                    .disabled(busy)
                Spacer(minLength: 0)
                Button(action: action) {
                    HStack(spacing: GlassTokens.Space.s3) {
                        if busy { GlassSpinner() }
                        Text(primary)
                    }
                }
                .buttonStyle(GlassButtonStyle(.primary, size: .stage))
                .disabled(busy || !enabled)
            }
            .padding(.horizontal, FirstRunFrameLayout.barInset)
            .padding(.bottom, FirstRunFrameLayout.barBottom)
        }
        .padding(.top, FirstRunFrameLayout.threadBottom + GlassTokens.Space.windowControlsInset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}
