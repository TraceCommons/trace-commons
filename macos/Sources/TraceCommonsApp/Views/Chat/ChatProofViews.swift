import AppKit
import SwiftUI
import TCDesign
import TCShellCore

/// Draft copy for the proof seal's surfaces (fork; Ron, 2026-12-08, from the
/// Private Chat reference). To move into the core's copy table with the
/// rest of Chat's words once Ron has confirmed them.
enum ChatProofWords {
    static let modelVerified = "Model verified"
    static let checking = "Checking the model"
    static let gateway = "NEAR AI Gateway"
    static let enclave = "CPU enclave · Intel TDX"
    static let signing = "Signing key and model"
    static let notChecked = "Not checked"
    static let verify = "Verify on NEAR AI Cloud"
    static let verifyURL = URL(string: "https://cloud.near.ai/verify")
}

/// What a reply's proof label and tier say, for the seal, its pill and the
/// checklist. Never upgrades a proof: only a verified provider TEE is
/// `verified`, and a row is marked passed only for a check that ran.
struct ChatProof: Equatable {
    let label: DaemonData.ProofLabel
    let tier: String?

    init(label: DaemonData.ProofLabel, tier: String?) {
        self.label = label
        self.tier = tier
    }

    init(message: DaemonData.ChatMessage) {
        self.init(
            label: message.receiptSummary?.proofLabel ?? .unrecorded,
            tier: message.receiptSummary?.tier ?? message.tier)
    }

    private var isTEE: Bool { tier == "near_ai" || tier == "external" }

    var seal: GlassProofSeal.Status {
        switch label {
        case .verified: isTEE ? .verified : .gatewayOnly
        case .gatewayOnly: .gatewayOnly
        case .pending: .checking
        case .failed: .failed
        case .unattested, .unavailable, .unrecorded, .outside: .none
        }
    }

    /// The proof word on a reply's pill: the core's truthful label.
    var word: String { ChatTierTone.pillLabel(tier: tier, proof: label) }

    /// The words on the header's pill and at the head of the popover and
    /// the drawer.
    var title: String {
        switch seal {
        case .verified: ChatProofWords.modelVerified
        case .checking: ChatProofWords.checking
        case .gatewayOnly, .failed, .none: word
        }
    }

    var summary: String {
        switch seal {
        case .verified: ChatWords.receiptVerifiedSummary
        case .gatewayOnly: ChatWords.receiptGatewayOnlySummary
        case .checking: ChatWords.receiptPendingSummary
        case .failed, .none: ChatWords.receiptUnverifiedSummary
        }
    }

    struct Check: Identifiable {
        let name: String
        let status: GlassProofSeal.Status
        var id: String { name }
    }

    /// The checks behind the seal. Empty where the label does not say which
    /// checks ran (a failed or unrecorded proof).
    var checks: [Check] {
        let rest: GlassProofSeal.Status
        let gateway: GlassProofSeal.Status
        switch seal {
        case .verified: (gateway, rest) = (.verified, .verified)
        case .gatewayOnly: (gateway, rest) = (.verified, .none)
        case .checking: (gateway, rest) = (.checking, .checking)
        case .failed, .none: return []
        }
        return [
            Check(name: ChatProofWords.gateway, status: gateway),
            Check(name: ChatProofWords.enclave, status: rest),
            Check(name: ChatProofWords.signing, status: rest),
        ]
    }
}

/// A reply's proof pill: the seal and the proof word.
struct ChatProofTag: View {
    let proof: ChatProof
    /// The header's pill reads the title ("Model verified").
    var showsTitle = false

    var body: some View {
        if proof.label == .outside {
            // An outside call has no proof to seal; it keeps its red tag.
            GlassTag(proof.word, tone: .outside)
        } else {
            GlassProofTag(showsTitle ? proof.title : proof.word, status: proof.seal, isProminent: showsTitle)
        }
    }
}

/// The seal at a drawer's size, the proof's title and its one-line summary.
struct ChatProofHeader: View {
    let proof: ChatProof

    var body: some View {
        HStack(alignment: .top, spacing: GlassTokens.Space.s6) {
            GlassProofSeal(proof.seal, size: GlassTokens.Size.proofSealLarge, isDetailed: true)
            VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
                Text(proof.title)
                    .glassType(GlassTokens.TypeScale.title)
                    .foregroundStyle(GlassColor.textPrimary)
                    .accessibilityAddTraits(.isHeader)
                Text(proof.summary)
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// The checks behind the seal, each with its own mark and word.
struct ChatProofChecklist: View {
    let proof: ChatProof

    var body: some View {
        let checks = proof.checks
        if !checks.isEmpty {
            GlassCard(quiet: true) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s4) {
                    ForEach(checks) { check in
                        HStack(spacing: GlassTokens.Space.s4) {
                            GlassProofSeal(check.status, size: GlassTokens.Size.glyph)
                            Text(check.name)
                                .glassType(GlassTokens.TypeScale.label)
                                .foregroundStyle(GlassColor.textPrimary)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: GlassTokens.Space.s2)
                            Text(Self.word(check.status))
                                .glassType(GlassTokens.TypeScale.caption)
                                .foregroundStyle(GlassColor.textTertiary)
                                .lineLimit(1)
                                .layoutPriority(1)
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
            }
        }
    }

    private static func word(_ status: GlassProofSeal.Status) -> String {
        switch status {
        case .verified: InferenceWords.proof(.verified)
        case .checking: InferenceWords.proof(.pending)
        case .failed: InferenceWords.proof(.failed)
        case .gatewayOnly: InferenceWords.proof(.gatewayOnly)
        case .none: ChatProofWords.notChecked
        }
    }
}

/// The link to the public verifier.
struct ChatProofVerifyLink: View {
    var body: some View {
        if let url = ChatProofWords.verifyURL {
            Button(ChatProofWords.verify) { NSWorkspace.shared.open(url) }
                .buttonStyle(GlassButtonStyle(.link))
        }
    }
}

/// The header's proof pill and the popover it opens: the seal, the checks
/// and the way into the receipt (Private Chat reference).
struct ChatProofPill: View {
    let proof: ChatProof
    let modelId: String
    let isReceiptOpen: Bool
    let onInspectReceipt: () -> Void

    @State private var isOpen = false

    var body: some View {
        Button { isOpen.toggle() } label: {
            ChatProofTag(proof: proof, showsTitle: true)
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityLabel(ChatWords.inspectReceiptLabel(proof: proof.title, model: modelId))
        .accessibilityAddTraits(isReceiptOpen ? .isSelected : [])
        .popover(isPresented: $isOpen, arrowEdge: .bottom) {
            GlassPopover(onDismiss: { isOpen = false }) {
                VStack(alignment: .leading, spacing: GlassTokens.Space.s6) {
                    ChatProofHeader(proof: proof)
                    ChatProofChecklist(proof: proof)
                    HStack(spacing: GlassTokens.Space.s4) {
                        ChatProofVerifyLink()
                        Spacer(minLength: GlassTokens.Space.s2)
                        Button(ChatWords.receiptTitle) {
                            isOpen = false
                            onInspectReceipt()
                        }
                        .buttonStyle(GlassButtonStyle(.glass, size: .inline))
                    }
                }
                .frame(width: GlassTokens.Size.inspectorWidth)
            }
        }
    }
}
