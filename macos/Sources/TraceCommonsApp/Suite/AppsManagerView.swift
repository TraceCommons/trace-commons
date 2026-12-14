import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// The Apps Manager window (fork; Ron's concept canvas, rulings of
/// 2026-12-07): one window, the NEAR AI wordmark and the app's name over
/// one list of apps, each in its own card with its action
/// (`design/CONVENTIONS.md`). It has no side panel, and the list is in a
/// pane set into the window's backing, as the Chat app's chat is (Ron,
/// 2026-12-09).
struct AppsManagerView: View {
    /// Which of the suite's apps are on this Mac, re-read whenever the
    /// window comes forward: an install happens outside this app.
    @State private var installed = AppsManagerView.readInstalled()

    /// The concept's window, 900 by 740. No token names this size yet.
    static let defaultSize = CGSize(width: 900, height: 740)
    /// From the window's top to the list's pane: the Chat app's bar, then
    /// the wordmark's row.
    private static let headerHeight = GlassFramedWindow.barHeight + SuiteAppTitle.height + GlassTokens.Space.s5

    @MainActor
    static func readInstalled() -> [AppRole: Bool] {
        Dictionary(uniqueKeysWithValues: AppRole.allCases.map { ($0, NearAISuite.isInstalled($0)) })
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            GlassPane(padding: 0, edge: GlassTokens.Shadow.chatPaneRidge) {
                appList
                    .clipShape(RoundedRectangle(cornerRadius: GlassTokens.Radius.pane, style: .continuous))
            }
            .padding([.horizontal, .bottom], GlassFramedWindow.inset)
        }
        .background {
            GlassWindowBacking(panes: ChatPanesOutline(
                paneLeading: GlassFramedWindow.inset, paneTop: Self.headerHeight))
        }
        .frame(
            minWidth: GlassTokens.Size.chatWindowMinWidth,
            minHeight: GlassTokens.Size.chatWindowMinHeight)
        // Under the hidden title bar, as the Monitor's panes are.
        .ignoresSafeArea(.container, edges: .top)
        .glassWindow(headerHeight: Self.headerHeight)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            installed = Self.readInstalled()
        }
    }

    private var header: some View {
        SuiteAppTitle(name: AppsManagerWords.shortName)
            .padding(.top, GlassFramedWindow.barHeight)
            // On the same edge as the list's headings and cards.
            .padding(.leading, GlassFramedWindow.inset + GlassTokens.Space.panePadding)
            .frame(height: Self.headerHeight, alignment: .top)
    }

    // MARK: App list

    private var onThisMac: [AppsManagerCards.Card] {
        AppsManagerCards.onThisMac(role: AppRole.current, installed: installed)
    }

    private var appList: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
                eyebrow(AppsManagerWords.onThisMac)
                ForEach(onThisMac, id: \.self) { card in
                    switch card {
                    case .chat: chatCard
                    case .menuBar: menuBarCard
                    case .gateway: gatewayCard
                    }
                }

                eyebrow(AppsManagerWords.moreApps)
                    .padding(.top, GlassTokens.Space.s4)
                if !onThisMac.contains(.gateway) { gatewayCard }
                ForEach(AppsManagerEntry.partners) { entry in
                    partnerCard(entry)
                }
                Text(AppsManagerWords.footnote)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
            }
            .padding(GlassTokens.Space.panePadding)
        }
        .scrollIndicators(.never)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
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
                // A Gateway's own Chat window when no Chat app is installed.
                if !NearAISuite.open(.chat) { OpenMonitor.request(.chat(threadId: nil)) }
            }
        })
    }

    private var menuBarCard: some View {
        GlassIconCard(
            systemImage: "menubar.rectangle", title: AppsManagerWords.menuBarName,
            subtitle: [AppsManagerWords.menuBarLine],
            // Nothing to switch here: it comes with the install.
            trailing: { GlassTag(AppsManagerWords.included) })
    }

    private var gatewayCard: some View {
        GlassIconCard(
            systemImage: "point.3.connected.trianglepath.dotted", title: AppsManagerWords.gatewayName,
            subtitle: [AppsManagerWords.gatewayLine],
            trailing: {
            if onThisMac.contains(.gateway) {
                actionButton(AppsManagerWords.actionOpen, name: AppsManagerWords.gatewayName) {
                    NearAISuite.open(.gateway)
                }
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
