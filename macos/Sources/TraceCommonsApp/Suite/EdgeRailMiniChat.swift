import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// The Chat app's own words where it follows the Private Chat reference
/// (nearai/LibreChat), from the launcher's core table.
enum ChatAppWords {
    static var emptyHeading: String { AppsManagerWords.table?.chatEmptyHeading ?? "" }

    /// "Ask anything": no model named (Ron, 2026-12-14; it was "Ask <model>
    /// anything"). The core's composer placeholder while the table has not
    /// decoded. `model` is kept for its existing callers.
    static func placeholder(model: String) -> String {
        guard let table = AppsManagerWords.table, !table.chatPlaceholder.isEmpty else {
            return ChatWords.composerPlaceholder
        }
        return table.chatPlaceholder
    }
}

/// The rail's Chat peek in the Apps Manager (Ron, 2026-12-08): a mini chat.
/// A new conversation is typed and answered here, in the rail; until one
/// starts it lists the recent chats as the Gateway's peek does. It is a
/// `ChatStore` of its own, so it has the Chat window's models, sending and
/// streaming, and its conversation is saved like any other.
struct EdgeRailMiniChat: View {
    let list: EdgeRailChatList
    let navigation: MainWindowNavigation?
    /// Holds the rail open while the chat is being typed in or answered.
    let pin: (Bool) -> Void
    let close: () -> Void

    @EnvironmentObject private var model: AppModel
    @State private var store = ChatStore(client: nil)
    @FocusState private var focused: Bool

    private var canSend: Bool {
        !store.isCoreDown && !store.isStreaming
            && !store.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Whether the rail's panel has the keyboard. The field holds the rail
    /// open only while it does: a field focused in a panel that is not
    /// key is not being typed in, and no resign would come to let go.
    @State private var panelKey = NSApp.keyWindow is EdgeRailPanel

    private var holdsOpen: Bool { (focused && panelKey) || store.isStreaming }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            if store.messages.isEmpty {
                EdgeRailChatPeek(list: list) { $0.perform(navigation: navigation, close: close) }
                    .task { await list.reload() }
            } else {
                conversation
            }
            if let label = store.inlineErrorLabel {
                Text(ChatWords.errorMessage(for: label))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            composer
        }
        .task(id: MonitorWindowView.Attachment(model)) {
            let attachment = MonitorWindowView.Attachment(model)
            store.attach(MonitorWindowView.sampleClient() ?? model.daemonData, awaiting: attachment.awaiting)
            await store.run()
        }
        .onChange(of: holdsOpen, initial: true) { _, holds in pin(holds) }
        .onDisappear { pin(false) }
        // The rail's panel gave up the keyboard (a click elsewhere): the
        // field is no longer being typed in.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didResignKeyNotification)) { note in
            if note.object is EdgeRailPanel {
                panelKey = false
                focused = false
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
            if note.object is EdgeRailPanel { panelKey = true }
        }
    }

    /// The conversation so far, with New chat and the way into the Chat
    /// app under it.
    private var conversation: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            ChatThreadView(
                messages: store.messages,
                isStreaming: store.isStreaming,
                inspectedMessageId: nil,
                onRegenerate: { id in Task { await store.regenerate(messageId: id) } },
                onInspectReceipt: { _ in })
                .id(store.activeThread?.id)
                // As tall as the peek is wide.
                .frame(height: GlassTokens.Size.edgeRailPeekWidth)
            HStack(spacing: GlassTokens.Space.s3) {
                Button(ChatWords.newChat) { store.startNewChat() }
                    .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                    .disabled(store.isStreaming)
                Spacer(minLength: 0)
                Button(ChatWords.railOpenChat) {
                    let route: EdgeRailChatRoute = store.activeThread.map { .thread($0.id) } ?? .openChat
                    route.perform(navigation: navigation, close: close)
                }
                .buttonStyle(GlassButtonStyle(.link))
            }
        }
    }

    private var composer: some View {
        GlassCard(quiet: true) {
            HStack(alignment: .bottom, spacing: GlassTokens.Space.s3) {
                TextField(
                    ChatAppWords.placeholder(model: store.activeModelDisplayName),
                    text: Binding(get: { store.draftText }, set: { store.draftText = $0 }),
                    axis: .vertical)
                    .textFieldStyle(.plain)
                    .lineLimit(1...4)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassColor.textPrimary)
                    .focused($focused)
                    .onSubmit(send)
                    .disabled(store.isCoreDown)
                    .accessibilityLabel(ChatWords.composerAccessibility)
                if store.isStreaming {
                    GlassRoundButton(ChatWords.stopAccessibility, systemImage: "stop.fill", small: true) {
                        Task { await store.stopStreaming() }
                    }
                } else {
                    // Chat's own Send (`ChatSendArrow`), as the menu-bar
                    // panel's composer has.
                    Button(action: send) {
                        ChatSendArrow(canSend: canSend)
                    }
                    .buttonStyle(GlassPressStyle())
                    .disabled(!canSend)
                    .accessibilityLabel(ChatWords.sendAccessibility)
                }
            }
        }
        // Stop has no container, as Chat's buttons have none (Ron,
        // 2026-12-14).
        .environment(\.glassBareControls, true)
    }

    private func send() {
        guard canSend else { return }
        // Gateway doesn't subscribe to reply text (AppModel.chatEvents).
        // Hand off to the installed Chat app just as its menu bar does.
        if AppRole.current == .gateway {
            guard ChatHandoff.send(store.draftText, directory: model.configDirectory) else { return }
            store.draftText = ""
            focused = false
            pin(false)
            close()
            return
        }
        Task { await store.send() }
    }
}
