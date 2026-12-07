import Observation
import SwiftUI
import TCDesign
import TCShellCore

/// The Chat peek's read (owner, 2026-12-06): the most recent saved chats,
/// in the Chat sidebar's order, read only while the rail is open and only
/// while `chat_main_experience` is on. It reads and never writes: no
/// models, no drafts, no streams, unlike `ChatStore`.
@Observable
@MainActor
final class EdgeRailChatList {
    /// The most rows the peek lists.
    static let limit = 5

    /// One listed chat and its sidebar group, which is the row's time word.
    struct Row: Equatable, Identifiable {
        let thread: DaemonData.ChatThreadSummary
        let bucket: ChatThreadGrouping.Bucket
        var id: String { thread.id }
    }

    enum Phase: Equatable {
        /// Asked, and not answered yet.
        case awaiting
        /// A read answered; an empty list is a real "no saved chats".
        case loaded([Row])
        /// The read failed, or this daemon has no Chat: never a fake empty list.
        case unknown
    }

    private(set) var phase: Phase = .awaiting
    private var client: (any DaemonDataClient)?
    private var awaiting = false
    /// Whether a client was ever attached: before that, nothing to read.
    private var attached = false
    private var generation = 0

    init(client: (any DaemonDataClient)? = nil) {
        self.client = client
    }

    /// The saved chats the peek lists: temporary ones dropped, the `limit`
    /// most recently updated (owner, 2026-12-06: "the 5 most recent saved
    /// chats"; unlike the sidebar, a pinned chat gets no precedence). Each
    /// row carries its recency word (Today, Yesterday, ...), never Pinned.
    static func recent(
        _ threads: [DaemonData.ChatThreadSummary],
        now: Date = Date(),
        calendar: Calendar = .current
    ) -> [Row] {
        let newest = threads
            .filter { !$0.temporary }
            .sorted { lhs, rhs in
                lhs.updatedAt != rhs.updatedAt ? lhs.updatedAt > rhs.updatedAt : lhs.id < rhs.id
            }
            .prefix(limit)
        let startOfToday = calendar.startOfDay(for: now)
        let startOfYesterday = calendar.date(byAdding: .day, value: -1, to: startOfToday) ?? startOfToday
        let startOfPrevious7Days = calendar.date(byAdding: .day, value: -7, to: startOfToday) ?? startOfYesterday
        return newest.map { thread in
            let bucket: ChatThreadGrouping.Bucket =
                thread.updatedAt >= startOfToday ? .today
                : thread.updatedAt >= startOfYesterday ? .yesterday
                : thread.updatedAt >= startOfPrevious7Days ? .previous7Days
                : .older
            return Row(thread: thread, bucket: bucket)
        }
    }

    /// Attaches a client, dropping any read from an earlier one.
    func attach(_ client: (any DaemonDataClient)?, awaiting: Bool = false) {
        self.client = client
        self.awaiting = awaiting && client == nil
        attached = true
        generation += 1
        phase = client == nil && !self.awaiting ? .unknown : .awaiting
    }

    /// Reads once, then again on every chat thread change while the
    /// calling task lives (the rail's open task: a closed rail reads
    /// nothing and nothing ticks).
    func run() async {
        guard !awaiting else { return }
        await load()
        guard let client else { return }
        let mine = generation
        for await event in client.events() {
            if Task.isCancelled || mine != generation { return }
            switch event {
            case .chatThreadsChanged, .snapshot, .resyncRequired:
                await load()
            default:
                break
            }
        }
    }

    /// Reads again, once a client is attached: the peek asks for this each
    /// time it is shown.
    func reload() async {
        guard attached else { return }
        await load()
    }

    /// Reads every page of `chat_list_threads` (pinned order is the
    /// shell's, so the first page alone could miss an old pinned chat).
    func load() async {
        guard !awaiting else { return }
        guard let client else {
            phase = .unknown
            return
        }
        let mine = generation
        do {
            var all: [DaemonData.ChatThreadSummary] = []
            var seen: Set<String> = []
            var cursor: String?
            for _ in 0..<100 {
                let page = try await client.chatListThreads(query: nil, limit: nil, cursor: cursor)
                guard mine == generation else { return }
                for thread in page.threads where seen.insert(thread.id).inserted {
                    all.append(thread)
                }
                guard let next = page.nextCursor, !next.isEmpty, next != cursor else { break }
                cursor = next
            }
            phase = .loaded(Self.recent(all))
        } catch {
            // `notAvailableYet` included: a daemon with no Chat cannot say
            // there are none.
            guard mine == generation else { return }
            phase = .unknown
        }
    }
}

/// Where the Chat peek's three actions go. Each closes the rail first.
enum EdgeRailChatRoute: Equatable {
    /// A saved chat, opened in the Chat window.
    case thread(String)
    /// A new chat, as Cmd-N starts one.
    case newChat
    /// The Chat window as it was.
    case openChat

    @MainActor
    func perform(navigation: MainWindowNavigation?, close: () -> Void) {
        close()
        switch self {
        case .thread(let id):
            OpenMonitor.request(.chat(threadId: id))
        case .newChat:
            navigation?.requestNewChat()
            OpenMonitor.request(.chat(threadId: nil))
        case .openChat:
            OpenMonitor.request(.chat(threadId: nil))
        }
    }
}

/// The Chat peek's body: New chat, the recent saved chats, and Open Chat.
/// Every word is the core's (`ChatWords`, and the history table's "Status
/// unavailable" for a failed read). No badge, count or dot: it is a way
/// into Chat, not a notice (copy guide rule 9).
struct EdgeRailChatPeek: View {
    let list: EdgeRailChatList
    let go: (EdgeRailChatRoute) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            Button { go(.newChat) } label: {
                HStack(spacing: GlassTokens.Space.s2) {
                    Image(systemName: "plus")
                        .glassGlyph(11, weight: .semibold)
                        .accessibilityHidden(true)
                    Text(ChatWords.newChat)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(GlassButtonStyle(.glass, size: .inline))
            .accessibilityLabel(ChatWords.newChat)

            rows

            GlassHairline(GlassTokens.Color.rule.color)

            Button { go(.openChat) } label: {
                HStack(spacing: GlassTokens.Space.s2) {
                    Text(ChatWords.railOpenChat)
                        .glassType(GlassTokens.TypeScale.label)
                        .foregroundStyle(GlassColor.textPrimary)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    Image(systemName: "arrow.up.forward.app")
                        .glassGlyph(11, weight: .medium)
                        .foregroundStyle(GlassColor.textTertiary)
                        .accessibilityHidden(true)
                }
                .padding(.horizontal, GlassTokens.Space.s3)
                .padding(.vertical, GlassTokens.Space.s2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(GlassPressStyle())
            .accessibilityLabel(ChatWords.railOpenChat)
        }
    }

    @ViewBuilder
    private var rows: some View {
        switch list.phase {
        case .awaiting:
            HStack {
                Spacer(minLength: 0)
                SettingsAwaiting()
                Spacer(minLength: 0)
            }
            .padding(.vertical, GlassTokens.Space.s4)
        case .unknown:
            note(ShellWords.unavailableTitle ?? "")
        case .loaded(let rows) where rows.isEmpty:
            note(ChatWords.noChatsYet)
        case .loaded(let rows):
            VStack(alignment: .leading, spacing: 2) {
                ForEach(rows) { row in
                    EdgeRailChatRow(row: row) { go(.thread(row.thread.id)) }
                }
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text)
            .glassType(GlassTokens.TypeScale.caption)
            .foregroundStyle(GlassColor.textTertiary)
            .padding(.horizontal, GlassTokens.Space.s3)
            .padding(.vertical, GlassTokens.Space.s2)
    }
}

/// One saved chat: its title, and its sidebar group as when it was last
/// used (Pinned, Today, Yesterday, Previous 7 days, Older).
private struct EdgeRailChatRow: View {
    let row: EdgeRailChatList.Row
    let open: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: open) {
            HStack(spacing: GlassTokens.Space.s2) {
                Text(verbatim: row.thread.title)
                    .glassType(GlassTokens.TypeScale.label)
                    .foregroundStyle(GlassColor.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: GlassTokens.Space.s2)
                Text(ChatWords.groupHeading(for: row.bucket))
                    .glassType(GlassTokens.TypeScale.caption)
                    .foregroundStyle(GlassColor.textTertiary)
                    .lineLimit(1)
            }
            .padding(.horizontal, GlassTokens.Space.s3)
            .padding(.vertical, GlassTokens.Space.s2)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
            .background(
                RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                    .fill(hovering ? GlassTokens.Color.rowHover.color : Color.clear))
        }
        .buttonStyle(GlassPressStyle())
        .onHover { hovering = $0 }
        .accessibilityLabel(Text(verbatim: row.thread.title))
        .accessibilityValue(ChatWords.groupHeading(for: row.bucket))
    }
}
