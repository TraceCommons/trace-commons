import Foundation

// MARK: - Gateway Chat wire models (§2.3 & §3.2)

extension DaemonData {
    /// A single model returned by `chat_list_models` (`managed::models::ChatModel`).
    public struct ChatModel: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String?
        /// Wire privacy tier (`"near_ai"`, `"external"`, `"incognito"`, `"unknown"`).
        public let tier: String?
        public let contextLength: Int64?
        public let maxOutputLength: Int64?

        public init(
            id: String,
            name: String? = nil,
            tier: String? = nil,
            contextLength: Int64? = nil,
            maxOutputLength: Int64? = nil
        ) {
            self.id = id
            self.name = name
            self.tier = tier
            self.contextLength = contextLength
            self.maxOutputLength = maxOutputLength
        }

        public enum CodingKeys: String, CodingKey {
            case id, name, tier
            case contextLength = "context_length"
            case maxOutputLength = "max_output_length"
        }

        /// Display name provided by NEAR AI, or the canonical model id when absent.
        public var displayName: String {
            guard let name, !name.isEmpty else { return id }
            return name
        }

        /// Wire tier string, failing closed to `"unknown"` when absent.
        public var tierLabel: String {
            tier ?? "unknown"
        }
    }

    /// `chat_list_models` response payload.
    public struct ChatModelCatalog: Codable, Equatable, Sendable {
        public let models: [ChatModel]
        public let defaultModelId: String?
        public let tierOrder: [String]
        public let favorites: [String]
        /// Latest verification time for deployment evidence present in the daemon cache.
        public let deploymentVerifiedAtUnix: [String: UInt64]

        public init(
            models: [ChatModel],
            defaultModelId: String?,
            tierOrder: [String],
            favorites: [String] = [],
            deploymentVerifiedAtUnix: [String: UInt64] = [:]
        ) {
            self.models = models
            self.defaultModelId = defaultModelId
            self.tierOrder = tierOrder
            self.favorites = favorites
            self.deploymentVerifiedAtUnix = deploymentVerifiedAtUnix
        }

        public enum CodingKeys: String, CodingKey {
            case models
            case defaultModelId = "default"
            case tierOrder = "tier_order"
            case favorites
            case deploymentVerifiedAtUnix = "deployment_verified_at_unix"
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            models = try container.decode([ChatModel].self, forKey: .models)
            defaultModelId = try container.decodeIfPresent(String.self, forKey: .defaultModelId)
            tierOrder = try container.decodeIfPresent([String].self, forKey: .tierOrder) ?? []
            favorites = try container.decodeIfPresent([String].self, forKey: .favorites) ?? []
            deploymentVerifiedAtUnix = try container.decodeIfPresent(
                [String: UInt64].self, forKey: .deploymentVerifiedAtUnix) ?? [:]
        }
    }

    /// Lifecycle state of a single chat message (`daemon::chat::ChatMessageStatus`).
    public enum ChatMessageStatus: String, Codable, Equatable, Sendable, CaseIterable {
        case streaming
        case complete
        case cancelled
        case error
    }

    /// Summary of a persisted or in-memory temporary thread (`daemon::chat::ChatThreadSummary`).
    public struct ChatThreadSummary: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public var title: String
        public var modelId: String
        public var tier: String
        public var pinned: Bool
        public var collectTrace: Bool
        public let temporary: Bool
        public var messageCount: Int
        public let createdAt: Date
        public var updatedAt: Date
        public var lastProof: String?
        public var enabledTools: [String]

        public init(
            id: String,
            title: String,
            modelId: String,
            tier: String,
            pinned: Bool = false,
            collectTrace: Bool = false,
            temporary: Bool = false,
            messageCount: Int = 0,
            createdAt: Date,
            updatedAt: Date,
            lastProof: String? = nil,
            enabledTools: [String] = []
        ) {
            self.id = id
            self.title = title
            self.modelId = modelId
            self.tier = tier
            self.pinned = pinned
            self.collectTrace = collectTrace
            self.temporary = temporary
            self.messageCount = messageCount
            self.createdAt = createdAt
            self.updatedAt = updatedAt
            self.lastProof = lastProof
            self.enabledTools = enabledTools
        }

        public enum CodingKeys: String, CodingKey {
            case id, title, tier, pinned, temporary
            case modelId = "model_id"
            case collectTrace = "collect_trace"
            case messageCount = "message_count"
            case createdAt = "created_at"
            case updatedAt = "updated_at"
            case lastProof = "last_proof"
            case enabledTools = "enabled_tools"
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            id = try container.decode(String.self, forKey: .id)
            title = try container.decode(String.self, forKey: .title)
            modelId = try container.decode(String.self, forKey: .modelId)
            tier = try container.decode(String.self, forKey: .tier)
            pinned = try container.decode(Bool.self, forKey: .pinned)
            collectTrace = try container.decode(Bool.self, forKey: .collectTrace)
            temporary = try container.decode(Bool.self, forKey: .temporary)
            messageCount = try container.decode(Int.self, forKey: .messageCount)
            createdAt = try container.decode(Date.self, forKey: .createdAt)
            updatedAt = try container.decode(Date.self, forKey: .updatedAt)
            lastProof = try container.decodeIfPresent(String.self, forKey: .lastProof)
            enabledTools = try container.decodeIfPresent([String].self, forKey: .enabledTools) ?? []
        }

        public var lastProofLabel: ProofLabel? {
            lastProof.map { ProofLabel(rawValue: $0) ?? .unrecorded }
        }
    }

    /// `chat_list_threads` response payload.
    public struct ChatThreadList: Codable, Equatable, Sendable {
        public let threads: [ChatThreadSummary]
        public let nextCursor: String?

        public init(threads: [ChatThreadSummary], nextCursor: String? = nil) {
            self.threads = threads
            self.nextCursor = nextCursor
        }

        public enum CodingKeys: String, CodingKey {
            case threads
            case nextCursor = "next_cursor"
        }
    }

    /// Attachment metadata returned on a `ChatMessage` (`daemon::chat::ChatAttachmentView`).
    public struct ChatAttachment: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let displayName: String
        public let mediaType: String
        public let byteLen: Int64
        public let contentSha256: String?

        public init(
            id: String,
            displayName: String,
            mediaType: String,
            byteLen: Int64,
            contentSha256: String? = nil
        ) {
            self.id = id
            self.displayName = displayName
            self.mediaType = mediaType
            self.byteLen = byteLen
            self.contentSha256 = contentSha256
        }

        public enum CodingKeys: String, CodingKey {
            case id
            case displayName = "display_name"
            case mediaType = "media_type"
            case byteLen = "byte_len"
            case contentSha256 = "content_sha256"
        }
    }

    /// Outbound attachment specification sent with `chat_send_message`.
    public struct ChatAttachmentInput: Codable, Equatable, Sendable {
        public let displayName: String
        public let mediaType: String
        public let contentText: String?
        public let path: String?

        public init(
            displayName: String,
            mediaType: String,
            contentText: String? = nil,
            path: String? = nil
        ) {
            self.displayName = displayName
            self.mediaType = mediaType
            self.contentText = contentText
            self.path = path
        }

        public enum CodingKeys: String, CodingKey {
            case displayName = "display_name"
            case mediaType = "media_type"
            case contentText = "content_text"
            case path
        }

        func toJSONObject() -> [String: Any] {
            var object: [String: Any] = [
                "display_name": displayName,
                "media_type": mediaType,
            ]
            if let contentText { object["content_text"] = contentText }
            if let path { object["path"] = path }
            return object
        }
    }

    /// Compact receipt summary embedded on each assistant `ChatMessage`.
    public struct ChatReceiptSummary: Codable, Equatable, Sendable {
        public let proof: String
        public let modelId: String
        public let tier: String
        public let pricedMicros: Int64?
        public let inputTokens: Int64?
        public let outputTokens: Int64?

        public init(
            proof: String,
            modelId: String,
            tier: String,
            pricedMicros: Int64? = nil,
            inputTokens: Int64? = nil,
            outputTokens: Int64? = nil
        ) {
            self.proof = proof
            self.modelId = modelId
            self.tier = tier
            self.pricedMicros = pricedMicros
            self.inputTokens = inputTokens
            self.outputTokens = outputTokens
        }

        public enum CodingKeys: String, CodingKey {
            case proof, tier
            case modelId = "model_id"
            case pricedMicros = "priced_micros"
            case inputTokens = "input_tokens"
            case outputTokens = "output_tokens"
        }

        public var proofLabel: ProofLabel {
            ProofLabel(rawValue: proof) ?? .unrecorded
        }

        public var isVerifiedTEE: Bool {
            proofLabel == .verified && (tier == "near_ai" || tier == "external")
        }
    }

    /// A single user or assistant turn returned by `chat_get_thread`.
    public struct ChatMessage: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let seq: Int64
        public let role: String
        public var content: String
        public let modelId: String?
        public let tier: String?
        public var status: ChatMessageStatus
        public var errorLabel: String?
        public let createdAt: Date
        public let attachments: [ChatAttachment]
        public var receiptSummary: ChatReceiptSummary?
        public let turnId: String?
        public let toolCalls: [ChatToolCallView]?
        public let tool: ChatToolResultView?
        /// Set when the daemon cut `content` to fit one reply. `chatGetThread`
        /// reads the rest and clears both, so no screen sees a cut message.
        public var contentTruncated: Bool?
        public var contentTotalBytes: Int64?

        public init(
            id: String,
            seq: Int64,
            role: String,
            content: String,
            modelId: String? = nil,
            tier: String? = nil,
            status: ChatMessageStatus,
            errorLabel: String? = nil,
            createdAt: Date,
            attachments: [ChatAttachment] = [],
            receiptSummary: ChatReceiptSummary? = nil,
            turnId: String? = nil,
            toolCalls: [ChatToolCallView]? = nil,
            tool: ChatToolResultView? = nil
        ) {
            self.id = id
            self.seq = seq
            self.role = role
            self.content = content
            self.modelId = modelId
            self.tier = tier
            self.status = status
            self.errorLabel = errorLabel
            self.createdAt = createdAt
            self.attachments = attachments
            self.receiptSummary = receiptSummary
            self.turnId = turnId
            self.toolCalls = toolCalls
            self.tool = tool
        }

        public enum CodingKeys: String, CodingKey {
            case id, seq, role, content, tier, status, attachments, tool
            case modelId = "model_id"
            case errorLabel = "error_label"
            case createdAt = "created_at"
            case receiptSummary = "receipt_summary"
            case turnId = "turn_id"
            case toolCalls = "tool_calls"
            case contentTruncated = "content_truncated"
            case contentTotalBytes = "content_total_bytes"
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            id = try container.decode(String.self, forKey: .id)
            seq = try container.decode(Int64.self, forKey: .seq)
            role = try container.decode(String.self, forKey: .role)
            content = try container.decode(String.self, forKey: .content)
            modelId = try container.decodeIfPresent(String.self, forKey: .modelId)
            tier = try container.decodeIfPresent(String.self, forKey: .tier)
            status = try container.decode(ChatMessageStatus.self, forKey: .status)
            errorLabel = try container.decodeIfPresent(String.self, forKey: .errorLabel)
            createdAt = try container.decode(Date.self, forKey: .createdAt)
            attachments = try container.decodeIfPresent([ChatAttachment].self, forKey: .attachments) ?? []
            receiptSummary = try container.decodeIfPresent(ChatReceiptSummary.self, forKey: .receiptSummary)
            turnId = try container.decodeIfPresent(String.self, forKey: .turnId)
            toolCalls = try container.decodeIfPresent([ChatToolCallView].self, forKey: .toolCalls)
            tool = try container.decodeIfPresent(ChatToolResultView.self, forKey: .tool)
            contentTruncated = try container.decodeIfPresent(Bool.self, forKey: .contentTruncated)
            contentTotalBytes = try container.decodeIfPresent(Int64.self, forKey: .contentTotalBytes)
        }
    }

    /// Which version of a regenerated part of a thread is showing.
    public struct ChatMessageVersion: Codable, Equatable, Sendable {
        /// The first message of the regenerated part.
        public let messageId: String
        /// 1-based.
        public let index: Int
        public let count: Int

        public init(messageId: String, index: Int, count: Int) {
            self.messageId = messageId
            self.index = index
            self.count = count
        }

        public enum CodingKeys: String, CodingKey {
            case index, count
            case messageId = "message_id"
        }
    }

    /// `chat_get_thread` response payload.
    public struct ChatThread: Codable, Equatable, Sendable {
        public let thread: ChatThreadSummary
        public let messages: [ChatMessage]
        /// Regenerated parts with more than one version. Empty from an older core.
        public let versions: [ChatMessageVersion]
        /// Older messages the daemon left out to fit one reply; nil when whole.
        public let messagesOmitted: Int?

        public init(
            thread: ChatThreadSummary,
            messages: [ChatMessage],
            versions: [ChatMessageVersion] = [],
            messagesOmitted: Int? = nil
        ) {
            self.thread = thread
            self.messages = messages
            self.versions = versions
            self.messagesOmitted = messagesOmitted
        }

        public enum CodingKeys: String, CodingKey {
            case thread, messages, versions
            case messagesOmitted = "messages_omitted"
        }

        public init(from decoder: Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            thread = try container.decode(ChatThreadSummary.self, forKey: .thread)
            messages = try container.decode([ChatMessage].self, forKey: .messages)
            versions = try container.decodeIfPresent([ChatMessageVersion].self, forKey: .versions) ?? []
            messagesOmitted = try container.decodeIfPresent(Int.self, forKey: .messagesOmitted)
        }
    }

    /// One page of a long message's body (`chat_get_thread` with `message_id`).
    struct ChatMessagePage: Codable, Equatable, Sendable {
        let chunk: String
        let offset: Int
        let nextOffset: Int?
        let totalBytes: Int

        enum CodingKeys: String, CodingKey {
            case chunk, offset
            case nextOffset = "next_offset"
            case totalBytes = "total_bytes"
        }
    }

    /// `chat_select_version` response payload.
    public struct ChatVersionSelection: Codable, Equatable, Sendable {
        public let selected: Bool

        public init(selected: Bool) {
            self.selected = selected
        }
    }

    /// Wrapper returned by `chat_create_thread` and `chat_update_thread`.
    struct ChatThreadEnvelope: Codable, Equatable, Sendable {
        let thread: ChatThreadSummary
    }

    /// `chat_send_message` acknowledgement payload.
    public struct ChatSendAck: Codable, Equatable, Sendable {
        public let threadId: String
        public let userMessageId: String
        public let assistantMessageId: String
        public let streamId: String
        public let modelId: String
        public let tier: String

        public init(
            threadId: String,
            userMessageId: String,
            assistantMessageId: String,
            streamId: String,
            modelId: String,
            tier: String
        ) {
            self.threadId = threadId
            self.userMessageId = userMessageId
            self.assistantMessageId = assistantMessageId
            self.streamId = streamId
            self.modelId = modelId
            self.tier = tier
        }

        public enum CodingKeys: String, CodingKey {
            case tier
            case threadId = "thread_id"
            case userMessageId = "user_message_id"
            case assistantMessageId = "assistant_message_id"
            case streamId = "stream_id"
            case modelId = "model_id"
        }
    }

    /// `chat_cancel_stream` response payload.
    public struct ChatCancelResult: Codable, Equatable, Sendable {
        public let cancelled: Bool

        public init(cancelled: Bool) {
            self.cancelled = cancelled
        }
    }

    /// `chat_delete_thread` response payload.
    public struct ChatDeleteResult: Codable, Equatable, Sendable {
        public let deleted: Bool

        public init(deleted: Bool) {
            self.deleted = deleted
        }
    }

    /// Full attestation receipt returned by `chat_get_receipt`.
    public struct ChatReceipt: Codable, Equatable, Sendable {
        public let messageId: String
        public let chatId: String?
        public let ledgerRowId: Int64?
        public let modelId: String
        public let tier: String
        public let proof: String
        public let signatureKind: String?
        public let signingAlgo: String?
        public let signingAddress: String?
        public let quoteSha256: String?
        public let mrtd: String?
        public let requestSha256: String?
        public let responseSha256: String?
        public let inputTokens: Int64?
        public let outputTokens: Int64?
        public let pricedMicros: Int64?
        public let verifiedAt: Date?

        public init(
            messageId: String,
            chatId: String? = nil,
            ledgerRowId: Int64? = nil,
            modelId: String,
            tier: String,
            proof: String,
            signatureKind: String? = nil,
            signingAlgo: String? = nil,
            signingAddress: String? = nil,
            quoteSha256: String? = nil,
            mrtd: String? = nil,
            requestSha256: String? = nil,
            responseSha256: String? = nil,
            inputTokens: Int64? = nil,
            outputTokens: Int64? = nil,
            pricedMicros: Int64? = nil,
            verifiedAt: Date? = nil
        ) {
            self.messageId = messageId
            self.chatId = chatId
            self.ledgerRowId = ledgerRowId
            self.modelId = modelId
            self.tier = tier
            self.proof = proof
            self.signatureKind = signatureKind
            self.signingAlgo = signingAlgo
            self.signingAddress = signingAddress
            self.quoteSha256 = quoteSha256
            self.mrtd = mrtd
            self.requestSha256 = requestSha256
            self.responseSha256 = responseSha256
            self.inputTokens = inputTokens
            self.outputTokens = outputTokens
            self.pricedMicros = pricedMicros
            self.verifiedAt = verifiedAt
        }

        public enum CodingKeys: String, CodingKey {
            case tier, proof, mrtd
            case messageId = "message_id"
            case chatId = "chat_id"
            case ledgerRowId = "ledger_row_id"
            case modelId = "model_id"
            case signatureKind = "signature_kind"
            case signingAlgo = "signing_algo"
            case signingAddress = "signing_address"
            case quoteSha256 = "quote_sha256"
            case requestSha256 = "request_sha256"
            case responseSha256 = "response_sha256"
            case inputTokens = "input_tokens"
            case outputTokens = "output_tokens"
            case pricedMicros = "priced_micros"
            case verifiedAt = "verified_at"
        }

        public var proofLabel: ProofLabel {
            ProofLabel(rawValue: proof) ?? .unrecorded
        }

        /// True only when the receipt carries a locally verified provider TEE quote.
        public var isVerifiedTEE: Bool {
            proofLabel == .verified && (tier == "near_ai" || tier == "external")
        }

        /// Fail-closed accessor: returns quote hash only when `proofLabel == .verified`.
        public var verifiedQuoteSha256: String? {
            proofLabel == .verified ? quoteSha256 : nil
        }

        /// Fail-closed accessor: returns MRTD only when `proofLabel == .verified`.
        public var verifiedMrtd: String? {
            proofLabel == .verified ? mrtd : nil
        }
    }

    /// `chat_get_receipt` response payload.
    public struct ChatReceiptLookup: Codable, Equatable, Sendable {
        public let found: Bool
        public let receipt: ChatReceipt?
        public let earlierRounds: [ChatReceipt]?

        public init(found: Bool, receipt: ChatReceipt?, earlierRounds: [ChatReceipt]? = nil) {
            self.found = found
            self.receipt = receipt
            self.earlierRounds = earlierRounds
        }

        public enum CodingKeys: String, CodingKey {
            case found, receipt
            case earlierRounds = "earlier_rounds"
        }
    }

    // MARK: Opt-in streaming & lifecycle event payloads

    /// `chat_stream_delta` event payload.
    public struct ChatStreamDelta: Codable, Equatable, Sendable {
        public let streamId: String
        public let threadId: String
        public let messageId: String
        public let seq: UInt64
        public let delta: String

        public init(streamId: String, threadId: String, messageId: String, seq: UInt64, delta: String) {
            self.streamId = streamId
            self.threadId = threadId
            self.messageId = messageId
            self.seq = seq
            self.delta = delta
        }

        public enum CodingKeys: String, CodingKey {
            case seq, delta
            case streamId = "stream_id"
            case threadId = "thread_id"
            case messageId = "message_id"
        }
    }

    /// `chat_stream_done` event payload.
    public struct ChatStreamDone: Codable, Equatable, Sendable {
        public let streamId: String
        public let threadId: String
        public let messageId: String
        public let status: ChatMessageStatus
        public let modelId: String
        public let tier: String
        public let proof: String
        public let inputTokens: Int64?
        public let outputTokens: Int64?
        public let pricedMicros: Int64?
        /// True when a regenerate did not complete and the earlier version is back.
        public let restored: Bool?

        public init(
            streamId: String,
            threadId: String,
            messageId: String,
            status: ChatMessageStatus,
            modelId: String,
            tier: String,
            proof: String,
            inputTokens: Int64? = nil,
            outputTokens: Int64? = nil,
            pricedMicros: Int64? = nil,
            restored: Bool? = nil
        ) {
            self.streamId = streamId
            self.threadId = threadId
            self.messageId = messageId
            self.status = status
            self.modelId = modelId
            self.tier = tier
            self.proof = proof
            self.inputTokens = inputTokens
            self.outputTokens = outputTokens
            self.pricedMicros = pricedMicros
            self.restored = restored
        }

        public enum CodingKeys: String, CodingKey {
            case status, tier, proof, restored
            case streamId = "stream_id"
            case threadId = "thread_id"
            case messageId = "message_id"
            case modelId = "model_id"
            case inputTokens = "input_tokens"
            case outputTokens = "output_tokens"
            case pricedMicros = "priced_micros"
        }

        public var proofLabel: ProofLabel {
            ProofLabel(rawValue: proof) ?? .unrecorded
        }
    }

    /// `chat_stream_error` event payload.
    public struct ChatStreamError: Codable, Equatable, Sendable {
        public let streamId: String
        public let threadId: String
        public let messageId: String
        public let errorLabel: String
        /// True when a regenerate failed and the earlier version is back.
        public let restored: Bool?

        public init(
            streamId: String, threadId: String, messageId: String, errorLabel: String, restored: Bool? = nil
        ) {
            self.streamId = streamId
            self.threadId = threadId
            self.messageId = messageId
            self.errorLabel = errorLabel
            self.restored = restored
        }

        public enum CodingKeys: String, CodingKey {
            case restored
            case streamId = "stream_id"
            case threadId = "thread_id"
            case messageId = "message_id"
            case errorLabel = "error_label"
        }
    }

    /// `chat_receipt_updated` event payload.
    public struct ChatReceiptUpdated: Codable, Equatable, Sendable {
        public let threadId: String
        public let messageId: String
        public let proof: String
        public let tier: String
        public let modelId: String
        public let ledgerRowId: Int64?
        public let quoteSha256: String?
        public let mrtd: String?

        public init(
            threadId: String,
            messageId: String,
            proof: String,
            tier: String,
            modelId: String,
            ledgerRowId: Int64? = nil,
            quoteSha256: String? = nil,
            mrtd: String? = nil
        ) {
            self.threadId = threadId
            self.messageId = messageId
            self.proof = proof
            self.tier = tier
            self.modelId = modelId
            self.ledgerRowId = ledgerRowId
            self.quoteSha256 = quoteSha256
            self.mrtd = mrtd
        }

        public enum CodingKeys: String, CodingKey {
            case proof, tier, mrtd
            case threadId = "thread_id"
            case messageId = "message_id"
            case modelId = "model_id"
            case ledgerRowId = "ledger_row_id"
            case quoteSha256 = "quote_sha256"
        }

        public var proofLabel: ProofLabel {
            ProofLabel(rawValue: proof) ?? .unrecorded
        }

        /// Fail-closed accessor: returns quote hash only when `proofLabel == .verified`.
        public var verifiedQuoteSha256: String? {
            proofLabel == .verified ? quoteSha256 : nil
        }

        /// Fail-closed accessor: returns MRTD only when `proofLabel == .verified`.
        public var verifiedMrtd: String? {
            proofLabel == .verified ? mrtd : nil
        }
    }

    /// `chat_threads_changed` event payload.
    public struct ChatThreadsChanged: Codable, Equatable, Sendable {
        public let threadId: String
        public let reason: String

        public init(threadId: String, reason: String) {
            self.threadId = threadId
            self.reason = reason
        }

        public enum CodingKeys: String, CodingKey {
            case reason
            case threadId = "thread_id"
        }
    }

    // MARK: Chat tools wire models

    /// Tool group wire identifier (`"files"`, `"web"`, `"github"`).
    public enum ChatToolGroup: String, Codable, Equatable, Sendable, CaseIterable, Identifiable {
        case files
        case web
        case github

        public var id: String { rawValue }
    }

    /// Single tool group status returned by `chat_list_tools`.
    public struct ChatToolGroupStatus: Codable, Equatable, Sendable, Identifiable {
        public let group: String
        public let enabled: Bool
        public let ready: Bool
        public let needs: String?
        public let tools: [String]

        public var id: String { group }

        public init(
            group: String,
            enabled: Bool,
            ready: Bool,
            needs: String? = nil,
            tools: [String] = []
        ) {
            self.group = group
            self.enabled = enabled
            self.ready = ready
            self.needs = needs
            self.tools = tools
        }
    }

    /// Short folder reference returned by `chat_list_tools` (no full host path).
    public struct ChatToolFolderRef: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let displayName: String

        public init(id: String, displayName: String) {
            self.id = id
            self.displayName = displayName
        }

        public enum CodingKeys: String, CodingKey {
            case id
            case displayName = "display_name"
        }
    }

    /// Full folder entry returned in `get_settings` (`chat_tool_folders`).
    public struct ChatToolFolder: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let displayName: String
        public let path: String

        public init(id: String, displayName: String, path: String) {
            self.id = id
            self.displayName = displayName
            self.path = path
        }

        public enum CodingKeys: String, CodingKey {
            case id, path
            case displayName = "display_name"
        }
    }

    /// `chat_list_tools` response payload.
    public struct ChatToolList: Codable, Equatable, Sendable {
        public let groups: [ChatToolGroupStatus]
        public let modelSupportsTools: Bool
        public let folders: [ChatToolFolderRef]

        public init(
            groups: [ChatToolGroupStatus],
            modelSupportsTools: Bool = true,
            folders: [ChatToolFolderRef] = []
        ) {
            self.groups = groups
            self.modelSupportsTools = modelSupportsTools
            self.folders = folders
        }

        public enum CodingKeys: String, CodingKey {
            case groups, folders
            case modelSupportsTools = "model_supports_tools"
        }
    }

    /// `chat_set_tool_enabled` response payload.
    public struct ChatToolSetEnabledResult: Codable, Equatable, Sendable {
        public let enabledTools: [String]

        public init(enabledTools: [String]) {
            self.enabledTools = enabledTools
        }

        public enum CodingKeys: String, CodingKey {
            case enabledTools = "enabled_tools"
        }
    }

    /// `chat_resolve_tool_call` response payload.
    public struct ChatToolResolveResult: Codable, Equatable, Sendable {
        public let resolved: Bool

        public init(resolved: Bool) {
            self.resolved = resolved
        }
    }

    /// `chat_set_tool_credential` response payload.
    public struct ChatToolCredentialResult: Codable, Equatable, Sendable {
        public let stored: Bool

        public init(stored: Bool) {
            self.stored = stored
        }
    }

    /// One tool call requested by an assistant message.
    public struct ChatToolCallView: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public let arguments: String

        public init(id: String, name: String, arguments: String) {
            self.id = id
            self.name = name
            self.arguments = arguments
        }
    }

    /// Tool metadata attached to a `role == "tool"` message.
    public struct ChatToolResultView: Codable, Equatable, Sendable {
        public let toolCallId: String
        public let name: String
        public let `class`: String
        public let target: String?
        public let outcome: String

        public init(
            toolCallId: String,
            name: String,
            class: String,
            target: String? = nil,
            outcome: String
        ) {
            self.toolCallId = toolCallId
            self.name = name
            self.class = `class`
            self.target = target
            self.outcome = outcome
        }

        public enum CodingKeys: String, CodingKey {
            case name, target, outcome
            case toolCallId = "tool_call_id"
            case `class`
        }
    }

    /// Decision sent to `chat_resolve_tool_call`.
    public enum ChatToolDecision: Equatable, Sendable {
        case allow
        case allowForChat
        case deny(feedback: String?)

        var wireValue: String {
            switch self {
            case .allow: return "allow"
            case .allowForChat: return "allow_for_chat"
            case .deny: return "deny"
            }
        }

        var feedback: String? {
            if case .deny(let fb) = self { return fb }
            return nil
        }
    }

    /// `chat_tool_call_started` event payload.
    public struct ChatToolCallStarted: Codable, Equatable, Sendable, Identifiable {
        public let streamId: String
        public let threadId: String
        public let messageId: String
        public let callId: String
        public let tool: String
        public let group: String
        public let `class`: String
        public let target: String?

        public var id: String { callId }

        public init(
            streamId: String,
            threadId: String,
            messageId: String,
            callId: String,
            tool: String,
            group: String,
            class: String,
            target: String? = nil
        ) {
            self.streamId = streamId
            self.threadId = threadId
            self.messageId = messageId
            self.callId = callId
            self.tool = tool
            self.group = group
            self.class = `class`
            self.target = target
        }

        public enum CodingKeys: String, CodingKey {
            case tool, group, target
            case `class`
            case streamId = "stream_id"
            case threadId = "thread_id"
            case messageId = "message_id"
            case callId = "call_id"
        }
    }

    /// `chat_tool_approval_requested` event payload.
    public struct ChatToolApprovalRequest: Codable, Equatable, Sendable, Identifiable {
        public struct Field: Codable, Equatable, Sendable, Identifiable {
            public let name: String
            public let value: String

            public var id: String { name }

            public init(name: String, value: String) {
                self.name = name
                self.value = value
            }
        }

        public enum Preview: Codable, Equatable, Sendable {
            case fileNew(path: String, content: String)
            case fileDiff(path: String, diff: String)
            case fileMkdir(path: String)
            case fileMove(from: String, to: String)
            case fields([Field])
            case unsupported(kind: String)

            private enum CodingKeys: String, CodingKey {
                case kind, path, content, diff, from, to, fields
            }

            public init(from decoder: Decoder) throws {
                let container = try decoder.container(keyedBy: CodingKeys.self)
                let kind = try container.decodeIfPresent(String.self, forKey: .kind) ?? "unknown"
                switch kind {
                case "file_new":
                    let path = try container.decode(String.self, forKey: .path)
                    let content = try container.decode(String.self, forKey: .content)
                    self = .fileNew(path: path, content: content)
                case "file_diff":
                    let path = try container.decode(String.self, forKey: .path)
                    let diff = try container.decode(String.self, forKey: .diff)
                    self = .fileDiff(path: path, diff: diff)
                case "file_mkdir":
                    let path = try container.decode(String.self, forKey: .path)
                    self = .fileMkdir(path: path)
                case "file_move":
                    let from = try container.decode(String.self, forKey: .from)
                    let to = try container.decode(String.self, forKey: .to)
                    self = .fileMove(from: from, to: to)
                case "fields":
                    let fields = try container.decodeIfPresent([Field].self, forKey: .fields) ?? []
                    self = .fields(fields)
                default:
                    self = .unsupported(kind: kind)
                }
            }

            public func encode(to encoder: Encoder) throws {
                var container = encoder.container(keyedBy: CodingKeys.self)
                switch self {
                case .fileNew(let path, let content):
                    try container.encode("file_new", forKey: .kind)
                    try container.encode(path, forKey: .path)
                    try container.encode(content, forKey: .content)
                case .fileDiff(let path, let diff):
                    try container.encode("file_diff", forKey: .kind)
                    try container.encode(path, forKey: .path)
                    try container.encode(diff, forKey: .diff)
                case .fileMkdir(let path):
                    try container.encode("file_mkdir", forKey: .kind)
                    try container.encode(path, forKey: .path)
                case .fileMove(let from, let to):
                    try container.encode("file_move", forKey: .kind)
                    try container.encode(from, forKey: .from)
                    try container.encode(to, forKey: .to)
                case .fields(let fields):
                    try container.encode("fields", forKey: .kind)
                    try container.encode(fields, forKey: .fields)
                case .unsupported(let kind):
                    try container.encode(kind, forKey: .kind)
                }
            }
        }

        public let streamId: String
        public let threadId: String
        public let callId: String
        public let tool: String
        public let action: String
        public let `class`: String
        public let target: String?
        public let offerAllowForChat: Bool
        public let preview: Preview

        public var id: String { callId }

        public init(
            streamId: String,
            threadId: String,
            callId: String,
            tool: String,
            action: String,
            class: String,
            target: String? = nil,
            offerAllowForChat: Bool,
            preview: Preview
        ) {
            self.streamId = streamId
            self.threadId = threadId
            self.callId = callId
            self.tool = tool
            self.action = action
            self.class = `class`
            self.target = target
            self.offerAllowForChat = offerAllowForChat
            self.preview = preview
        }

        public enum CodingKeys: String, CodingKey {
            case tool, action, target, preview
            case `class`
            case streamId = "stream_id"
            case threadId = "thread_id"
            case callId = "call_id"
            case offerAllowForChat = "offer_allow_for_chat"
        }
    }

    /// `chat_tool_call_finished` event payload.
    public struct ChatToolCallFinished: Codable, Equatable, Sendable {
        public let streamId: String
        public let threadId: String
        public let callId: String
        public let tool: String
        public let outcome: String
        public let toolMessageId: String

        public init(
            streamId: String,
            threadId: String,
            callId: String,
            tool: String,
            outcome: String,
            toolMessageId: String
        ) {
            self.streamId = streamId
            self.threadId = threadId
            self.callId = callId
            self.tool = tool
            self.outcome = outcome
            self.toolMessageId = toolMessageId
        }

        public enum CodingKeys: String, CodingKey {
            case tool, outcome
            case streamId = "stream_id"
            case threadId = "thread_id"
            case callId = "call_id"
            case toolMessageId = "tool_message_id"
        }
    }
}

// MARK: - Pure sidebar grouping helper

/// Groups and filters chat threads for the sidebar (`Pinned`, `Today`,
/// `Yesterday`, `Previous 7 days`, `Older`).
public enum ChatThreadGrouping {
    public enum Bucket: String, CaseIterable, Equatable, Sendable, Identifiable {
        case pinned
        case today
        case yesterday
        case previous7Days
        case older

        public var id: String { rawValue }
    }

    public struct Section: Equatable, Sendable, Identifiable {
        public let bucket: Bucket
        public let threads: [DaemonData.ChatThreadSummary]

        public var id: Bucket { bucket }

        public init(bucket: Bucket, threads: [DaemonData.ChatThreadSummary]) {
            self.bucket = bucket
            self.threads = threads
        }
    }

    /// Filter threads by `query` (case-insensitive substring on `title` or
    /// `modelId`) and partition into ordered, non-empty recency buckets.
    public static func group(
        _ threads: [DaemonData.ChatThreadSummary],
        query: String = "",
        now: Date = Date(),
        calendar: Calendar = .current
    ) -> [Section] {
        let needle = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let filtered: [DaemonData.ChatThreadSummary]
        if needle.isEmpty {
            filtered = threads
        } else {
            filtered = threads.filter { thread in
                thread.title.localizedCaseInsensitiveContains(needle)
                    || thread.modelId.localizedCaseInsensitiveContains(needle)
            }
        }

        let startOfToday = calendar.startOfDay(for: now)
        let startOfYesterday = calendar.date(byAdding: .day, value: -1, to: startOfToday) ?? startOfToday
        let startOfPrevious7Days = calendar.date(byAdding: .day, value: -7, to: startOfToday) ?? startOfYesterday

        var buckets: [Bucket: [DaemonData.ChatThreadSummary]] = [:]
        for thread in filtered {
            let bucket: Bucket
            if thread.pinned {
                bucket = .pinned
            } else if thread.updatedAt >= startOfToday {
                bucket = .today
            } else if thread.updatedAt >= startOfYesterday {
                bucket = .yesterday
            } else if thread.updatedAt >= startOfPrevious7Days {
                bucket = .previous7Days
            } else {
                bucket = .older
            }
            buckets[bucket, default: []].append(thread)
        }

        return Bucket.allCases.compactMap { bucket in
            guard let items = buckets[bucket], !items.isEmpty else { return nil }
            let sorted = items.sorted { lhs, rhs in
                if lhs.updatedAt != rhs.updatedAt {
                    return lhs.updatedAt > rhs.updatedAt
                }
                return lhs.id < rhs.id
            }
            return Section(bucket: bucket, threads: sorted)
        }
    }
}

// MARK: - Pure Markdown block splitter

/// Deterministic block splitter separating prose and fenced code blocks.
///
/// Handles unclosed streaming fences without failing, never executes HTML, and
/// never loads remote URLs.
public enum ChatMarkdownBlock: Equatable, Sendable {
    case prose(String)
    case codeBlock(language: String?, code: String)

    public static func parse(_ markdown: String) -> [ChatMarkdownBlock] {
        guard !markdown.isEmpty else { return [] }
        let normalized = markdown
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\r", with: "\n")
        let lines = normalized.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)

        var blocks: [ChatMarkdownBlock] = []
        var proseLines: [String] = []
        var codeLines: [String] = []
        var activeFenceCount: Int?
        var activeLanguage: String?

        func flushProse() {
            guard !proseLines.isEmpty else { return }
            let joined = proseLines.joined(separator: "\n")
                .trimmingCharacters(in: .newlines)
            proseLines.removeAll(keepingCapacity: true)
            if !joined.isEmpty {
                blocks.append(.prose(joined))
            }
        }

        for line in lines {
            if let fenceCount = activeFenceCount {
                if isClosingFence(line, minBackticks: fenceCount) {
                    blocks.append(.codeBlock(language: activeLanguage, code: codeLines.joined(separator: "\n")))
                    codeLines.removeAll(keepingCapacity: true)
                    activeFenceCount = nil
                    activeLanguage = nil
                } else {
                    codeLines.append(line)
                }
            } else if let opening = parseOpeningFence(line) {
                flushProse()
                activeFenceCount = opening.backtickCount
                activeLanguage = opening.language
            } else {
                proseLines.append(line)
            }
        }

        if activeFenceCount != nil {
            // Unclosed streaming fence: emit accumulated code cleanly.
            blocks.append(.codeBlock(language: activeLanguage, code: codeLines.joined(separator: "\n")))
        } else {
            flushProse()
        }

        return blocks
    }

    private static func parseOpeningFence(_ line: String) -> (backtickCount: Int, language: String?)? {
        var idx = line.startIndex
        var leadingSpaces = 0
        while idx < line.endIndex, line[idx] == " ", leadingSpaces < 3 {
            idx = line.index(after: idx)
            leadingSpaces += 1
        }
        var backticks = 0
        while idx < line.endIndex, line[idx] == "`" {
            idx = line.index(after: idx)
            backticks += 1
        }
        guard backticks >= 3 else { return nil }
        let info = line[idx...].trimmingCharacters(in: .whitespaces)
        // CommonMark: backtick fence info strings cannot contain backticks.
        guard !info.contains("`") else { return nil }
        let language: String? = info.isEmpty ? nil : info.split(whereSeparator: \.isWhitespace).first.map(String.init)
        return (backticks, language)
    }

    private static func isClosingFence(_ line: String, minBackticks: Int) -> Bool {
        var idx = line.startIndex
        var leadingSpaces = 0
        while idx < line.endIndex, line[idx] == " ", leadingSpaces < 3 {
            idx = line.index(after: idx)
            leadingSpaces += 1
        }
        var backticks = 0
        while idx < line.endIndex, line[idx] == "`" {
            idx = line.index(after: idx)
            backticks += 1
        }
        guard backticks >= minBackticks else { return false }
        return line[idx...].allSatisfy { $0 == " " || $0 == "\t" }
    }
}
