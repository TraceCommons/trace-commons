import AppKit
import SwiftUI
import Foundation

/// Which NEAR AI app this bundle is (fork, Ron 2026-12-08).
///
/// One executable, three bundles. `make-suite-bundles.sh` copies the Gateway
/// bundle and writes `NearAIAppRole` into each copy's Info.plist; the entry
/// point reads it and starts that app's scenes. A bundle with no key is the
/// Gateway, so the upstream bundle is unchanged.
enum AppRole: String, CaseIterable, Sendable {
    /// Near AI Gateway: the Monitor, its menu-bar item and edge rail.
    case gateway
    /// NEAR AI Chat: the chat window alone, and the only app with one.
    case chat
    /// NEAR AI Apps Manager: the list of NEAR AI apps, and its menu-bar item.
    case appsManager = "apps-manager"

    static let infoKey = "NearAIAppRole"

    /// Resolves the app role from environment override (debug builds) or `Info.plist`.
    static func resolve(infoRole: String?, envRole: String?) -> AppRole {
        if let envRole, let role = AppRole(rawValue: envRole) { return role }
        return infoRole.flatMap(AppRole.init(rawValue:)) ?? .gateway
    }

    private static var debugEnvRole: String? {
        #if DEBUG
        // `swift run` has no bundle to carry the key.
        ProcessInfo.processInfo.environment["NEAR_AI_APP_ROLE"]
        #else
        nil
        #endif
    }

    /// This process's role, read once: it is fixed for the process.
    static let current: AppRole = resolve(
        infoRole: Bundle.main.object(forInfoDictionaryKey: infoKey) as? String,
        envRole: debugEnvRole)

    /// What follows the Gateway's bundle identifier in this role's.
    var identifierSuffix: String {
        switch self {
        case .gateway: ""
        case .chat: ".chat"
        case .appsManager: ".apps-manager"
        }
    }

    /// The bundle's file name without `.app`, as `make-suite-bundles.sh`
    /// writes it. Nil for the Gateway, whose name is its channel's.
    var bundleName: String? {
        switch self {
        case .gateway: nil
        case .chat: "NEAR AI Chat"
        case .appsManager: "NEAR AI Apps Manager"
        }
    }
}

/// The NEAR AI apps on this Mac: where each is, and opening it.
@MainActor
enum NearAISuite {
    /// The Gateway's bundle identifier, whichever app is asking.
    static var gatewayIdentifier: String? {
        guard let own = Bundle.main.bundleIdentifier else { return nil }
        let suffix = AppRole.current.identifierSuffix
        guard !suffix.isEmpty, own.hasSuffix(suffix) else { return own }
        return String(own.dropLast(suffix.count))
    }

    static func identifier(for role: AppRole) -> String? {
        gatewayIdentifier.map { $0 + role.identifierSuffix }
    }

    /// Whether the Apps Manager is one of the suite's apps. Not since Ron
    /// retired it (2026-12-14): its list is Explore, in the Chat app and on
    /// the Gateway's Home (`ExploreList`), and the menu-bar item and the
    /// edge rail are the Gateway's again. A copy left on this Mac is treated
    /// as not installed, so nothing opens it, starts it behind another app
    /// or leaves the menu bar to it. Its code stays, off, as upstream's
    /// Gateway chat does (`gatewayHasChat`).
    nonisolated static let hasAppsManager = false

    /// Where the app is, or nil when it is not installed. A bundle beside
    /// this one wins over Launch Services, so a set of development builds
    /// in one folder opens its own siblings and never an installed copy.
    static func location(of role: AppRole) -> URL? {
        if role == AppRole.current { return Bundle.main.bundleURL }
        if role == .appsManager, !hasAppsManager { return nil }
        guard let identifier = identifier(for: role) else { return nil }
        let folder = Bundle.main.bundleURL.deletingLastPathComponent()
        let siblings = (try? FileManager.default.contentsOfDirectory(
            at: folder, includingPropertiesForKeys: nil)) ?? []
        for url in siblings where url.pathExtension == "app" {
            if Bundle(url: url)?.bundleIdentifier == identifier { return url }
        }
        return NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier)
    }

    static func isInstalled(_ role: AppRole) -> Bool {
        location(of: role) != nil
    }

    /// The launch argument of an Apps Manager another NEAR AI app started
    /// for the menu-bar item and the edge rail: it opens no window.
    static let backgroundArgument = "--near-ai-background"

    /// Whether this app draws the NEAR AI menu-bar item and the edge rail.
    /// They are shared by every NEAR AI app and belonged to the Apps Manager
    /// when it was installed (Ron, 2026-12-08); a Gateway with no Apps
    /// Manager on this Mac draws its own, and since the Apps Manager was
    /// retired (Ron, 2026-12-14, `hasAppsManager`) that is every Gateway.
    static func drawsSharedSurfaces(
        role: AppRole = AppRole.current,
        appsManagerInstalled: Bool? = nil
    ) -> Bool {
        switch role {
        case .appsManager:
            return true
        case .chat:
            return false
        case .gateway:
            return !(appsManagerInstalled ?? isInstalled(.appsManager))
        }
    }

    /// Whether this app hosts the NEAR AI launcher: the Apps window, the
    /// apps in its menu-bar panel and the rail's mini chat. The Apps Manager
    /// always does; Chat never. Upstream's Gateway does while no Apps
    /// Manager is installed (owner, 2026-12-09, #2389); in this fork it never
    /// does (Ron, 2026-12-08): the launcher is the Apps Manager's, the
    /// Gateway has no chat (`gatewayHasChat`), and a Gateway with no Apps
    /// Manager keeps its own menu-bar item and rail as they were. Upstream's
    /// Gateway launcher code reads this and stays in place, off.
    static func hostsLauncher(
        role: AppRole = AppRole.current,
        appsManagerInstalled: Bool? = nil
    ) -> Bool {
        switch role {
        case .appsManager:
            return true
        case .chat, .gateway:
            return false
        }
    }

    /// Whether the edge rail has a Chat peek, and whether it is the mini
    /// chat (a chat answered in the rail). The Apps Manager's rail had it,
    /// first (Ron, 2026-12-08); since the Apps Manager was retired the
    /// Gateway draws the rail, and its rail has it while the Chat app is on
    /// this Mac (Ron, 2026-12-14), the chat's links opening in the Chat app
    /// (`EdgeRailChatRoute`). Read once: the rail asks often, and the answer
    /// is a disk read.
    static let railHasMiniChat: Bool = switch AppRole.current {
    case .appsManager: true
    case .gateway: !gatewayHasChat && isInstalled(.chat)
    case .chat: false
    }

    /// Whether the Gateway has a chat window of its own: upstream's Gateway
    /// Chat (#2369), its main window since #2389. Never in this fork (Ron,
    /// 2026-12-09): Chat is an app of its own, and the Gateway keeps the
    /// Monitor as its main window, with no Chat menu items, no Return to Chat
    /// and no chat on its rail. Upstream's Gateway chat code reads this and
    /// stays in place, off, so the daily upstream merge stays small.
    nonisolated static let gatewayHasChat = false

    /// Starts the Apps Manager behind this app when it is installed and
    /// not running, so the menu-bar item and the rail are there whichever
    /// NEAR AI app was opened first.
    static func startAppsManagerInBackground() {
        guard AppRole.current != .appsManager, let url = location(of: .appsManager),
              let identifier = identifier(for: .appsManager),
              NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty
        else { return }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = false
        configuration.addsToRecentItems = false
        configuration.arguments = [backgroundArgument]
        configuration.environment = reviewEnvironment
        NSWorkspace.shared.openApplication(at: url, configuration: configuration)
    }

    /// This app's part in handing the core to the Gateway (`CoreHandover`).
    private static var handover: CoreHandover?

    /// Watches for another NEAR AI app quitting: it may have been hosting
    /// the core this app is attached to (`AppModel.takeOverCoreIfHostQuit`).
    /// While the Gateway runs the others wait for it to host the core, since
    /// only the app that runs the core can open a trace's full text. Also
    /// starts this app's part in handing the core to the Gateway
    /// (`CoreHandover`).
    static func followCoreHost(_ model: AppModel) {
        let handover = CoreHandover(model: model)
        Self.handover = handover
        let siblings = Set(AppRole.allCases.filter { $0 != AppRole.current }.compactMap(identifier(for:)))
        NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didTerminateApplicationNotification, object: nil, queue: .main
        ) { [weak model] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            guard let quit = app?.bundleIdentifier, siblings.contains(quit) else { return }
            Task { @MainActor in
                await model?.takeOverCoreIfHostQuit(waitForAnotherHost: handover.waitForHost())
            }
        }
    }

    /// A development launch's switches (dry run, sample data, state
    /// directory) follow into the app it opens, so a set of review builds
    /// stays on one throwaway state. Empty in a release build.
    private static var reviewEnvironment: [String: String] {
        #if DEBUG
        ProcessInfo.processInfo.environment.filter {
            $0.key.hasPrefix("TC_") || $0.key.hasPrefix("TRACE_COMMONS_")
        }
        #else
        [:]
        #endif
    }

    /// Opens the launcher: the Apps window in this app when it hosts the
    /// launcher, the Apps Manager when that is installed. `openWindow` is
    /// the caller's, since a window opens from a view's environment.
    static func openLauncher(_ openWindow: OpenWindowAction) {
        if AppRole.current == .appsManager || !isInstalled(.appsManager) {
            NSApp.activate(ignoringOtherApps: true)
            openWindow(id: SuiteWindowID.appsManager)
        } else {
            open(.appsManager)
        }
    }

    /// Opens the app, or brings it forward when it is running. Returns
    /// false when it is not installed.
    @discardableResult
    static func open(_ role: AppRole) -> Bool {
        if role == AppRole.current {
            NSApp.activate(ignoringOtherApps: true)
            OpenMonitor.request()
            return true
        }
        guard let url = location(of: role) else { return false }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = true
        configuration.environment = reviewEnvironment
        NSWorkspace.shared.openApplication(at: url, configuration: configuration)
        return true
    }
}
