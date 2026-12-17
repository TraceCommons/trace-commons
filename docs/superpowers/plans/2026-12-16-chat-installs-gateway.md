# Chat Installs the Gateway Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One Install action in NEAR AI Chat downloads, checks and installs the Gateway on a Mac without one.

**Architecture:** The download, signature checks, mount and copy live in `TCUpdates` (no UI, testable with injected fetch/mount seams). A small observable model in `TraceCommonsApp/Suite` drives Explore's Gateway card and a one-time offer sheet in the Chat window. Words come from the shared Apps Manager copy table.

**Tech Stack:** Swift 6 / SwiftUI, Security.framework (`SecStaticCode`), `hdiutil`, `ditto`, URLSession; Rust copy table crossing the FFI.

**Spec:** `docs/superpowers/specs/2026-12-16-chat-installs-gateway-design.md`

## Global Constraints

- Team id `KXSWJN7WY8`; Gateway id = Chat's own id minus a trailing `.chat`; production Chat id `ai.tracecommons.shell.chat`.
- Download URL `AppsManagerEntry.gatewayDownload`; every hop https; body cap 1 GiB.
- Nothing mounted before the DMG passes its check; nothing installed unless the app passes; never overwrite; no admin prompt.
- Logs carry stage and failure labels only.
- No new dependency. Builds and tests through `~/.claude/turn-locks/turn.sh`.
- Approved wording (Zaki, 2026-12-16, "build it"): "Add the Gateway", "Not now", "Downloading the Gateway", "Checking the Gateway", "Installing the Gateway", "Install the Gateway with Homebrew:", "Copy", "Couldn't install the Gateway.", "Download in browser"; Install = `action_install`, body = `gateway_line`.

## Review Focus

- A DMG served by a compromised host or redirect: refused before mount (Task 2 test `testUnsignedImageIsNeverMounted`).
- A Gateway already in /Applications (other copy or other id): untouched (Task 2 `testExistingDestinationIsNeverReplaced`).
- A non-admin account: falls back to the browser, no partial bundle (Task 2 `testUnwritableDirectoryFallsBack`).
- A debug or staging Chat: browser button, never the in-app path (Task 2 `testInstallMode`).
- Quitting or cancelling mid-download: temp directory removed (cleanup in `defer`; reviewed, not unit-tested).

---

### Task 1: Copy

**Files:** Modify `crates/trace-commons-contributor/src/apps_manager_copy.rs`, `macos/Sources/TCShellCore/AppsManagerCopy.swift`, `macos/Sources/TraceCommonsApp/Suite/AppsManagerCatalog.swift`.

**Produces:** Rust fields and Swift properties (snake → camel): `gateway_offer_title`, `gateway_offer_not_now`, `gateway_downloading`, `gateway_checking`, `gateway_installing`, `gateway_homebrew_line`, `gateway_homebrew_copy`, `gateway_install_failed`, `gateway_download_in_browser`, with the approved strings in that order; `AppsManagerWords.<camel>` accessors.

- [ ] Add the fields; `apps_manager_copy_crosses_whole` (FFI abi test) already requires every string non-empty.
- [ ] `cargo check -p trace-commons-contributor`.

### Task 2: Installer core (TCUpdates)

**Files:** Create `macos/Sources/TCUpdates/GatewayInstaller.swift`, `macos/Tests/TCUpdatesTests/GatewayInstallerTests.swift`.

**Produces:**
- `public enum GatewayInstallFailure: String, Error { case downloadHTTP = "download_http", tooLarge = "too_large", imageSignature = "image_signature", mount, notOneApp = "not_one_app", signature, exists, notWritable = "not_writable", copy }`
- `public enum GatewayInstallStage: Equatable, Sendable { case downloading(fraction: Double?), checking, installing }`
- `public enum GatewayInstallMode: Equatable { case inApp, homebrew(command: String), browser }`
- `public enum GatewayInstallPolicy` with `teamIdentifier`, `maxBytes: Int64 = 1 << 30`, `gatewayIdentifier(forChat:) -> String?`, `imageRequirement: String`, `appRequirement(identifier:) -> String`, `mode(chatIdentifier: String?, homebrew: HomebrewInstallState) -> GatewayInstallMode`, `allowsRedirect(to: URL?) -> Bool`.
- `public enum CodeCheck { static func verify(_ url: URL, requirement: String, nested: Bool) throws(GatewayInstallFailure-able) }` — throws the failure the caller names.
- `public struct GatewayInstaller` with injected `fetch: (URL, Int64, progress) async throws -> URL`, `mount: (URL) throws -> MountedImage`, `applicationsDirectory: URL`; `func install(from: URL, chatIdentifier: String, progress:) async throws -> URL` and `static func place(app: URL, into: URL, requirement: String) throws -> URL`.

Tests (written first, run once at the end per repo rule):
- `testGatewayIdentifierDerivation` table: `ai.tracecommons.shell.chat`→`ai.tracecommons.shell`; `ai.tracecommons.shell`, `x.chatty`, `""`, `".chat"` → nil.
- `testInstallMode` table: production Chat unmanaged → `.inApp`; managed by `near-ai-chat` → `.homebrew("brew install --cask trace-commons")`; staging/debug id → `.browser`.
- `testRedirectsMustBeHTTPS`: https → true, http and nil → false.
- `testAdHocBundleFailsTheAppCheck`: ad hoc–signed tiny bundle with id `ai.tracecommons.shell` throws `.signature` against `appRequirement`.
- `testUnsignedImageIsNeverMounted`: fetch returns an ad hoc–signed DMG; `install` throws `.imageSignature`; mount spy never called.
- `testExistingDestinationIsNeverReplaced`, `testUnwritableDirectoryFallsBack` (`.notWritable`), `testFailedCheckLeavesNoPartialCopy`, `testPlaceLandsTheApp` (lax `identifier "ai.tracecommons.shell"` requirement; app at destination, no `.installing` left).

### Task 3: Chat UI

**Files:** Create `macos/Sources/TraceCommonsApp/Suite/GatewayInstall.swift`; modify `Suite/ExploreView.swift` (`gatewayCard(installed: false)` when host is `.chat`), `Views/Chat/ChatWindowView.swift` (offer sheet).

- `@MainActor @Observable final class GatewayInstallModel` (shared instance): `state: idle | running(GatewayInstallStage) | failed | homebrew(String)`, `start()`, `cancel()`; mode from `GatewayInstallPolicy.mode(chatIdentifier: Bundle.main.bundleIdentifier, homebrew: HomebrewDetector.detect())`; `.browser` mode opens the download URL as today. On success opens the Gateway.
- `GatewayInstallControl` view: Install button / progress with stage words / Homebrew line + command + Copy / failure line + Download in browser.
- Offer: `GatewayOffer.doneKey = "NearAIChatGatewayOfferDone"`; shown once when `AppRole.current == .chat`, Gateway not installed, key unset; "Not now" or finishing sets the key.

### Task 4: Verify

- [ ] `cargo test -p trace-commons-contributor-ffi --test abi -- apps_manager_copy` and `cargo test -p trace-commons-contributor apps_manager`; build the FFI dylib; full `swift test` (baseline 2182+28+1116+332+308, 0 failures); `cargo fmt --all -- --check`.
- [ ] Manual end-to-end per the spec's "Verification before merge", as far as this Mac allows (it has the Gateway installed, so the no-Gateway case runs against a scratch applications directory).
- [ ] Commit (deferred signing if the Mac is locked), whole-branch review on the strongest model.
