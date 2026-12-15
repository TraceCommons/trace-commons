import AppKit
import Darwin
import Foundation

/// A question typed in the menu-bar panel's Chat section, handed from the
/// Gateway to the Chat app, which opens, starts a new chat and sends it
/// (fork; Ron, 2026-12-14: "Open the Chat app"). The rail's Chat hands over
/// a saved chat to open, or a new chat, the same way.
///
/// The Gateway writes the question to a file only this user can read, in
/// the state directory both apps share, opens Chat and pings it; Chat takes
/// the file (taking it removes it). The question itself never travels in a
/// distributed notification, a launch argument or the environment, which
/// other processes can read; the ping carries nothing.
@MainActor
enum ChatHandoff {
    static let fileName = "chat-handoff.json"
    /// Tells a running Chat app to look for the file. Carries nothing.
    static let ping = Notification.Name("ai.tracecommons.near-ai.chat-handoff")
    /// A question older than this is dropped, never sent late: Chat may not
    /// have opened, and a person who typed it has moved on.
    static let freshness: TimeInterval = 120

    /// What the Chat app is asked to do.
    enum Request: Equatable {
        /// Start a new chat and send this question.
        case ask(String)
        /// Open this saved chat.
        case thread(String)
        /// Start a new chat.
        case newChat
    }

    private struct Payload: Codable {
        var prompt: String?
        var threadId: String?
        var newChat: Bool?
        let at: Date

        init(_ request: Request, at: Date) {
            switch request {
            case .ask(let prompt): self.prompt = prompt
            case .thread(let id): threadId = id
            case .newChat: newChat = true
            }
            self.at = at
        }

        var request: Request? {
            if let prompt, !prompt.isEmpty { return .ask(prompt) }
            if let threadId, !threadId.isEmpty { return .thread(threadId) }
            return newChat == true ? .newChat : nil
        }
    }

    private static func url(in directory: String) -> URL? {
        directory.isEmpty ? nil : URL(fileURLWithPath: directory).appendingPathComponent(fileName)
    }

    /// The Gateway's side: leaves `prompt` for Chat, then opens Chat.
    @discardableResult
    static func send(_ prompt: String, directory: String) -> Bool {
        send(.ask(prompt.trimmingCharacters(in: .whitespacesAndNewlines)), directory: directory)
    }

    /// The Gateway's side: leaves `request` for Chat, then opens Chat. False
    /// when there is nothing to send, no state directory yet, Chat is not
    /// on this Mac, or the file could not be written.
    @discardableResult
    static func send(_ request: Request, directory: String) -> Bool {
        let payload = Payload(request, at: Date())
        guard payload.request != nil, let url = url(in: directory), NearAISuite.isInstalled(.chat),
              let data = try? JSONEncoder().encode(payload)
        else { return false }
        // Written whole under another name with this user's permissions
        // only, then renamed over any earlier one, so Chat never reads half
        // a file or one anybody else can read.
        let temporary = url.deletingLastPathComponent()
            .appendingPathComponent(".\(fileName).\(UUID().uuidString)")
        guard FileManager.default.createFile(
            atPath: temporary.path, contents: data, attributes: [.posixPermissions: 0o600])
        else { return false }
        guard rename(temporary.path, url.path) == 0 else {
            try? FileManager.default.removeItem(at: temporary)
            return false
        }
        NearAISuite.open(.chat)
        DistributedNotificationCenter.default().postNotificationName(
            ping, object: nil, userInfo: nil, deliverImmediately: true)
        return true
    }

    /// Chat's side: the request waiting for it, removed as it is read, or
    /// nil.
    static func take(directory: String) -> Request? {
        guard let url = url(in: directory), let data = try? Data(contentsOf: url) else { return nil }
        try? FileManager.default.removeItem(at: url)
        guard let payload = try? JSONDecoder().decode(Payload.self, from: data),
              Date().timeIntervalSince(payload.at) < freshness
        else { return nil }
        return payload.request
    }
}
