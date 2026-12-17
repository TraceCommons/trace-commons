import AppKit
import Observation
import os
import SwiftUI
import TCDesign
import TCUpdates

/// The Chat app's install of the Gateway (Zaki, 2026-12-16; design:
/// docs/superpowers/specs/2026-12-16-chat-installs-gateway-design.md).
/// One install at a time, shared by Explore's Gateway card and the
/// one-time offer, so both show the same progress.
@MainActor @Observable
final class GatewayInstallModel {
    enum State: Equatable {
        case idle
        case running(GatewayInstallStage)
        case homebrew(command: String)
        case failed
        case installed
    }

    static let shared = GatewayInstallModel()

    private(set) var state: State = .idle
    private var task: Task<Void, Never>?

    static let logger = Logger(
        subsystem: Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName,
        category: "gateway-install")

    var isRunning: Bool {
        if case .running = state { return true }
        return false
    }

    /// Install, the way this build may: here, through Homebrew's command,
    /// or the browser download.
    func start() {
        guard !isRunning else { return }
        let identifier = Bundle.main.bundleIdentifier
        switch GatewayInstallPolicy.mode(chatIdentifier: identifier, homebrew: HomebrewDetector.detect()) {
        case .browser:
            openDownload()
        case .homebrew(let command):
            state = .homebrew(command: command)
        case .inApp:
            guard let url = AppsManagerEntry.gatewayDownload, let identifier else { return openDownload() }
            state = .running(.downloading(fraction: nil))
            Self.logger.info("gateway install: started")
            task = Task { [weak self] in
                do {
                    let installed = try await GatewayInstaller().install(
                        from: url, chatIdentifier: identifier,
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
        if let url = AppsManagerEntry.gatewayDownload { NSWorkspace.shared.open(url) }
    }

    private func advance(_ stage: GatewayInstallStage) {
        guard isRunning else { return }
        state = .running(stage)
    }

    private func finish(at url: URL) {
        Self.logger.info("gateway install: installed")
        state = .installed
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = true
        NSWorkspace.shared.openApplication(at: url, configuration: configuration)
    }

    private func fail(_ error: Error) {
        let failure = (error as? GatewayInstallFailure) ?? (error is CancellationError ? .cancelled : .copy)
        Self.logger.info("gateway install: stopped, \(failure.rawValue, privacy: .public)")
        state = failure == .cancelled ? .idle : .failed
    }
}

/// The install's control: Install, then its progress, Homebrew's command,
/// or the failure and the browser download.
struct GatewayInstallControl: View {
    @State private var model = GatewayInstallModel.shared

    var body: some View {
        switch model.state {
        case .installed:
            // Installed: the card opens it, whether or not it opened itself.
            Button(AppsManagerWords.actionOpen) { _ = NearAISuite.open(.gateway) }
                .buttonStyle(GlassButtonStyle(.glass))
                .accessibilityLabel("\(AppsManagerWords.actionOpen) \(AppsManagerWords.gatewayName)")
        case .idle:
            Button(AppsManagerWords.actionInstall) { model.start() }
                .buttonStyle(GlassButtonStyle(.glass))
                .accessibilityLabel("\(AppsManagerWords.actionInstall) \(AppsManagerWords.gatewayName)")
        case .running(let stage):
            HStack(spacing: GlassTokens.Space.s4) {
                if case .downloading(let fraction?) = stage {
                    ProgressView(value: fraction).frame(width: 80)
                } else {
                    ProgressView().controlSize(.small)
                }
                Text(Self.words(for: stage))
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                if case .downloading = stage {
                    Button(AppsManagerWords.gatewayInstallCancel) { model.cancel() }
                        .buttonStyle(GlassButtonStyle(.glass))
                }
            }
        case .homebrew(let command):
            HStack(spacing: GlassTokens.Space.s4) {
                Text(AppsManagerWords.gatewayHomebrewLine)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                Text(command)
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                Button(AppsManagerWords.gatewayHomebrewCopy) {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(command, forType: .string)
                }
                .buttonStyle(GlassButtonStyle(.glass))
            }
        case .failed:
            HStack(spacing: GlassTokens.Space.s4) {
                Text(AppsManagerWords.gatewayInstallFailed)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
                Button(AppsManagerWords.gatewayDownloadInBrowser) { model.openDownload() }
                    .buttonStyle(GlassButtonStyle(.glass))
            }
        }
    }

    static func words(for stage: GatewayInstallStage) -> String {
        switch stage {
        case .downloading: AppsManagerWords.gatewayDownloading
        case .checking: AppsManagerWords.gatewayChecking
        case .installing: AppsManagerWords.gatewayInstalling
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
            GatewayInstallControl()
        }
    }
}
