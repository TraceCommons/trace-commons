import AppKit
import SwiftUI
import TCBridge
import TCDesign
import TCShellCore
import UniformTypeIdentifiers

/// Floating 720pt bottom composer with auto-growing `NSTextView` (`Return` sends,
/// `Shift+Return` newline), local UTF-8 attachment picker (`NSOpenPanel`),
/// opt-in `Collect trace` toggle (off by default,
/// disabled in Temporary / pre-onboarding), inline sign-in / add-funds recovery,
/// and the 1-line Rust tier disclosure beneath. In the Chat app the
/// `Collect trace` toggle is in the composer's settings menu instead.
struct ChatComposerView: View {
    @EnvironmentObject private var model: AppModel
    @Bindable var store: ChatStore
    let isDisabledByCore: Bool
    var onOpenSettings: () -> Void = {}

    @State private var settingsOpen = false

    /// The Chat app's composer is compact (Ron, 2026-12-09): 6 round its
    /// content and small controls.
    private let compact = AppRole.current == .chat

    private var needsNearAiSignIn: Bool {
        store.needsSignIn(credential: model.credentialStatus)
    }

    private var isInputDisabled: Bool {
        isDisabledByCore || needsNearAiSignIn
    }

    private var canSend: Bool {
        guard !isInputDisabled, !store.isStreaming, !store.waitingForChatChange else { return false }
        return !store.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || !store.pendingAttachments.isEmpty
    }

    private var collectTraceDisabled: Bool {
        isDisabledByCore || !store.canToggleCollectTrace || model.requiresOnboarding
    }

    private var composerTierDisclosure: String {
        if store.isTemporaryActive {
            return ChatWords.tierDisclosure(for: store.activeTier, temporary: true)
        }
        if let line = TCCoreCopy.chatTierDisclosureLine(store.activeTier), !line.isEmpty {
            return line
        }
        return ChatWords.tierDisclosure(for: store.activeTier, temporary: false)
    }

    var body: some View {
        VStack(alignment: .center, spacing: GlassTokens.Space.s3) {
            inlineRecoveryBar

            GlassCard(flush: compact) {
                VStack(alignment: .leading, spacing: compact ? GlassTokens.Space.s2 : GlassTokens.Space.s3) {
                    if !store.pendingAttachments.isEmpty {
                        attachmentRow
                            .padding([.horizontal, .top], compact ? GlassTokens.Space.s3 : 0)
                    }

                    ChatGrowingTextView(
                        text: $store.draftText,
                        placeholder: AppRole.current == .chat
                            ? ChatAppWords.placeholder(model: store.activeModelDisplayName)
                            : ChatWords.composerPlaceholder,
                        accessibilityLabel: ChatWords.composerAccessibility,
                        isEditable: !isInputDisabled,
                        onSubmit: {
                            guard canSend else { return }
                            store.inCurrentComposer { await $0.send() }
                        })
                        .id(store.composerID)

                    toolbarRow
                        // One height while Send and Stop change places.
                        .frame(height: compact ? GlassTokens.Size.control : nil)

                    // The Chat app draws neither line (Ron, 2026-12-08 and
                    // 2026-12-09); the switch's tooltip says the same.
                    if store.isCollectTraceOn, AppRole.current != .chat {
                        Text(ChatWords.collectTraceHint)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .fixedSize(horizontal: false, vertical: true)
                    } else if store.isTemporaryActive, AppRole.current != .chat {
                        Text(ChatWords.collectTraceDisabledTemporaryHint)
                            .glassType(GlassTokens.TypeScale.caption)
                            .foregroundStyle(GlassColor.textTertiary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(compact ? GlassTokens.Space.s3 : 0)
            }
            .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth)

            // The Chat app draws no line under the composer (Ron,
            // 2026-12-08); the Gateway's chat keeps its disclosure.
            if AppRole.current != .chat {
                Text(composerTierDisclosure)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth)
            }
        }
        .padding(.horizontal, GlassTokens.Space.s8)
        .padding(.top, GlassTokens.Space.s3)
        .padding(.bottom, GlassTokens.Space.s5)
        .frame(maxWidth: .infinity)
        .onChange(of: model.accountSessionGeneration) { _, _ in
            store.clearSignInRequiredError()
        }
        .onChange(of: model.credentialStatus.state) { _, state in
            if state == CredentialSurface.statePresent {
                store.clearSignInRequiredError()
            }
        }
    }

    @ViewBuilder
    private var inlineRecoveryBar: some View {
        if needsNearAiSignIn {
            recoveryCard(ChatWords.errorMessage(for: "chat-near-ai-sign-in-required")) {
                NearAiSignInButton(
                    title: model.managedText("sign_in_near_ai"),
                    accessibilityName: model.managedText("sign_in_near_ai_accessibility"),
                    style: GlassButtonStyle(.primary)
                ) {
                    Task { await model.signInToNearAI() }
                }
                .disabled(model.credentialBusy || (model.nearAiSigningIn && !model.canRestartNearAiBrowserSignIn))
                .fixedSize()
            }
        } else if store.isBalanceTooLow {
            recoveryCard(ChatWords.errorMessage(for: "chat-near-ai-balance-too-low")) {
                if let copy = model.privateInferenceCopy {
                    FundingRow(copy: copy, style: .addFunds)
                }
            }
        } else if let label = store.inlineErrorLabel, !label.isEmpty {
            HStack(spacing: GlassTokens.Space.s3) {
                Text(ChatWords.errorMessage(for: label))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassTokens.Color.statusOutsideText.color)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: GlassTokens.Space.s2)
            }
            .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth)
        }
    }

    /// What stops a message, as the app's notice card over the composer (Ron,
    /// 2026-12-22), like the Gateway's own signed-out notice but with its button on the
    /// line's end. It has no X: it goes when its cause does.
    private func recoveryCard(_ line: String, @ViewBuilder action: () -> some View) -> some View {
        GlassPopoverNotice(title: line, actionsInline: true) {
            GlassNoticeMark(.ask)
        } summary: { EmptyView() } details: { EmptyView() } actions: {
            action()
        }
        .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth)
    }

    private var attachmentRow: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: GlassTokens.Space.s2) {
                ForEach(store.pendingAttachments) { item in
                    HStack(spacing: GlassTokens.Space.s2) {
                        GlassChip(item.displayName)
                        Button {
                            store.removeAttachment(id: item.id)
                        } label: {
                            Image(systemName: "xmark")
                                .glassGlyph(9, weight: .semibold)
                                .foregroundStyle(GlassColor.textTertiary)
                        }
                        .buttonStyle(GlassPressStyle())
                        .accessibilityLabel(ChatWords.removeAttachmentLabel(fileName: item.displayName))
                        .help(ChatWords.removeAttachmentLabel(fileName: item.displayName))
                    }
                }
            }
        }
    }

    private var toolbarRow: some View {
        HStack(spacing: compact ? GlassTokens.Space.s1 : GlassTokens.Space.s3) {
            if AppRole.current == .chat {
                // Icon only in the Chat app (Ron, 2026-12-08): a round "+",
                // like the round button beside it; the words are its name.
                GlassRoundButton(ChatWords.attachAccessibility, systemImage: "plus", small: true, action: pickAttachment)
                    .disabled(isInputDisabled || store.isStreaming)
            } else {
                Button(action: pickAttachment) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Image(systemName: "plus")
                            .glassGlyph(11, weight: .semibold)
                            .accessibilityHidden(true)
                        Text(ChatWords.attach)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                .disabled(isInputDisabled || store.isStreaming)
                .accessibilityLabel(ChatWords.attachAccessibility)
            }

            // The Chat app picks its model here (Private Chat reference),
            // after its settings (Ron, 2026-12-09).
            if AppRole.current == .chat {
                composerSettingsButton
                ChatModelPickerView(
                    catalog: store.catalog,
                    selectedModelId: store.activeModelId,
                    activeDisplayName: store.activeModelDisplayName,
                    activeTier: store.activeTier,
                    isDisabled: store.isStreaming,
                    onSelect: { store.selectModel($0) },
                    onOpen: { Task { await store.loadModels(cacheOnly: true) } })
            }

            // The chat's own tools (#2379). In the Chat app they are in the
            // composer's settings with Collect trace, and the Tools menu is
            // gone (Ron, 2026-12-14). The coding-tool launchers are gone
            // (owner, 2026-12-07, #2378).
            if AppRole.current != .chat {
                toolsMenu
                collectTraceToggle
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textSecondary)
            }

            Spacer(minLength: GlassTokens.Space.s3)

            // The model's tier dot. Not in the Chat app (Ron, 2026-12-08):
            // its model picker, beside Attach, already leads with it.
            if AppRole.current != .chat {
                GlassStatusDot(ChatTierTone.dotStatus(tier: store.activeTier), size: GlassTokens.Size.dot)
            }

            if store.isStreaming {
                Button(action: { Task { await store.stopStreaming() } }) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Image(systemName: "stop.fill")
                            .glassGlyph(10, weight: .semibold)
                            .accessibilityHidden(true)
                        Text(ChatWords.stop)
                            .lineLimit(1)
                    }
                }
                .buttonStyle(GlassButtonStyle(.destructive, size: .inline))
                .disabled(store.isStopping)
                .accessibilityLabel(ChatWords.stopAccessibility)
            } else if AppRole.current == .chat {
                // The Chat app's Send is the arrow alone, with no container
                // (Ron, 2026-12-09), in the accent; the words are its name.
                // Under the pointer it reverses out (`ChatSendArrow`).
                Button {
                    store.inCurrentComposer { await $0.send() }
                } label: {
                    ChatSendArrow(canSend: canSend)
                }
                .buttonStyle(GlassPressStyle())
                .disabled(!canSend)
                .accessibilityLabel(ChatWords.sendAccessibility)
                .help(ChatWords.sendAccessibility)
            } else {
                Button {
                    store.inCurrentComposer { await $0.send() }
                } label: {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Text(ChatWords.send)
                            .lineLimit(1)
                        Image(systemName: "arrow.up")
                            .glassGlyph(11, weight: .semibold)
                            .accessibilityHidden(true)
                    }
                }
                .buttonStyle(GlassButtonStyle(.primary, small: true))
                .disabled(!canSend)
                .accessibilityLabel(ChatWords.sendAccessibility)
            }
        }
    }

    /// Collect trace, off by default. Its tooltip says what it does, or why
    /// a temporary chat cannot.
    private var collectTraceToggle: some View {
        collectTraceSwitch(.standard)
    }

    /// Collect trace as a switch of `kind`: `.settings` in the composer's
    /// settings, where the switches stand in one column.
    private func collectTraceSwitch(_ kind: GlassSwitchKind) -> some View {
        Toggle(
            ChatWords.collectTrace,
            isOn: Binding(
                get: { store.isCollectTraceOn },
                set: { next in store.inCurrentComposer { await $0.setCollectTrace(next) } })
        )
        .toggleStyle(GlassToggleStyle(kind))
        .disabled(collectTraceDisabled)
        .accessibilityLabel(ChatWords.collectTraceAccessibility)
        .helpIfAny(store.isTemporaryActive ? ChatWords.collectTraceDisabledTemporaryHint : ChatWords.collectTraceHint)
    }

    /// The Chat app's composer settings (Ron, 2026-12-08): Collect trace
    /// sits in this menu rather than in the row, which keeps room for the
    /// model's name, and the chat's tools sit under it, moved in from the
    /// Tools menu (Ron, 2026-12-14). Named with the core's "Settings"; the
    /// sliders, not the gear, which opens the Settings window from the
    /// sidebar.
    private var composerSettingsButton: some View {
        GlassRoundButton(
            MonitorWords.table?.settingsTitle ?? "",
            systemImage: "slider.horizontal.3",
            small: true,
            action: { settingsOpen.toggle() })
            // Above the button: the composer is at the window's foot. The
            // system's own popover, with no glass card inside it (Ron,
            // 2026-12-08), tinted edge to edge as every popover is (Ron,
            // 2026-12-09); it closes itself on Escape.
            .popover(isPresented: $settingsOpen, arrowEdge: .top) {
                composerSettings
                    .glassType(GlassTokens.TypeScale.label)
                    .foregroundStyle(GlassColor.textPrimary)
                    .padding(GlassTokens.Space.s5)
                    .fixedSize()
                    .glassPopoverSurface()
            }
            // The Tools menu read the tools when it appeared; the popover's
            // rows need them before it opens.
            .onAppear { Task { await store.loadTools() } }
    }

    /// Collect trace, then each of the chat's tools: a switch for a tool
    /// that is set up, and for one that is not, its switch off and dimmed
    /// with the hint that opens Settings, as the menu's item did. The
    /// menu's note on where tool results go is not carried over (Ron,
    /// 2026-12-14). One column: the switches line up on the trailing edge.
    private var composerSettings: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            collectTraceSwitch(.settings)
            if let list = store.toolList, !list.groups.isEmpty {
                if !list.modelSupportsTools {
                    Text(ChatWords.toolsModelUnsupported)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ForEach(list.groups) { group in
                    let title = ChatWords.toolGroupLabel(for: group.group)
                    if group.ready {
                        Toggle(
                            title,
                            isOn: Binding(
                                get: { store.activeEnabledTools.contains(group.group) },
                                set: { on in store.inCurrentComposer { await $0.setToolEnabled(group: group.group, enabled: on) } })
                        )
                        .toggleStyle(GlassToggleStyle(.settings))
                        .disabled(!list.modelSupportsTools || isInputDisabled || store.isStreaming)
                    } else if let hint = Self.setupLink(for: group) {
                        HStack(spacing: GlassTokens.Space.s6) {
                            VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                                Text(title)
                                Button(hint) {
                                    settingsOpen = false
                                    if Self.picksFolder(group) {
                                        // Local files with no folder pick one
                                        // here, as the Tools menu does (#2401).
                                        guard let path = FolderPanel.choose() else { return }
                                        Task { await store.addToolFolder(path) }
                                    } else {
                                        onOpenSettings()
                                    }
                                }
                                .buttonStyle(GlassButtonStyle(.link))
                                .glassType(GlassTokens.TypeScale.caption)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            Toggle(title, isOn: .constant(false))
                                .toggleStyle(GlassToggleStyle(.settings, showsLabel: false))
                                .disabled(true)
                        }
                    }
                }
            }
        }
    }

    /// Local files waiting on a folder: its link opens the folder picker
    /// rather than Settings (#2401).
    static func picksFolder(_ group: DaemonData.ChatToolGroupStatus) -> Bool {
        group.group == "files" && group.needs == "folder"
    }

    /// The link under a tool that is not set up: Add folder for Local
    /// files, else the hint that opens Settings.
    static func setupLink(for group: DaemonData.ChatToolGroupStatus) -> String? {
        picksFolder(group) ? ChatWords.settingsAddFolder : ChatWords.toolNeedsHint(for: group.needs)
    }

    private func pickAttachment() {
        let composerID = store.composerID
        let files = FolderPanel.chooseFiles(allowedContentTypes: [.plainText, .sourceCode, .json, .utf8PlainText])
        guard store.composerID == composerID else { return }
        for url in files {
            store.addAttachment(from: url)
        }
    }

    @ViewBuilder
    private var toolsMenu: some View {
        if let list = store.toolList, !list.groups.isEmpty {
            let activeCount = store.activeEnabledTools.count
            Menu {
                if !list.modelSupportsTools {
                    Text(ChatWords.toolsModelUnsupported)
                    Divider()
                }
                ForEach(list.groups) { group in
                    let isOn = store.activeEnabledTools.contains(group.group)
                    let title = ChatWords.toolGroupLabel(for: group.group)
                    if group.ready {
                        Button {
                            store.inCurrentComposer { await $0.setToolEnabled(group: group.group, enabled: !isOn) }
                        } label: {
                            if isOn {
                                Label(title, systemImage: "checkmark")
                            } else {
                                Text(title)
                            }
                        }
                        .disabled(!list.modelSupportsTools)
                    } else if group.group == "files", group.needs == "folder" {
                        Button {
                            guard let path = FolderPanel.choose() else { return }
                            Task { await store.addToolFolder(path) }
                        } label: {
                            Text(verbatim: "\(title) · \(ChatWords.settingsAddFolder)")
                        }
                    } else if let hint = ChatWords.toolNeedsHint(for: group.needs) {
                        Button {
                            onOpenSettings()
                        } label: {
                            Text(verbatim: "\(title) \u{00b7} \(hint)")
                        }
                    }
                }
                Divider()
                Text(ChatWords.toolsPrivacyNote)
            } label: {
                HStack(spacing: GlassTokens.Space.s2) {
                    Image(systemName: "wrench.and.screwdriver")
                        .glassGlyph(11, weight: .semibold)
                        .accessibilityHidden(true)
                    Text(activeCount > 0 ? "\(ChatWords.toolsMenuTitle) (\(activeCount))" : ChatWords.toolsMenuTitle)
                        .lineLimit(1)
                }
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .disabled(isInputDisabled || store.isStreaming)
            .accessibilityLabel(ChatWords.toolsMenuAccessibility)
            .onAppear {
                Task { await store.loadTools() }
            }
        }
    }
}

/// Auto-growing AppKit `NSTextView` inside SwiftUI (`38...180pt`).
///
/// `Return` without `Shift` (when not composing IME text) submits;
/// `Shift+Return` inserts a newline.
/// The Chat app's Send (Ron, 2026-12-14): the accent arrow alone at rest;
/// under the pointer it reverses out, an accent circle with the arrow cut
/// out of it, so the composer shows through the arrow. Disabled, it is the
/// dimmed arrow and answers no pointer. The menu-bar panel's composer
/// sends with it too.
struct ChatSendArrow: View {
    let canSend: Bool
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var arrow: some View {
        Image(systemName: "arrow.up")
            .glassGlyph(13, weight: .medium)
    }

    var body: some View {
        let reversed = canSend && GlassHover.shows(hovering: hovering, enabled: isEnabled)
        ZStack {
            arrow
                .foregroundStyle(canSend ? GlassTokens.Color.controlSelected.color : GlassColor.textPrimary)
                .opacity(reversed ? 0 : 1)
            // The circle in the accent with the arrow cut out of it, as the
            // menu-bar badge cuts its figure out.
            ZStack {
                Circle().fill(GlassTokens.Color.controlSelected.color)
                arrow
                    .foregroundStyle(Color.black)
                    .blendMode(.destinationOut)
            }
            .compositingGroup()
            .opacity(reversed ? 1 : 0)
        }
        .animation(GlassMotion.fast(reduceMotion), value: reversed)
        .frame(width: GlassTokens.Size.control, height: GlassTokens.Size.control)
        .glassPressedWash(Circle())
        .contentShape(Circle())
        .onHover { hovering = $0 }
        .opacity(canSend ? 1 : GlassTokens.Opacity.disabled)
    }
}

private struct ChatGrowingTextView: View {
    @Binding var text: String
    let placeholder: String
    let accessibilityLabel: String
    let isEditable: Bool
    let onSubmit: () -> Void

    @State private var measuredHeight: CGFloat = 38

    static let minHeight: CGFloat = 38
    static let maxHeight: CGFloat = 180

    var body: some View {
        ZStack(alignment: .topLeading) {
            if text.isEmpty {
                Text(placeholder)
                    .glassType(GlassTokens.TypeScale.body)
                    .foregroundStyle(GlassTokens.Color.placeholder.color)
                    .padding(.horizontal, GlassTokens.Space.s3)
                    .padding(.vertical, GlassTokens.Space.s4)
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
            }

            ChatTextViewRepresentable(
                text: $text,
                measuredHeight: $measuredHeight,
                accessibilityLabel: accessibilityLabel,
                isEditable: isEditable,
                onSubmit: onSubmit)
                .frame(height: min(max(measuredHeight, Self.minHeight), Self.maxHeight))
        }
    }
}

private struct ChatTextViewRepresentable: NSViewRepresentable {
    @Binding var text: String
    @Binding var measuredHeight: CGFloat
    let accessibilityLabel: String
    let isEditable: Bool
    let onSubmit: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder

        let textView = SubmittingTextView()
        textView.delegate = context.coordinator
        textView.onSubmit = { context.coordinator.submit() }
        textView.isRichText = false
        textView.importsGraphics = false
        textView.allowsUndo = true
        textView.drawsBackground = false
        textView.font = NSFont.systemFont(ofSize: 13)
        textView.textColor = NSColor.labelColor
        textView.insertionPointColor = NSColor.labelColor
        textView.textContainerInset = NSSize(width: 2, height: 8)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.widthTracksTextView = true
        textView.setAccessibilityLabel(accessibilityLabel)

        scrollView.documentView = textView
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let textView = scrollView.documentView as? SubmittingTextView else { return }
        textView.isEditable = isEditable
        textView.isSelectable = isEditable
        textView.setAccessibilityLabel(accessibilityLabel)
        if textView.string != text {
            textView.string = text
            // A programmatic replacement (send clearing the draft, a switch of
            // conversation) starts a fresh history: undo must not bring back
            // a prompt that was already sent, or another chat's draft.
            context.coordinator.undoManager.removeAllActions()
            context.coordinator.recalculateHeight(textView)
        }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: ChatTextViewRepresentable
        /// The composer's own undo history (`undoManager(for:)`), so it can be
        /// cleared without touching the window's shared manager.
        let undoManager = UndoManager()

        init(_ parent: ChatTextViewRepresentable) {
            self.parent = parent
        }

        func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? NSTextView else { return }
            if parent.text != textView.string {
                parent.text = textView.string
            }
            recalculateHeight(textView)
        }

        func submit() {
            parent.onSubmit()
        }

        func undoManager(for view: NSTextView) -> UndoManager? {
            undoManager
        }

        func recalculateHeight(_ textView: NSTextView) {
            guard let layoutManager = textView.layoutManager,
                  let textContainer = textView.textContainer
            else { return }
            layoutManager.ensureLayout(for: textContainer)
            let used = layoutManager.usedRect(for: textContainer).height
            let target = ceil(used + textView.textContainerInset.height * 2 + 4)
            let clamped = min(max(target, ChatGrowingTextView.minHeight), ChatGrowingTextView.maxHeight)
            if abs(parent.measuredHeight - clamped) > 0.5 {
                GlassWindowFrame.onNextTurn { [weak self] in
                    self?.parent.measuredHeight = clamped
                }
            }
        }
    }
}

private final class SubmittingTextView: NSTextView {
    var onSubmit: (@MainActor () -> Void)?

    override func keyDown(with event: NSEvent) {
        let isReturn = event.keyCode == 36 || event.keyCode == 76
        let hasShift = event.modifierFlags.contains(.shift)
        if isReturn && !hasShift && !hasMarkedText() {
            onSubmit?()
            return
        }
        super.keyDown(with: event)
    }
}
