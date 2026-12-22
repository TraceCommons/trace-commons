import Foundation
import Security
import XCTest
@testable import TCUpdates

/// The in-app companion install's rules and the order of its checks. A real
/// Developer ID signature cannot be made here, so the fixtures are ad hoc
/// signed: they must fail every requirement that names our team.
final class GatewayInstallerTests: XCTestCase {
    private var scratch: URL!
    private let directions: [(target: CompanionApp, host: String, hostCask: String, command: String)] = [
        (.gateway, "ai.tracecommons.shell.chat", "near-ai-chat", "brew install --cask trace-commons"),
        (.chat, "ai.tracecommons.shell", "trace-commons", "brew install --cask near-ai-chat"),
    ]

    override func setUpWithError() throws {
        scratch = FileManager.default.temporaryDirectory
            .appendingPathComponent("gateway-installer-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        // Undo the read-only directory before removing it.
        let locked = scratch.appendingPathComponent("locked")
        try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: locked.path)
        try? FileManager.default.removeItem(at: scratch)
    }

    func testInstallModeUsesTheCompanionsCaskWhenTheHostIsManaged() {
        for (target, host, hostCask, command) in directions {
            let unmanaged = HomebrewInstallState(isManaged: false, caskName: hostCask, caskroomPath: nil)
            let managed = HomebrewInstallState(isManaged: true, caskName: hostCask, caskroomPath: "/x")
            XCTAssertEqual(
                GatewayInstallPolicy.mode(target: target, hostIdentifier: host, homebrew: unmanaged), .inApp)
            XCTAssertEqual(
                GatewayInstallPolicy.mode(target: target, hostIdentifier: host, homebrew: managed),
                .homebrew(command: command))
        }
    }

    func testWrongHostFallsBackToBrowserAndCannotStartADownload() async {
        let fetched = Counter()
        let installer = GatewayInstaller(
            fetch: { _, _, _, _ in
                fetched.increment()
                throw GatewayInstallFailure.downloadHTTP
            },
            applicationsDirectory: scratch)
        let identifiers: [String?] = [
            nil, "", ".chat", "x.chatty", "other.chat", "ai.tracecommons.shell.staging",
            "ai.tracecommons.shell.staging.chat", "ai.tracecommons.shell.chat.chat",
            "ai.tracecommons.shell", "ai.tracecommons.shell.chat",
        ]
        for (target, host, hostCask, _) in directions {
            for identifier in identifiers where identifier != host {
                for managed in [true, false] {
                    let brew = HomebrewInstallState(isManaged: managed, caskName: hostCask, caskroomPath: nil)
                    XCTAssertEqual(
                        GatewayInstallPolicy.mode(target: target, hostIdentifier: identifier, homebrew: brew),
                        .browser, identifier ?? "nil")
                }
                guard let identifier else { continue }
                do {
                    _ = try await installer.install(
                        from: URL(string: "https://example.invalid/app.dmg")!, target: target,
                        hostIdentifier: identifier, progress: { _ in })
                    XCTFail("wrong host accepted: \(identifier)")
                } catch {
                    XCTAssertEqual(error as? GatewayInstallFailure, .signature, identifier)
                }
            }
        }
        XCTAssertEqual(fetched.value, 0)
    }

    /// The release requirement verified against Gateway 1.0.40 (2026-12-16)
    /// with the identifier pinned to each companion.
    func testRequirementsAreTheOnesTheReleasePasses() {
        let developerID = "anchor apple generic and certificate leaf[subject.OU] = \"KXSWJN7WY8\""
            + " and certificate 1[field.1.2.840.113635.100.6.2.6]"
            + " and certificate leaf[field.1.2.840.113635.100.6.1.13]"
        XCTAssertEqual(GatewayInstallPolicy.imageRequirement, developerID + " and notarized")
        XCTAssertEqual(
            GatewayInstallPolicy.appRequirement(target: .gateway),
            developerID + " and identifier \"ai.tracecommons.shell\"")
        XCTAssertEqual(
            GatewayInstallPolicy.appRequirement(target: .chat),
            developerID + " and identifier \"ai.tracecommons.shell.chat\"")
        // They parse: a malformed requirement would make every negative
        // test above pass while refusing the real release too.
        for requirement in [
            GatewayInstallPolicy.imageRequirement,
            GatewayInstallPolicy.appRequirement(target: .gateway),
            GatewayInstallPolicy.appRequirement(target: .chat),
        ] {
            var parsed: SecRequirement?
            XCTAssertEqual(SecRequirementCreateWithString(requirement as CFString, [], &parsed), errSecSuccess)
            XCTAssertNotNil(parsed)
        }
    }

    func testRedirectsMustBeHTTPS() {
        XCTAssertTrue(GatewayInstallPolicy.allowsRedirect(to: URL(string: "https://github.com/x.dmg")))
        XCTAssertFalse(GatewayInstallPolicy.allowsRedirect(to: URL(string: "http://github.com/x.dmg")))
        XCTAssertFalse(GatewayInstallPolicy.allowsRedirect(to: URL(string: "file:///tmp/x.dmg")))
        XCTAssertFalse(GatewayInstallPolicy.allowsRedirect(to: nil))
    }

    func testAdHocBundleFailsTheAppCheck() throws {
        for direction in directions {
            let app = try makeBundle(in: scratch, target: direction.target)
            let requirement = GatewayInstallPolicy.appRequirement(target: direction.target)
            XCTAssertThrowsError(try CodeCheck.verify(app, requirement: requirement, nested: true, failure: .signature)) {
                XCTAssertEqual($0 as? GatewayInstallFailure, .signature)
            }
        }
    }

    func testUnsignedImageIsNeverMounted() async throws {
        let image = try makeImage()
        let mounted = Counter()
        let installer = GatewayInstaller(
            fetch: { _, directory, _, _ in
                let copy = directory.appendingPathComponent("Companion.dmg")
                try FileManager.default.copyItem(at: image, to: copy)
                return copy
            },
            mount: { _, _ in
                mounted.increment()
                throw GatewayInstallFailure.mount
            },
            applicationsDirectory: scratch)
        for direction in directions {
            do {
                _ = try await installer.install(
                    from: URL(string: "https://example.invalid/app.dmg")!, target: direction.target,
                    hostIdentifier: direction.host, progress: { _ in })
                XCTFail("an ad hoc image must be refused")
            } catch {
                XCTAssertEqual(error as? GatewayInstallFailure, .imageSignature)
            }
        }
        XCTAssertEqual(mounted.value, 0)
    }

    func testExistingDestinationIsNeverReplaced() throws {
        let source = scratch.appendingPathComponent("source")
        let app = try makeBundle(in: source)
        let apps = scratch.appendingPathComponent("apps")
        try FileManager.default.createDirectory(at: apps, withIntermediateDirectories: true)
        let existing = apps.appendingPathComponent(app.lastPathComponent)
        try FileManager.default.createDirectory(at: existing, withIntermediateDirectories: true)
        let marker = existing.appendingPathComponent("keep")
        try Data("mine".utf8).write(to: marker)

        XCTAssertThrowsError(try GatewayInstaller.place(app: app, into: apps, requirement: lax)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .exists)
        }
        XCTAssertEqual(try Data(contentsOf: marker), Data("mine".utf8))
    }

    func testUnwritableDirectoryFallsBack() throws {
        let app = try makeBundle(in: scratch.appendingPathComponent("source"))
        let locked = scratch.appendingPathComponent("locked")
        try FileManager.default.createDirectory(at: locked, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: locked.path)

        XCTAssertThrowsError(try GatewayInstaller.place(app: app, into: locked, requirement: lax)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .notWritable)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: locked.path), [])
    }

    func testFailedCheckLeavesNoPartialCopy() throws {
        let app = try makeBundle(in: scratch.appendingPathComponent("source"))
        let apps = scratch.appendingPathComponent("apps")
        try FileManager.default.createDirectory(at: apps, withIntermediateDirectories: true)
        let strict = GatewayInstallPolicy.appRequirement(target: .gateway)

        XCTAssertThrowsError(try GatewayInstaller.place(app: app, into: apps, requirement: strict)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .signature)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: apps.path), [])
    }

    func testPlaceLandsTheApp() throws {
        let app = try makeBundle(in: scratch.appendingPathComponent("source"))
        let apps = scratch.appendingPathComponent("apps")
        try FileManager.default.createDirectory(at: apps, withIntermediateDirectories: true)

        let placed = try GatewayInstaller.place(app: app, into: apps, requirement: lax)
        XCTAssertEqual(placed.lastPathComponent, app.lastPathComponent)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: apps.path), [app.lastPathComponent])
        XCTAssertNoThrow(try CodeCheck.verify(placed, requirement: lax, nested: true, failure: .signature))
    }

    func testChatCopyRequiresItsOwnIdentifierAndCannotReplaceAnExistingApp() throws {
        let app = try makeBundle(in: scratch.appendingPathComponent("source"), target: .chat)
        let apps = scratch.appendingPathComponent("apps")
        try FileManager.default.createDirectory(at: apps, withIntermediateDirectories: true)

        // Use identifier-only requirements here to isolate the bundle check
        // from the Developer ID check, which rejects both ad hoc fixtures.
        let other = apps.appendingPathComponent(".NEAR AI Chat.app.installing")
        try Data("another install".utf8).write(to: other)
        XCTAssertThrowsError(try GatewayInstaller.place(app: app, into: apps, requirement: lax)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .signature)
        }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: apps.path), [other.lastPathComponent])
        let chat = "identifier \"ai.tracecommons.shell.chat\""
        let placed = try GatewayInstaller.place(app: app, into: apps, requirement: chat)
        XCTAssertEqual(placed.lastPathComponent, "NEAR AI Chat.app")
        XCTAssertThrowsError(try GatewayInstaller.place(app: app, into: apps, requirement: chat)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .exists)
        }
        XCTAssertNoThrow(try CodeCheck.verify(placed, requirement: chat, nested: true, failure: .signature))
        XCTAssertEqual(try Data(contentsOf: other), Data("another install".utf8))
    }

    func testOnlyAppIgnoresTheApplicationsLink() throws {
        let volume = scratch.appendingPathComponent("volume")
        let app = try makeBundle(in: volume)
        try FileManager.default.createSymbolicLink(
            at: volume.appendingPathComponent("Applications"), withDestinationURL: URL(fileURLWithPath: "/Applications"))
        XCTAssertEqual(try GatewayInstaller.onlyApp(in: volume).lastPathComponent, app.lastPathComponent)

        try Data().write(to: volume.appendingPathComponent("extra.txt"))
        XCTAssertThrowsError(try GatewayInstaller.onlyApp(in: volume)) {
            XCTAssertEqual($0 as? GatewayInstallFailure, .notOneApp)
        }
    }

    // MARK: Fixtures

    /// Satisfied by an ad hoc signature with the Gateway's id.
    private let lax = "identifier \"ai.tracecommons.shell\""

    /// A minimal app with the companion's id, ad hoc signed.
    private func makeBundle(in directory: URL, target: CompanionApp = .gateway) throws -> URL {
        let name = target == .gateway ? "Near.ai.app" : "NEAR AI Chat.app"
        let app = directory.appendingPathComponent(name, isDirectory: true)
        let macos = app.appendingPathComponent("Contents/MacOS", isDirectory: true)
        try FileManager.default.createDirectory(at: macos, withIntermediateDirectories: true)
        let plist: [String: Any] = [
            "CFBundleIdentifier": target == .gateway ? "ai.tracecommons.shell" : "ai.tracecommons.shell.chat",
            "CFBundleExecutable": "Near.ai",
            "CFBundlePackageType": "APPL",
        ]
        let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
        try data.write(to: app.appendingPathComponent("Contents/Info.plist"))
        try FileManager.default.copyItem(
            at: URL(fileURLWithPath: "/usr/bin/true"), to: macos.appendingPathComponent("Near.ai"))
        try run("/usr/bin/codesign", ["--force", "--sign", "-", app.path])
        return app
    }

    /// A small disk image, ad hoc signed.
    private func makeImage() throws -> URL {
        let image = scratch.appendingPathComponent("fixture.dmg")
        try run("/usr/bin/hdiutil", ["create", "-quiet", "-size", "1m", "-fs", "HFS+", "-volname", "T", image.path])
        try run("/usr/bin/xattr", ["-c", image.path])
        try run("/usr/bin/codesign", ["--force", "--sign", "-", image.path])
        return image
    }

    private func run(_ tool: String, _ arguments: [String]) throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: tool)
        process.arguments = arguments
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        try process.run()
        process.waitUntilExit()
        XCTAssertEqual(process.terminationStatus, 0, "\(tool) \(arguments.first ?? "")")
    }
}

private final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0
    var value: Int { lock.withLock { count } }
    func increment() { lock.withLock { count += 1 } }
}
