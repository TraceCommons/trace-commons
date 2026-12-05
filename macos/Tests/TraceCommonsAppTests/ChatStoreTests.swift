import Foundation
import TCDesign
@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

@MainActor
final class ChatStoreTests: XCTestCase {
    private func isolatedDefaults() -> UserDefaults {
        let suite = "chat-store-tests-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        addTeardownBlock {
            defaults.removePersistentDomain(forName: suite)
        }
        return defaults
    }

    func test_reconcileModelSelectionNeverDowngradesToIncognitoWhileTEEExists() {
        let catalog = DaemonData.ChatModelCatalog(
            models: [
                .init(id: "openai/gpt-6-sol", name: "GPT-6 Sol", tier: "incognito"),
                .init(id: "Qwen/Qwen3.8-27B", name: "Qwen 3.8 27B", tier: "near_ai"),
                .init(id: "moonshotai/kimi-k3", name: "Kimi K3", tier: "external"),
            ],
            defaultModelId: nil,
            tierOrder: ["near_ai", "external", "incognito"])

        // Absent stored TEE model picks NEAR AI TEE, never Incognito.
        XCTAssertEqual(
            ChatStore.reconcileModelSelection(stored: "removed/model", catalog: catalog),
            "Qwen/Qwen3.8-27B")

        // Stored model present in catalog is preserved.
        XCTAssertEqual(
            ChatStore.reconcileModelSelection(stored: "moonshotai/kimi-k3", catalog: catalog),
            "moonshotai/kimi-k3")
    }

    func test_collectTraceDefaultsFalseAndTemporaryDisablesCollectTrace() async {
        let store = ChatStore(client: nil, defaults: isolatedDefaults())
        XCTAssertFalse(store.collectTrace)
        XCTAssertFalse(store.temporaryChat)

        await store.setCollectTrace(true)
        XCTAssertTrue(store.collectTrace)

        store.setTemporaryChat(true)
        XCTAssertTrue(store.temporaryChat)
        XCTAssertFalse(store.collectTrace, "enabling temporary must force collectTrace off")

        await store.setCollectTrace(true)
        XCTAssertFalse(store.collectTrace)
        XCTAssertEqual(store.inlineErrorLabel, "chat-temporary-cannot-collect")
    }

    func test_attachAwaitingStaysLoadingWhileNilWithoutAwaitingIsCoreDown() {
        let store = ChatStore(client: nil, defaults: isolatedDefaults())
        store.attach(nil, awaiting: true)
        XCTAssertEqual(store.phase, .loading)
        XCTAssertTrue(store.awaiting)
        XCTAssertFalse(store.isCoreDown)

        store.attach(nil, awaiting: false)
        XCTAssertEqual(store.phase, .failed(.unreachable))
        XCTAssertFalse(store.awaiting)
        XCTAssertTrue(store.isCoreDown)
    }

    func test_chatTierToneSeparatesTiersAndNeverUpgradesUnverifiedProof() {
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai"), .on)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "external"), .accent)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "incognito"), .ask)

        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .verified), .on)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "external", proof: .verified), .accent)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .pending), .neutral)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .gatewayOnly), .ask)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "near_ai", proof: .failed), .failed)
        XCTAssertEqual(ChatTierTone.tagTone(tier: "incognito", proof: .verified), .ask)
    }

    #if DEBUG
    func test_sampleStreamingLifecycleAndReceiptSettlement() async throws {
        let defaults = isolatedDefaults()
        let client = SampleDaemonClient(.normalDay)
        let store = ChatStore(client: client, defaults: defaults)
        store.attach(client)

        let runner = Task { await store.run() }
        defer { runner.cancel() }

        let loadDeadline = Date().addingTimeInterval(3)
        while store.phase != .loaded, Date() < loadDeadline {
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertEqual(store.phase, .loaded)
        XCTAssertNotNil(store.catalog)
        XCTAssertFalse(store.threads.isEmpty)

        store.startNewChat()
        store.draftText = "Hello private TEE"
        await store.send()
        XCTAssertEqual(store.draftText, "")
        XCTAssertNotNil(store.activeThread)

        let streamDeadline = Date().addingTimeInterval(5)
        while store.latestAssistantMessage?.receiptSummary?.proof != "verified",
              Date() < streamDeadline
        {
            try await Task.sleep(for: .milliseconds(25))
        }
        let assistant = try XCTUnwrap(store.latestAssistantMessage)
        XCTAssertEqual(assistant.status, .complete)
        XCTAssertTrue(assistant.content.contains("Verified TEE"))
        XCTAssertEqual(assistant.receiptSummary?.proofLabel, .verified)

        await store.inspectReceipt(for: assistant.id)
        let receipt = try XCTUnwrap(store.inspectedReceipt)
        XCTAssertTrue(receipt.isVerifiedTEE)
        XCTAssertNotNil(receipt.verifiedQuoteSha256)
        XCTAssertNotNil(receipt.verifiedMrtd)

        // Never persist search queries or drafts in UserDefaults.
        store.searchQuery = "secret search"
        store.draftText = "unsent prompt"
        let persistedKeys = Set(defaults.dictionaryRepresentation().keys)
        XCTAssertTrue(persistedKeys.contains(ChatStore.selectedModelKey))
        XCTAssertFalse(persistedKeys.contains { $0.localizedCaseInsensitiveContains("search") })
        XCTAssertFalse(persistedKeys.contains { $0.localizedCaseInsensitiveContains("draft") })
    }

    func test_stopStreamingCancelsActiveTurn() async throws {
        let client = SampleDaemonClient(.normalDay)
        let store = ChatStore(client: client, defaults: isolatedDefaults())
        store.attach(client)
        await store.load()

        store.startNewChat()
        await store.send(promptOverride: "Cancel me")
        XCTAssertTrue(store.isStreaming)
        store.stopStreaming()
        XCTAssertFalse(store.isStreaming)
        XCTAssertEqual(store.latestAssistantMessage?.status, .cancelled)
    }
    #endif
}
