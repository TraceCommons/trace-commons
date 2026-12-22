import Foundation
import Security

/// Why an in-app companion install stopped. The raw value is a stable label,
/// never a URL, a path or a network error string, so it is safe to log.
public enum GatewayInstallFailure: String, Error, Sendable {
    case downloadHTTP = "download_http"
    case tooLarge = "too_large"
    case imageSignature = "image_signature"
    case mount
    case notOneApp = "not_one_app"
    case signature
    case exists
    case notWritable = "not_writable"
    case copy
    case cancelled
}

/// Where an install has got to, for the words beside its progress.
public enum GatewayInstallStage: Equatable, Sendable {
    /// `fraction` is nil while the size is unknown.
    case downloading(fraction: Double?)
    case checking
    case installing
}

/// The requested app, fixed by the caller before any download. Only its
/// production sibling may install it, and the image must contain this app.
public enum CompanionApp: Sendable, Equatable {
    case gateway, chat

    fileprivate var bundleIdentifier: String {
        switch self {
        case .gateway: HomebrewDetector.productionBundleIdentifier
        case .chat: HomebrewDetector.chatBundleIdentifier
        }
    }

    fileprivate var host: CompanionApp {
        switch self {
        case .gateway: .chat
        case .chat: .gateway
        }
    }
}

/// How the running app may install its companion.
public enum GatewayInstallMode: Equatable, Sendable {
    /// Download, check and install it here.
    case inApp
    /// Homebrew owns the running app. Show the companion's cask command.
    case homebrew(command: String)
    /// Any other build: the browser download, as before.
    case browser
}

/// The fixed rules of the in-app install (design:
/// docs/superpowers/specs/2026-12-16-chat-installs-gateway-design.md).
public enum GatewayInstallPolicy {
    /// The Developer ID team every release is signed by.
    public static let teamIdentifier = "KXSWJN7WY8"
    /// A download larger than this is refused. Today's DMG is ~140 MB.
    public static let maxBytes: Int64 = 1 << 30

    /// A Developer ID Application certificate of our team, as requirement
    /// clauses (joined with "and" below).
    private static var developerID: [String] {
        [
            "anchor apple generic",
            "certificate leaf[subject.OU] = \"\(teamIdentifier)\"",
            "certificate 1[field.1.2.840.113635.100.6.2.6]",
            "certificate leaf[field.1.2.840.113635.100.6.1.13]",
        ]
    }

    private static func all(_ clauses: [String]) -> String {
        clauses.joined(separator: " and ")
    }

    /// The disk image: ours, and notarized. The release staples the ticket
    /// to the DMG, so this holds offline.
    public static var imageRequirement: String { all(developerID + ["notarized"]) }

    /// Pin both the mounted app and its copy to the requested production
    /// bundle. The disk image's notarization is checked first.
    public static func appRequirement(target: CompanionApp) -> String {
        all(developerID + ["identifier \"\(target.bundleIdentifier)\""])
    }

    /// The downloads serve production releases. Only an unmanaged production
    /// sibling installs one in-app.
    public static func mode(
        target: CompanionApp, hostIdentifier: String?, homebrew: HomebrewInstallState
    ) -> GatewayInstallMode {
        guard hostIdentifier == target.host.bundleIdentifier else { return .browser }
        if homebrew.isManaged {
            guard let cask = HomebrewDetector.caskName(for: target.bundleIdentifier) else { return .browser }
            return .homebrew(command: "brew install --cask \(cask)")
        }
        return .inApp
    }

    /// Every hop of the download must stay on https.
    public static func allowsRedirect(to url: URL?) -> Bool {
        url?.scheme?.lowercased() == "https"
    }
}

/// Code-signature checks against a requirement, for a bundle or a disk image.
public enum CodeCheck {
    /// Throws `failure` unless the code at `url` is validly signed and meets
    /// `requirement`. `nested` also checks nested code and every
    /// architecture (for an app; a disk image has neither).
    public static func verify(
        _ url: URL, requirement: String, nested: Bool, failure: GatewayInstallFailure
    ) throws {
        var code: SecStaticCode?
        guard SecStaticCodeCreateWithPath(url as CFURL, [], &code) == errSecSuccess, let code else {
            throw failure
        }
        var req: SecRequirement?
        guard SecRequirementCreateWithString(requirement as CFString, [], &req) == errSecSuccess, let req else {
            throw failure
        }
        // Revocation is checked online, as Gatekeeper would for a browser
        // download: the installed copy carries no quarantine, so this is
        // the only place a revoked ticket or certificate can be caught.
        var flags: SecCSFlags = [SecCSFlags(rawValue: kSecCSStrictValidate), .enforceRevocationChecks]
        if nested {
            flags.insert(SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSCheckNestedCode))
        }
        guard SecStaticCodeCheckValidityWithErrors(code, flags, req, nil) == errSecSuccess else {
            throw failure
        }
    }
}

/// A mounted disk image, detached when `detach` is called.
public struct MountedImage: Sendable {
    public let mountPoint: URL
    public let detach: @Sendable () -> Void

    public init(mountPoint: URL, detach: @escaping @Sendable () -> Void) {
        self.mountPoint = mountPoint
        self.detach = detach
    }
}

/// Downloads, checks and installs the companion. The network and `hdiutil`
/// are seams, so the order of the checks is testable without either.
public struct GatewayInstaller: Sendable {
    public typealias Progress = @Sendable (GatewayInstallStage) -> Void
    /// Fetches `url` into `directory`, refusing more than `maxBytes`;
    /// returns the downloaded file.
    public typealias Fetch = @Sendable (_ url: URL, _ directory: URL, _ maxBytes: Int64, _ progress: @escaping Progress)
        async throws -> URL
    public typealias Mount = @Sendable (_ image: URL, _ directory: URL) throws -> MountedImage

    public let fetch: Fetch
    public let mount: Mount
    public let applicationsDirectory: URL

    public init(
        fetch: @escaping Fetch = GatewayDownload.fetch,
        mount: @escaping Mount = DiskImage.attach,
        applicationsDirectory: URL = URL(fileURLWithPath: "/Applications", isDirectory: true)
    ) {
        self.fetch = fetch
        self.mount = mount
        self.applicationsDirectory = applicationsDirectory
    }

    /// Installs the companion for this host and returns where it now is.
    /// Every path out removes the temporary directory and detaches the image.
    public func install(
        from url: URL, target: CompanionApp, hostIdentifier: String, progress: @escaping Progress
    ) async throws -> URL {
        guard hostIdentifier == target.host.bundleIdentifier else { throw GatewayInstallFailure.signature }
        let work = try Self.makeWorkDirectory()
        defer { try? FileManager.default.removeItem(at: work) }

        progress(.downloading(fraction: nil))
        let image = try await fetch(url, work, GatewayInstallPolicy.maxBytes, progress)
        try Task.checkCancellation()

        // Nothing reads the image's contents until it is ours.
        progress(.checking)
        try CodeCheck.verify(
            image, requirement: GatewayInstallPolicy.imageRequirement, nested: false, failure: .imageSignature)

        let mountDirectory = work.appendingPathComponent("mount", isDirectory: true)
        try? FileManager.default.createDirectory(at: mountDirectory, withIntermediateDirectories: true)
        let mounted: MountedImage
        do { mounted = try mount(image, mountDirectory) } catch { throw GatewayInstallFailure.mount }
        defer { mounted.detach() }

        let app = try Self.onlyApp(in: mounted.mountPoint)
        let requirement = GatewayInstallPolicy.appRequirement(target: target)
        try CodeCheck.verify(app, requirement: requirement, nested: true, failure: .signature)
        try Task.checkCancellation()

        progress(.installing)
        return try Self.place(app: app, into: applicationsDirectory, requirement: requirement)
    }

    /// The one app at the image's root. The release's `Applications` link
    /// and hidden entries are ignored; anything else is refused.
    static func onlyApp(in volume: URL) throws -> URL {
        let entries = (try? FileManager.default.contentsOfDirectory(
            at: volume, includingPropertiesForKeys: [.isSymbolicLinkKey], options: [.skipsHiddenFiles])) ?? []
        var apps: [URL] = []
        for entry in entries {
            let isLink = (try? entry.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == true
            if entry.lastPathComponent == "Applications", isLink { continue }
            guard entry.pathExtension == "app", !isLink else { throw GatewayInstallFailure.notOneApp }
            apps.append(entry)
        }
        guard apps.count == 1 else { throw GatewayInstallFailure.notOneApp }
        return apps[0]
    }

    /// Copies `app` into `directory` under its own name: never over
    /// anything already there, through a hidden partial copy that is
    /// checked again before it is renamed into place, and removed on any
    /// failure.
    public static func place(app: URL, into directory: URL, requirement: String) throws -> URL {
        let fm = FileManager.default
        let destination = directory.appendingPathComponent(app.lastPathComponent, isDirectory: true)
        // attributesOfItem does not follow a link, so a dangling one counts.
        if (try? fm.attributesOfItem(atPath: destination.path)) != nil {
            throw GatewayInstallFailure.exists
        }
        guard fm.isWritableFile(atPath: directory.path) else { throw GatewayInstallFailure.notWritable }

        // Only ever clean up this attempt's partial copy. Another process
        // may be installing the same companion at the same time.
        let partial = directory.appendingPathComponent(
            ".\(app.lastPathComponent).\(UUID().uuidString).installing", isDirectory: true)
        do {
            try ditto(app, partial)
            try CodeCheck.verify(partial, requirement: requirement, nested: true, failure: .signature)
            // Exclusive rename: fails rather than replace anything that
            // appeared there meanwhile, an empty folder included (plain
            // rename(2) would replace an empty directory).
            guard renamex_np(partial.path, destination.path, UInt32(RENAME_EXCL)) == 0 else {
                throw errno == EEXIST ? GatewayInstallFailure.exists : GatewayInstallFailure.copy
            }
        } catch {
            try? fm.removeItem(at: partial)
            if let failure = error as? GatewayInstallFailure { throw failure }
            throw GatewayInstallFailure.copy
        }
        return destination
    }

    private static func ditto(_ source: URL, _ destination: URL) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/ditto")
        process.arguments = [source.path, destination.path]
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch {
            throw isPermission(error) ? GatewayInstallFailure.notWritable : GatewayInstallFailure.copy
        }
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { throw GatewayInstallFailure.copy }
    }

    private static func isPermission(_ error: Error) -> Bool {
        let ns = error as NSError
        return ns.code == NSFileWriteNoPermissionError || ns.code == Int(EACCES) || ns.code == Int(EPERM)
    }

    /// A private (0700) directory for this install.
    static func makeWorkDirectory() throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("gateway-install-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        return url
    }
}

/// The download: https on every hop, and no more than the cap, stopped as
/// soon as it passes it.
public enum GatewayDownload {
    public static let fetch: GatewayInstaller.Fetch = { url, directory, maxBytes, progress in
        guard GatewayInstallPolicy.allowsRedirect(to: url) else { throw GatewayInstallFailure.downloadHTTP }
        let file = directory.appendingPathComponent("Companion.dmg")
        let watch = Watch(destination: file, maxBytes: maxBytes, progress: progress)
        // A session delegate, not a per-task one: the async download API
        // never reports bytes written to a task's delegate, and the cap
        // needs them.
        let session = URLSession(configuration: .ephemeral, delegate: watch, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let task = session.downloadTask(with: url)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                watch.start(continuation)
                task.resume()
            }
        } onCancel: {
            task.cancel()
        }
        return file
    }

    /// Refuses any redirect off https, reports progress, stops a download
    /// that passes the cap, and moves the finished file into place.
    final class Watch: NSObject, URLSessionDownloadDelegate, @unchecked Sendable {
        private let destination: URL
        private let maxBytes: Int64
        private let progress: GatewayInstaller.Progress
        private let lock = NSLock()
        private var continuation: CheckedContinuation<Void, Error>?
        private var failure: GatewayInstallFailure?
        private var lastPercent = -1

        init(destination: URL, maxBytes: Int64, progress: @escaping GatewayInstaller.Progress) {
            self.destination = destination
            self.maxBytes = maxBytes
            self.progress = progress
        }

        private var outcome: Result<Void, Error>?

        /// Resumes at once if the task already ended (a cancel can end it
        /// before it is resumed); otherwise when it ends.
        func start(_ continuation: CheckedContinuation<Void, Error>) {
            let ended = lock.withLock { () -> Result<Void, Error>? in
                if outcome == nil { self.continuation = continuation }
                return outcome
            }
            if let ended { continuation.resume(with: ended) }
        }

        private func note(_ failure: GatewayInstallFailure) {
            lock.withLock { if self.failure == nil { self.failure = failure } }
        }

        func urlSession(
            _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
        ) {
            if GatewayInstallPolicy.allowsRedirect(to: request.url) {
                completionHandler(request)
            } else {
                note(.downloadHTTP)
                completionHandler(nil)
            }
        }

        func urlSession(
            _ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData bytesWritten: Int64,
            totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64
        ) {
            if totalBytesWritten > maxBytes || totalBytesExpectedToWrite > maxBytes {
                note(.tooLarge)
                downloadTask.cancel()
                return
            }
            guard totalBytesExpectedToWrite > 0 else { return }
            let fraction = min(1, Double(totalBytesWritten) / Double(totalBytesExpectedToWrite))
            let percent = Int(fraction * 100)
            let report = lock.withLock { () -> Bool in
                guard percent != lastPercent else { return false }
                lastPercent = percent
                return true
            }
            if report { progress(.downloading(fraction: fraction)) }
        }

        func urlSession(
            _ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL
        ) {
            // The file at `location` is deleted when this returns.
            guard let http = downloadTask.response as? HTTPURLResponse, http.statusCode == 200,
                  GatewayInstallPolicy.allowsRedirect(to: http.url) else {
                return note(.downloadHTTP)
            }
            let size = (try? FileManager.default.attributesOfItem(atPath: location.path)[.size] as? Int64) ?? nil
            guard let size, size <= maxBytes else { return note(.tooLarge) }
            do { try FileManager.default.moveItem(at: location, to: destination) } catch { note(.downloadHTTP) }
        }

        func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
            let failure = lock.withLock { self.failure }
            let result: Result<Void, Error>
            if let failure {
                result = .failure(failure)
            } else if let error = error as? URLError, error.code == .cancelled {
                result = .failure(GatewayInstallFailure.cancelled)
            } else if error != nil || !FileManager.default.fileExists(atPath: destination.path) {
                result = .failure(GatewayInstallFailure.downloadHTTP)
            } else {
                result = .success(())
            }
            let continuation = lock.withLock { () -> CheckedContinuation<Void, Error>? in
                outcome = result
                defer { self.continuation = nil }
                return self.continuation
            }
            continuation?.resume(with: result)
        }
    }
}

/// `hdiutil`, read-only, hidden from Finder, at a random mount point.
public enum DiskImage {
    public static let attach: GatewayInstaller.Mount = { image, directory in
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/hdiutil")
        process.arguments = [
            "attach", "-nobrowse", "-readonly", "-noautoopen", "-plist",
            "-mountrandom", directory.path, image.path,
        ]
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        try process.run()
        let data = out.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0,
              let plist = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any],
              let entities = plist["system-entities"] as? [[String: Any]] else {
            throw GatewayInstallFailure.mount
        }
        let points = entities.compactMap { $0["mount-point"] as? String }
        guard points.count == 1, let point = points.first else {
            // Detach whatever did mount before refusing.
            for p in points { detach(p) }
            throw GatewayInstallFailure.mount
        }
        return MountedImage(mountPoint: URL(fileURLWithPath: point, isDirectory: true)) { detach(point) }
    }

    /// Detaches, forcing on a second attempt.
    static func detach(_ point: String) {
        for args in [["detach", point], ["detach", "-force", point]] {
            let process = Process()
            process.executableURL = URL(fileURLWithPath: "/usr/bin/hdiutil")
            process.arguments = args
            process.standardOutput = FileHandle.nullDevice
            process.standardError = FileHandle.nullDevice
            guard (try? process.run()) != nil else { continue }
            process.waitUntilExit()
            if process.terminationStatus == 0 { return }
        }
    }
}
