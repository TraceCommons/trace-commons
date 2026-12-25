import TCBridge
import TCShellCore
import XCTest

/// Verifies `tc_chat_copy_json` and `tc_chat_tier_disclosure_line` across the C ABI.
final class ChatCopyExportTests: XCTestCase {
    func test_theExportCarriesExactlyTheFieldsThisShellDecodes() throws {
        let json = try XCTUnwrap(TCCoreCopy.chatCopyJSON())
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(object.keys.sorted(), ChatCopy.consumedFields.sorted())

        let copy = try XCTUnwrap(ChatCopy.decode(fromJSON: json))
        XCTAssertEqual(copy.starters.count, 3)

        let starters = try XCTUnwrap(object["starters"] as? [[String: Any]])
        let allowedStarterFields = Set(ChatStarterCopy.consumedFields)
        for starter in starters {
            XCTAssertTrue(Set(starter.keys).isSubset(of: allowedStarterFields))
        }
        XCTAssertTrue(copy.starters.allSatisfy { !$0.prompt.isEmpty })
    }

    func test_tierDisclosureLineIsPlatformNeutralAndFailsClosed() throws {
        let nearAi = try XCTUnwrap(TCCoreCopy.chatTierDisclosureLine("near_ai"))
        let external = try XCTUnwrap(TCCoreCopy.chatTierDisclosureLine("external"))
        let incognito = try XCTUnwrap(TCCoreCopy.chatTierDisclosureLine("incognito"))
        let unknown = try XCTUnwrap(TCCoreCopy.chatTierDisclosureLine("unknown"))
        let absent = try XCTUnwrap(TCCoreCopy.chatTierDisclosureLine(nil))

        XCTAssertEqual(unknown, incognito, "unknown tier must fail closed to the incognito line")
        XCTAssertEqual(absent, incognito, "nil tier must fail closed to the incognito line")
        XCTAssertNotEqual(nearAi, incognito)
        XCTAssertNotEqual(external, incognito)

        for line in [nearAi, external, incognito] {
            XCTAssertTrue(line.contains("this Mac"), line)
            XCTAssertFalse(line.lowercased().contains("private inference"), line)
        }
    }

    func test_chatCopyHelpersSubstituteDeclaredPlaceholders() throws {
        let copy = try XCTUnwrap(ChatCopy.decode(fromJSON: TCCoreCopy.chatCopyJSON()))
        XCTAssertEqual(copy.waitingBadge(count: 1), copy.monitorWaitingOne)
        XCTAssertTrue(copy.waitingBadge(count: 4).contains("4"))
        XCTAssertTrue(copy.copyCodeLabel(language: "rust").contains("rust"))
        XCTAssertEqual(copy.copyCodeLabel(language: nil), copy.copyCodePlainAccessibility)
        XCTAssertTrue(copy.inspectReceiptLabel(proof: "Verified", model: "Qwen/Qwen3.8-27B").contains("Qwen/Qwen3.8-27B"))
        let position = copy.versionPositionText(index: 2, count: 37)
        XCTAssertTrue(position.contains("2") && position.contains("37"), position)
        XCTAssertFalse(position.contains("{"), "a placeholder reached the screen: \(position)")
        XCTAssertEqual(copy.errorMessage(for: "chat-unknown-future-code"), copy.errorGeneric)
        XCTAssertNotEqual(copy.errorMessage(for: "chat-near-ai-balance-too-low"), copy.errorGeneric)
    }
}
