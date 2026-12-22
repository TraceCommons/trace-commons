import Foundation

/// The NEAR AI launcher's words, as `apps_manager_copy` in the contributor
/// crate writes them (`tc_apps_manager_copy`). Nothing here authors wording.
public struct AppsManagerCopy: Decodable, Equatable, Sendable {
    public struct Partner: Decodable, Equatable, Sendable {
        public let id: String
        public let name: String
        public let line: String
    }

    public let appName: String
    public let shortName: String
    public let open: String
    public let title: String
    public let subtitle: String
    public let onThisMac: String
    public let moreApps: String
    public let footnote: String
    public let partner: String
    public let included: String
    public let actionOpen: String
    public let actionInstall: String
    public let comingSoon: String
    public let quit: String
    public let chatName: String
    public let chatLine: String
    public let menuBarName: String
    public let menuBarLine: String
    /// The NEAR AI first run's Ready where the edge rail is off.
    public let menuBarReady: String
    public let gatewayName: String
    public let gatewayLine: String
    public let gatewayMenuLine: String
    public let versionLine: String
    public let chatEmptyHeading: String
    public let chatPlaceholderWithModel: String
    /// The composer's placeholder with no model named (Ron, 2026-12-14).
    public let chatPlaceholder: String
    /// The section that took the Apps Manager's list in (Ron, 2026-12-14).
    public let explore: String
    /// The Private AI tab's card that opens the Chat app (Ron, 2026-12-14).
    public let openChatApp: String
    /// The Chat app's offer and install flow for the Gateway (Zaki, 2026-12-16).
    public let gatewayOfferTitle: String
    public let gatewayOfferNotNow: String
    public let gatewayDownloading: String
    public let gatewayChecking: String
    public let gatewayInstalling: String
    public let gatewayHomebrewLine: String
    public let gatewayHomebrewCopy: String
    public let gatewayInstallFailed: String
    public let gatewayInstallCancel: String
    public let gatewayDownloadInBrowser: String
    public let chatDownloading: String
    public let chatChecking: String
    public let chatInstalling: String
    public let chatHomebrewLine: String
    public let chatInstallFailed: String
    public let partners: [Partner]

    /// Nil for JSON that does not decode, so the launcher reads as wordless
    /// rather than crashing.
    public static func decode(fromJSON json: String?) -> AppsManagerCopy? {
        guard let data = json?.data(using: .utf8) else { return nil }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try? decoder.decode(AppsManagerCopy.self, from: data)
    }

    /// "Version <line>".
    public func version(_ line: String) -> String {
        versionLine.replacingOccurrences(of: "{version}", with: line)
    }

    /// The composer placeholder naming `model`.
    public func placeholder(model: String) -> String {
        chatPlaceholderWithModel.replacingOccurrences(of: "{model}", with: model)
    }

    /// The partner with this id, if the table has it.
    public func partnerEntry(id: String) -> Partner? {
        partners.first { $0.id == id }
    }
}
