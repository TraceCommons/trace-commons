import AppKit
import SwiftUI
import TCBridge
import TCDesign
import TCShellCore

/// Trailing 340pt slide-over drawer inspecting a single turn's TDX attestation
/// receipt (or gateway-only proof for Incognito models).
///
/// Never shows TDX quote or MRTD rows unless `proof == .verified` (`verifiedQuoteSha256`
/// / `verifiedMrtd`). Escape closes via `.onExitCommand`.
struct AttestationReceiptDrawer: View {
    let receipt: DaemonData.ChatReceipt?
    let fallbackSummary: DaemonData.ChatReceiptSummary?
    let isLoading: Bool
    let onClose: () -> Void
    let onOpenLedger: () -> Void
    var showsProofSeal: Bool = false

    private static let insightsCopy = TCInsights.copy() ?? [:]

    var body: some View {
        GlassPane(insets: GlassPaneInsets.inspector) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                HStack(spacing: GlassTokens.Space.s3) {
                    Text(ChatWords.receiptTitle)
                        .glassType(GlassTokens.TypeScale.title)
                        .foregroundStyle(GlassColor.textPrimary)
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: GlassTokens.Space.s2)
                    GlassRoundButton(
                        ChatWords.receiptCloseAccessibility,
                        systemImage: "xmark",
                        small: true,
                        action: onClose)
                }

                GlassHairline(GlassTokens.Color.rule.color)

                if isLoading {
                    VStack {
                        Spacer(minLength: GlassTokens.Space.s8)
                        SettingsAwaiting()
                        Spacer(minLength: GlassTokens.Space.s8)
                    }
                    .frame(maxWidth: .infinity)
                } else if let receipt {
                    ScrollView {
                        VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                            receiptHeader(
                                proof: receipt.proofLabel,
                                tier: receipt.tier,
                                isVerifiedTEE: receipt.isVerifiedTEE)

                            fieldRow(label: ChatWords.receiptFieldStatus, value: InferenceWords.proof(receipt.proofLabel))
                            fieldRow(label: ChatWords.receiptFieldModel, value: receipt.modelId, mono: true)
                            fieldRow(label: ChatWords.receiptFieldTier, value: ChatWords.tierBadge(for: receipt.tier))

                            if let quote = receipt.verifiedQuoteSha256, !quote.isEmpty {
                                CopyableHashRow(
                                    label: ChatWords.receiptFieldQuoteHash,
                                    value: quote,
                                    copyAccessibility: ChatWords.receiptCopyQuoteAccessibility)
                            }
                            if let mrtd = receipt.verifiedMrtd, !mrtd.isEmpty {
                                CopyableHashRow(
                                    label: ChatWords.receiptFieldMrtd,
                                    value: mrtd,
                                    copyAccessibility: ChatWords.receiptCopyMrtdAccessibility)
                            }
                            if let reqHash = receipt.requestSha256, !reqHash.isEmpty {
                                CopyableHashRow(
                                    label: ChatWords.receiptFieldPromptHash,
                                    value: reqHash,
                                    copyAccessibility: ChatWords.receiptCopyPromptHashAccessibility)
                            }
                            if let resHash = receipt.responseSha256, !resHash.isEmpty {
                                CopyableHashRow(
                                    label: ChatWords.receiptFieldResponseHash,
                                    value: resHash,
                                    copyAccessibility: ChatWords.receiptCopyResponseHashAccessibility)
                            }

                            fieldRow(
                                label: ChatWords.receiptFieldUsage,
                                value: usageLine(
                                    inputTokens: receipt.inputTokens,
                                    outputTokens: receipt.outputTokens,
                                    pricedMicros: receipt.pricedMicros),
                                mono: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .scrollIndicators(.never)
                } else if let summary = fallbackSummary {
                    ScrollView {
                        VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                            receiptHeader(
                                proof: summary.proofLabel,
                                tier: summary.tier,
                                isVerifiedTEE: summary.isVerifiedTEE)
                            fieldRow(label: ChatWords.receiptFieldStatus, value: InferenceWords.proof(summary.proofLabel))
                            fieldRow(label: ChatWords.receiptFieldModel, value: summary.modelId, mono: true)
                            fieldRow(label: ChatWords.receiptFieldTier, value: ChatWords.tierBadge(for: summary.tier))
                            fieldRow(
                                label: ChatWords.receiptFieldUsage,
                                value: usageLine(
                                    inputTokens: summary.inputTokens,
                                    outputTokens: summary.outputTokens,
                                    pricedMicros: summary.pricedMicros),
                                mono: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .scrollIndicators(.never)
                } else {
                    Text(ChatWords.receiptUnverifiedSummary)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(GlassColor.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                }

                GlassHairline(GlassTokens.Color.rule.color)

                if showsProofSeal {
                    ChatProofVerifyLink()
                }

                Button(action: onOpenLedger) {
                    HStack(spacing: GlassTokens.Space.s2) {
                        Text(ChatWords.receiptOpenLedger)
                            .lineLimit(1)
                        Image(systemName: "arrow.up.right")
                            .glassGlyph(10, weight: .semibold)
                            .accessibilityHidden(true)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                .accessibilityLabel(ChatWords.receiptOpenLedgerAccessibility)
            }
        }
        .frame(width: GlassTokens.Size.chatReceiptDrawerWidth)
        .onExitCommand(perform: onClose)
    }

    /// The seal, what it says and the checks behind it (fork; Ron,
    /// 2026-12-08, Private Chat reference) when `chat_proof_seal` is on,
    /// or the upstream tag + summary while off.
    @ViewBuilder
    private func receiptHeader(proof: DaemonData.ProofLabel, tier: String, isVerifiedTEE: Bool) -> some View {
        if showsProofSeal {
            let state = ChatProof(label: proof, tier: tier)
            VStack(alignment: .leading, spacing: GlassTokens.Space.s5) {
                ChatProofHeader(proof: state)
                if proof == .gatewayOnly || tier == "incognito" {
                    GlassTag(ChatWords.receiptNoProviderTee, tone: .ask)
                }
                ChatProofChecklist(proof: state)
            }
        } else {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
                HStack(spacing: GlassTokens.Space.s2) {
                    GlassTag(
                        InferenceWords.proof(proof),
                        tone: ChatTierTone.tagTone(tier: tier, proof: proof))
                    if proof == .gatewayOnly || tier == "incognito" {
                        GlassTag(ChatWords.receiptNoProviderTee, tone: .ask)
                    }
                }
                Text(summaryText(proof: proof, isVerifiedTEE: isVerifiedTEE))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func summaryText(proof: DaemonData.ProofLabel, isVerifiedTEE: Bool) -> String {
        if isVerifiedTEE {
            return ChatWords.receiptVerifiedSummary
        }
        switch proof {
        case .gatewayOnly: return ChatWords.receiptGatewayOnlySummary
        case .pending: return ChatWords.receiptPendingSummary
        case .verified, .unattested, .unavailable, .failed, .outside, .unrecorded:
            return ChatWords.receiptUnverifiedSummary
        }
    }

    private func fieldRow(label: String, value: String, mono: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
            Text(label)
                .glassType(GlassTokens.TypeScale.eyebrow)
                .foregroundStyle(GlassColor.textTertiary)
            Text(verbatim: value)
                .glassType(mono ? GlassTokens.TypeScale.mono : GlassTokens.TypeScale.label)
                .foregroundStyle(GlassColor.textPrimary)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func usageLine(inputTokens: Int64?, outputTokens: Int64?, pricedMicros: Int64?) -> String {
        let inputLabel = InsightsOverviewWords.text("metric_input_tokens", Self.insightsCopy)
        let outputLabel = InsightsOverviewWords.text("metric_output_tokens", Self.insightsCopy)
        let inputFigure = inputTokens.flatMap { $0 >= 0 ? UInt64($0) : nil }
            .map { InsightsOverviewWords.figure($0, copy: Self.insightsCopy) } ?? ChatWords.unknownValue
        let outputFigure = outputTokens.flatMap { $0 >= 0 ? UInt64($0) : nil }
            .map { InsightsOverviewWords.figure($0, copy: Self.insightsCopy) } ?? ChatWords.unknownValue
        let cost = pricedMicros.map { micros in
            (Double(micros) / 1_000_000).formatted(.currency(code: "USD").precision(.fractionLength(2 ... 4)))
        } ?? ChatWords.unknownValue
        var parts: [String] = []
        if !inputLabel.isEmpty {
            parts.append("\(inputLabel) \(inputFigure)")
        } else {
            parts.append(inputFigure)
        }
        if !outputLabel.isEmpty {
            parts.append("\(outputLabel) \(outputFigure)")
        } else {
            parts.append(outputFigure)
        }
        parts.append(cost)
        return parts.joined(separator: " · ")
    }
}

private struct CopyableHashRow: View {
    let label: String
    let value: String
    let copyAccessibility: String

    @State private var copied = false

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
            HStack(spacing: GlassTokens.Space.s2) {
                Text(label)
                    .glassType(GlassTokens.TypeScale.eyebrow)
                    .foregroundStyle(GlassColor.textTertiary)
                Spacer(minLength: GlassTokens.Space.s2)
                Button {
                    let board = NSPasteboard.general
                    board.clearContents()
                    board.setString(value, forType: .string)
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
                .accessibilityLabel(copyAccessibility)
            }
            Text(verbatim: value)
                .glassType(GlassTokens.TypeScale.mono)
                .foregroundStyle(GlassColor.textPrimary)
                .lineLimit(2)
                .truncationMode(.middle)
                .textSelection(.enabled)
        }
    }
}
