import Foundation

extension DaemonClient {
    /// `core_handover_ready` (fork): whether the core this app hosts can
    /// stop now so the Gateway hosts it (`CoreHandover`).
    func coreHandoverReady() throws -> Bool {
        struct Reply: Decodable { let ready: Bool }
        return try call("core_handover_ready", as: Reply.self).ready
    }
}
