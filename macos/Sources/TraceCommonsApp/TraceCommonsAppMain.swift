import AppKit
import Combine
import SwiftUI
import TCDesign
import TCShellCore

/// The macOS contributor shell.
///
/// One application bundle, no second binary: the app links the C ABI and
/// hosts the watch/upload/digest loops in-process (see the macOS design
/// spec). It is a regular app: a Dock icon AND a menu-bar item. It was
/// menu-bar-only until `LSUIElement` was removed, because a status item is
/// not a reliable way to reach an app -- on a notched display with a full
/// menu bar it is assigned a frame that never draws, and there was no other
/// door.
///
/// A quiet launch (R-44: at login, `open -g`) puts no window on screen for
/// an onboarded install; a launch the person started opens the Monitor in
/// front (`LaunchRouting.LaunchKind`). SwiftUI opens the first `Window` scene, the Monitor, on a normal
/// launch; from macOS 15 that scene's launch is suppressed, and the launch
/// opens what it needs itself (`Launcher.openAtLaunch`). A scene modifier
/// cannot be applied under `if #available` without dropping the scene on
/// the older system (`SceneBuilder` has no `else`), so the policy is a type
/// chosen once, here, rather than a branch in `body`. On macOS 14 the
/// Monitor still comes up on a normal launch, as the main window did
/// before R15, and is closed when the launch opens first run instead.
@main
enum TraceCommonsEntry {
    static func main() {
        // The fork's other two bundles around this executable (`AppRole`).
        switch AppRole.current {
        case .chat: return NearAIChatShell.main()
        case .appsManager: return AppsManagerLaunch.main()
        case .gateway: break
        }
        if #available(macOS 15, *) {
            TraceCommonsShell<PrimaryLaunchSuppressed>.main()
        } else {
            TraceCommonsShell<PrimaryLaunchAutomatic>.main()
        }
    }
}

/// Whether SwiftUI opens the Monitor or Chat by itself at launch. Only
/// these two scenes take the policy; first run, Settings, About and the
/// menu preview keep the scene modifiers they had before Chat.
protocol PrimaryWindowLaunchPolicy {
    associatedtype LaunchedMonitor: Scene
    associatedtype LaunchedChat: Scene
    associatedtype LaunchedApps: Scene
    @MainActor static func launchMonitor(_ monitor: MonitorScene) -> LaunchedMonitor
    @MainActor static func launchChat(_ chat: ChatScene) -> LaunchedChat
    @MainActor static func launchApps(_ apps: GatewayAppsScene) -> LaunchedApps
}

/// macOS 14: SwiftUI's own launch window, which cannot be suppressed there.
/// It is the first window scene, the Monitor, so a launch with Chat off is
/// the launch from before Chat; with Chat primary the Launcher puts Chat in
/// its place (`Launcher.dismissAutoOpenedMonitor`).
enum PrimaryLaunchAutomatic: PrimaryWindowLaunchPolicy {
    static func launchMonitor(_ monitor: MonitorScene) -> MonitorScene { monitor }
    static func launchChat(_ chat: ChatScene) -> ChatScene { chat }
    /// Not the first window scene, so never the one opened at launch.
    static func launchApps(_ apps: GatewayAppsScene) -> GatewayAppsScene { apps }
}

/// macOS 15 and later: no Monitor or Chat unless something asks for it.
@available(macOS 15, *)
enum PrimaryLaunchSuppressed: PrimaryWindowLaunchPolicy {
    static func launchMonitor(_ monitor: MonitorScene) -> some Scene { monitor.defaultLaunchBehavior(.suppressed) }
    static func launchChat(_ chat: ChatScene) -> some Scene { chat.defaultLaunchBehavior(.suppressed) }
    /// Nor does an Apps window left open at the last quit come back.
    static func launchApps(_ apps: GatewayAppsScene) -> some Scene {
        apps.defaultLaunchBehavior(.suppressed).restorationBehavior(.disabled)
    }
}

struct TraceCommonsShell<PrimaryLaunch: PrimaryWindowLaunchPolicy>: App {
    private let insightsStoreSelection: InsightsStoreSelection
    /// Held, not observed. The views that read it observe it themselves
    /// (`environmentObject`, `Launcher`). Observed here, every change to any
    /// of its published values re-ran this body, so SwiftUI rebuilt every
    /// scene and the whole main menu on each daemon status update: the main
    /// thread stayed busy rebuilding menus, about one core while idle.
    @State private var model: AppModel
    /// The one thing the app menu shows from the model: the Private AI
    /// switch, republished only when its label or state changes.
    @State private var privateInferenceMenu: PrivateInferenceMenuItem
    /// Whether the Chat menu items exist (`chat_main_experience`),
    /// republished only when that changes.
    @State private var chatMenu: ChatPrimaryMenuState
    @State private var compute = ComputeModel()
    @State private var navigation = MainWindowNavigation()
    @State private var missionDrafts = MissionDraftsModel()
    /// The glass menu-bar popover's data (R13), shared by its item and panel.
    /// No client until the daemon runs: the menu-bar label attaches the
    /// app's live one (`AppModel.daemonData`), never sample data.
    @State private var menuPanel = MenuPanelStore(client: nil)
    /// Quit confirmation, Dock reopen and invite links all arrive outside
    /// SwiftUI's reach. See `AppDelegate`.
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    init() {
        insightsStoreSelection = .parse(arguments: CommandLine.arguments)
        let model = AppModel()
        _model = State(initialValue: model)
        _privateInferenceMenu = State(initialValue: PrivateInferenceMenuItem(model: model))
        _chatMenu = State(initialValue: ChatPrimaryMenuState(model: model))
        // Earlier builds wrote the preview sheet's recent-search list to
        // UserDefaults. That list is the contributor's own record of what
        // they were checking for -- client names, employers, unreleased
        // products -- so it is removed here rather than only when a preview
        // sheet next happens to open. An upgraded install where nobody opens
        // a preview again would otherwise keep those terms forever, with no
        // surface left in the app that could clear them.
        RecentSearches.purgeLegacyStore()
    }

    var body: some Scene {
        // The glass strip and panel (R13 of #1173), the only menu-bar item
        // since R15. Its label is the `Launcher`, which starts the app's
        // services.
        MenuBarExtra {
            MenuBarGlassPanel(navigation: navigation, store: menuPanel)
                .environmentObject(model)
                .tint(GlassTokens.Color.purpleSoft.color)
                // No focus ring drawn round controls (owner, 2026-10-11).
                .focusEffectDisabled()
                // Animations hold still while the window cannot be seen.
                .glassAnimationVisibility()
        } label: {
            Launcher(model: model, compute: compute, navigation: navigation,
                     appDelegate: appDelegate, missionDrafts: missionDrafts, menuPanel: menuPanel)
        }
        .menuBarExtraStyle(.window)

        // Gateway Monitor (Home, Private AI, Traces, Insights): the main
        // window (R5 of #1173) while `chat_main_experience` is off, and a
        // secondary window while it is on. Declared first: on macOS 14
        // SwiftUI opens the first window scene at launch, and with the flag
        // off that must stay the Monitor.
        PrimaryLaunch.launchMonitor(MonitorScene(
            model: model, compute: compute, navigation: navigation,
            insightsStoreSelection: insightsStoreSelection, missionDrafts: missionDrafts,
            privateInferenceMenu: privateInferenceMenu, chatMenu: chatMenu))

        // Near AI Gateway Chat: the main window when `chat_main_experience`
        // is enabled.
        PrimaryLaunch.launchChat(ChatScene(model: model, navigation: navigation))

        // The NEAR AI launcher's Apps window, while this Gateway hosts the
        // launcher (`NearAISuite.hostsLauncher`; owner, 2026-12-09). Only
        // ever opened on request: File > Open Apps, the Monitor's Apps
        // button, the menu-bar panel.
        PrimaryLaunch.launchApps(GatewayAppsScene(model: model))

        #if DEBUG
        // The menu-bar item and popover in a window (R13 of #1173), for
        // review on a menu bar with no room for the item. Debug builds only
        // (D-18). TRACE_COMMONS_MENU_PREVIEW=1 opens it at launch.
        MenuPreviewScene(model: model, navigation: navigation, menuPanel: menuPanel)
        #endif

        // First run in a glass pane over the scene (R12 of #1173): the
        // onboarding gate, opened by `OpenMonitor` while onboarding is
        // required.
        FirstRunScene(model: model, navigation: navigation)

        // Settings, in a window of its own beside Chat and Monitor (owner,
        // 2026-10-08), no longer a modal over it.
        SettingsScene(model: model, compute: compute, navigation: navigation)

        // About, from the app menu: the standard panel's lines, and a Copy
        // button for the version, which the standard panel cannot hold.
        AboutScene()
    }
}

/// The Settings window: the Settings body (`SettingsModal` drawn in a
/// window), at the section last asked for.
struct SettingsWindowView: View {
    let navigation: MainWindowNavigation
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        SettingsModal(
            request: navigation.settingsRequest ?? SettingsRequest(section: nil),
            navigation: navigation, paused: model.status.paused,
            onClose: { dismiss() })
            .frame(minWidth: GlassTokens.Size.modalNavWidth * 3, minHeight: 420)
            // The sheet for sent traces without Train coding models, when
            // turning it on here raised it.
            .modifier(SentTracesTrainingPresenter(site: .settings))
            // The change of login's sheet (F10), raised from the Connection
            // and Private AI sections. Once per window: the Monitor's
            // Settings draws every section at once.
            .modifier(AccountLoginChangePresenter())
            // Confirmations raised by a section cover this window, with
            // #1146's close button in the core's words.
            .glassModalHost()
            .environment(\.glassModalCloseLabel, MonitorWords.table?.close ?? "")
            .onAppear { navigation.activateServicesForWindow() }
    }
}

/// Near AI Gateway Chat's primary window scene.
struct ChatScene: Scene {
    let model: AppModel
    let navigation: MainWindowNavigation

    var body: some Scene {
        Window(ChatWords.windowTitle, id: WindowID.chat) {
            ChatWindowView(navigation: navigation)
                .environmentObject(model)
                // Under the hidden title bar, as the Monitor's panes are;
                // otherwise a clear strip sits above the content and the
                // window buttons float over whatever is behind it.
                .ignoresSafeArea(.container, edges: .top)
                .onAppear { navigation.activateServicesForWindow() }
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
                .windowBreadcrumb(.chat)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: GlassTokens.Size.chatWindowWidth, height: GlassTokens.Size.chatWindowHeight)
        .windowResizability(.contentMinSize)
    }
}

#if DEBUG
struct MenuPreviewScene: Scene {
    let model: AppModel
    let navigation: MainWindowNavigation
    let menuPanel: MenuPanelStore

    var body: some Scene {
        Window("Menu bar", id: WindowID.menuPreview) {
            MenuBarPreviewWindow(navigation: navigation, store: menuPanel)
                .environmentObject(model)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
        }
        .windowResizability(.contentSize)
    }
}
#endif

struct FirstRunScene: Scene {
    let model: AppModel
    let navigation: MainWindowNavigation

    var body: some Scene {
        Window("First run", id: WindowID.firstRun) {
            FirstRunWindowView(navigation: navigation)
                .environmentObject(model)
                // First run is dark whatever the app's appearance (Ron,
                // 2026-11-05); the other windows keep following it.
                .preferredColorScheme(.dark)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
                .windowBreadcrumb(.firstRun)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 860, height: 760)
    }
}

struct SettingsScene: Scene {
    let model: AppModel
    let compute: ComputeModel
    let navigation: MainWindowNavigation

    var body: some Scene {
        Window(MonitorWords.table?.settingsTitle ?? "", id: WindowID.settings) {
            SettingsWindowView(navigation: navigation)
                .environmentObject(model)
                .environment(compute)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
                .windowBreadcrumb(.settings)
        }
        .defaultSize(width: GlassTokens.Size.modalWidth, height: 640)
        .windowResizability(.contentMinSize)
    }
}

struct AboutScene: Scene {
    var body: some Scene {
        Window(MonitorWords.table?.aboutApp ?? "", id: WindowID.about) {
            AboutWindowView()
        }
        .windowResizability(.contentSize)
        .windowStyle(.hiddenTitleBar)
        .defaultPosition(.center)
    }
}

/// The Monitor's window scene, named so `PrimaryWindowLaunchPolicy` has a
/// concrete type to suppress on macOS 15+.
struct MonitorScene: Scene {
    let model: AppModel
    let compute: ComputeModel
    let navigation: MainWindowNavigation
    let insightsStoreSelection: InsightsStoreSelection
    let missionDrafts: MissionDraftsModel
    /// The app menu's Private AI switch (`MonitorCommands`).
    let privateInferenceMenu: PrivateInferenceMenuItem
    /// Whether the Chat menu items exist (`MonitorCommands`).
    let chatMenu: ChatPrimaryMenuState

    var body: some Scene {
        Window("Monitor", id: WindowID.monitor) {
            MonitorWindowView(navigation: navigation, insightsStoreSelection: insightsStoreSelection, missionDrafts: missionDrafts)
                .environmentObject(model)
                // The monitor reads the daemon, so it starts services on
                // appear (D-11).
                .onAppear { navigation.activateServicesForWindow() }
                .environment(compute)
                // The brand purple (D3), not the platform blue. Overriding the
                // user's chosen accent colour is a real departure from macOS
                // convention and it is made on purpose: the accent is the
                // single strongest cue that this app is the Trace product.
                // Everything else about the controls -- shape, keyboard
                // behaviour -- stays stock; the focus ring is not drawn
                // (owner, 2026-10-11).
                .tint(GlassTokens.Color.purpleSoft.color)
                // No focus ring drawn round controls (owner, 2026-10-11).
                .focusEffectDisabled()
                // Animations hold still while the window cannot be seen.
                .glassAnimationVisibility()
                // Names this window in the log when it resizes.
                .windowBreadcrumb(.monitor)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: GlassThreePane<EmptyView, EmptyView, EmptyView>.defaultWidth,
                     height: GlassTokens.Size.windowHeight)
        // The panes set the window's minimum width (there is no maximum: a
        // wider window gives the map, or without it the main pane, the
        // room). Showing or hiding a pane grows or shrinks the window on its
        // right (`GlassPaneLayout`), and `GlassThreePane` makes that resize
        // itself, once per change and on the next turn, so the scene takes
        // only its minimum size from its content: with `.contentSize`
        // SwiftUI resized the window to its content as well, from inside
        // the window's layout pass, a second writer of the same frame.
        .windowResizability(.contentMinSize)
        // Cmd-N for new chat, Cmd-0 for Chat, Cmd-1..4 for Monitor tabs, and
        // Cmd-Shift-M for the Private AI switch. Menu items, so they are
        // in-app only; see `MonitorCommands` (`GatewayCommands`).
        .commands {
            MonitorCommands(privateInference: privateInferenceMenu, chatMenu: chatMenu, navigation: navigation)
        }
    }
}

/// The View menu's Monitor commands, and the one shortcut that acts rather
/// than navigates.
///
/// In-app only, by construction: these are menu items, so they fire when
/// this app is frontmost and never while another app owns the keyboard. A
/// global, system-wide hotkey would need a registration this app does not
/// make and is deliberately out of scope.
///
/// It authors no wording: each tab's item is the tab's own word
/// (`MonitorWindowView.Tab.title`), the switch's is the core's. Every item
/// opens through `OpenMonitor`, so while onboarding is required Home and
/// Traces open first run, and Inference opens the Monitor on its own tab,
/// where Private AI sign-in is (R-38).
/// Alias naming the evolved app-wide Gateway commands (`Cmd-N`, `Cmd-0`,
/// `Cmd-1..4`, `Cmd-Shift-M`, `Cmd-,`, About, CLI tool).
typealias GatewayCommands = MonitorCommands

struct MonitorCommands: Commands {
    /// The switch's item, not the whole `AppModel`: SwiftUI rebuilds the
    /// entire main menu whenever a `Commands` value's observed object
    /// changes, and the model changes on every daemon status update.
    @ObservedObject var privateInference: PrivateInferenceMenuItem
    /// Whether `chat_main_experience` is on: the New Chat and Chat items
    /// exist only then, and File > New is the system's own while it is off.
    @ObservedObject var chatMenu: ChatPrimaryMenuState
    /// The command-line tool's item, observed here so a change of status
    /// rebuilds the menu item; it publishes only on a change.
    @ObservedObject var cliTool: CliToolController = .shared
    let navigation: MainWindowNavigation
    /// The person's tab order, so Cmd-N follows the strip as dragged.
    @AppStorage(MonitorWindowView.Tab.orderKey) private var tabOrder = ""

    /// Cmd-N for new chat and Cmd-0 for focusing Chat.
    static let newChatKey: Character = "n"
    static let focusChatKey: Character = "0"
    /// Cmd-1..4 for Monitor tabs.
    static let tabModifiers: EventModifiers = [.command]
    /// Cmd-Shift-M for the switch. Shifted so it cannot be reached by the
    /// same reflex that reaches a tab: this one changes what the machine is
    /// doing, the other three only change what is on screen.
    static let toggleModifiers: EventModifiers = [.command, .shift]
    static let toggleKey: Character = "m"

    /// The tab's shortcut: its position in the tab strip, in the person's
    /// order (Home is always Cmd-1).
    static func shortcut(_ tab: MonitorWindowView.Tab, order: String = "") -> Character {
        let position = MonitorWindowView.Tab.ordered(order).firstIndex(of: tab) ?? 0
        return Character(String(position + 1))
    }

    /// Where the tab's item goes. Home lands on its overview.
    static func destination(_ tab: MonitorWindowView.Tab) -> MonitorDestination {
        switch tab {
        case .home: .home(.overview)
        case .inference: .inference
        case .traces: .traces(entryId: nil)
        case .insights: .insights
        }
    }

    var body: some Commands {
        if chatMenu.enabled {
            CommandGroup(replacing: .newItem) {
                Button(ChatWords.newChat) {
                    navigation.requestNewChat()
                    OpenMonitor.request(.chat(threadId: nil))
                }
                .keyboardShortcut(KeyEquivalent(Self.newChatKey), modifiers: Self.tabModifiers)
            }
        }
        // File > Open Apps Manager (fork), while `near_ai_apps_suite` is on
        // and the Apps Manager is installed.
        if chatMenu.suiteEnabled {
            CommandGroup(after: .newItem) {
                OpenAppsManagerMenuItem()
            }
        }
        CommandGroup(after: .sidebar) {
            if chatMenu.enabled {
                Button(ChatWords.railChat) { OpenMonitor.request(.chat(threadId: nil)) }
                    .keyboardShortcut(KeyEquivalent(Self.focusChatKey), modifiers: Self.tabModifiers)
                Divider()
            }
            ForEach(MonitorWindowView.Tab.ordered(tabOrder)) { tab in
                Button(tab.title) { OpenMonitor.request(Self.destination(tab)) }
                    .keyboardShortcut(KeyEquivalent(Self.shortcut(tab, order: tabOrder)), modifiers: Self.tabModifiers)
            }
            Divider()
            toggle
        }
        // The app menu's About opens the app's own About window, which can
        // hold a Copy button for the version (owner, 2026-11-09).
        CommandGroup(replacing: .appInfo) {
            OpenAboutButton()
        }
        // Cmd-comma: the Settings window (owner, 2026-10-08).
        CommandGroup(replacing: .appSettings) {
            OpenSettingsButton(navigation: navigation)
        }
        // Install, update or remove the command-line tool (owner,
        // 2026-10-29), like VS Code's "Install 'code' command in PATH".
        CommandGroup(after: .appSettings) {
            CliToolMenuItem(controller: cliTool)
        }
    }

    /// The switch, under the same asymmetry the menu-bar row follows.
    ///
    /// This is a menu, and a menu press must not enable answering: the on
    /// direction raises the window at the destination, where
    /// `offer_exposure` is, and writes nothing. It shares
    /// `PrivateInferenceTray.perform` with the menu-bar row rather than
    /// restating the rule, because two statements of one rule is how this
    /// shortcut came to disagree with that row in the first place.
    ///
    /// The off direction *sets* false; it does not invert. An inverted press
    /// against a stale switch position is an enable.
    @ViewBuilder
    private var toggle: some View {
        if let item = privateInference.state {
            Button(item.label) {
                PrivateInferenceTray.perform(
                    on: item.on,
                    turnOff: { privateInference.turnOff() },
                    open: { OpenMonitor.request(.inference) })
            }
            .keyboardShortcut(KeyEquivalent(Self.toggleKey), modifiers: Self.toggleModifiers)
            // Only the writing direction can be unavailable. Navigation stays
            // reachable whatever the daemon is doing.
            .disabled(item.disabled)
        }
    }
}

/// The app menu's Private AI switch, derived from `AppModel` and republished
/// only when what the item shows changes.
///
/// `MonitorCommands` observes this instead of the model. The model publishes
/// on every daemon status update, and each publish to an object a `Commands`
/// value observes makes SwiftUI rebuild the whole main menu.
@MainActor
final class PrivateInferenceMenuItem: ObservableObject {
    /// What the item shows, or nil if the core's Private AI words did not
    /// load (they are decoded once, in `AppModel`'s initializer).
    struct Item: Equatable {
        let label: String
        let on: Bool
        let disabled: Bool
    }

    @Published private(set) var state: Item?
    private let model: AppModel
    private var watch: AnyCancellable?

    init(model: AppModel) {
        self.model = model
        let copy = model.privateInferenceCopy
        state = Self.item(copy: copy, settings: model.daemonSettings, busy: model.privateInferenceBusy)
        // Only these two values change what the item shows. A @Published
        // value sends its new value, so the item follows in the same turn.
        watch = model.$daemonSettings
            .combineLatest(model.$privateInferenceBusy)
            .map { Self.item(copy: copy, settings: $0, busy: $1) }
            .removeDuplicates()
            .sink { [weak self] item in self?.state = item }
    }

    /// The off direction, the one write the item may make
    /// (`PrivateInferenceTray.perform`).
    func turnOff() {
        model.applyPrivateInference(false)
    }

    static func state(of model: AppModel) -> Item? {
        item(copy: model.privateInferenceCopy, settings: model.daemonSettings, busy: model.privateInferenceBusy)
    }

    private static func item(copy: PrivateInferenceCopy?, settings: DaemonSettingsView?, busy: Bool) -> Item? {
        guard let copy else { return nil }
        let on = settings?.privateInferenceOn ?? false
        return Item(label: PrivateInferenceTray.label(on: on, copy: copy), on: on, disabled: on && busy)
    }
}

/// Whether the app menu carries Gateway Chat's items, derived from
/// `AppModel` and republished only when `chat_main_experience` changes, for
/// the same reason as `PrivateInferenceMenuItem`: `MonitorCommands` must not
/// observe the whole model.
@MainActor
final class ChatPrimaryMenuState: ObservableObject {
    @Published private(set) var enabled: Bool
    @Published private(set) var suiteEnabled: Bool
    private var watch: AnyCancellable?
    private var suiteWatch: AnyCancellable?

    init(model: AppModel) {
        enabled = model.chatMainExperienceEnabled
        suiteEnabled = model.nearAiAppsSuiteEnabled
        watch = model.$featureFlags
            .map { $0?.isEnabled("chat_main_experience") ?? false }
            .removeDuplicates()
            .sink { [weak self] on in self?.enabled = on }
        suiteWatch = model.$featureFlags
            .map { $0?.isEnabled(NearAISuite.suiteFlagID) ?? false }
            .removeDuplicates()
            .sink { [weak self] on in self?.suiteEnabled = on }
    }
}

private struct OpenAboutButton: View {
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(MonitorWords.table?.aboutApp ?? "") { openWindow(id: WindowID.about) }
    }
}

private struct OpenSettingsButton: View {
    let navigation: MainWindowNavigation
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(MonitorWords.table?.settings ?? "") {
            navigation.requestSettings()
            openWindow(id: WindowID.settings)
        }
        .keyboardShortcut(",", modifiers: .command)
    }
}

/// The menu-bar label, plus the one-time launch work. It lives in a view
/// rather than in `App` so it can reach `openWindow`, which every
/// `OpenMonitor` request needs.
private struct Launcher: View {
    let model: AppModel
    @StateObject private var labelModel: MenuBarLabelModel
    let compute: ComputeModel
    let navigation: MainWindowNavigation
    let appDelegate: AppDelegate
    let missionDrafts: MissionDraftsModel
    /// The glass menu-bar item's data (R13), drawn as its strip.
    let menuPanel: MenuPanelStore
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow

    /// Whether the launch has made its one `OpenMonitor` request.
    @State private var openedAtLaunch = false
    /// Whether a request is waiting for the core (`LaunchRouting.holdsForCore`).
    @State private var heldForCore = false
    /// The destination carried by the held request, if any.
    @State private var heldDestination: MonitorDestination?

    private var chatPrimary: Bool {
        model.chatMainExperienceEnabled
    }

    init(
        model: AppModel,
        compute: ComputeModel,
        navigation: MainWindowNavigation,
        appDelegate: AppDelegate,
        missionDrafts: MissionDraftsModel,
        menuPanel: MenuPanelStore
    ) {
        self.model = model
        _labelModel = StateObject(wrappedValue: MenuBarLabelModel(model: model))
        self.compute = compute
        self.navigation = navigation
        self.appDelegate = appDelegate
        self.missionDrafts = missionDrafts
        self.menuPanel = menuPanel
    }

    var body: some View {
        let snap = labelModel.snapshot
        MenuBarStripLabel(model: model, store: menuPanel)
            .task { launch() }
            .onChange(of: snap.launchOpening, initial: true) { _, opening in
                openAtLaunch(opening)
            }
            // A held request waits for the flags too, so it does not open
            // the Monitor just before they say Chat is primary. The hold's own
            // deadline (`holdForCore`) still bounds it.
            .onChange(of: snap.onboardingKnown && snap.chatPrimaryKnown) { _, known in
                if known { releaseHeldRequest() }
            }
            .onChange(of: snap.creditArrivalCount) { _, count in
                if count > 0 { DockCreditAnimator.shared.celebrate() }
            }
            .onChange(of: snap.suiteEnabled, initial: true) { _, suiteEnabled in
                syncSuiteHandoff(suiteEnabled: suiteEnabled)
            }
    }

    @MainActor
    private func syncSuiteHandoff(suiteEnabled: Bool) {
        if NearAISuite.drawsSharedSurfaces(suiteEnabled: suiteEnabled) {
            SuiteStatusItem.showOwn()
            EdgeRailController.shared.attach(model: model, navigation: navigation)
        } else {
            EdgeRailController.shared.detach()
            SuiteStatusItem.hideOwn()
            NearAISuite.startAppsManagerInBackground()
        }
    }

    @MainActor
    private func activateServices() {
        navigation.activateServicesIfNeeded { startServices() }
    }

    /// The service start, once, from whichever comes first: launch, or a
    /// window that needs services (Settings, Chat, Monitor) opening (D-11).
    @MainActor
    private func startServices() {
        model.start()
        Task {
            await compute.start()
            compute.startMonitoring()
        }
        // Update checks begin here and nowhere else. UpdateController itself
        // decides whether Sparkle runs at all: under a Homebrew install this
        // call constructs no updater and schedules nothing.
        UpdateController.shared.start()
        Notifier.shared.configure()
    }

    @MainActor
    private func launch() {
        OpenMonitor.handler = { destination, activate in
            if activate { NSApp.activate(ignoringOtherApps: true) }
            open(destination)
        }
        appDelegate.compute = compute
        appDelegate.model = model
        // Fail closed at startup: keep Gateway's own rail until runtime flags
        // confirm `near_ai_apps_suite` is enabled (`syncSuiteHandoff`).
        EdgeRailController.shared.attach(model: model, navigation: navigation)
        navigation.registerServiceStart { startServices() }
        activateServices()
        // The only thing a digest action may do is open the Monitor at
        // Traces.
        Notifier.shared.onReview = { OpenMonitor.request(.traces(entryId: nil)) }
        // A re-engagement button sends its one request (best effort: the
        // place opens either way, and a "Not now" the core did not take
        // leaves the suggestion as it was) and opens its place, if any.
        Notifier.shared.onNudge = { intent in
            let effect = NudgeSurface.effect(intent)
            if let client = model.daemonData {
                Task { try? await NudgeSurface.send(effect, through: client) }
            }
            if let destination = effect.destination {
                OpenMonitor.request(MonitorDestination(nudge: destination))
            }
        }

        // The re-engagement declaration follows whether a notification can
        // be posted: re-read once the prompt is answered, and whenever the
        // app comes forward, since System Settings may have changed it. The
        // balance is re-read on the same cue once billing has been opened,
        // since a payment may have landed while the browser was in front.
        Notifier.shared.onAuthorizationAnswered = {
            Task { @MainActor in await model.refreshReengageDeclaration() }
        }
        NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification,
            object: nil,
            queue: .main
        ) { _ in
            Task { @MainActor in
                model.refreshBalanceOnActivation()
                model.refreshCredentialOnActivation()
                model.refreshManagedSessions()
                await model.refreshReengageDeclaration()
            }
        }

        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification,
            object: nil,
            queue: .main
        ) { _ in
            MainActor.assumeIsolated {
                DockCreditAnimator.shared.stop()
                model.shutdown()
            }
        }

        // Development hook, same family as TRACE_COMMONS_SHOW_WINDOW below:
        // pins the app to one appearance so a capture run can produce light
        // and dark images without touching the machine's system setting.
        // Unset (the normal case) leaves the app following the system, which
        // is the only correct behaviour for a shipping build.
        switch ProcessInfo.processInfo.environment["TRACE_COMMONS_APPEARANCE"] {
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        default: break
        }

        // Used by scripts/run-demo.sh to bring the window up, activated, for
        // a screenshot: the primary window, or first run while onboarding is
        // required. The launch's own request (`openAtLaunch`) opens no
        // window for an onboarded install, so a login launch or `open -g`
        // puts nothing on screen (R-44); this hook always opens one.
        if ProcessInfo.processInfo.environment["TRACE_COMMONS_SHOW_WINDOW"] == "1" {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
                OpenMonitor.request()
            }
        }
        #if DEBUG
        if ProcessInfo.processInfo.environment["TRACE_COMMONS_MENU_PREVIEW"] == "1" {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                openWindow(id: WindowID.menuPreview)
            }
        }
        #endif
        DebugScreenshot.scheduleIfRequested(model: model)
        SelfTest.runIfRequested(model: model)
    }

    @MainActor
    private static func matchesWindowID(_ window: NSWindow, id: String) -> Bool {
        guard let raw = window.identifier?.rawValue else { return false }
        return raw == id || raw.hasPrefix("\(id)-")
    }

    /// The launch's window (`LaunchRouting.launchOpening`), once, when the
    /// core and the feature flags have said enough. An onboarded install
    /// opens nothing on a quiet launch (R-44), and the primary window (Chat
    /// when `chat_main_experience` is on, the Monitor otherwise) in front on
    /// one the person started. First run opens activated, alone: a Monitor
    /// SwiftUI may have opened at launch (macOS 14), or that opened before the
    /// core answered (Inference, or a held request past its deadline), is
    /// closed. A destination an earlier opener left keeps waiting in
    /// `navigation.pending` for first run's hand-off: this plain request does
    /// not clear it (`MainWindowNavigation.leave`). A refused daemon opens the
    /// Monitor at the refusal, without taking focus. With Chat off every case
    /// is the launch from before Chat.
    @MainActor
    private func openAtLaunch(_ opening: LaunchRouting.LaunchOpening) {
        guard opening != .wait, !openedAtLaunch else { return }
        openedAtLaunch = true
        switch opening {
        case .firstRun:
            dismissWindow(id: WindowID.chat)
            dismissWindow(id: WindowID.monitor)
            OpenMonitor.request()
        case .monitor:
            OpenMonitor.request(activate: false)
        case .focusedMonitor:
            // The person launched the app and is looking at it. The first
            // activation's request (`AppDelegate`) can be lost at a cold
            // launch, so the Monitor is asked for again here, once the
            // core has answered, unless a titled window (the Monitor,
            // first run, Settings) is already up. The status item and the
            // edge rail are borderless, so they do not count.
            guard !NSApp.windows.contains(where: { $0.isVisible && $0.styleMask.contains(.titled) }) else { return }
            OpenMonitor.request()
        case .focusedChat:
            // As for the Monitor, except that the Monitor macOS 14 opened by
            // itself gives way to Chat rather than counting as a window up.
            let replaced = dismissAutoOpenedMonitor()
            guard !NSApp.windows.contains(where: {
                $0.isVisible && $0.styleMask.contains(.titled)
                    && !(replaced && Self.matchesWindowID($0, id: WindowID.monitor))
            }) else { return }
            OpenMonitor.request()
        case .nothing:
            // A quiet launch opens nothing. On macOS 14 the Monitor SwiftUI
            // opened stays up, as it did before Chat; with Chat primary,
            // Chat takes its place, without taking focus.
            if chatPrimary, dismissAutoOpenedMonitor() {
                OpenMonitor.request(activate: false)
            }
        case .wait:
            break
        }
    }

    /// On macOS 14 SwiftUI opens the first window scene, the Monitor, by
    /// itself at launch. With Chat primary that window is closed so Chat can
    /// take its place; returns whether it was. On macOS 15 nothing opens by
    /// itself, so a Monitor that is up was asked for, and stays.
    @MainActor
    private func dismissAutoOpenedMonitor() -> Bool {
        if #available(macOS 15, *) { return false }
        guard NSApp.windows.contains(where: { $0.isVisible && Self.matchesWindowID($0, id: WindowID.monitor) })
        else { return false }
        dismissWindow(id: WindowID.monitor)
        return true
    }

    /// Waits for the core before opening a window, up to the deadline, after
    /// which the active primary window opens in its waiting state.
    @MainActor
    private func holdForCore() {
        guard !heldForCore else { return }
        heldForCore = true
        Task { @MainActor in
            try? await Task.sleep(for: LaunchRouting.coreAnswerDeadline)
            guard heldForCore else { return }
            let destination = heldDestination
            heldForCore = false
            heldDestination = nil
            let openChat = chatPrimary && (destination == nil || destination?.isChat == true)
            openWindow(id: openChat ? WindowID.chat : WindowID.monitor)
        }
    }

    /// Opens the window a held request was waiting for. Its destination is
    /// already in `navigation.pending` or `navigation.pendingChatThreadId`.
    @MainActor
    private func releaseHeldRequest() {
        guard heldForCore else { return }
        let destination = heldDestination
        heldForCore = false
        heldDestination = nil
        switch LaunchRouting.windowAfterHold(
            startup: model.startup, statusAnswered: model.status.answered,
            requiresOnboarding: model.requiresOnboarding,
            destination: destination, chatPrimary: chatPrimary)
        {
        case .firstRun: openWindow(id: WindowID.firstRun)
        case .chat: openWindow(id: WindowID.chat)
        case .monitor: openWindow(id: WindowID.monitor)
        }
    }

    /// One `OpenMonitor` request: first run while onboarding is required,
    /// Chat or Monitor otherwise (and over a refused daemon), which consumes
    /// its pending destination once it can show it; a Settings destination
    /// opens Settings alone, at its section. A request made before the core
    /// has said waits for it (`holdForCore`).
    @MainActor
    private func open(_ destination: MonitorDestination?) {
        if LaunchRouting.holdsForCore(
            destination, onboardingKnown: model.onboardingKnown,
            chatPrimaryKnown: model.launchChatPrimary != nil)
        {
            recordDestination(destination)
            heldDestination = destination
            holdForCore()
            return
        }
        recordDestination(destination)
        let opening = LaunchRouting.opening(
            destination, startup: model.startup, requiresOnboarding: model.requiresOnboarding,
            onboardingKnown: model.onboardingKnown, chatPrimary: chatPrimary)
        switch opening.window {
        case .firstRun: openWindow(id: WindowID.firstRun)
        case .chat: openWindow(id: WindowID.chat)
        case .monitor: openWindow(id: WindowID.monitor)
        case nil: break
        }
        // A Settings destination opens the Settings window at the section
        // (owner, 2026-10-08: Settings is its own window).
        if let section = opening.settings {
            navigation.requestSettings(at: section)
            openWindow(id: WindowID.settings)
        }
    }

    @MainActor
    private func recordDestination(_ destination: MonitorDestination?) {
        if case .chat(let threadId) = destination {
            navigation.leaveChat(threadId: threadId)
        } else {
            navigation.leave(destination)
        }
    }
}

enum WindowID {
    /// Near AI Gateway Chat, primary window when `chat_main_experience` is enabled.
    static let chat = "trace-commons-chat"
    /// The glass monitor window (R5), secondary launchable window when Chat is primary.
    static let monitor = "trace-commons-monitor"
    /// The glass first-run pane (R12), the onboarding gate.
    static let firstRun = "trace-commons-first-run"
    /// Settings, its own window since 2026-10-08.
    static let settings = "trace-commons-settings"
    /// The menu-bar item and popover in a window (R13), for review where
    /// the menu bar has no room for the item. Debug builds only.
    static let menuPreview = "trace-commons-menu-preview"
    /// About, in place of the standard panel, so the version can be copied.
    static let about = "trace-commons-about"
}
