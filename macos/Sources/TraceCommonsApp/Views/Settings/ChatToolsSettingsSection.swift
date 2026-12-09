import SwiftUI
import TCDesign
import TCShellCore

/// Settings card for Gateway Chat tools: allowed local folders (via
/// `FolderPanel.choose()`), Brave Search API key, and GitHub token (stored
/// in the OS credential store; values are never read back).
///
/// Zero prose is authored here: every label comes from `ChatWords` (backed by
/// `chat_copy.rs`).
struct ChatToolsSettingsSection: View {
    @EnvironmentObject private var model: AppModel

    @State private var folders: [DaemonData.ChatToolFolder] = []
    @State private var braveStored = false
    @State private var githubStored = false
    @State private var braveInput = ""
    @State private var githubInput = ""
    @State private var errorLabel: String?
    @State private var busy = false

    private var client: (any DaemonDataClient)? {
        MonitorWindowView.sampleClient() ?? model.daemonData
    }

    var body: some View {
        GlassEyebrowCard(ChatWords.toolsMenuTitle) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                Text(ChatWords.toolsPrivacyNote)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)

                foldersBlock

                GlassHairline(GlassColor.hairline)

                credentialRow(
                    title: ChatWords.toolGroupWeb,
                    help: ChatWords.settingsBraveKeyHelp,
                    stored: braveStored,
                    input: $braveInput,
                    kind: "brave")

                GlassHairline(GlassColor.hairline)

                credentialRow(
                    title: ChatWords.toolGroupGithub,
                    help: ChatWords.settingsGithubTokenHelp,
                    stored: githubStored,
                    input: $githubInput,
                    kind: "github")

                if let errorLabel, !errorLabel.isEmpty {
                    Text(ChatWords.errorMessage(for: errorLabel))
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassTokens.Color.statusOutsideText.color)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .task(id: MonitorWindowView.Attachment(model)) {
            await reload()
        }
    }

    private var foldersBlock: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            HStack(spacing: GlassTokens.Space.s3) {
                Text(ChatWords.toolGroupFiles)
                    .glassType(GlassTokens.TypeScale.bodyStrong)
                    .foregroundStyle(GlassColor.textPrimary)
                Spacer(minLength: GlassTokens.Space.s2)
                Button {
                    addFolder()
                } label: {
                    HStack(spacing: GlassTokens.Space.s1) {
                        Image(systemName: "plus")
                            .glassGlyph(10, weight: .semibold)
                            .accessibilityHidden(true)
                        Text(ChatWords.toolGroupFiles)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                .disabled(busy || client == nil)
            }

            if folders.isEmpty {
                Text(ChatWords.toolsNeedsFolder)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
            } else {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                    ForEach(folders) { folder in
                        HStack(spacing: GlassTokens.Space.s3) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(verbatim: folder.displayName)
                                    .glassType(GlassTokens.TypeScale.body)
                                    .foregroundStyle(GlassColor.textPrimary)
                                Text(verbatim: folder.path)
                                    .glassType(GlassTokens.TypeScale.mono)
                                    .foregroundStyle(GlassColor.textTertiary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                            }
                            Spacer(minLength: GlassTokens.Space.s2)
                            Button {
                                Task { await removeFolder(id: folder.id) }
                            } label: {
                                Image(systemName: "trash")
                                    .glassGlyph(11, weight: .medium)
                                    .foregroundStyle(GlassColor.textTertiary)
                            }
                            .buttonStyle(GlassPressStyle())
                            .disabled(busy)
                            .accessibilityLabel(ChatWords.delete)
                        }
                    }
                }
            }
        }
    }

    private func credentialRow(
        title: String,
        help: String,
        stored: Bool,
        input: Binding<String>,
        kind: String
    ) -> some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            HStack(spacing: GlassTokens.Space.s2) {
                Text(title)
                    .glassType(GlassTokens.TypeScale.bodyStrong)
                    .foregroundStyle(GlassColor.textPrimary)
                if stored {
                    Image(systemName: "checkmark.circle.fill")
                        .glassGlyph(12, weight: .semibold)
                        .foregroundStyle(GlassTokens.Color.statusOnText.color)
                        .accessibilityHidden(true)
                }
                Spacer(minLength: GlassTokens.Space.s2)
                if stored {
                    Button(ChatWords.delete) {
                        Task { await setCredential(kind: kind, value: nil) }
                    }
                    .buttonStyle(GlassButtonStyle(.destructive, size: .inline))
                    .disabled(busy || client == nil)
                }
            }

            Text(help)
                .glassType(GlassTokens.TypeScale.caption)
                .foregroundStyle(GlassColor.textSecondary)
                .fixedSize(horizontal: false, vertical: true)

            HStack(spacing: GlassTokens.Space.s3) {
                SecureField(ChatWords.settingsCredentialPlaceholder, text: input)
                    .textFieldStyle(.roundedBorder)
                    .disabled(busy || client == nil)

                Button {
                    let value = input.wrappedValue
                    input.wrappedValue = ""
                    Task { await setCredential(kind: kind, value: value) }
                } label: {
                    Image(systemName: "checkmark")
                        .glassGlyph(11, weight: .semibold)
                }
                .buttonStyle(GlassButtonStyle(.primary, small: true))
                .disabled(busy || client == nil || input.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .accessibilityLabel(kind == "github" ? ChatWords.toolGroupGithub : ChatWords.toolGroupWeb)
            }
        }
    }

    private func reload() async {
        guard let client else { return }
        if let settings = try? await client.settings() {
            folders = settings.chatToolFolders ?? []
        }
        if let list = try? await client.chatListTools(threadId: nil, modelId: nil) {
            braveStored = list.groups.first(where: { $0.group == "web" })?.ready ?? false
            githubStored = list.groups.first(where: { $0.group == "github" })?.ready ?? false
        }
    }

    private func addFolder() {
        guard let path = FolderPanel.choose() else { return }
        Task { await patchFolders(add: [path], remove: []) }
    }

    private func removeFolder(id: String) async {
        await patchFolders(add: [], remove: [id])
    }

    private func patchFolders(add: [String], remove: [String]) async {
        guard let client else { return }
        busy = true
        errorLabel = nil
        defer { busy = false }
        do {
            let updated = try await client.setChatToolFolders(add: add, remove: remove)
            folders = updated.chatToolFolders ?? []
        } catch {
            errorLabel = ChatStore.extractChatErrorLabel(error)
        }
    }

    private func setCredential(kind: String, value: String?) async {
        guard let client else { return }
        busy = true
        errorLabel = nil
        defer { busy = false }
        do {
            let res = try await client.chatSetToolCredential(kind: kind, value: value)
            if kind == "brave" {
                braveStored = res.stored
            } else if kind == "github" {
                githubStored = res.stored
            }
        } catch {
            errorLabel = ChatStore.extractChatErrorLabel(error)
        }
    }
}
