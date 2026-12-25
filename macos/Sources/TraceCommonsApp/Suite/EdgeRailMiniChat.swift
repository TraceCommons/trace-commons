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

/// The small composer of the rail's Chat peek and the menu-bar panel's Chat
/// section: the Chat app's composer card, field and text colours, with the
/// text level with the button after it (Ron, 2026-12-22). A longer question
/// grows upward and keeps its last line there.
struct ChatMiniComposer<Action: View>: View {
    @Binding var text: String
    let focused: FocusState<Bool>.Binding
    var isDisabled = false
    let onSubmit: () -> Void
    @ViewBuilder let action: Action

    var body: some View {
        GlassCard(flush: true) {
            HStack(alignment: .bottom, spacing: GlassTokens.Space.s3) {
                // No prompt and no label of its own: a field with a label
                // and no prompt draws the label as one.
                TextField(text: $text, prompt: Text(verbatim: ""), axis: .vertical) {
                    Text(verbatim: "")
                }
                .textFieldStyle(.plain)
                .lineLimit(1...4)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textPrimary)
                // The caret in the text's colour, as the Chat app's.
                .tint(GlassColor.textPrimary)
                .focused(focused)
                .onSubmit(onSubmit)
                .disabled(isDisabled)
                .accessibilityLabel(ChatWords.composerAccessibility)
                // Drawn over the field, as the Chat app draws it: a
                // system prompt is dimmed below the placeholder's colour.
                .background(alignment: .leading) {
                    if text.isEmpty {
                        Text(ChatAppWords.placeholder(model: ""))
                            .glassType(GlassTokens.TypeScale.body)
                            .foregroundStyle(GlassTokens.Color.placeholder.color)
                            .lineLimit(1)
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .padding(.leading, GlassTokens.Space.s3)
                .frame(minHeight: GlassTokens.Size.control)
                action
            }
            .padding(GlassTokens.Space.s3)
        }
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
    /// The rail's count of clicks outside it.
    let outsideClicks: Int
    let close: () -> Void

    @EnvironmentObject private var model: AppModel
    @State private var store = ChatStore(client: nil)
    @FocusState private var focused: Bool
    @FocusState private var searching: Bool

    private var canSend: Bool {
        !store.isCoreDown && !store.isStreaming
            && !store.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Clicked into, the composer or the search, and not yet let go of: the
    /// rail stays open, wherever the pointer goes, until a click outside it
    /// (Ron, 2026-12-22).
    @State private var held = false
    @State private var clicks = EdgeRailClicks()

    private var holdsOpen: Bool { held || store.isStreaming }

    /// Holds the rail when a click lands in one of its fields. A field that
    /// merely has the focus in a panel nobody has clicked is not being
    /// typed in.
    private func holdIfField(_ event: NSEvent) {
        guard let panel = event.window as? EdgeRailPanel, let content = panel.contentView else { return }
        var view = content.hitTest(content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow)
        while let hit = view {
            if hit is NSTextField || hit is NSText { return held = true }
            view = hit.superview
        }
    }

    /// A click on the composer around its line of text is a click into it.
    private func enterComposer() {
        NSApp.windows.first { $0 is EdgeRailPanel }?.makeKey()
        focused = true
        held = true
    }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            if store.messages.isEmpty {
                EdgeRailChatPeek(list: list, searchFocus: $searching) { $0.perform(navigation: navigation, close: close) }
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
        // The question is typed first, not the search over it.
        .defaultFocus($focused, true)
        .task(id: MonitorWindowView.Attachment(model)) {
            let attachment = MonitorWindowView.Attachment(model)
            store.attach(MonitorWindowView.sampleClient() ?? model.daemonData, awaiting: attachment.awaiting)
            await store.run()
        }
        .onChange(of: holdsOpen, initial: true) { _, holds in pin(holds) }
        .onAppear { clicks.start(holdIfField) }
        .onDisappear {
            clicks.stop()
            pin(false)
        }
        .onChange(of: outsideClicks) {
            held = false
            focused = false
            searching = false
        }
        // The rail's panel gave up the keyboard (a click elsewhere): the
        // field is no longer being typed in.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didResignKeyNotification)) { note in
            if note.object is EdgeRailPanel {
                focused = false
                searching = false
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didBecomeKeyNotification)) { note in
            // The panel takes the keyboard only for a field clicked in it
            // (`becomesKeyOnlyIfNeeded`).
            if note.object is EdgeRailPanel { held = true }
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
                onInspectReceipt: { _ in },
                versions: store.versions,
                canSelectVersion: store.canSelectVersion,
                onSelectVersion: { id, index in Task { await store.selectVersion(messageId: id, index: index) } })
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
        ChatMiniComposer(
            text: Binding(get: { store.draftText }, set: { store.draftText = $0 }),
            focused: $focused, isDisabled: store.isCoreDown, onSubmit: send
        ) {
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
                .help(ChatWords.sendAccessibility)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: enterComposer)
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
