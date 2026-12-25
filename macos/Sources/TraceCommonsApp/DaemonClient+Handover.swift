import Foundation

/// What `core_handover_ready` says the core this app hosts is doing.
struct CoreHolding: Decodable, Equatable, Sendable {
    let ready: Bool
    let streamingReplies: Bool?
    let temporaryChats: Int?
    let signIns: Int?

    enum CodingKeys: String, CodingKey {
        case ready
        case streamingReplies = "streaming_replies"
        case temporaryChats = "temporary_chats"
        case signIns = "sign_ins"
    }

    /// Whether quitting the app that hosts the core would cut off something
    /// Chat is showing (`QuitWait`). A coding session alone does not hold a
    /// quit, so this is not `!ready`.
    var holdsQuit: Bool {
        streamingReplies == true || (temporaryChats ?? 0) > 0 || (signIns ?? 0) > 0
    }
}

extension DaemonClient {
    /// `core_handover_ready`: whether the core this app hosts can
    /// stop now so the Gateway hosts it (`CoreHandover`).
    func coreHandoverReady() throws -> Bool {
        try coreHolding().ready
    }

    func coreHolding(reserving quit: UUID? = nil) throws -> CoreHolding {
        let params = quit.map { ["reserve_quit": $0.uuidString] } ?? [:]
        return try call("core_handover_ready", params: params, as: CoreHolding.self)
    }

    func cancelQuit(_ quit: UUID) throws {
        _ = try call("core_handover_ready", params: ["cancel_quit": quit.uuidString], as: CoreHolding.self)
    }
}
