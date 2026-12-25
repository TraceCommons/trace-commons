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
                "chat_tool_call_started",
                "chat_tool_approval_requested",
                "chat_tool_call_finished",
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

    func test_decodesToolMessagesAndApprovalPreviews() throws {
        let toolMsgJSON = """
        {
          "id": "m-tool-1",
          "seq": 3,
          "role": "tool",
          "content": "README.md\\nsrc/lib.rs",
          "status": "complete",
          "created_at": "2026-12-08T10:00:00Z",
          "attachments": [],
          "turn_id": "turn-1",
          "tool": {
            "tool_call_id": "call_1",
            "name": "list_files",
            "class": "read_only",
            "target": "f0/.",
            "outcome": "ran"
          }
        }
        """
        let toolMsg = try DaemonDataDecoding.decoder().decode(
            DaemonData.ChatMessage.self, from: Data(toolMsgJSON.utf8))
        XCTAssertEqual(toolMsg.role, "tool")
        XCTAssertEqual(toolMsg.turnId, "turn-1")
        XCTAssertEqual(toolMsg.tool?.name, "list_files")
        XCTAssertEqual(toolMsg.tool?.outcome, "ran")
        XCTAssertEqual(toolMsg.tool?.target, "f0/.")

        let assistantCallsJSON = """
        {
          "id": "m-asst-1",
          "seq": 2,
          "role": "assistant",
          "content": "",
          "status": "complete",
          "created_at": "2026-12-08T10:00:00Z",
          "attachments": [],
          "tool_calls": [
            {"id": "call_1", "name": "list_files", "arguments": "{\\"folder\\":\\"f0\\"}"}
          ]
        }
        """
        let asstMsg = try DaemonDataDecoding.decoder().decode(
            DaemonData.ChatMessage.self, from: Data(assistantCallsJSON.utf8))
        XCTAssertEqual(asstMsg.toolCalls?.count, 1)
        XCTAssertEqual(asstMsg.toolCalls?.first?.name, "list_files")

        let diffEvent = #"{"event":"chat_tool_approval_requested","data":{"stream_id":"s1","thread_id":"t1","call_id":"c1","tool":"edit_file","action":"edit_file","class":"write_confirmable","target":"f0/a.rs","offer_allow_for_chat":true,"preview":{"kind":"file_diff","path":"a.rs","diff":"--- a.rs\n+++ a.rs\n@@ -1 +1 @@\n-old\n+new\n"}}}"#
        guard case .chatToolApprovalRequested(let diffReq) = DaemonDataEventParser.parse(diffEvent) else {
            return XCTFail("expected chatToolApprovalRequested")
        }
        XCTAssertEqual(diffReq.callId, "c1")
        XCTAssertTrue(diffReq.offerAllowForChat)
        XCTAssertEqual(diffReq.preview, .fileDiff(path: "a.rs", diff: "--- a.rs\n+++ a.rs\n@@ -1 +1 @@\n-old\n+new\n"))

        let fieldsEvent = #"{"event":"chat_tool_approval_requested","data":{"stream_id":"s1","thread_id":"t1","call_id":"c2","tool":"issue_write","action":"issue_write","class":"write_always_confirm","target":"acme/repo","offer_allow_for_chat":false,"preview":{"kind":"fields","fields":[{"name":"title","value":"Fix bug"}]}}}"#
        guard case .chatToolApprovalRequested(let fieldsReq) = DaemonDataEventParser.parse(fieldsEvent) else {
            return XCTFail("expected fields approval")
        }
        XCTAssertFalse(fieldsReq.offerAllowForChat)
        XCTAssertEqual(fieldsReq.preview, .fields([.init(name: "title", value: "Fix bug")]))

        let unknownEvent = #"{"event":"chat_tool_approval_requested","data":{"stream_id":"s1","thread_id":"t1","call_id":"c3","tool":"future_tool","action":"future","class":"write_always_confirm","offer_allow_for_chat":false,"preview":{"kind":"future_kind","extra":123}}}"#
        guard case .chatToolApprovalRequested(let unknownReq) = DaemonDataEventParser.parse(unknownEvent) else {
            return XCTFail("expected unknown preview fallback")
        }
        XCTAssertEqual(unknownReq.preview, .unsupported(kind: "future_kind"))

        let startedFrame = #"{"event":"chat_tool_call_started","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","call_id":"c1","tool":"read_file","group":"files","class":"read_only","target":"f0/README.md"}}"#
        guard case .chatToolCallStarted(let started) = DaemonDataEventParser.parse(startedFrame) else {
            return XCTFail("expected chatToolCallStarted")
        }
        XCTAssertEqual(started.tool, "read_file")
        XCTAssertEqual(started.target, "f0/README.md")

        let finishedFrame = #"{"event":"chat_tool_call_finished","data":{"stream_id":"s1","thread_id":"t1","call_id":"c1","tool":"read_file","outcome":"ran","tool_message_id":"m2"}}"#
        guard case .chatToolCallFinished(let finished) = DaemonDataEventParser.parse(finishedFrame) else {
            return XCTFail("expected chatToolCallFinished")
        }
        XCTAssertEqual(finished.outcome, "ran")
        XCTAssertEqual(finished.toolMessageId, "m2")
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

    func test_streamEndsSayWhenTheEarlierReplyIsBack() {
        let done = #"{"event":"chat_stream_done","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","status":"cancelled","model_id":"m","tier":"near_ai","proof":"unrecorded","restored":true}}"#
        guard case .chatStreamDone(let ended) = DaemonDataEventParser.parse(done) else { return XCTFail("done") }
        XCTAssertEqual(ended.restored, true)
        let error = #"{"event":"chat_stream_error","data":{"stream_id":"s1","thread_id":"t1","message_id":"m1","error_label":"chat-upstream-timeout","restored":true}}"#
        guard case .chatStreamError(let failed) = DaemonDataEventParser.parse(error) else { return XCTFail("error") }
        XCTAssertEqual(failed.restored, true)
    }

    private static let threadHead = #"{"id":"t1","title":"T","model_id":"m","tier":"near_ai","pinned":false,"collect_trace":false,"temporary":false,"message_count":3,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T00:00:00Z","last_proof":null}"#

    private static func row(_ seq: Int, _ content: String, extra: String = "") -> String {
        #"{"id":"m\#(seq)","seq":\#(seq),"role":"user","content":"\#(content)","status":"complete","created_at":"2026-12-05T00:00:00Z","attachments":[]\#(extra)}"#
    }

    private static func page(_ rows: [String], extra: String = "") -> String {
        #"{"result":{"thread":\#(threadHead),"messages":[\#(rows.joined(separator: ","))]\#(extra)}}"#
    }

    /// A long chat comes over the socket in parts: older messages left out,
    /// long ones cut. The thread is whole, or the read fails.
    func test_aLongThreadIsReadWhole() async throws {
        let transport = FakeTransport { _, params in
            if params.contains(#""message_id":"m3""#) {
                return params.contains(#""offset":3}"#) || params.contains(#""offset":3,"#)
                    ? #"{"result":{"chunk":"two ","offset":3,"next_offset":7,"total_bytes":12}}"#
                    : #"{"result":{"chunk":"three","offset":7,"next_offset":null,"total_bytes":12}}"#
            }
            // A page of older messages can itself be cut and incomplete.
            if params.contains(#""message_id":"m2""#) {
                return #"{"result":{"chunk":"b","offset":1,"next_offset":null,"total_bytes":2}}"#
            }
            if params.contains(#""before_seq":3"#) {
                return Self.page(
                    [Self.row(2, "a", extra: #","content_truncated":true,"content_total_bytes":2"#)],
                    extra: #","messages_omitted":1"#)
            }
            if params.contains(#""before_seq":2"#) { return Self.page([Self.row(1, "first")]) }
            // "\u00e9 " is three bytes: the offset counts UTF-8, not characters.
            return Self.page(
                [Self.row(3, "\u{e9} ", extra: #","content_truncated":true,"content_total_bytes":12"#)],
                extra: #","messages_omitted":2,"versions":[{"message_id":"m3","index":1,"count":2}]"#)
        }
        let thread = try await LiveDaemonClient(transport: transport).chatGetThread(threadId: "t1")
        XCTAssertEqual(thread.messages.map(\.content), ["first", "ab", "\u{e9} two three"])
        XCTAssertTrue(thread.messages.allSatisfy { $0.contentTruncated == nil })
        XCTAssertNil(thread.messagesOmitted)
        XCTAssertEqual(thread.versions, [.init(messageId: "m3", index: 1, count: 2)])
        XCTAssertEqual(transport.calls.count, 6)
    }

    /// A core that never gets further back or further on ends the read as a
    /// failure, never as a loop or as a thread with a hole in it.
    func test_aLongThreadThatCannotBeReadWholeFails() async {
        let stuck: [@Sendable (String, String) -> String] = [
            { _, _ in Self.page([Self.row(3, "x")], extra: #","messages_omitted":2"#) },
            { _, _ in Self.page([], extra: #","messages_omitted":2"#) },
            { _, params in
                params.contains("offset")
                    ? #"{"result":{"chunk":"","offset":1,"next_offset":1,"total_bytes":9}}"#
                    : Self.page([Self.row(3, "x", extra: #","content_truncated":true,"content_total_bytes":9"#)])
            },
            { _, params in
                params.contains("before_seq")
                    ? #"{"error":{"code":"unavailable","message":"chat-storage-unavailable"}}"#
                    : Self.page([Self.row(3, "x")], extra: #","messages_omitted":2"#)
            },
        ]
        for answer in stuck {
            let transport = FakeTransport(answer)
            do {
                _ = try await LiveDaemonClient(transport: transport).chatGetThread(threadId: "t1")
                XCTFail("a thread with a part missing was returned as whole")
            } catch {
                XCTAssertTrue(error is DaemonDataError)
            }
            XCTAssertLessThanOrEqual(transport.calls.count, 2)
        }
    }

    func test_aShortHistoryPageOrInconsistentUTF8ChunkIsNotAWholeChat() async {
        let partial = Self.page([Self.row(3, "x")], extra: #","messages_omitted":2"#)
        let cut = Self.page(
            [Self.row(1, "x", extra: #","content_truncated":true,"content_total_bytes":4"#)])
        for (initial, answer) in [
            (partial, Self.page([])),
            (partial, Self.page([Self.row(2, "y")])),
            (cut, #"{"result":{"chunk":"é","offset":1,"next_offset":null,"total_bytes":4}}"#),
            (cut, #"{"result":{"chunk":"é","offset":1,"next_offset":2,"total_bytes":4}}"#),
            (cut, #"{"result":{"chunk":"é","offset":1,"next_offset":null,"total_bytes":3}}"#),
        ] {
            let transport = FakeTransport { _, params in
                params.contains("before_seq") || params.contains("offset") ? answer : initial
            }
            do {
                _ = try await LiveDaemonClient(transport: transport).chatGetThread(threadId: "t1")
                XCTFail("An incomplete history must not replace the conversation")
            } catch {
                XCTAssertEqual(error as? DaemonDataError, .undecodable(method: "chat_get_thread"))
            }
            XCTAssertEqual(transport.calls.count, 2)
        }
    }

    func test_selectVersionSendsTheMessageAndTheIndex() async throws {
        let transport = FakeTransport(response: #"{"result":{"selected":true}}"#)
        let selection = try await LiveDaemonClient(transport: transport)
            .chatSelectVersion(threadId: "t1", messageId: "m1", index: 2)
        XCTAssertTrue(selection.selected)
        XCTAssertEqual(transport.calls.map(\.method), ["chat_select_version"])
        XCTAssertEqual(transport.calls.map(\.params), [#"{"index":2,"message_id":"m1","thread_id":"t1"}"#])
    }
}
