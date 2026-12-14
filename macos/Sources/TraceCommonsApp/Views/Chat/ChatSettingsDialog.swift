import SwiftUI
import TCDesign
import TCShellCore

/// The Chat app's own Settings (Ron, 2026-12-09): a dialog over the chat
/// window with only what the Chat app uses, in place of the Gateway's
/// Settings window. In order: the appearance, the model a new chat starts
/// on, Chat's tools (the folders it may read and the web search and GitHub
/// keys, which the Gateway's Settings also holds: Ron, 2026-12-14), the
/// NEAR AI balance and organization, and the account. Every control but the
/// model's is the Gateway's own, and every word is one the app already has.
struct ChatSettingsDialog: View {
    let store: ChatStore
    let onClose: () -> Void

    @EnvironmentObject private var model: AppModel

    var body: some View {
        GlassModal(title: MonitorWords.table?.settingsTitle ?? "", onCancel: onClose) {
            GlassModalBody(spacing: GlassTokens.Space.cardGap) {
                AppearanceCard()
                ChatDefaultModelCard(store: store)
                ChatToolsSettingsSection()
                if let copy = model.privateInferenceCopy, !balanceNeedsSignIn {
                    PrivateAIBalanceCard(copy: copy)
                }
                // Drawn only with two or more organizations.
                SpendOrganizationCard()
                account
            }
        }
        // The close button has no container, as the window's buttons.
        .environment(\.glassBareControls, true)
        // The change of login's sheet, raised from the mismatch block.
        .modifier(AccountLoginChangePresenter())
        .task {
            model.refreshNearAiCredential()
            model.refreshSpendOrganizations()
            // Whether there is a session to sign out of.
            if model.accountSession == .unread { model.refreshAccountSession() }
        }
    }

    /// While the balance waits for a sign-in, the account below is the one
    /// place that offers it.
    private var balanceNeedsSignIn: Bool {
        NearAiSignInOffer.balanceHeadSignIn(
            state: model.balanceStatus.state, renewalFailure: model.accountRenewalFailure,
            failed: model.nearAiSignInFailed, signingIn: model.nearAiSigningIn)
    }

    @ViewBuilder
    private var account: some View {
        AccountLoginMismatchBlock()
        if AccountSection.head(
            loggedIn: model.status.loggedIn, accountSignedIn: model.status.accountSignedIn) == .signedOut
        {
            // The account's Sign in restores the NEAR AI login too, as in
            // the Gateway's Account section.
            GlassEyebrowCard(AccountSection.eyebrow, title: MonitorWords.signedOut) {
                if let signIn = MonitorWords.table?.signIn, !signIn.isEmpty {
                    Button(signIn) { Task { await model.signInToAccount() } }
                        .buttonStyle(GlassButtonStyle(.primary, small: true))
                        .disabled(model.accountSigningIn && !model.canRetryAccountSignIn)
                        .fixedSize()
                }
            }
        } else if let copy = model.privateInferenceCopy {
            GlassEyebrowCard(copy.credentialTitle) {
                CredentialSection(copy: copy, titled: false, placement: .account)
            }
        }
        // Sign out only: Set up again opens the Gateway's first run, which
        // the Chat app does not have.
        AccountLeaveCard(offersSetUpAgain: false)
    }
}

/// The model a new chat starts on. The open chat keeps its own.
private struct ChatDefaultModelCard: View {
    let store: ChatStore
    @EnvironmentObject private var model: AppModel

    var body: some View {
        if let catalog = store.catalog, !catalog.models.isEmpty {
            GlassEyebrowCard(ChatWords.newChat) {
                HStack(spacing: GlassTokens.Space.s4) {
                    Text(ChatWords.receiptFieldModel)
                        .glassType(GlassTokens.TypeScale.bodyStrong)
                        .foregroundStyle(GlassColor.textPrimary)
                    Spacer(minLength: 0)
                    GlassPicker(
                        ChatWords.receiptFieldModel,
                        selection: Binding(
                            get: { ChatStore.reconcileModelSelection(stored: store.defaultModelId, catalog: catalog) },
                            set: { if let id = $0 { store.setDefaultModel(id) } }),
                        options: options(catalog),
                        placeholder: ChatWords.unknownValue,
                        menuDots: true)
                }
            }
        }
    }

    /// The catalogue under its privacy tiers, in the composer picker's order.
    private func options(_ catalog: DaemonData.ChatModelCatalog) -> [GlassPickerOption<String>] {
        let order = catalog.tierOrder
        let rank = { (tier: String) in order.firstIndex(of: tier) ?? order.count }
        return catalog.models.enumerated()
            .sorted { (rank($0.element.tierLabel), $0.offset) < (rank($1.element.tierLabel), $1.offset) }
            .map { _, item in
                let tier = item.tierLabel
                let known = order.contains(tier)
                return GlassPickerOption(
                    item.displayName, value: item.id, dot: ChatTierTone.dotStatus(tier: tier),
                    section: known ? model.managedText(ManagedSurface.modelGroupKey(tier))
                                   : ChatWords.tierBadge(for: "unknown"),
                    detail: ChatWords.tierBadge(for: tier))
            }
    }
}
