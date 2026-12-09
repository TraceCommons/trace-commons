import AppKit
import SwiftUI
import Foundation
import TCBridge

/// Which NEAR AI app this bundle is (fork, Ron 2026-12-08).
///
/// One executable, three bundles. `make-suite-bundles.sh` copies the Gateway
/// bundle and writes `NearAIAppRole` into each copy's Info.plist; the entry
/// point reads it and starts that app's scenes. A bundle with no key is the
/// Gateway, so the upstream bundle is unchanged.
enum AppRole: String, CaseIterable, Sendable {
    /// Near AI Gateway: the Monitor, its menu-bar item and edge rail.
    case gateway
    /// NEAR AI Chat: the chat window alone.
    case chat
    /// NEAR AI Apps Manager: the list of NEAR AI apps, and its menu-bar item.
    case appsManager = "apps-manager"

    static let infoKey = "NearAIAppRole"

    /// Resolves the app role, collapsing to `.gateway` unless the build's
    /// embedded feature profile includes `near_ai_apps_suite_v1`.
    static func resolve(infoRole: String?, envRole: String?, suiteCapable: Bool) -> AppRole {
        guard suiteCapable else { return .gateway }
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
        envRole: debugEnvRole,
        suiteCapable: TCFeatureFlags.buildProfileHasCapability(NearAISuite.suiteCapability))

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
    nonisolated static let suiteCapability = "near_ai_apps_suite_v1"
    nonisolated static let suiteFlagID = "near_ai_apps_suite"
    nonisolated static let proofSealFlagID = "chat_proof_seal"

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

    /// Where the app is, or nil when it is not installed. A bundle beside
    /// this one wins over Launch Services, so a set of development builds
    /// in one folder opens its own siblings and never an installed copy.
    static func location(of role: AppRole) -> URL? {
        if role == AppRole.current { return Bundle.main.bundleURL }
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
    /// They are shared by every NEAR AI app and belong to the Apps Manager
    /// when `near_ai_apps_suite` is enabled (Ron, 2026-12-08). A Gateway
    /// with the suite flag off or no Apps Manager on this Mac keeps drawing
    /// its own.
    static func drawsSharedSurfaces(
        role: AppRole = AppRole.current,
        suiteEnabled: Bool,
        appsManagerInstalled: Bool? = nil
    ) -> Bool {
        switch role {
        case .appsManager:
            return true
        case .chat:
            return false
        case .gateway:
            guard suiteEnabled else { return true }
            return !(appsManagerInstalled ?? isInstalled(.appsManager))
        }
    }

    /// Whether this app hosts the NEAR AI launcher: the Apps window, the
    /// apps in its menu-bar panel and the rail's mini chat. The Apps Manager
    /// always does; a Gateway does while `near_ai_apps_suite` is on and no
    /// Apps Manager is installed to take the shared surfaces from it (owner,
    /// 2026-12-09: the launcher integrated into the Gateway). Chat never.
    static func hostsLauncher(
        role: AppRole = AppRole.current,
        suiteEnabled: Bool,
        appsManagerInstalled: Bool? = nil
    ) -> Bool {
        switch role {
        case .appsManager:
            return true
        case .chat:
            return false
        case .gateway:
            return suiteEnabled
                && drawsSharedSurfaces(role: role, suiteEnabled: suiteEnabled, appsManagerInstalled: appsManagerInstalled)
        }
    }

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
