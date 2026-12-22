import Foundation
import TCBridge
import TCShellCore

/// The NEAR AI launcher's words, from the core's table
/// (`apps_manager_copy`). Empty where the table did not decode.
enum AppsManagerWords {
    static let table: AppsManagerCopy? = AppsManagerCopy.decode(fromJSON: TCCoreCopy.appsManagerCopyJSON())

    static var appName: String { table?.appName ?? "" }
    static var shortName: String { table?.shortName ?? "" }
    static var open: String { table?.open ?? "" }
    static var title: String { table?.title ?? "" }
    static var subtitle: String { table?.subtitle ?? "" }
    static var onThisMac: String { table?.onThisMac ?? "" }
    static var moreApps: String { table?.moreApps ?? "" }
    static var footnote: String { table?.footnote ?? "" }
    static var partner: String { table?.partner ?? "" }
    static var included: String { table?.included ?? "" }
    static var actionOpen: String { table?.actionOpen ?? "" }
    static var actionInstall: String { table?.actionInstall ?? "" }
    static var comingSoon: String { table?.comingSoon ?? "" }
    static var quit: String { table?.quit ?? "" }

    static var chatName: String { table?.chatName ?? "" }
    static var chatLine: String { table?.chatLine ?? "" }
    /// The menu bar and the edge rail, shared by every NEAR AI app (Ron,
    /// 2026-12-08): one name and one line, here and in the first run.
    static var menuBarName: String { table?.menuBarName ?? "" }
    static var menuBarLine: String { table?.menuBarLine ?? "" }
    static var menuBarReady: String { table?.menuBarReady ?? "" }
    static var gatewayName: String { table?.gatewayName ?? "" }
    static var gatewayLine: String { table?.gatewayLine ?? "" }
    static var gatewayMenuLine: String { table?.gatewayMenuLine ?? "" }
    /// The Apps Manager's list, now a section of the Chat app and of the
    /// Gateway's Home (Ron, 2026-12-14).
    static var explore: String { table?.explore ?? "" }
    /// "Open NEAR AI Chat", the Private AI tab's card.
    static var openChatApp: String { table?.openChatApp ?? "" }
    /// The Chat app's offer and install flow for the Gateway (Zaki, 2026-12-16).
    static var gatewayOfferTitle: String { table?.gatewayOfferTitle ?? "" }
    static var gatewayOfferNotNow: String { table?.gatewayOfferNotNow ?? "" }
    static var gatewayDownloading: String { table?.gatewayDownloading ?? "" }
    static var gatewayChecking: String { table?.gatewayChecking ?? "" }
    static var gatewayInstalling: String { table?.gatewayInstalling ?? "" }
    static var gatewayHomebrewLine: String { table?.gatewayHomebrewLine ?? "" }
    static var gatewayHomebrewCopy: String { table?.gatewayHomebrewCopy ?? "" }
    static var gatewayInstallFailed: String { table?.gatewayInstallFailed ?? "" }
    static var gatewayInstallCancel: String { table?.gatewayInstallCancel ?? "" }
    static var gatewayDownloadInBrowser: String { table?.gatewayDownloadInBrowser ?? "" }
    static var chatDownloading: String { table?.chatDownloading ?? "" }
    static var chatChecking: String { table?.chatChecking ?? "" }
    static var chatInstalling: String { table?.chatInstalling ?? "" }
    static var chatHomebrewLine: String { table?.chatHomebrewLine ?? "" }
    static var chatInstallFailed: String { table?.chatInstallFailed ?? "" }

    static func version(_ line: String) -> String { table?.version(line) ?? "" }
}

/// Which cards the Apps window lists under "On this Mac": only apps this
/// Mac can open from here.
enum AppsManagerCards {
    enum Card: Hashable {
        case chat, menuBar, gateway
    }

    /// `installed` says which NEAR AI bundles are on this Mac.
    /// A Gateway always has Chat in-process.
    static func onThisMac(role: AppRole, installed: [AppRole: Bool]) -> [Card] {
        var cards: [Card] = []
        if installed[.chat] == true || role == .gateway { cards.append(.chat) }
        cards.append(.menuBar)
        if role == .gateway || installed[.gateway] == true { cards.append(.gateway) }
        return cards
    }
}

/// One card under "More apps": an app or site outside this install.
struct AppsManagerEntry: Identifiable, Equatable {
    enum Action: Equatable {
        /// Opens a site in the browser.
        case open(URL)
        /// Opens the app's download page.
        case install(URL)
    }

    let id: String
    let systemImage: String
    let name: String
    let line: String
    let partner: Bool
    /// Nil while there is nowhere to send the person yet: the card then
    /// shows no button (an action that cannot be used is not drawn).
    let action: Action?

    /// Each app's own production download, as the site links it.
    static let gatewayDownload = URL(string: "https://gateway.near.ai/download/latest")
    static let chatDownload = URL(string: "https://gateway.near.ai/download/chat/latest")

    /// Every partner app and site, in the concept's order (Ron,
    /// 2026-12-07: all of them, plus Financial Agent). Recordless, the
    /// phone app and Financial Agent have no address yet.
    static var partners: [AppsManagerEntry] {
        [
            partner("recordless", systemImage: "mic", partner: true, action: nil),
            partner("phone", systemImage: "iphone", partner: false, action: nil),
            partner("market", systemImage: "storefront", partner: true,
                    action: URL(string: "https://market.near.ai").map(Action.open)),
            partner("financial-agent", systemImage: "chart.bar", partner: false, action: nil),
            partner("cloud", systemImage: "cloud", partner: false,
                    action: URL(string: "https://cloud.near.ai").map(Action.open)),
        ].compactMap { $0 }
    }

    /// A partner card, its words from the core's table; nil when the table
    /// has no words for it (a card with no name is not drawn).
    private static func partner(
        _ id: String, systemImage: String, partner: Bool, action: Action?
    ) -> AppsManagerEntry? {
        guard let words = AppsManagerWords.table?.partnerEntry(id: id) else { return nil }
        return AppsManagerEntry(
            id: id, systemImage: systemImage, name: words.name, line: words.line,
            partner: partner, action: action)
    }
}
