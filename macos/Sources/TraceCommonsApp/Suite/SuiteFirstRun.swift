import AppKit
import SwiftUI
import TCDesign
import TCShellCore

// The first run for the new install (fork; Ron's concept canvas,
// `design/refs/near-ai-hub-concept/FirstRun.dc.html`): the Apps Manager is
// what a person installs, so its first run introduces the apps, offers the
// Gateway as an extra, signs in once, and ends on what to open. The
// Gateway's own first run (Tools, Private AI, Traces, Uses, Terms, Join) is
// untouched and still runs in the Gateway.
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
    static let gatewayNote = "A separate app with its own short setup. You can add it later from the Apps Manager."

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

    /// The steps the thread names: those between Welcome and Ready. The
    /// terms are read before the sign-in (Ron, 2026-12-08).
    static let threadSteps: [SuiteFirstRunStep] = [.apps, .gateway, .terms, .join]
    static var threadLabels: [String] {
        [
            SuiteFirstRunWords.stepApps, SuiteFirstRunWords.stepGateway,
            TermsWords.table?.frame.stepTerms ?? "", SuiteFirstRunWords.stepJoin,
        ]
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
    /// Leaves the first run for the Apps Manager's own window.
    let onFinish: () -> Void

    @State private var step: SuiteFirstRunStep = SuiteFirstRunGate.reviewStep ?? .welcome
    @State private var addGateway = SuiteFirstRunGate.reviewStep == .ready
    @State private var signInFailed = false
    /// The published terms and the acceptance of the ones on screen, as the
    /// Gateway's Terms step keeps them (`TermsScreen`).
    @StateObject private var termsLoader = TermsLoader()
    @State private var acceptedTerms: AcceptedTerms?
    @State private var gatewayInstalled = NearAISuite.isInstalled(.gateway)
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack(alignment: .top) {
            FirstRunBackdrop()
            screen
                .transition(.opacity)
                .id(step)
            if let index = SuiteFirstRunStep.threadSteps.firstIndex(of: step) {
                FirstRunStepThread(
                    labels: SuiteFirstRunStep.threadLabels, current: index, enabled: !model.nearAiSigningIn
                ) { picked in
                    guard SuiteFirstRunStep.threadSteps.indices.contains(picked) else { return }
                    go(to: SuiteFirstRunStep.threadSteps[picked])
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
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            gatewayInstalled = NearAISuite.isInstalled(.gateway)
        }
        // Someone already signed in (through the Gateway, say) goes
        // straight to the list of apps (Ron, 2026-12-08). Only from
        // Welcome: a sign-in made on Join still ends on Ready.
        .onChange(of: model.status.loggedIn, initial: true) { _, loggedIn in
            if loggedIn, step == .welcome, !SuiteFirstRunGate.forcedForReview { finish {} }
        }
    }

    private func go(to next: SuiteFirstRunStep) {
        withAnimation(GlassMotion.spatial(reduceMotion, duration: 0.4)) { step = next }
    }

    private func move(by offset: Int) {
        guard let next = SuiteFirstRunStep(rawValue: step.rawValue + offset) else { return }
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
            if await model.signInNearAI() {
                move(by: 1)
            } else {
                signInFailed = true
            }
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
                Text(SuiteFirstRunWords.readyBody)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                if addGateway {
                    Text(gatewayInstalled
                        ? SuiteFirstRunWords.readyGatewayInstalled : SuiteFirstRunWords.readyGatewayMissing)
                        .glassType(GlassTokens.TypeScale.body)
                        .foregroundStyle(GlassColor.textSecondary)
                }
            }
            .multilineTextAlignment(.center)
            HStack(spacing: GlassTokens.Space.s4) {
                if addGateway {
                    if gatewayInstalled {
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
            Spacer(minLength: 0)
        }
        .padding(.horizontal, FirstRunFrameLayout.barInset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func finish(then open: () -> Void) {
        SuiteFirstRunGate.finish()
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
