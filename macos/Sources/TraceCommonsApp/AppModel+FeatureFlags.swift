import Foundation
import TCShellCore
extension AppModel {
    func refreshFeatureFlags() {
        guard let client = featureFlagClient else { featureFlags = nil; return }
        featureFlagReadGeneration &+= 1
        let requestGeneration = featureFlagReadGeneration
        Task.detached(priority: .utility) {
            let read = Result { try client.featureFlagsSnapshot() }
            let snapshot = try? read.get()
            switch read {
            case .success(let s): FeatureBreadcrumb.flagsRead(claudeDesktop: s.isEnabled("claude_desktop_private_ai"), source: s.source.rawValue)
            case .failure(let error): FeatureBreadcrumb.flagsFailed(error)
            }
            await MainActor.run {
                guard self.featureFlagClient === client, self.featureFlagReadGeneration == requestGeneration else { return }
                let chatBefore = self.chatMainExperienceEnabled
                defer {
                    // A failed read settles too: the launch then keeps the
                    // Monitor, the flag-off default.
                    self.featureFlagsSettled = true
                    if self.chatMainExperienceEnabled != chatBefore {
                        Task { await self.refreshReengageDeclaration() }
                    }
                }
                guard let snapshot else { self.featureFlags = nil; return }
                if let old = self.featureFlags, !old.acceptsSuccessor(snapshot) { return }
                self.featureFlags = snapshot
            }
        }
    }
    func refreshFeatureFlagsAfterWake() {
        guard let client = featureFlagClient else { return }
        Task.detached(priority: .utility) { try? client.requestFeatureFlagsRefresh() }
        refreshFeatureFlags()
    }
    func featureIsEnabled(_ id: String) -> Bool { featureFlags?.isEnabled(id) ?? false }

    /// Gateway Chat as the main window, with its menu items and events.
    var chatMainExperienceEnabled: Bool { featureIsEnabled("chat_main_experience") }

    /// Multi-bundle NEAR AI Apps Manager / standalone Chat suite integration.
    var nearAiAppsSuiteEnabled: Bool { featureIsEnabled(NearAISuite.suiteFlagID) }

    /// NEAR AI proof seal, header proof popover, checklist, and verifier link.
    var chatProofSealEnabled: Bool { featureIsEnabled(NearAISuite.proofSealFlagID) }

    /// The launch's answer to "is Chat primary": nil while a running daemon's
    /// flags have not settled (the launch waits), false whenever no running
    /// daemon can answer (the Monitor, the flag-off default).
    var launchChatPrimary: Bool? {
        guard startup == .running else { return false }
        return featureFlagsSettled ? chatMainExperienceEnabled : nil
    }

    /// Settles the flags for the launch after `LaunchRouting.coreAnswerDeadline`
    /// if no read has answered by then, so a slow read never holds a window.
    func armFeatureFlagSettleDeadline() {
        featureFlagsSettled = false
        featureFlagSettleDeadline?.cancel()
        let client = featureFlagClient
        featureFlagSettleDeadline = Task { @MainActor [weak self] in
            try? await Task.sleep(for: LaunchRouting.coreAnswerDeadline)
            guard !Task.isCancelled, let self, self.featureFlagClient === client else { return }
            self.featureFlagsSettled = true
        }
    }
}
