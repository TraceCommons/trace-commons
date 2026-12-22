import AppKit
import SwiftUI
import TCDesign
import TCShellCore
import TCUpdates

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
    let companion: CompanionInstallModel

    var body: some View {
        let cards = ExploreCards(target: companion.target, installed: companion.isInstalled)
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            if !cards.onThisMac.isEmpty {
                eyebrow(AppsManagerWords.onThisMac)
                ForEach(cards.onThisMac, id: \.self) { card in
                    switch card {
                    case .companion: CompanionCard(model: companion)
                    case .menuBar: menuBarCard
                    }
                }
            }

            eyebrow(AppsManagerWords.moreApps)
                .padding(.top, cards.onThisMac.isEmpty ? 0 : GlassTokens.Space.s4)
            if cards.offersInstall {
                CompanionCard(model: companion)
            }
            ForEach(AppsManagerEntry.partners) { entry in
                partnerCard(entry)
            }
            // No footnote under the list (Ron, 2026-12-14): the Apps
            // Manager's line on partner apps and sites is not carried over.
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func eyebrow(_ title: String) -> some View {
        Text(title)
            .glassType(GlassTokens.TypeScale.eyebrow)
            .foregroundStyle(GlassColor.textTertiary)
            .accessibilityAddTraits(.isHeader)
    }

    private var menuBarCard: some View {
        GlassIconCard(
            systemImage: "menubar.rectangle", title: AppsManagerWords.menuBarName,
            subtitle: [AppsManagerWords.menuBarLine],
            // Nothing to switch here: it comes with the Gateway.
            trailing: { GlassTag(AppsManagerWords.included) })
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

/// Each host lists its companion exactly once. The menu bar comes with
/// the Gateway, including when Chat installs it.
struct ExploreCards {
    enum Card: Hashable { case companion, menuBar }

    let target: CompanionApp
    let installed: Bool

    var onThisMac: [Card] {
        switch target {
        case .chat: installed ? [.companion, .menuBar] : [.menuBar]
        case .gateway: installed ? [.menuBar, .companion] : []
        }
    }

    var offersInstall: Bool { !installed && target.download != nil }
}

/// Keep short actions next to the app name. The command, progress and
/// recovery controls get the width below it, even in a narrow Monitor.
struct CompanionCard: View {
    let model: CompanionInstallModel

    var body: some View {
        let icon = model.target == .chat ? "bubble.left" : "point.3.connected.trianglepath.dotted"
        let control = CompanionInstallControl(model: model)
        switch model.state {
        case .idle, .installed:
            GlassIconCard(
                systemImage: icon, title: model.target.name, subtitle: [model.target.line],
                trailing: { control })
        case .running, .homebrew, .failed:
            GlassIconCard(
                systemImage: icon, title: model.target.name, subtitle: [model.target.line],
                accessory: { EmptyView() }, content: { control })
        }
    }
}

/// The Explore row's and card's icon (Claude's choice, to confirm): a grid
/// of apps.
enum ExploreIcon {
    static let systemImage = "square.grid.2x2"
}

/// Private AI keeps its Open shortcut once Chat is available. Until
/// then it offers the same install and progress as Explore.
struct OpenChatAppCard: View {
    var model: CompanionInstallModel = .chat

    var body: some View {
        if model.isInstalled {
            Button {
                NearAISuite.open(.chat)
            } label: {
                GlassIconCard(
                    systemImage: "bubble.left", title: AppsManagerWords.openChatApp,
                    interactive: true, chevron: true,
                    accessory: { EmptyView() }, content: { EmptyView() })
            }
            .buttonStyle(GlassPressStyle())
        } else {
            CompanionCard(model: model)
        }
    }
}
