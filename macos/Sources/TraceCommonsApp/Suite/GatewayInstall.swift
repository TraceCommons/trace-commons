import AppKit
import Observation
import os
import SwiftUI
import TCDesign
import TCUpdates

extension CompanionApp {
    var role: AppRole { self == .chat ? .chat : .gateway }
    var download: URL? { self == .chat ? AppsManagerEntry.chatDownload : AppsManagerEntry.gatewayDownload }
    var name: String { self == .chat ? AppsManagerWords.chatName : AppsManagerWords.gatewayName }
    var line: String { self == .chat ? AppsManagerWords.chatLine : AppsManagerWords.gatewayLine }
    var homebrewLine: String { self == .chat ? AppsManagerWords.chatHomebrewLine : AppsManagerWords.gatewayHomebrewLine }
    var failure: String { self == .chat ? AppsManagerWords.chatInstallFailed : AppsManagerWords.gatewayInstallFailed }

    func words(for stage: GatewayInstallStage) -> String {
        switch (self, stage) {
        case (.chat, .downloading): AppsManagerWords.chatDownloading
        case (.chat, .checking): AppsManagerWords.chatChecking
        case (.chat, .installing): AppsManagerWords.chatInstalling
        case (.gateway, .downloading): AppsManagerWords.gatewayDownloading
        case (.gateway, .checking): AppsManagerWords.gatewayChecking
        case (.gateway, .installing): AppsManagerWords.gatewayInstalling
        }
    }
}

/// One install per companion. Explore, Private AI and the Chat app's
/// Gateway offer keep their progress when the person changes screens.
@MainActor @Observable
final class CompanionInstallModel {
    enum State: Equatable {
        case idle
        case running(GatewayInstallStage)
        case homebrew(command: String)
        case failed
        case installed
    }

    static let chat = CompanionInstallModel(target: .chat)
    static let gateway = CompanionInstallModel(target: .gateway)

    let target: CompanionApp
    private(set) var state: State = .idle
    private var task: Task<Void, Never>?
    private let detect: @MainActor (AppRole) -> Bool

    init(target: CompanionApp, detect: @escaping @MainActor (AppRole) -> Bool = NearAISuite.isInstalled) {
        self.target = target
        self.detect = detect
        refresh()
    }

    var isInstalled: Bool { state == .installed }

    /// Also pick up a manual or Homebrew install, and a later removal.
    /// Never treat a temporarily mounted DMG as a completed install.
    func refresh() {
        guard !isRunning else { return }
        let found = detect(target.role)
        guard found != isInstalled else { return }
        state = found ? .installed : .idle
    }

    static let logger = Logger(
        subsystem: Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName,
        category: "companion-install")

    var isRunning: Bool {
        if case .running = state { return true }
        return false
    }

    /// Install, the way this build may: here, through Homebrew's command,
    /// or the browser download.
    func start(
        hostIdentifier: String? = Bundle.main.bundleIdentifier,
        homebrew: HomebrewInstallState = HomebrewDetector.detect()
    ) {
        guard !isRunning else { return }
        refresh()
        guard !isInstalled else { return }
        switch GatewayInstallPolicy.mode(target: target, hostIdentifier: hostIdentifier, homebrew: homebrew) {
        case .browser:
            openDownload()
        case .homebrew(let command):
            state = .homebrew(command: command)
        case .inApp:
            guard let url = target.download, let hostIdentifier else { return openDownload() }
            state = .running(.downloading(fraction: nil))
            Self.logger.info("companion install: started")
            task = Task { [weak self, target] in
                do {
                    let installed = try await GatewayInstaller().install(
                        from: url, target: target, hostIdentifier: hostIdentifier,
                        progress: { stage in Task { @MainActor in self?.advance(stage) } })
                    self?.finish(at: installed)
                } catch {
                    self?.fail(error)
                }
            }
        }
    }

    func cancel() {
        task?.cancel()
    }

    /// Today's download, in the browser: the fallback for any failure.
    func openDownload() {
        if let url = target.download { NSWorkspace.shared.open(url) }
    }

    private func advance(_ stage: GatewayInstallStage) {
        guard isRunning else { return }
        state = .running(stage)
    }

    private func finish(at url: URL) {
        Self.logger.info("companion install: installed")
        state = .installed
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = true
        NSWorkspace.shared.openApplication(at: url, configuration: configuration)
    }

    private func fail(_ error: Error) {
        let failure = (error as? GatewayInstallFailure) ?? (error is CancellationError ? .cancelled : .copy)
        Self.logger.info("companion install: stopped, \(failure.rawValue, privacy: .public)")
        state = failure == .cancelled ? .idle : .failed
    }
}

/// The install's control: Install, then its progress, Homebrew's command,
/// or the failure and the browser download.
struct CompanionInstallControl: View {
    let model: CompanionInstallModel
    @State private var copied = false

    var body: some View {
        switch model.state {
        case .installed:
            // Installed: the card opens it, whether or not it opened itself.
            Button(AppsManagerWords.actionOpen) { _ = NearAISuite.open(model.target.role) }
                .buttonStyle(GlassButtonStyle(.glass))
                .accessibilityLabel("\(AppsManagerWords.actionOpen) \(model.target.name)")
        case .idle:
            Button(AppsManagerWords.actionInstall) { model.start() }
                .buttonStyle(GlassButtonStyle(.glass))
                .accessibilityLabel("\(AppsManagerWords.actionInstall) \(model.target.name)")
        case .running(let stage):
            HStack(spacing: GlassTokens.Space.s4) {
                if case .downloading(let fraction?) = stage {
                    ProgressView(value: fraction).frame(width: 80)
                } else {
                    GlassSpinner()
                }
                Text(model.target.words(for: stage))
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                if case .downloading = stage {
                    Button(AppsManagerWords.gatewayInstallCancel) { model.cancel() }
                        .buttonStyle(GlassButtonStyle(.glass))
                }
            }
        case .homebrew(let command):
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                HStack(spacing: GlassTokens.Space.s4) {
                    Text(model.target.homebrewLine)
                        .glassType(GlassTokens.TypeScale.body)
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Button(copied ? ChatWords.copied : AppsManagerWords.gatewayHomebrewCopy) {
                        NSPasteboard.general.clearContents()
                        copied = NSPasteboard.general.setString(command, forType: .string)
                    }
                    .buttonStyle(GlassButtonStyle(.glass))
                }
                GlassWell {
                    Text(command)
                        .glassType(GlassTokens.TypeScale.mono)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(GlassTokens.Space.s3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        case .failed:
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                Button(AppsManagerWords.gatewayDownloadInBrowser) { model.openDownload() }
                    .buttonStyle(GlassButtonStyle(.glass))
                GlassAlert(model.target.failure)
            }
        }
    }
}

/// The one-time offer in the Chat app on a Mac with no Gateway: shown
/// once, and never again once dismissed or used. Explore's card stays.
@MainActor
enum GatewayOffer {
    static let doneKey = "NearAIChatGatewayOfferDone"

    static var shouldOffer: Bool {
        AppRole.current == .chat
            && !NearAISuite.isInstalled(.gateway)
            && !UserDefaults.standard.bool(forKey: doneKey)
            && !AppModel.reviewSkipsSignIn
    }

    static func markDone() {
        UserDefaults.standard.set(true, forKey: doneKey)
    }
}

/// The offer's body: what the Gateway is, and the install control.
struct GatewayOfferBody: View {
    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s6) {
            Text(AppsManagerWords.gatewayLine)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
            CompanionInstallControl(model: .gateway)
        }
    }
}
