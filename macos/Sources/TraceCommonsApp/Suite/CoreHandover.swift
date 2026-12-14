import AppKit
import Combine
import CryptoKit
import Foundation

/// Hands the shared core to the Gateway (fork, Ron 2026-12-11).
///
/// The NEAR AI apps share one core, run in process by whichever app opened
/// first; the others attach to it. Only the app that runs it can open a
/// trace's full text, so the Gateway asks for the core when it opens beside
/// another host:
///
/// 1. The Gateway, attached, posts "core wanted" every couple of seconds
///    for a while.
/// 2. The host (Chat or the Apps Manager) asks its core whether stopping
///    would cut anything off (`core_handover_ready`: a chat reply that is
///    streaming, a temporary chat, a coding session on the NEAR AI sign-in),
///    and asks again every couple of seconds while the Gateway runs.
/// 3. Once nothing would be cut off it stops its core and posts "core
///    released".
/// 4. The Gateway lets go of the stopping core and starts its own as soon
///    as the stopping core gives up the state directory's lock, then posts
///    "core hosted". A stopping core answers until it lets go of the lock,
///    so no app may attach between 3 and 4: it would stay on a core that
///    then goes.
/// 5. Every other app, the old host included, lets go at 3 and attaches at
///    4. If 4 does not come in time it starts as usual, which runs the core
///    when no app does.
///
/// The notifications go between this user's apps only and carry no data: a
/// short digest of the state directory, so apps on another state stay out.
@MainActor
final class CoreHandover {
    /// How often, and for how long, the Gateway asks.
    static let askEvery: Duration = .seconds(2)
    static let askFor: Duration = .seconds(30)
    /// How often a busy host asks its core again.
    static let checkEvery: Duration = .seconds(2)
    /// How long the Gateway waits for a released core's lock, and the
    /// others for the Gateway to say it runs the core, before starting as
    /// usual. A stopping core can take several seconds to end its pass.
    static let waitForRelease: TimeInterval = 20
    /// How long an app whose host quit waits for the Gateway to run the
    /// core before running it itself.
    static let waitForGateway: TimeInterval = 10

    static let wantedName = Notification.Name("ai.near.suite.core-wanted")
    static let releasedName = Notification.Name("ai.near.suite.core-released")
    static let hostedName = Notification.Name("ai.near.suite.core-hosted")

    /// Which state directory a notification is about: a digest, never the path.
    nonisolated static func key(for configDirectory: String) -> String {
        let digest = SHA256.hash(data: Data(configDirectory.utf8))
        return digest.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    private weak var model: AppModel?
    private let role: AppRole
    private let center = DistributedNotificationCenter.default()
    /// Kept for the app's life, as is this object (`NearAISuite.followCoreHost`).
    private var observers: [NSObjectProtocol] = []
    private var startupWatch: AnyCancellable?
    private var asking: Task<Void, Never>?
    private var checking: Task<Void, Never>?
    private var following = false
    /// How many "core hosted" have arrived (`nextHosted`).
    private var hostedCount = 0

    init(model: AppModel, role: AppRole = AppRole.current) {
        self.model = model
        self.role = role
        let handlers: [(Notification.Name, @MainActor (CoreHandover, String?) -> Void)] = [
            (Self.wantedName, { $0.wanted(key: $1) }),
            (Self.releasedName, { $0.released(key: $1) }),
            (Self.hostedName, { $0.hosted(key: $1) }),
        ]
        for (name, handle) in handlers {
            observers.append(center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                let key = note.object as? String
                MainActor.assumeIsolated {
                    guard let self else { return }
                    handle(self, key)
                }
            })
        }
        if role == .gateway {
            // `@Published` emits before the value is stored: look once the
            // start has landed.
            startupWatch = model.$startup.sink { [weak self] startup in
                guard case .running = startup else { return }
                Task { @MainActor in self?.askIfAttached() }
            }
        }
    }

    /// Whether the Gateway is open on this Mac.
    static var gatewayIsRunning: Bool {
        guard let identifier = NearAISuite.identifier(for: .gateway) else { return false }
        return !NSRunningApplication.runningApplications(withBundleIdentifier: identifier).isEmpty
    }

    /// How long an app whose host quit waits for another to run the core:
    /// while the Gateway runs, long enough for it to; otherwise not at all.
    func waitForHost() -> TimeInterval? {
        role != .gateway && Self.gatewayIsRunning ? Self.waitForGateway : nil
    }

    private func ours(_ key: String?) -> Bool {
        guard let model, !model.configDirectory.isEmpty else { return false }
        return key == Self.key(for: model.configDirectory)
    }

    private func post(_ name: Notification.Name) {
        guard let model, !model.configDirectory.isEmpty else { return }
        center.postNotificationName(
            name, object: Self.key(for: model.configDirectory), userInfo: nil, deliverImmediately: true)
    }

    // MARK: The Gateway

    private func askIfAttached() {
        guard role == .gateway, asking == nil, model?.isAttachedDaemon == true else { return }
        asking = Task { @MainActor [weak self] in
            let until = ContinuousClock.now + Self.askFor
            while ContinuousClock.now < until, !Task.isCancelled,
                  let self, self.model?.isAttachedDaemon == true {
                self.post(Self.wantedName)
                try? await Task.sleep(for: Self.askEvery)
            }
            self?.asking = nil
        }
    }

    // MARK: The host

    private func wanted(key: String?) {
        guard role != .gateway, checking == nil, ours(key), model?.hostsCore == true else { return }
        checking = Task { @MainActor [weak self] in
            while !Task.isCancelled, Self.gatewayIsRunning,
                  let model = self?.model, model.hostsCore {
                if await model.coreHandoverReady() == true {
                    guard let self, model.hostsCore else { break }
                    if model.stopCoreForHandover() {
                        // Counted before the release goes out, so the
                        // Gateway's answer cannot come first.
                        let hosted = self.nextHosted()
                        self.post(Self.releasedName)
                        await hosted.value
                    }
                    model.restartCore(preferring: .either)
                    break
                }
                try? await Task.sleep(for: Self.checkEvery)
            }
            self?.checking = nil
        }
    }

    // MARK: Every app attached to the host

    /// The host is stopping its core for the Gateway. The Gateway runs it
    /// as soon as it is free; every other app waits for that and attaches.
    private func released(key: String?) {
        guard !following, ours(key), let model, model.isAttachedDaemon else { return }
        following = true
        let hosted = nextHosted()
        model.dropAttachedCore()
        if role == .gateway {
            model.restartCore(preferring: .hostFirst(Self.waitForRelease)) { [weak self] _ in
                guard let self else { return }
                self.following = false
                if self.model?.hostsCore == true { self.post(Self.hostedName) }
            }
        } else {
            Task { @MainActor [weak self] in
                await hosted.value
                self?.model?.restartCore(preferring: .either)
                self?.following = false
            }
        }
    }

    private func hosted(key: String?) {
        guard ours(key) else { return }
        hostedCount += 1
    }

    /// Ends when the next "core hosted" arrives, or after `waitForRelease`.
    /// The count is read now, so one that arrives before the task first
    /// runs still ends it.
    private func nextHosted() -> Task<Void, Never> {
        let seen = hostedCount
        return Task { @MainActor [weak self] in
            let until = ContinuousClock.now + .seconds(Self.waitForRelease)
            while ContinuousClock.now < until, let self, self.hostedCount == seen {
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }
}

