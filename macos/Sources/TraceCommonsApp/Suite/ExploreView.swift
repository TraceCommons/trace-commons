import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Explore (Ron, 2026-12-14): the Apps Manager's list of NEAR AI apps
/// and partner apps, now a section of the Chat app (the Explore row above
/// Settings in its sidebar) and of the Gateway (the Explore card at the foot
/// of Home, opening a Home page with a breadcrumb back). The Apps Manager
/// itself is retired (`NearAISuite.hasAppsManager`).
///
/// Each app lists the others and never itself: the Chat app has no Chat
/// card, the Gateway no Gateway card. The cards, words and actions are the
/// Apps Manager's (`AppsManagerView`, which stays as it is).
struct ExploreList: View {
    /// The app showing the list, whose own card is left out.
    var host: AppRole = AppRole.current

    /// Which of the suite's apps are on this Mac, re-read whenever the app
    /// comes forward: an install happens outside it.
    @State private var installed = AppsManagerView.readInstalled()

    private var onThisMac: [ExploreCards.Card] {
        ExploreCards.onThisMac(host: host, installed: installed)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            if !onThisMac.isEmpty {
                eyebrow(AppsManagerWords.onThisMac)
                ForEach(onThisMac, id: \.self) { card in
                    switch card {
                    case .chat: chatCard
                    case .menuBar: menuBarCard
                    case .gateway: gatewayCard(installed: true)
                    }
                }
            }

            eyebrow(AppsManagerWords.moreApps)
                .padding(.top, onThisMac.isEmpty ? 0 : GlassTokens.Space.s4)
            if ExploreCards.offersGatewayInstall(host: host, installed: installed) {
                gatewayCard(installed: false)
            }
            ForEach(AppsManagerEntry.partners) { entry in
                partnerCard(entry)
            }
            // No footnote under the list (Ron, 2026-12-14): the Apps
            // Manager's line on partner apps and sites is not carried over.
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            installed = AppsManagerView.readInstalled()
        }
    }

    private func eyebrow(_ title: String) -> some View {
        Text(title)
            .glassType(GlassTokens.TypeScale.eyebrow)
            .foregroundStyle(GlassColor.textTertiary)
            .accessibilityAddTraits(.isHeader)
    }

    private var chatCard: some View {
        GlassIconCard(
            systemImage: "bubble.left", title: AppsManagerWords.chatName,
            subtitle: [AppsManagerWords.chatLine],
            trailing: {
                actionButton(AppsManagerWords.actionOpen, name: AppsManagerWords.chatName) {
                    NearAISuite.open(.chat)
                }
            })
    }

    private var menuBarCard: some View {
        GlassIconCard(
            systemImage: "menubar.rectangle", title: AppsManagerWords.menuBarName,
            subtitle: [AppsManagerWords.menuBarLine],
            // Nothing to switch here: it comes with the Gateway.
            trailing: { GlassTag(AppsManagerWords.included) })
    }

    private func gatewayCard(installed: Bool) -> some View {
        GlassIconCard(
            systemImage: "point.3.connected.trianglepath.dotted", title: AppsManagerWords.gatewayName,
            subtitle: [AppsManagerWords.gatewayLine],
            trailing: {
                if installed {
                    actionButton(AppsManagerWords.actionOpen, name: AppsManagerWords.gatewayName) {
                        NearAISuite.open(.gateway)
                    }
                } else if host == .chat {
                    // The Chat app installs it itself (Zaki, 2026-12-16).
                    GatewayInstallControl()
                } else if let download = AppsManagerEntry.gatewayDownload {
                    actionButton(AppsManagerWords.actionInstall, name: AppsManagerWords.gatewayName) {
                        NSWorkspace.shared.open(download)
                    }
                }
            })
    }

    private func partnerCard(_ entry: AppsManagerEntry) -> some View {
        GlassIconCard(
            systemImage: entry.systemImage, title: entry.name, subtitle: [entry.line],
            trailing: {
                HStack(spacing: GlassTokens.Space.s4) {
                    if entry.partner { GlassTag(AppsManagerWords.partner) }
                    switch entry.action {
                    case .open(let url):
                        actionButton(AppsManagerWords.actionOpen, name: entry.name) { NSWorkspace.shared.open(url) }
                    case .install(let url):
                        actionButton(AppsManagerWords.actionInstall, name: entry.name) { NSWorkspace.shared.open(url) }
                    case nil:
                        GlassTag(AppsManagerWords.comingSoon)
                    }
                }
            })
    }

    /// A card's action: a glass pill, never coloured (Install buttons are
    /// glass). Its accessibility name carries the app's name.
    private func actionButton(_ title: String, name: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(GlassButtonStyle(.glass))
            .accessibilityLabel("\(title) \(name)")
    }
}

/// Which cards Explore lists under "On this Mac", for the app showing it.
enum ExploreCards {
    enum Card: Hashable {
        case chat, menuBar, gateway
    }

    /// `installed` says which NEAR AI bundles are on this Mac. The host's
    /// own card is never listed. The menu bar and edge rail come with the
    /// Gateway again now the Apps Manager is retired, so they are listed
    /// where the Gateway is.
    static func onThisMac(host: AppRole, installed: [AppRole: Bool]) -> [Card] {
        var cards: [Card] = []
        if host != .chat, installed[.chat] == true { cards.append(.chat) }
        if host == .gateway || installed[.gateway] == true { cards.append(.menuBar) }
        if host != .gateway, installed[.gateway] == true { cards.append(.gateway) }
        return cards
    }

    /// The Gateway's install card, under "More apps", in an app beside a
    /// Mac with no Gateway.
    static func offersGatewayInstall(host: AppRole, installed: [AppRole: Bool]) -> Bool {
        host != .gateway && installed[.gateway] != true && AppsManagerEntry.gatewayDownload != nil
    }
}

/// The Explore row's and card's icon (Claude's choice, to confirm): a grid
/// of apps.
enum ExploreIcon {
    static let systemImage = "square.grid.2x2"
}

/// The Gateway Private AI tab's way into the Chat app (Ron,
/// 2026-12-14): one row, "Open NEAR AI Chat", laid out as Home's cards that
/// open a screen. Drawn only while Chat is on this Mac: an action that
/// cannot be used is not drawn.
struct OpenChatAppCard: View {
    @State private var installed = NearAISuite.isInstalled(.chat)

    var body: some View {
        if installed, !AppsManagerWords.openChatApp.isEmpty {
            Button {
                NearAISuite.open(.chat)
            } label: {
                GlassIconCard(
                    systemImage: "bubble.left", title: AppsManagerWords.openChatApp,
                    interactive: true, chevron: true,
                    accessory: { EmptyView() }, content: { EmptyView() })
            }
            .buttonStyle(GlassPressStyle())
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
                installed = NearAISuite.isInstalled(.chat)
            }
        }
    }
}
