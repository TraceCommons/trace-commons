import Foundation

/// The Apps Manager's words (fork, draft: Ron's concept canvas of
/// 2026-12-07). Kept in one place so they can move to the core's copy
/// tables when the wording is settled.
enum AppsManagerWords {
    static let appName = "NEAR AI Apps Manager"
    static let shortName = "Apps Manager"
    static let open = "Open Apps Manager"
    static let title = "Apps"
    static let subtitle = "Your NEAR AI apps in one place."
    static let onThisMac = "On this Mac"
    static let moreApps = "More apps"
    static let footnote = "Partner apps install and sign in on their own. Sites open in your browser."
    static let partner = "Partner"
    static let included = "Included"
    static let actionOpen = "Open"
    static let actionInstall = "Install"
    static let comingSoon = "Coming soon"
    static let quit = "Quit"

    static let chatName = "Chat"
    static let chatLine = "Answered by Private AI, with proof on every reply."
    /// The menu bar and the edge rail, shared by every NEAR AI app (Ron,
    /// 2026-12-08): one name and one line, here and in the first run.
    static let menuBarName = "Menu bar and edge rail"
    static let menuBarLine = "Ask a question or open an app from anywhere on your Mac."
    static let gatewayName = "Gateway"
    static let gatewayLine = "Connect coding tools to Private AI and share the traces you choose."
    static let gatewayMenuLine = "Coding tools and traces"

    static func version(_ line: String) -> String { "Version \(line)" }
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

    /// The Gateway's download, as its site links it.
    static let gatewayDownload = URL(string: "https://gateway.near.ai/download/latest")

    /// Every partner app and site, in the concept's order (Ron,
    /// 2026-12-07: all of them, plus Financial Agent). Recordless, the
    /// phone app and Financial Agent have no address yet.
    static let partners: [AppsManagerEntry] = [
        AppsManagerEntry(
            id: "recordless", systemImage: "mic", name: "Recordless",
            line: "Meeting notes for your Mac, recorded and summarized on private models.",
            partner: true, action: nil),
        AppsManagerEntry(
            id: "phone", systemImage: "iphone", name: "NEAR AI for iPhone",
            line: "Chat on your phone.",
            partner: false, action: nil),
        AppsManagerEntry(
            id: "market", systemImage: "storefront", name: "Agent Market",
            line: "Hire an agent for a task. Your payment is held until you accept the work.",
            partner: true, action: URL(string: "https://market.near.ai").map(Action.open)),
        AppsManagerEntry(
            id: "financial-agent", systemImage: "chart.bar", name: "Financial Agent",
            line: "An agent for questions about markets and your money.",
            partner: false, action: nil),
        AppsManagerEntry(
            id: "cloud", systemImage: "cloud", name: "NEAR AI Cloud",
            line: "API keys, credit and usage for Private AI.",
            partner: false, action: URL(string: "https://cloud.near.ai").map(Action.open)),
    ]
}
