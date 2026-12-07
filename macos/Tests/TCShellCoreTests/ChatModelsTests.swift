import Foundation
import TCShellCore
import XCTest

/// Wire contract, grouping, Markdown parsing, and copy decoding tests for
/// Gateway Chat in `TCShellCore`.
final class ChatModelsTests: XCTestCase {
    // MARK: Wire decoding

    func test_chatModelCatalogDecodesCanonicalWireJSON() throws {
        let json = """
        {
          "models": [
            {
              "id": "Qwen/Qwen3.8-27B",
              "name": "Qwen 3.8 27B",
              "tier": "near_ai",
              "context_length": 131072,
              "max_output_length": 16384
            },
            {
              "id": "moonshotai/kimi-k3",
              "tier": "external"
            },
            {
              "id": "openai/gpt-6-sol",
              "name": "GPT-6 Sol",
              "tier": "incognito"
            }
          ],
          "default": "Qwen/Qwen3.8-27B",
          "tier_order": ["near_ai", "external", "incognito"],
          "favorites": ["Qwen/Qwen3.8-27B"],
          "deployment_verified_at_unix": {
            "Qwen/Qwen3.8-27B": 1796407200
          }
        }
        """
        let catalog = try DaemonDataDecoding.decoder().decode(
            DaemonData.ChatModelCatalog.self, from: Data(json.utf8))
        XCTAssertEqual(catalog.defaultModelId, "Qwen/Qwen3.8-27B")
        XCTAssertEqual(catalog.tierOrder, ["near_ai", "external", "incognito"])
        XCTAssertEqual(catalog.favorites, ["Qwen/Qwen3.8-27B"])
        XCTAssertEqual(catalog.models.count, 3)
        XCTAssertEqual(catalog.models[0].displayName, "Qwen 3.8 27B")
        XCTAssertEqual(catalog.models[0].tierLabel, "near_ai")
        XCTAssertEqual(catalog.models[1].displayName, "moonshotai/kimi-k3")
        XCTAssertEqual(catalog.models[1].tierLabel, "external")
        XCTAssertEqual(catalog.models[2].tierLabel, "incognito")
        XCTAssertEqual(
            catalog.deploymentVerifiedAtUnix["Qwen/Qwen3.8-27B"], 1796407200)
        XCTAssertNil(catalog.deploymentVerifiedAtUnix["openai/gpt-6-sol"])
    }

    func test_chatReceiptFailsClosedOnUnverifiedProofs() throws {
        let verifiedJSON = """
        {
          "message_id": "msg-1",
          "chat_id": "chatcmpl-123",
          "ledger_row_id": 281474976710657,
          "model_id": "Qwen/Qwen3.8-27B",
          "tier": "near_ai",
          "proof": "verified",
          "signature_kind": "provider_tee",
          "signing_algo": "ed25519",
          "signing_address": "0xabc",
          "quote_sha256": "aaa111",
          "mrtd": "bbb222",
          "request_sha256": "req111",
          "response_sha256": "res222",
          "input_tokens": 120,
          "output_tokens": 48,
          "priced_micros": 950,
          "verified_at": "2026-12-04T18:00:00Z"
        }
        """
        let verified = try DaemonDataDecoding.decoder().decode(
            DaemonData.ChatReceipt.self, from: Data(verifiedJSON.utf8))
        XCTAssertTrue(verified.isVerifiedTEE)
        XCTAssertEqual(verified.verifiedQuoteSha256, "aaa111")
        XCTAssertEqual(verified.verifiedMrtd, "bbb222")
        XCTAssertEqual(verified.ledgerRowId, 281_474_976_710_657)

        let gatewayOnly = DaemonData.ChatReceipt(
            messageId: "msg-2",
            modelId: "openai/gpt-6-sol",
            tier: "incognito",
            proof: "gateway_only",
            quoteSha256: "should-not-expose",
            mrtd: "should-not-expose")
        XCTAssertFalse(gatewayOnly.isVerifiedTEE)
        XCTAssertNil(gatewayOnly.verifiedQuoteSha256)
        XCTAssertNil(gatewayOnly.verifiedMrtd)

        // Even if proof says verified on an incognito tier, isVerifiedTEE stays false.
        let spoofedTier = DaemonData.ChatReceipt(
            messageId: "msg-3",
            modelId: "openai/gpt-6-sol",
            tier: "incognito",
            proof: "verified")
        XCTAssertFalse(spoofedTier.isVerifiedTEE)
    }

    func test_optInChatEventsParseCanonicalFrames() {
        XCTAssertEqual(
            DaemonDataEvent.chatOptInEvents,
            [
                "chat_stream_delta",
                "chat_stream_done",
                "chat_stream_error",
                "chat_receipt_updated",
                "chat_threads_changed",
            ])

        let deltaFrame = #"{"event":"chat_stream_delta","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","seq":2,"delta":"hi"}}"#
        XCTAssertEqual(
            DaemonDataEventParser.parse(deltaFrame),
            .chatStreamDelta(.init(streamId: "s1", threadId: "t1", messageId: "m1", seq: 2, delta: "hi")))

        let doneFrame = #"{"event":"chat_stream_done","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","status":"complete","model_id":"Qwen/Qwen3.8-27B","tier":"near_ai","proof":"pending","input_tokens":10,"output_tokens":20,"priced_micros":100}}"#
        XCTAssertEqual(
            DaemonDataEventParser.parse(doneFrame),
            .chatStreamDone(.init(
                streamId: "s1", threadId: "t1", messageId: "m1", status: .complete,
                modelId: "Qwen/Qwen3.8-27B", tier: "near_ai", proof: "pending",
                inputTokens: 10, outputTokens: 20, pricedMicros: 100)))

        let errFrame = #"{"event":"chat_stream_error","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","error_label":"chat-upstream-timeout"}}"#
        XCTAssertEqual(
            DaemonDataEventParser.parse(errFrame),
            .chatStreamError(.init(streamId: "s1", threadId: "t1", messageId: "m1", errorLabel: "chat-upstream-timeout")))

        let receiptFrame = #"{"event":"chat_receipt_updated","data":{"thread_id":"t1","message_id":"m1","proof":"verified","tier":"near_ai","model_id":"Qwen/Qwen3.8-27B","ledger_row_id":42,"quote_sha256":"q1","mrtd":"m9"}}"#
        XCTAssertEqual(
            DaemonDataEventParser.parse(receiptFrame),
            .chatReceiptUpdated(.init(
                threadId: "t1", messageId: "m1", proof: "verified", tier: "near_ai",
                modelId: "Qwen/Qwen3.8-27B", ledgerRowId: 42, quoteSha256: "q1", mrtd: "m9")))

        let changedFrame = #"{"event":"chat_threads_changed","data":{"thread_id":"t1","reason":"deleted"}}"#
        XCTAssertEqual(
            DaemonDataEventParser.parse(changedFrame),
            .chatThreadsChanged(.init(threadId: "t1", reason: "deleted")))
    }

    // MARK: ChatThreadGrouping

    func test_threadGroupingPartitionsBucketsAndFiltersByQuery() {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        let now = calendar.date(from: DateComponents(year: 2026, month: 12, day: 10, hour: 15, minute: 0))!
        let today = calendar.date(byAdding: .hour, value: -2, to: now)!
        let yesterday = calendar.date(byAdding: .day, value: -1, to: now)!
        let fourDaysAgo = calendar.date(byAdding: .day, value: -4, to: now)!
        let twoWeeksAgo = calendar.date(byAdding: .day, value: -14, to: now)!

        let threads = [
            DaemonData.ChatThreadSummary(
                id: "t-older", title: "SQLite WAL", modelId: "Qwen/Qwen3.8-27B", tier: "near_ai",
                createdAt: twoWeeksAgo, updatedAt: twoWeeksAgo),
            DaemonData.ChatThreadSummary(
                id: "t-pinned", title: "Audit webhook", modelId: "Qwen/Qwen3.8-27B", tier: "near_ai",
                pinned: true, createdAt: twoWeeksAgo, updatedAt: twoWeeksAgo),
            DaemonData.ChatThreadSummary(
                id: "t-week", title: "TDX quote flow", modelId: "moonshotai/kimi-k3", tier: "external",
                createdAt: fourDaysAgo, updatedAt: fourDaysAgo),
            DaemonData.ChatThreadSummary(
                id: "t-yesterday", title: "Review diffs", modelId: "openai/gpt-6-sol", tier: "incognito",
                createdAt: yesterday, updatedAt: yesterday),
            DaemonData.ChatThreadSummary(
                id: "t-today", title: "Today chat", modelId: "Qwen/Qwen3.8-27B", tier: "near_ai",
                createdAt: today, updatedAt: today),
        ]

        let sections = ChatThreadGrouping.group(threads, query: "", now: now, calendar: calendar)
        XCTAssertEqual(sections.map(\.bucket), [.pinned, .today, .yesterday, .previous7Days, .older])
        XCTAssertEqual(sections[0].threads.map(\.id), ["t-pinned"])
        XCTAssertEqual(sections[1].threads.map(\.id), ["t-today"])
        XCTAssertEqual(sections[2].threads.map(\.id), ["t-yesterday"])
        XCTAssertEqual(sections[3].threads.map(\.id), ["t-week"])
        XCTAssertEqual(sections[4].threads.map(\.id), ["t-older"])

        let filtered = ChatThreadGrouping.group(threads, query: "kimi", now: now, calendar: calendar)
        XCTAssertEqual(filtered.map(\.bucket), [.previous7Days])
        XCTAssertEqual(filtered[0].threads.map(\.id), ["t-week"])
    }

    // MARK: ChatMarkdownBlock

    func test_markdownParserSplitsProseCodeBlocksAndUnclosedStreamingFence() {
        let input = """
        Intro line.

        ```rust
        fn ok() -> bool { true }
        ```

        Closing note.
        """
        let blocks = ChatMarkdownBlock.parse(input)
        XCTAssertEqual(blocks, [
            .prose("Intro line."),
            .codeBlock(language: "rust", code: "fn ok() -> bool { true }"),
            .prose("Closing note."),
        ])

        let streaming = "Streaming:\n```swift\nlet x = 1"
        XCTAssertEqual(ChatMarkdownBlock.parse(streaming), [
            .prose("Streaming:"),
            .codeBlock(language: "swift", code: "let x = 1"),
        ])

        XCTAssertEqual(ChatMarkdownBlock.parse(""), [])
    }

    // MARK: ChatCopy

    func test_chatCopyRejectsMalformedOrEmptyJSON() {
        XCTAssertNil(ChatCopy.decode(fromJSON: nil))
        XCTAssertNil(ChatCopy.decode(fromJSON: "{}"))
        XCTAssertNil(ChatCopy.decode(fromJSON: "not-json"))
    }
}
