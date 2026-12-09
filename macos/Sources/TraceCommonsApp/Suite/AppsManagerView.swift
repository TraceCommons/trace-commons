import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// The Apps Manager window (fork; Ron's concept canvas, rulings of
/// 2026-12-07): one window, an inset panel card on the left (wordmark,
/// account, version) and on the right a title over one list of apps, each
/// in its own card with its action (`design/CONVENTIONS.md`).
struct AppsManagerView: View {
    @EnvironmentObject private var model: AppModel
    /// Which of the suite's apps are on this Mac, re-read whenever the
    /// window comes forward: an install happens outside this app.
    @State private var installed = AppsManagerView.readInstalled()

    /// The concept's window, 900 by 740. No token names this size yet.
    static let defaultSize = CGSize(width: 900, height: 740)
    /// The wordmark's height in the panel: the design system's logo size.
    static let wordmarkHeight: CGFloat = GlassTokens.Space.s10

    @MainActor
    static func readInstalled() -> [AppRole: Bool] {
        Dictionary(uniqueKeysWithValues: AppRole.allCases.map { ($0, NearAISuite.isInstalled($0)) })
    }

    var body: some View {
        GlassPane {
            HStack(alignment: .top, spacing: GlassTokens.Space.s10) {
                sidePanel
                    .frame(width: GlassTokens.Size.modalNavWidth)
                appList
            }
        }
        .frame(
            minWidth: GlassTokens.Size.chatWindowMinWidth,
            minHeight: GlassTokens.Size.chatWindowMinHeight)
        // Under the hidden title bar, as the Monitor's panes are.
        .ignoresSafeArea(.container, edges: .top)
        .glassWindow()
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            installed = Self.readInstalled()
        }
    }

    // MARK: Left panel

    private var sidePanel: some View {
        GlassCard {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                    GlassNearWordmark()
                        .frame(height: Self.wordmarkHeight)
                    Text(AppsManagerWords.shortName)
                        .glassType(GlassTokens.TypeScale.label)
                        .foregroundStyle(GlassColor.textSecondary)
                }
                // Clear of the window's close, minimise and zoom buttons.
                .padding(.top, GlassTokens.Space.windowControlsInset)

                Spacer(minLength: GlassTokens.Space.s8)

                GlassHairline(GlassTokens.Color.rule.color)
                if let login = model.status.accountLogin, !login.isEmpty {
                    Text(verbatim: login)
                        .glassType(GlassTokens.TypeScale.label)
                        .foregroundStyle(GlassColor.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Text(AppsManagerWords.version(AboutLines.version))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .lineLimit(1)
            }
            .frame(maxHeight: .infinity, alignment: .topLeading)
        }
    }

    // MARK: App list

    private var onThisMac: [AppsManagerCards.Card] {
        AppsManagerCards.onThisMac(
            role: AppRole.current, installed: installed, chatInProcess: model.chatMainExperienceEnabled)
    }

    private var appList: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s8) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                Text(AppsManagerWords.title)
                    .glassType(GlassTokens.TypeScale.display)
                    .foregroundStyle(GlassColor.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                Text(AppsManagerWords.subtitle)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textSecondary)
            }
            .padding(.top, GlassTokens.Space.s8)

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
                .padding(.trailing, GlassTokens.Space.s6)
                .padding(.bottom, GlassTokens.Space.s2)
            }
            .scrollIndicators(.never)
        }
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
