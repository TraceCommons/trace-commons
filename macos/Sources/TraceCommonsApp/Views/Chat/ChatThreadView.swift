import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Centered 720pt conversation transcript with user bubbles, structured
/// assistant Markdown + per-block copyable code blocks, and clickable
/// per-turn attestation proof pills.
struct ChatThreadView: View {
    let messages: [DaemonData.ChatMessage]
    let isStreaming: Bool
    let inspectedMessageId: String?
    var runningToolCalls: [DaemonData.ChatToolCallStarted] = []
    var pendingApprovals: [DaemonData.ChatToolApprovalRequest] = []
    let onRegenerate: (String) -> Void
    let onInspectReceipt: (String) -> Void
    var versions: [DaemonData.ChatMessageVersion] = []
    var canSelectVersion = false
    var onSelectVersion: (String, Int) -> Void = { _, _ in }
    var onResolveToolCall: (String, DaemonData.ChatToolDecision) -> Void = { _, _ in }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var follow = ChatScrollFollow()
    @Namespace private var transcript

    var body: some View {
        ScrollViewReader { proxy in
            GeometryReader { viewport in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: GlassTokens.Space.s7) {
                        ForEach(messages) { message in
                            if message.role == "user" {
                                ChatUserTurnRow(message: message)
                                    .id(message.id)
                            } else if message.role == "tool" {
                                ChatToolCallLine(message: message)
                                    .id(message.id)
                            } else if message.content.isEmpty,
                                      let calls = message.toolCalls,
                                      !calls.isEmpty,
                                      message.status == .complete
                            {
                                // A regenerated part that starts with a tool
                                // call draws no reply here, only its versions.
                                if let control = versionControl(message.id) {
                                    control.id(message.id)
                                }
                            } else {
                                ChatAssistantTurnRow(
                                    message: message,
                                    isStreaming: isStreaming,
                                    isInspected: inspectedMessageId == message.id,
                                    onRegenerate: { onRegenerate(message.id) },
                                    onInspectReceipt: { onInspectReceipt(message.id) },
                                    versionControl: versionControl(message.id))
                                    .id(message.id)
                            }
                        }
                        ForEach(runningToolCalls) { call in
                            ChatRunningToolLine(call: call)
                                .id("running-\(call.callId)")
                        }
                        ForEach(pendingApprovals) { req in
                            ChatToolApprovalCard(request: req) { decision in
                                onResolveToolCall(req.callId, decision)
                            }
                            .id("approval-\(req.callId)")
                        }
                        Color.clear
                            .frame(height: GlassTokens.Space.s4)
                            .id("chat-thread-bottom")
                    }
                    .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth, alignment: .leading)
                    .frame(maxWidth: .infinity)
                    .padding(.horizontal, GlassTokens.Space.s8)
                    .padding(.vertical, GlassTokens.Space.s7)
                    .background {
                        GeometryReader { content in
                            Color.clear.preference(
                                key: ChatTranscriptFrame.self,
                                value: content.frame(in: .named(transcript)))
                        }
                    }
                }
                .coordinateSpace(name: transcript)
                .defaultScrollAnchor(follow.isFollowing ? .bottom : nil)
                .onPreferenceChange(ChatTranscriptFrame.self) { frame in
                    guard let frame else { return }
                    follow.update(frame: frame, viewportHeight: viewport.size.height)
                }
                .overlay(alignment: .bottomTrailing) {
                    if !follow.isFollowing, !ChatWords.jumpToLatest.isEmpty {
                        GlassRoundButton(ChatWords.jumpToLatest, systemImage: "arrow.down", small: true) {
                            follow = ChatScrollFollow()
                            scrollToBottom(proxy)
                        }
                        // It floats over the conversation, so it keeps its
                        // container where the window's other buttons have none.
                        .environment(\.glassBareControls, false)
                        .padding(GlassTokens.Space.s4)
                    }
                }
            }
            .onChange(of: messages.count) { _, _ in
                if follow.isFollowing { scrollToBottom(proxy) }
            }
            .onChange(of: messages.last?.content.count ?? 0) { _, _ in
                if follow.isFollowing {
                    proxy.scrollTo("chat-thread-bottom", anchor: .bottom)
                }
            }
        }
    }

    private func versionControl(_ messageId: String) -> ChatVersionControl? {
        versions.first { $0.messageId == messageId }.map { version in
            ChatVersionControl(version: version, enabled: canSelectVersion) { index in
                onSelectVersion(messageId, index)
            }
        }
    }

    private func scrollToBottom(_ proxy: ScrollViewProxy) {
        if reduceMotion {
            proxy.scrollTo("chat-thread-bottom", anchor: .bottom)
        } else {
            withAnimation(GlassMotion.fast(reduceMotion)) {
                proxy.scrollTo("chat-thread-bottom", anchor: .bottom)
            }
        }
    }
}

private struct ChatTranscriptFrame: PreferenceKey {
    static let defaultValue: CGRect? = nil

    static func reduce(value: inout CGRect?, nextValue: () -> CGRect?) {
        value = nextValue() ?? value
    }
}

struct ChatScrollFollow {
    private(set) var isFollowing = true
    private var previousFrame: CGRect?
    private var previousViewportHeight: CGFloat?

    mutating func update(frame: CGRect, viewportHeight: CGFloat) {
        defer {
            previousFrame = frame
            previousViewportHeight = viewportHeight
        }
        guard let previousFrame, previousFrame.size == frame.size,
              previousViewportHeight == viewportHeight else { return }
        let topChange = frame.minY - previousFrame.minY
        let nearBottom = frame.maxY - viewportHeight <= 32
        if topChange > 0, !nearBottom {
            isFollowing = false
        } else if topChange < 0, nearBottom {
            isFollowing = true
        }
    }
}

private struct ChatUserTurnRow: View {
    let message: DaemonData.ChatMessage

    var body: some View {
        HStack {
            Spacer(minLength: 64)
            GlassCard(quiet: true) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                    if !message.attachments.isEmpty {
                        HStack(spacing: GlassTokens.Space.s2) {
                            ForEach(message.attachments) { item in
                                GlassChip(item.displayName)
                            }
                        }
                    }
                    if !message.content.isEmpty {
                        Text(verbatim: message.content)
                            .glassType(GlassTokens.TypeScale.body)
                            .foregroundStyle(GlassColor.textPrimary)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: GlassTokens.Size.chatColumnMaxWidth * 0.78, alignment: .trailing)
        }
    }
}

/// "2 of 3" between a previous and a next button: which version of a
/// regenerated reply, and of all that followed it, is showing.
private struct ChatVersionControl: View {
    let version: DaemonData.ChatMessageVersion
    let enabled: Bool
    let onSelect: (Int) -> Void

    var body: some View {
        HStack(spacing: GlassTokens.Space.s1) {
            step("chevron.left", ChatWords.versionPrevious, to: version.index - 1)
            Text(verbatim: ChatWords.versionPositionText(index: version.index, count: version.count))
                .glassType(GlassTokens.TypeScale.caption)
                .foregroundStyle(GlassColor.textTertiary)
                .monospacedDigit()
            step("chevron.right", ChatWords.versionNext, to: version.index + 1)
        }
    }

    private func step(_ systemImage: String, _ label: String, to index: Int) -> some View {
        Button { onSelect(index) } label: {
            Image(systemName: systemImage)
                .glassGlyph(10, weight: .medium)
                .foregroundStyle(GlassColor.textTertiary)
                .padding(GlassTokens.Space.s1)
                .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        .disabled(!enabled || index < 1 || index > version.count)
        .accessibilityLabel(label)
        .help(label)
    }
}

private struct ChatAssistantTurnRow: View {
    let message: DaemonData.ChatMessage
    let isStreaming: Bool
    let isInspected: Bool
    let onRegenerate: () -> Void
    let onInspectReceipt: () -> Void
    let versionControl: ChatVersionControl?

    @State private var copiedResponse = false

    private var proofLabel: DaemonData.ProofLabel {
        message.receiptSummary?.proofLabel ?? .unrecorded
    }

    private var effectiveTier: String {
        message.receiptSummary?.tier ?? message.tier ?? "unknown"
    }

    private var effectiveModelId: String {
        message.receiptSummary?.modelId ?? message.modelId ?? ""
    }

    private var pillLabel: String {
        ChatTierTone.pillLabel(tier: effectiveTier, proof: proofLabel)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            if !message.content.isEmpty {
                ChatMarkdownView(markdown: message.content)
            }

            switch message.status {
            case .streaming:
                HStack(spacing: GlassTokens.Space.s3) {
                    // The Chat app and the rail's mini chat think with the
                    // N (Private Chat reference); the Gateway keeps its
                    // spinner.
                    if AppRole.current == .gateway {
                        GlassSpinner()
                    } else {
                        GlassThinkingMark()
                    }
                    Text(ChatWords.statusStreaming)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textTertiary)
                }
            case .cancelled:
                Text(ChatWords.statusCancelled)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
            case .error:
                Text(ChatWords.errorMessage(for: message.errorLabel))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassTokens.Color.statusOutsideText.color)
                    .fixedSize(horizontal: false, vertical: true)
            case .complete:
                EmptyView()
            }

            if message.status != .streaming {
                turnFooter
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var turnFooter: some View {
        HStack(spacing: GlassTokens.Space.s3) {
            if !message.content.isEmpty {
                Button {
                    copyToPasteboard(message.content)
                    copiedResponse = true
                    Task {
                        try? await Task.sleep(for: .seconds(1.5))
                        copiedResponse = false
                    }
                } label: {
                    HStack(spacing: GlassTokens.Space.s1) {
                        Image(systemName: copiedResponse ? "checkmark" : "doc.on.doc")
                            .glassGlyph(10, weight: .medium)
                            .accessibilityHidden(true)
                        Text(copiedResponse ? ChatWords.copied : ChatWords.copy)
                            .glassType(GlassTokens.TypeScale.caption)
                    }
                    .foregroundStyle(GlassColor.textTertiary)
                }
                .buttonStyle(GlassPressStyle())
                .accessibilityLabel(ChatWords.copyResponseAccessibility)
            }

            Button(action: onRegenerate) {
                HStack(spacing: GlassTokens.Space.s1) {
                    Image(systemName: "arrow.clockwise")
                        .glassGlyph(10, weight: .medium)
                        .accessibilityHidden(true)
                    Text(ChatWords.regenerate)
                        .glassType(GlassTokens.TypeScale.caption)
                }
                .foregroundStyle(GlassColor.textTertiary)
            }
            .buttonStyle(GlassPressStyle())
            .disabled(isStreaming)
            .accessibilityLabel(ChatWords.regenerateAccessibility)

            versionControl

            if !effectiveModelId.isEmpty {
                Text(verbatim: effectiveModelId)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer(minLength: GlassTokens.Space.s3)

            if message.receiptSummary != nil || message.status == .complete {
                Button(action: onInspectReceipt) {
                    ChatProofTag(proof: ChatProof(label: proofLabel, tier: effectiveTier))
                }
                .buttonStyle(GlassPressStyle())
                .accessibilityLabel(
                    ChatWords.inspectReceiptLabel(proof: pillLabel, model: effectiveModelId))
                .accessibilityAddTraits(isInspected ? .isSelected : [])
            }
        }
    }

    private func copyToPasteboard(_ text: String) {
        let board = NSPasteboard.general
        board.clearContents()
        board.setString(text, forType: .string)
    }
}

/// Deterministic Markdown renderer built on `TCShellCore.ChatMarkdownBlock`.
///
/// Renders prose with `AttributedString(markdown:)` (inline syntax preserving
/// whitespace; falls back to verbatim `Text`) and fenced code blocks on
/// `GlassTokens.Color.chartSurface` with per-block Copy.
struct ChatMarkdownView: View {
    let markdown: String

    var body: some View {
        let blocks = ChatMarkdownBlock.parse(markdown)
        VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { _, block in
                switch block {
                case .prose(let text):
                    proseView(text)
                case .codeBlock(let language, let code):
                    ChatCodeBlockView(language: language, code: code)
                }
            }
        }
    }

    @ViewBuilder
    private func proseView(_ text: String) -> some View {
        if let attributed = try? AttributedString(
            markdown: text,
            options: AttributedString.MarkdownParsingOptions(
                interpretedSyntax: .inlineOnlyPreservingWhitespace))
        {
            Text(attributed)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textPrimary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            Text(verbatim: text)
                .glassType(GlassTokens.TypeScale.body)
                .foregroundStyle(GlassColor.textPrimary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}

private struct ChatCodeBlockView: View {
    let language: String?
    let code: String
    @State private var copied = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: GlassTokens.Radius.cardQuiet, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: GlassTokens.Space.s3) {
                if let language, !language.isEmpty {
                    Text(verbatim: language)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textTertiary)
                }
                Spacer(minLength: GlassTokens.Space.s2)
                Button {
                    let board = NSPasteboard.general
                    board.clearContents()
                    board.setString(code, forType: .string)
                    copied = true
                    Task {
                        try? await Task.sleep(for: .seconds(1.5))
                        copied = false
                    }
                } label: {
                    HStack(spacing: GlassTokens.Space.s1) {
                        Image(systemName: copied ? "checkmark" : "doc.on.doc")
                            .glassGlyph(10, weight: .medium)
                            .accessibilityHidden(true)
                        Text(copied ? ChatWords.copied : ChatWords.copy)
                            .glassType(GlassTokens.TypeScale.caption)
                    }
                    .foregroundStyle(GlassColor.textSecondary)
                }
                .buttonStyle(GlassPressStyle())
                .accessibilityLabel(ChatWords.copyCodeLabel(language: language))
            }
            .padding(.horizontal, GlassTokens.Space.s5)
            .padding(.vertical, GlassTokens.Space.s3)

            GlassHairline(GlassTokens.Color.chartGrid.color)

            ScrollView(.horizontal, showsIndicators: false) {
                Text(verbatim: code)
                    .glassType(GlassTokens.TypeScale.mono)
                    .foregroundStyle(GlassColor.textPrimary)
                    .textSelection(.enabled)
                    .padding(GlassTokens.Space.s5)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(shape.fill(GlassTokens.Color.chartSurface.color))
        .clipShape(shape)
        .glassEdge(GlassTokens.Shadow.cardEdgeQuiet, in: shape)
    }
}

private struct ChatToolCallLine: View {
    let message: DaemonData.ChatMessage
    @State private var expanded = false

    private var toolName: String { message.tool?.name ?? "" }
    /// A tool message without tool metadata has no known outcome; "" never reads as success.
    private var outcome: String { message.tool?.outcome ?? "" }
    private var target: String? { message.tool?.target }

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            Button {
                withAnimation(GlassMotion.fast(GlassMotion.systemReducesMotion)) { expanded.toggle() }
            } label: {
                HStack(spacing: GlassTokens.Space.s2) {
                    Image(systemName: "chevron.right")
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                        .glassGlyph(9, weight: .semibold)
                        .foregroundStyle(GlassColor.textTertiary)
                        .accessibilityHidden(true)
                    Text(ChatWords.toolLineText(tool: toolName, outcome: outcome))
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textSecondary)
                    if let target, !target.isEmpty {
                        Text(verbatim: target)
                            .glassType(GlassTokens.TypeScale.mono)
                            .foregroundStyle(GlassColor.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer(minLength: GlassTokens.Space.s2)
                }
            }
            .buttonStyle(GlassPressStyle())

            if expanded, !message.content.isEmpty {
                ScrollView([.horizontal, .vertical]) {
                    Text(verbatim: message.content)
                        .glassType(GlassTokens.TypeScale.mono)
                        .foregroundStyle(GlassColor.textPrimary)
                        .textSelection(.enabled)
                        .padding(GlassTokens.Space.s3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 220)
                .background(
                    RoundedRectangle(cornerRadius: GlassTokens.Radius.cardQuiet, style: .continuous)
                        .fill(GlassTokens.Color.chartSurface.color)
                )
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct ChatRunningToolLine: View {
    let call: DaemonData.ChatToolCallStarted

    var body: some View {
        HStack(spacing: GlassTokens.Space.s2) {
            GlassSpinner()
            Text(ChatWords.toolLineText(tool: call.tool, outcome: nil))
                .glassType(GlassTokens.TypeScale.caption)
                .foregroundStyle(GlassColor.textSecondary)
            if let target = call.target, !target.isEmpty {
                Text(verbatim: target)
                    .glassType(GlassTokens.TypeScale.mono)
                    .foregroundStyle(GlassColor.textTertiary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            Spacer(minLength: GlassTokens.Space.s2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}
