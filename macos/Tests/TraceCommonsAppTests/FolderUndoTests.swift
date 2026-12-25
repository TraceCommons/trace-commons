import Foundation
@testable import TCShellCore
import XCTest
@testable import TraceCommonsApp

#if DEBUG
/// Undo after a folder's Submit all says truthfully what came back and what
/// was sent (docs/flows/gateway-chat, promise 3).
@MainActor
final class FolderUndoTests: XCTestCase {
    /// The sample core's reads, with scripted `approve` and `cancel`.
    private final class UndoDaemon: DaemonTransport, @unchecked Sendable {
        private let lock = NSLock()
        private let approve: String
        private var cancel: String
        private var sent: [String] = []

        init(approvedIds: [String]?, approved: Int = 3, approvedAt: String? = nil, cancel: String) {
            let ids = approvedIds.map { ids in
                ",\"approved_ids\":[" + ids.map { "\"\($0)\"" }.joined(separator: ",") + "]"
            } ?? ""
            let stamp = approvedAt.map { #","approved_at":"\#($0)""# } ?? ""
            approve = #"{"result":{"approved":\#(approved),"hold_secs":10,"hold_until":null,"flagged":0,"redactions":{},"skipped":[],"excluded_held":0\#(ids)\#(stamp)}}"#
            self.cancel = cancel
        }

        func answerCancel(_ answer: String) { lock.withLock { cancel = answer } }
        var cancels: [String] { lock.withLock { sent } }

        func call(_ method: String, params: String) -> String {
            switch method {
            case "approve": return approve
            case "cancel":
                return lock.withLock {
                    sent.append(params)
                    return cancel
                }
            default:
                guard let reply = SampleDaemonData.reply(method, in: .normalDay) else {
                    return #"{"error":{"code":"unknown_method","message":"unknown-method"}}"#
                }
                return #"{"result":\#(reply)}"#
            }
        }
    }

    private static let unreachable = #"{"error":{"code":"unavailable","message":"daemon-disconnected"}}"#

    private func contributed(_ daemon: UndoDaemon) async throws -> (TracesStore, TracesTree.FolderNode) {
        let store = TracesStore(client: LiveDaemonClient(transport: daemon), orderDefaults: nil)
        await store.load()
        let folder = try XCTUnwrap(
            (store.tree.tools.flatMap(\.folders) + store.tree.unplaced).first { !$0.sessions.isEmpty })
        await store.contributeFolder(folder, verdict: nil)
        XCTAssertNotNil(store.lastContributedFolder)
        return (store, folder)
    }

    func test_undoTakesBackOnlyWhatItsOwnSubmitApproved() async throws {
        let daemon = UndoDaemon(
            approvedIds: ["e1", "e2"], cancel: #"{"result":{"canceled":2,"sent":0,"message":null}}"#)
        let (store, folder) = try await contributed(daemon)
        await store.undoFolder(folder.id)
        XCTAssertEqual(daemon.cancels, [#"{"entry_ids":["e1","e2"]}"#])
        XCTAssertNil(store.lastContributedFolder)
        XCTAssertNil(store.folderNotice, "everything came back: nothing to say")
    }

    func test_whatWasAlreadySentIsSaidInTheCoresSentence() async throws {
        let daemon = UndoDaemon(
            approvedIds: ["e1", "e2", "e3"],
            cancel: #"{"result":{"canceled":1,"sent":2,"message":"The core's sentence."}}"#)
        let (store, folder) = try await contributed(daemon)
        await store.undoFolder(folder.id)
        XCTAssertEqual(store.folderNotice, "The core's sentence.")
        XCTAssertNil(store.lastContributedFolder)
    }

    func test_pendingUploadLeavesUndoAvailableUntilItsOutcomeIsKnown() async throws {
        let daemon = UndoDaemon(
            approvedIds: ["e1", "e2"], approved: 2, approvedAt: "2026-12-24T01:02:03.123456789Z",
            cancel: #"{"result":{"canceled":1,"sent":0,"unconfirmed":1,"message":null}}"#)
        let (store, folder) = try await contributed(daemon)
        await store.undoFolder(folder.id)
        XCTAssertEqual(store.folderNotice, try XCTUnwrap(store.words).undo.unconfirmed)
        XCTAssertNotNil(store.lastContributedFolder)
        daemon.answerCancel(#"{"result":{"canceled":0,"sent":1,"unconfirmed":0,"message":"One sent."}}"#)
        await store.undoFolder(folder.id)
        let params = #"{"approved_at":"2026-12-24T01:02:03.123456789Z","entry_ids":["e1","e2"]}"#
        XCTAssertEqual(daemon.cancels, [params, params])
        XCTAssertEqual(store.folderNotice, "One sent.")
        XCTAssertNil(store.lastContributedFolder)
    }

    func test_noAnswerIsSaidAndUndoCanBePressedAgain() async throws {
        let daemon = UndoDaemon(approvedIds: ["e1"], cancel: Self.unreachable)
        let (store, folder) = try await contributed(daemon)
        await store.undoFolder(folder.id)
        XCTAssertEqual(store.folderNotice, try XCTUnwrap(store.words).undo.unconfirmed)
        XCTAssertNotNil(store.lastContributedFolder, "the card closed as if the undo had worked")
        daemon.answerCancel(#"{"result":{"canceled":1,"sent":0,"message":null}}"#)
        await store.undoFolder(folder.id)
        XCTAssertNil(store.folderNotice)
        XCTAssertNil(store.lastContributedFolder)
    }

    /// An older core has no `approved_ids`: the folder is cancelled as
    /// before, and a short count is never drawn as a clean undo.
    func test_anOlderCoresShortCountIsNotDrawnAsAnUndo() async throws {
        let daemon = UndoDaemon(approvedIds: nil, approved: 3, cancel: #"{"result":{"canceled":3}}"#)
        let (store, folder) = try await contributed(daemon)
        await store.undoFolder(folder.id)
        XCTAssertEqual(daemon.cancels.count, 1)
        XCTAssertTrue(daemon.cancels[0].contains("project_id"))
        XCTAssertNil(store.folderNotice)

        daemon.answerCancel(#"{"result":{"canceled":1}}"#)
        await store.contributeFolder(folder, verdict: nil)
        await store.undoFolder(folder.id)
        XCTAssertEqual(store.folderNotice, try XCTUnwrap(store.words).undo.unconfirmed)
    }
}
#endif
