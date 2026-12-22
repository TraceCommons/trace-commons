import AppKit
import SwiftUI
import TCDesign
import TCShellCore

// The two NEAR AI apps beside the Gateway (Ron, 2026-12-08): the Apps
// Manager and the standalone Chat. Each is this executable in its own
// bundle (`AppRole`), with its own scenes and menus, on the same core: the
// first of the three to start hosts it and the others attach
// (`DaemonStartup`).

enum SuiteWindowID {
    static let appsManager = "near-ai-apps-manager"
}

/// The launch work the Gateway's `Launcher` does, for an app that has no
/// Monitor: the window opener, the service start, and the stop at quit.
@MainActor
enum SuiteBootstrap {
    private static var started = false

    static func start(
        model: AppModel, navigation: MainWindowNavigation, appDelegate: AppDelegate,
        open: @escaping (MonitorDestination?) -> Void
    ) {
        guard !started else { return }
        started = true
        OpenMonitor.handler = { destination, activate in
            if activate { NSApp.activate(ignoringOtherApps: true) }
            open(destination)
        }
        appDelegate.model = model
        // The service start, as the Gateway's `startServices` has it: the
        // core, then update checks. A released Chat has its own appcast
        // (owner, 2026-12-15); UpdateController decides whether Sparkle runs
        // at all, and under a Homebrew install it does not.
        let startServices = {
            model.start()
            UpdateController.shared.start()
        }
        navigation.registerServiceStart(startServices)
        navigation.activateServicesIfNeeded(startServices)
        NearAISuite.followCoreHost(model)
        if AppRole.current == .appsManager {
            // The menu-bar item and the edge rail are the Apps Manager's
            // (Ron, 2026-12-08). The rail comes on with the install: a
            // person who has never set it gets it, and Settings turns it off.
            if UserDefaults.standard.object(forKey: EdgeRailPreference.key) == nil {
                EdgeRailPreference.set(true)
            }
            EdgeRailController.shared.attach(model: model, navigation: navigation)
        } else {
            NearAISuite.startAppsManagerInBackground()
        }
        NotificationCenter.default.addObserver(
            forName: NSApplication.willTerminateNotification, object: nil, queue: .main
        ) { _ in
            MainActor.assumeIsolated { model.shutdown() }
        }
        NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
        ) { _ in
            Task { @MainActor in
                model.refreshBalanceOnActivation()
                model.refreshCredentialOnActivation()
            }
        }
        // The release job launches the signed Chat to prove it reaches the
        // credential store (`verify-macos-entitlements.sh`), as it does the
        // Gateway; this is the hook that answers it.
        SelfTest.runIfRequested(model: model)
        // The Gateway's capture hook: pins one appearance for a review run.
        switch ProcessInfo.processInfo.environment["TRACE_COMMONS_APPEARANCE"] {
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        default: break
        }
    }
}

/// File > Open Apps Manager, in every NEAR AI app but the Apps Manager
/// itself. Drawn only while the Apps Manager is on this Mac.
struct OpenAppsManagerMenuItem: View {
    /// Read once: a menu is rebuilt often, and the answer is a disk read.
    @MainActor static let available = NearAISuite.isInstalled(.appsManager)
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        if AppRole.current != .appsManager,
           Self.available || NearAISuite.hostsLauncher(appsManagerInstalled: Self.available) {
            Button(AppsManagerWords.open) { NearAISuite.openLauncher(openWindow) }
        }
    }
}

// MARK: - Apps Manager

/// Whether the Apps Manager's window opens by itself at launch. Another
/// NEAR AI app starts the Apps Manager in the background for its menu-bar
/// item and edge rail (`NearAISuite.startAppsManagerInBackground`); that
/// launch opens no window, where the system can suppress one.
protocol AppsManagerLaunchPolicy {
    associatedtype Launched: Scene
    @MainActor static func launch(_ window: AppsManagerWindowScene) -> Launched
}

enum AppsManagerLaunchAutomatic: AppsManagerLaunchPolicy {
    static func launch(_ window: AppsManagerWindowScene) -> AppsManagerWindowScene { window }
}

@available(macOS 15, *)
enum AppsManagerLaunchSuppressed: AppsManagerLaunchPolicy {
    static func launch(_ window: AppsManagerWindowScene) -> some Scene {
        // Nor does a window left open at the last quit come back.
        window.defaultLaunchBehavior(.suppressed).restorationBehavior(.disabled)
    }
}

enum AppsManagerLaunch {
    /// A background launch with nothing to ask the person: first run still
    /// opens its window.
    @MainActor static var opensNoWindow: Bool {
        CommandLine.arguments.contains(NearAISuite.backgroundArgument) && !SuiteFirstRunGate.needed
    }

    /// How long a background launch ignores its own request for a window.
    static let quietLaunch: TimeInterval = 3

    @MainActor static func main() {
        if #available(macOS 15, *), opensNoWindow {
            AppsManagerShell<AppsManagerLaunchSuppressed>.main()
        } else {
            AppsManagerShell<AppsManagerLaunchAutomatic>.main()
        }
    }
}

struct AppsManagerWindowScene: Scene {
    let model: AppModel

    var body: some Scene {
        Window(AppsManagerWords.appName, id: SuiteWindowID.appsManager) {
            AppsManagerRoot()
                .environmentObject(model)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: AppsManagerView.defaultSize.width, height: AppsManagerView.defaultSize.height)
        .windowResizability(.contentMinSize)
        .commands { AppsManagerCommands() }
    }
}

/// The Apps window in a Gateway that hosts the launcher: the Apps Manager's
/// list, without its first run (the Gateway has its own) and without the
/// Apps Manager's menu commands (the Gateway's own File menu opens it).
struct GatewayAppsScene: Scene {
    let model: AppModel

    var body: some Scene {
        Window(AppsManagerWords.title, id: SuiteWindowID.appsManager) {
            AppsManagerView()
                // Never restored at the next launch: on macOS 14, where the
                // scene cannot be suppressed, a restored Apps window would
                // stand in for the Monitor or Chat the launch opens.
                .background(NonRestorableWindow())
                .environmentObject(model)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: AppsManagerView.defaultSize.width, height: AppsManagerView.defaultSize.height)
        .windowResizability(.contentMinSize)
    }
}

/// Marks its window as never restored by the system at the next launch.
private struct NonRestorableWindow: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { Probe() }
    func updateNSView(_ view: NSView, context: Context) {}

    private final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.isRestorable = false
        }
    }
}

struct AppsManagerShell<Launch: AppsManagerLaunchPolicy>: App {
    @State private var model = AppModel()
    @State private var compute = ComputeModel()
    @State private var navigation = MainWindowNavigation()
    /// The shared menu-bar item's data, as the Gateway keeps it.
    @State private var menuPanel = MenuPanelStore(client: nil)
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    var body: some Scene {
        // The NEAR AI menu-bar item and its panel, shared by every NEAR AI
        // app and drawn here (Ron, 2026-12-08): the Gateway's strip and
        // panel, with the apps first in the panel.
        MenuBarExtra {
            MenuBarGlassPanel(navigation: navigation, store: menuPanel)
                .environmentObject(model)
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
        } label: {
            AppsManagerMenuLabel(
                model: model, navigation: navigation, appDelegate: appDelegate, menuPanel: menuPanel)
        }
        .menuBarExtraStyle(.window)

        Launch.launch(AppsManagerWindowScene(model: model))

        #if DEBUG
        // The menu-bar item and panel in a window, for review, as in the
        // Gateway. TRACE_COMMONS_MENU_PREVIEW=1 opens it at launch.
        MenuPreviewScene(model: model, navigation: navigation, menuPanel: menuPanel)
        #endif

        // Settings, for the panel's gear and the rail's switch.
        SettingsScene(model: model, compute: compute, navigation: navigation)

        AboutScene()
    }
}

/// The Apps Manager's window: the new first run until it has been finished
/// once, then the list of apps.
private struct AppsManagerRoot: View {
    @State private var firstRun = SuiteFirstRunGate.needed

    var body: some View {
        if firstRun {
            SuiteFirstRunView(host: .appsManager) { firstRun = false }
        } else {
            AppsManagerView()
        }
    }
}

struct AppsManagerCommands: Commands {
    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            OpenAppWindowButton(title: AppsManagerWords.shortName, id: SuiteWindowID.appsManager)
                .keyboardShortcut("0", modifiers: .command)
        }
        CommandGroup(replacing: .appInfo) {
            OpenAppWindowButton(title: MonitorWords.table?.aboutApp ?? "", id: WindowID.about)
        }
    }
}

private struct OpenAppWindowButton: View {
    let title: String
    let id: String
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(title) { openWindow(id: id) }
    }
}

/// The shared menu-bar item (the Gateway's strip), and the launch work.
private struct AppsManagerMenuLabel: View {
    let model: AppModel
    let navigation: MainWindowNavigation
    let appDelegate: AppDelegate
    let menuPanel: MenuPanelStore
    @Environment(\.openWindow) private var openWindow
    /// On a background launch, until when a request for the window is the
    /// launch's own and not a person's.
    @State private var quietUntil: Date?

    var body: some View {
        MenuBarStripLabel(model: model, store: menuPanel)
            .task {
                // Started by another NEAR AI app for the menu-bar item and
                // the rail: no Dock icon and no window until a person asks
                // for the Apps Manager.
                if AppsManagerLaunch.opensNoWindow {
                    quietUntil = Date().addingTimeInterval(AppsManagerLaunch.quietLaunch)
                    NSApp.setActivationPolicy(.accessory)
                }
                SuiteBootstrap.start(model: model, navigation: navigation, appDelegate: appDelegate) { destination in
                    open(destination)
                }
                #if DEBUG
                if ProcessInfo.processInfo.environment["TRACE_COMMONS_MENU_PREVIEW"] == "1" {
                    try? await Task.sleep(for: .milliseconds(500))
                    openWindow(id: WindowID.menuPreview)
                }
                #endif
            }
    }

    /// Where the panel and the rail send a person: the Apps Manager's own
    /// window and Settings here, Chat in the Chat app, and a Gateway place
    /// in the Gateway. Another app opens at its front window: the place
    /// itself does not travel between apps yet.
    private func open(_ destination: MonitorDestination?) {
        switch destination {
        case nil:
            // The launch's own request for a window (`AppDelegate`), on a
            // background launch: nobody asked.
            if let quietUntil, Date() < quietUntil { return }
            NSApp.setActivationPolicy(.regular)
            NSApp.activate(ignoringOtherApps: true)
            openWindow(id: SuiteWindowID.appsManager)
        case .settings(let section):
            navigation.requestSettings(at: section)
            openWindow(id: WindowID.settings)
        case .chat:
            if !NearAISuite.open(.chat) { openWindow(id: SuiteWindowID.appsManager) }
        default:
            if !NearAISuite.open(.gateway) { openWindow(id: SuiteWindowID.appsManager) }
        }
    }
}

/// The NEAR AI apps in the shared menu-bar panel, under its top row
/// (concept canvas): a card for each with its action.
struct SuiteMenuApps: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openWindow) private var openWindow
    @State private var installed = AppsManagerView.readInstalled()

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            if AppRole.current == .gateway {
                // The Gateway hosting the launcher: its own Chat, and the
                // Apps window (owner, 2026-12-09). The panel's own button
                // already opens the Gateway.
                if AppsManagerCards.onThisMac(role: .gateway, installed: installed).contains(.chat) {
                    appRow(AppsManagerWords.chatName, line: AppsManagerWords.chatLine,
                           action: AppsManagerWords.actionOpen) {
                        if !NearAISuite.open(.chat) { OpenMonitor.request(.chat(threadId: nil)) }
                    }
                }
                appRow(AppsManagerWords.title, line: AppsManagerWords.subtitle,
                       action: AppsManagerWords.actionOpen) { NearAISuite.openLauncher(openWindow) }
            } else {
                if installed[.chat] == true {
                    appRow(AppsManagerWords.chatName, line: AppsManagerWords.chatLine,
                           action: AppsManagerWords.actionOpen) { NearAISuite.open(.chat) }
                }
                if installed[.gateway] == true {
                    appRow(AppsManagerWords.gatewayName, line: AppsManagerWords.gatewayMenuLine,
                           action: AppsManagerWords.actionOpen) { NearAISuite.open(.gateway) }
                } else if let download = AppsManagerEntry.gatewayDownload {
                    appRow(AppsManagerWords.gatewayName, line: AppsManagerWords.gatewayMenuLine,
                           action: AppsManagerWords.actionInstall) { NSWorkspace.shared.open(download) }
                }
            }
        }
        .onAppear { installed = AppsManagerView.readInstalled() }
    }

    private func appRow(_ name: String, line: String, action: String, perform: @escaping () -> Void) -> some View {
        GlassCard(quiet: true) {
            HStack(spacing: GlassTokens.Space.s4) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                    Text(name)
                        .glassType(GlassTokens.TypeScale.bodyStrong)
                        .foregroundStyle(GlassColor.textPrimary)
                    Text(line)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: GlassTokens.Space.s2)
                Button(action, action: perform)
                    .buttonStyle(GlassButtonStyle(.glass))
                    .accessibilityLabel("\(action) \(name)")
            }
        }
    }
}

/// A Gateway that leaves the menu-bar item to the Apps Manager still makes
/// its own: the item's label is where its launch work runs (`Launcher`).
/// This takes that item off the menu bar and leaves the label running.
@MainActor
enum SuiteStatusItem {
    private static var hidden = false

    private static func statusItems() -> [NSStatusItem] {
        let selector = NSSelectorFromString("statusItem")
        return NSApp.windows
            .filter { $0.className.contains("StatusBarWindow") && $0.responds(to: selector) }
            .compactMap { $0.value(forKey: "statusItem") as? NSStatusItem }
    }

    static func hideOwn(attempt: Int = 0) {
        hidden = true
        let items = statusItems()
        items.forEach { $0.isVisible = false }
        // The item may not exist yet on the first turn of the launch.
        if items.isEmpty, attempt < 20 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                guard hidden else { return }
                hideOwn(attempt: attempt + 1)
            }
        }
    }

    static func showOwn() {
        guard hidden else { return }
        hidden = false
        statusItems().forEach { $0.isVisible = true }
    }
}

// MARK: - Chat

struct NearAIChatShell: App {
    @State private var model = AppModel()
    @State private var navigation = MainWindowNavigation()
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    var body: some Scene {
        Window(AppRole.chat.bundleName ?? ChatWords.windowTitle, id: WindowID.chat) {
            ChatAppRoot(navigation: navigation)
                .environmentObject(model)
                .modifier(ChatAppLaunch(model: model, navigation: navigation, appDelegate: appDelegate))
                .tint(GlassTokens.Color.purpleSoft.color)
                .focusEffectDisabled()
                .glassAnimationVisibility()
                .windowBreadcrumb(.chat)
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: GlassTokens.Size.chatWindowWidth, height: GlassTokens.Size.chatWindowHeight)
        .windowResizability(.contentMinSize)
        .commands { ChatAppCommands(navigation: navigation) }

        AboutScene()
    }
}

/// The Chat window: the first run on this Mac's first launch of Chat, the
/// chat after it (Zaki, 2026-12-21). The launch work is on the window
/// either way (`ChatAppLaunch`), so the core starts behind the first run.
private struct ChatAppRoot: View {
    let navigation: MainWindowNavigation
    @State private var firstRun = SuiteFirstRunGate.needed
    @State private var windowSize = SuiteFirstRunWindowSize()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if firstRun {
                SuiteFirstRunView(host: .chat) {
                    firstRun = false
                    windowSize.end(reduceMotion: reduceMotion)
                }
            } else {
                ChatWindowView(navigation: navigation)
            }
        }
        .background(
            GlassWindowProbe { if firstRun { windowSize.begin($0) } }
                .frame(width: 0, height: 0))
    }
}

/// Chat's window while its first run is up: the size of the Gateway's
/// first-run window (Ron, 2026-12-21: at the chat's own size it was "way
/// too big"), then the size the chat had, or its default, about the same
/// centre.
@MainActor
final class SuiteFirstRunWindowSize {
    private weak var window: NSWindow?
    private var chatSize: CGSize?

    func begin(_ window: NSWindow) {
        guard self.window !== window else { return }
        self.window = window
        GlassWindowFrame.onNextTurn { [self] in
            guard chatSize == nil, !window.styleMask.contains(.fullScreen) else { return }
            // The title bar is over the content, and in the frame.
            let bar = window.frame.height - window.contentLayoutRect.height
            let stage = CGSize(
                width: FirstRunProgress.minimumSize.width, height: FirstRunProgress.minimumSize.height + bar)
            chatSize = Self.chatSize(from: window.frame.size, stage: stage)
            window.setFrame(Self.frame(of: window, size: stage), display: true)
        }
    }

    func end(reduceMotion: Bool) {
        // After the chat has replaced the first run, whose minimum differs.
        GlassWindowFrame.onNextTurn { [self] in
            guard let window, let chatSize, !window.styleMask.contains(.fullScreen) else { return }
            self.chatSize = nil
            window.setFrame(Self.frame(of: window, size: chatSize), display: true, animate: !reduceMotion)
        }
    }

    /// What the window goes back to: its own size, unless a first run left
    /// part way saved the small one, then the chat's default.
    static func chatSize(from current: CGSize, stage: CGSize) -> CGSize {
        current.width > stage.width
            ? current
            : CGSize(width: GlassTokens.Size.chatWindowWidth, height: GlassTokens.Size.chatWindowHeight)
    }

    /// `size` about the window's centre, kept on its screen.
    private static func frame(of window: NSWindow, size: CGSize) -> CGRect {
        frame(from: window.frame, size: size, visible: window.screen?.visibleFrame ?? window.frame)
    }

    static func frame(from current: CGRect, size: CGSize, visible: CGRect) -> CGRect {
        let width = min(size.width, visible.width), height = min(size.height, visible.height)
        return CGRect(
            x: min(max(current.midX - width / 2, visible.minX), visible.maxX - width),
            y: min(max(current.midY - height / 2, visible.minY), visible.maxY - height),
            width: width, height: height)
    }
}

/// The Chat app's launch work, on its one window: the window is the first
/// scene, so it is up at launch and this runs once.
private struct ChatAppLaunch: ViewModifier {
    let model: AppModel
    let navigation: MainWindowNavigation
    let appDelegate: AppDelegate
    @Environment(\.openWindow) private var openWindow

    func body(content: Content) -> some View {
        content.task {
            SuiteBootstrap.start(model: model, navigation: navigation, appDelegate: appDelegate) { destination in
                switch destination {
                case nil:
                    openWindow(id: WindowID.chat)
                case .chat(let threadId):
                    navigation.leaveChat(threadId: threadId)
                    openWindow(id: WindowID.chat)
                case .settings(let section):
                    navigation.requestSettings(at: section)
                    openWindow(id: WindowID.chat)
                default:
                    // A Gateway place: the Gateway, when it is on this Mac.
                    // The Apps Manager it fell back to is retired (Ron,
                    // 2026-12-14).
                    NearAISuite.open(.gateway)
                }
            }
        }
    }
}

struct ChatAppCommands: Commands {
    let navigation: MainWindowNavigation

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button(ChatWords.newChat) {
                navigation.requestNewChat()
                OpenMonitor.request(.chat(threadId: nil))
            }
            .keyboardShortcut(KeyEquivalent(MonitorCommands.newChatKey), modifiers: .command)
            // No Open Apps Manager: the Apps Manager is retired, and its
            // list is the sidebar's Explore (Ron, 2026-12-14).
        }
        CommandGroup(replacing: .appInfo) {
            OpenAppWindowButton(title: MonitorWords.table?.aboutApp ?? "", id: WindowID.about)
        }
        CommandGroup(replacing: .appSettings) {
            ChatSettingsButton(navigation: navigation)
        }
    }
}

/// The Chat app's Settings is a dialog over its window
/// (`ChatSettingsDialog`), so this opens the window.
private struct ChatSettingsButton: View {
    let navigation: MainWindowNavigation
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        Button(MonitorWords.table?.settings ?? "") {
            navigation.requestSettings()
            openWindow(id: WindowID.chat)
        }
        .keyboardShortcut(",", modifiers: .command)
    }
}
