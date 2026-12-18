# NEAR AI Chat on Windows Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the Windows app a second time as a standalone "NEAR AI Chat" MSIX that works without the Gateway, shares one core with it when both are installed, and installs the Gateway in one step.

**Architecture:** One build of `TraceCommons.App`, packed into two MSIX files; the app reads its role from its package name. Chat starts the core in a new chat-only mode that skips the session-roots refusal without writing settings. A second app attaches to the running core over the existing named pipe, and the Gateway takes the core over with the macOS handover protocol, signalled through per-user named events.

**Tech Stack:** Rust (contributor FFI), C# / WinUI 3 / .NET 8, WinRT `PackageManager`, PowerShell packaging scripts, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-17-windows-chat-app-design.md`

## Global Constraints

- No new dependency, Rust or NuGet.
- Wording: only macOS Chat's approved strings ("Add the Gateway", "Install", "Not now", "Downloading the Gateway", "Installing the Gateway", "Couldn't install the Gateway.", "Download in browser", "Cancel"), reached through the shared copy tables. No other new user-facing text.
- Chat package identity: `Name="Iqlusion.NearAIChat"`, the Gateway's Publisher, DisplayName "NEAR AI Chat", x64.
- Gateway constants: package name `Iqlusion.TraceCommons`; feed `https://storage.googleapis.com/tracecommons-flatpak/windows/NearAIGateway.appinstaller`. Chat feed: `.../windows/NearAIChat.appinstaller`. Browser fallback: `https://github.com/TraceCommons/trace-commons/releases/latest`.
- Logging is label-only: no URLs, paths or error text from the network.
- The roots rule stays defined once, in `daemon::settings::roots_declared`. Chat never writes a source declaration.
- The C ABI header exists twice (`crates/trace-commons-contributor-ffi/include/trace_commons.h`, `macos/Sources/CTraceCommons/include/trace_commons.h`); a new export goes in both, and `tests/header.rs` / `abi_header_surface.rs` must pass.
- Mac builds and tests through `~/.claude/turn-locks/turn.sh build|test "<label>" -- <cmd>`. C# tests run on `zakiwindows` (`rex -S zakiwindows`), on this branch fetched there, after `cargo build -p trace-commons-contributor-ffi` on that machine (a stale dylib fakes results).
- Per the repo's CLAUDE.md, tasks write their tests and run at most `cargo check`; the full suites run once after the last task (Task 10).

## Review Focus

1. The Gateway installed but never set up (roots undeclared) and opened while Chat runs the chat-only core: it must not take the core over (its own start would be refused). It attaches and shows its roots screen. Test in Task 4.
2. The Gateway asks for the core while Chat is streaming a reply: Chat keeps the core until `core_handover_ready` says yes. Test in Task 4.
3. Cancelling the Gateway install mid-download leaves no Gateway package registered and Chat usable. Test in Task 6.
4. The core's host quits (or the Gateway is uninstalled) while the other app is attached: that app starts its own core within the handover timeout. Test in Task 4.
5. A staging-channel Chat and a production Gateway: different state directories, so they never attach to each other or exchange signals. Test in Task 4 (signal names are keyed by the state-directory digest).

---

### Task 1: Chat-only core start in the FFI

**Files:**
- Modify: `crates/trace-commons-contributor-ffi/src/lib.rs` (beside `tc_daemon_start_with_settings`, ~1151)
- Modify: both `trace_commons.h` copies
- Test: `crates/trace-commons-contributor-ffi/tests/abi.rs`

**Interfaces:**
- Produces: `tc_daemon_start_chat_only(config_dir: *const c_char, err: *mut *mut c_char) -> *mut tc_handle`. Same store opening and `finish_daemon_start` as `tc_daemon_start`; applies no settings; does not call `roots_refusal`. The handle is freed like any start handle.

- [ ] **Step 1: Write the failing tests** in `abi.rs`:
  - `chat_only_start_runs_with_roots_undeclared`: fresh temp state dir; `tc_daemon_start` returns null with `roots-not-declared`; `tc_daemon_start_chat_only` returns a non-null handle; stop and free.
  - `chat_only_start_writes_no_declaration`: after a chat-only start and stop, `DaemonSettings::load` has `claude_source.is_none() && codex_source.is_none()`, and the settings file bytes are unchanged if it existed before.
- [ ] **Step 2:** `turn.sh test "ffi chat-only" -- cargo test -p trace-commons-contributor-ffi --test it -- 'abi::chat_only'`. Expected: FAIL, unresolved `tc_daemon_start_chat_only`.
- [ ] **Step 3:** Implement the export, its doc comment (why it skips the roots refusal: undeclared sources build no adapter and scan nothing), and the header lines in both copies.
- [ ] **Step 4:** `cargo check -p trace-commons-contributor-ffi --all-targets`.
- [ ] **Step 5:** Commit "Let Chat start the core without session folders".

### Task 2: Role from package identity, and the chat-only start in Interop

**Files:**
- Create: `windows/src/TraceCommons.Interop/Shell/AppRole.cs`
- Modify: `windows/src/TraceCommons.Interop/NativeMethods.cs`, `TcDaemon.cs`
- Test: `windows/tests/TraceCommons.Interop.Tests/AppRoleTests.cs`

**Interfaces:**
- Produces: `public enum AppRole { Gateway, Chat }`; `public static class AppRoles { public const string ChatPackageName = "Iqlusion.NearAIChat"; public const string GatewayPackageName = "Iqlusion.TraceCommons"; public static AppRole From(string? packageName, string? envOverride, bool isDebugBuild); }`. Chat when the package name equals `ChatPackageName`, or when unpackaged, debug, and `envOverride == "chat"` (`NEAR_AI_APP_ROLE`). Everything else is Gateway.
- Produces: `TcDaemon.StartChatOnly(string configDir)`, the same as the existing start, through `tc_daemon_start_chat_only`.

- [ ] **Step 1: Write the failing test** `AppRoleTests.From_cases`, table-driven: `("Iqlusion.NearAIChat", null, false) -> Chat`, `("Iqlusion.TraceCommons", "chat", true) -> Gateway`, `(null, "chat", true) -> Chat`, `(null, "chat", false) -> Gateway`, `(null, null, true) -> Gateway`.
- [ ] **Step 2:** Implement `AppRoles.From`, the P/Invoke, and `StartChatOnly`.
- [ ] **Step 3:** Commit "Tell Chat from the Gateway by package name on Windows".

### Task 3: Attach to a running core

**Files:**
- Modify: `NativeMethods.cs`, `TcDaemon.cs` (add `tc_daemon_attach`, `TcDaemon.Attach(string configDir)`)
- Create: `windows/src/TraceCommons.Interop/Shell/CoreStart.cs`
- Modify: `windows/src/TraceCommons.App/DaemonHost.cs` (~280-340)
- Test: `windows/tests/TraceCommons.Interop.Tests/CoreStartTests.cs`

**Interfaces:**
- Produces: `public enum CoreStartStep { Host, HostChatOnly, Attach, NeedsRoots, Refused }`; `public static class CoreStart { public static CoreStartStep After(AppRole role, string? startErrorLabel, string? attachErrorLabel); }`. With no start error: Host (Gateway) or HostChatOnly (Chat). On a lock-held start failure (`daemon-start-failed`), try attach: Attach if it succeeds, Refused if not. `roots-not-declared` gives NeedsRoots for the Gateway only; Chat never gets it, because it starts chat-only.
- `DaemonHost` runs the start for its role, then the attach on lock contention. An attached `TcDaemon` serves `CallAsync` and events as a started one does.

- [ ] **Step 1: Write the failing test** `CoreStartTests.After_cases`, table-driven over role × start label × attach label, including `(Gateway, "roots-not-declared", null) -> NeedsRoots` and `(Chat, "daemon-start-failed", null) -> Attach`.
- [ ] **Step 2:** Implement `CoreStart.After`, the P/Invoke and `Attach`, and the `DaemonHost` wiring. `ChatRouting`'s refused branch now runs only on `Refused`.
- [ ] **Step 3:** Commit "Attach to a running core on Windows instead of refusing".

### Task 4: Core handover between the two apps

**Files:**
- Create: `windows/src/TraceCommons.Interop/Shell/CoreHandover.cs` (the pure state machine)
- Create: `windows/src/TraceCommons.App/CoreHandoverSignals.cs` (named events)
- Modify: `DaemonHost.cs`, `App.xaml.cs`
- Test: `windows/tests/TraceCommons.Interop.Tests/CoreHandoverTests.cs`

**Interfaces:**
- Produces: `public enum HandoverSignal { CoreWanted, CoreReleased, CoreHosted }`; `public static string SignalName(HandoverSignal s, string stateDirDigest) => $"Local\\NearAI.{s}.{stateDirDigest}"`; `public static string StateDirDigest(string canonicalStateDir)` (first 16 hex of SHA-256, the same digest as `win_pipe.rs:85-90`).
- Produces: `public sealed class CoreHandover`, driven by inputs `(role, hosting, rootsDeclared, handoverReady, signal, now)` and returning actions `{ PostWanted, StopCoreAndPostReleased, StartCoreAndPostHosted, Reattach, StartOwnCore, None }`. Timings are macOS `CoreHandover.swift`'s constants, copied with a citation.
- The Gateway asks for the core only when `rootsDeclared`. Otherwise it stays attached (Review Focus 1).

- [ ] **Step 1: Write the failing tests** (`CoreHandoverTests`):
  - `gateway_with_roots_takes_core_from_chat`: Chat hosting; Gateway attached → PostWanted; Chat with handoverReady=false → None; then handoverReady=true → StopCoreAndPostReleased; Gateway on CoreReleased → StartCoreAndPostHosted; Chat on CoreHosted → Reattach.
  - `gateway_without_roots_never_asks` (Review Focus 1).
  - `host_gone_starts_own_core_after_timeout` (Review Focus 4).
  - `signal_names_differ_per_state_dir` (Review Focus 5).
- [ ] **Step 2:** Implement the state machine, the named-event signals (`EventWaitHandle` with `Local\` names, auto-reset, waited on a background thread), and the wiring.
- [ ] **Step 3:** Commit "Hand the core to the Gateway on Windows, as macOS does".

### Task 5: The Chat shell

**Files:**
- Modify: `windows/src/TraceCommons.App/App.xaml.cs`, `MainWindow.Chat.cs`, `MainWindow.Shell.cs`, `EdgeRailWindow.cs` (role gating)
- Modify: `windows/src/TraceCommons.Interop/Shell/ChatRouting.cs`
- Test: `windows/tests/TraceCommons.Interop.Tests/ChatRoutingTests.cs` (extend)

**Interfaces:**
- Consumes: `AppRole`, `CoreStart`.
- `ChatRouting.Window(...)` gains an `AppRole role` parameter: Chat always gets the chat window, never the Monitor or onboarding. Chat asks for sign-in only.
- In the Chat role: no tray icon, rail, Monitor or StartupTask registration. Closing the last chat window quits.
- In the Gateway role with Chat installed (`PackageManager.FindPackagesForUser("", AppRoles.ChatPackageName, publisher)` non-empty): chat entry points and chat toasts launch Chat's app entry, not the in-process chat window.

- [ ] **Step 1: Write the failing test** `ChatRoutingTests.Chat_role_always_opens_chat`, table-driven over startup states, with role Chat → the chat window.
- [ ] **Step 2:** Implement the routing and the gating.
- [ ] **Step 3:** Commit "Open Windows Chat straight into chat".

### Task 6: Chat installs the Gateway

**Files:**
- Create: `windows/src/TraceCommons.Interop/Shell/GatewayInstall.cs` (state and decisions)
- Create: `windows/src/TraceCommons.App/GatewayInstaller.cs` (PackageManager calls)
- Create: `windows/src/TraceCommons.App/Chat/ChatGatewayOffer.cs` (the one-time offer and the progress UI)
- Modify: the Chat menu (in `Chat/ChatTopBar.cs` or `ChatSidebar.cs`, wherever its menu lives), `ChatCopy.cs` (the wording)
- Test: `windows/tests/TraceCommons.Interop.Tests/GatewayInstallTests.cs`

**Interfaces:**
- Produces: `public enum GatewayInstallState { Idle, Downloading, Installing, Done, Failed }`; `public static class GatewayInstall { public static readonly Uri GatewayFeed; public static readonly Uri BrowserFallback; public static bool OffersInstall(AppRole role, bool gatewayInstalled, bool isProductionChat); public static bool ShowsOneTimeOffer(bool offerSeen, bool gatewayInstalled); public static bool IsOurGateway(string packageName, string publisher, string expectedPublisher); }`.
- `GatewayInstaller.InstallAsync(IProgress<double>, CancellationToken) -> Task<GatewayInstallState>` calls `PackageManager.AddPackageByAppInstallerFileAsync(GatewayFeed, AddPackageByAppInstallerOptions.None, PackageManager.GetDefaultPackageVolume())`. Afterwards it requires `IsOurGateway` on the installed package, then launches its first `AppListEntry`. Cancel cancels the operation.
- `isProductionChat`: package name is `Iqlusion.NearAIChat` and the channel is production. Otherwise the button opens `BrowserFallback`.
- The one-time offer's "seen" flag goes in `ShellPreferences`, written on Not now or on finishing.

- [ ] **Step 1: Write the failing tests** (`GatewayInstallTests`), table-driven: `OffersInstall`, `ShowsOneTimeOffer`, `IsOurGateway` (wrong name, wrong publisher → false), and `cancel_leaves_state_failed_not_done` (Review Focus 3: a cancelled `InstallAsync` returns Failed, and no Gateway package is found afterwards; run against a fake `IPackageInstaller` seam).
- [ ] **Step 2:** Implement, with failure labels `download`, `cancelled`, `not_ours`, `launch` (label-only logging).
- [ ] **Step 3:** Commit "Install the Gateway from Windows Chat".

### Task 7: Updates by role

**Files:**
- Modify: `windows/src/TraceCommons.App/AppUpdater.cs` (~47, ~154, ~186), `windows/src/TraceCommons.Interop/UpdateRelaunch.cs`
- Test: `windows/tests/TraceCommons.Interop.Tests/UpdateRelaunchTests.cs` (extend)

**Interfaces:**
- `AppUpdater.FeedUri` becomes `FeedUriFor(AppRole)`: Gateway → `NearAIGateway.appinstaller`, Chat → `NearAIChat.appinstaller`.
- `UpdateRelaunch` relaunches the running role's own package (`AppRoles.*PackageName`), never the other.

- [ ] **Step 1: Write the failing test** `UpdateRelaunchTests.Relaunch_targets_own_role`, table-driven over both roles.
- [ ] **Step 2:** Implement.
- [ ] **Step 3:** Commit "Update and relaunch Windows Chat from its own feed".

### Task 8: The Chat manifest

**Files:**
- Create: `windows/scripts/derive-chat-manifest.ps1` (`-GatewayManifest <path> -OutPath <path>`)
- Test: `windows/tests/TraceCommons.Interop.Tests/ManifestBrandTests.cs` (extend, running the script on the real manifest)

**Interfaces:**
- Produces: a manifest with Identity `Name="Iqlusion.NearAIChat"` (Publisher and Version untouched, for `stamp-package-identity.ps1` to stamp). DisplayName and VisualElements DisplayName are "NEAR AI Chat". The `tracecommons` protocol, the StartupTask, and the `ManagedSessionHelper` application with its alias are removed. `runFullTrust`, `packageManagement`, `unvirtualizedResources` and both `desktop6` virtualization `disabled` elements are kept.

- [ ] **Step 1: Write the failing test** `ManifestBrandTests.Chat_manifest_is_derived`: run the script into a temp file, then assert each item above by XPath.
- [ ] **Step 2:** Implement the script with `[xml]` edits, not text replace.
- [ ] **Step 3:** Commit "Derive the Windows Chat manifest from the Gateway's".

### Task 9: Release the Chat MSIX

**Files:**
- Modify: `.github/workflows/release-apps.yml` (`windows-app` job ~950-1327; the `publish` job ~1597)
- Modify: `docs/release-runbook.md` (a "NEAR AI Chat on Windows" subsection)
- Test: `crates/trace-commons-contributor/tests/release_pipeline.rs` (extend)

**Interfaces:**
- After the Gateway MSIX is built and signed: derive the Chat manifest, stamp it with the same version and `$env:CERT_SUBJECT`, and pack the same build output into `NEAR-AI-Chat_<ver>_x64.msix`. Sign it with `sign-with-trusted-signing.ps1`, install it beside the Gateway, and run the same not-virtualized check. Then `make-appinstaller.ps1 -PackageName Iqlusion.NearAIChat -FeedName NearAIChat.appinstaller`, upload both with the Gateway's cache settings, and attach the MSIX and its `.sha256` to the release. The notes link Chat's feed.
- Any Chat step failing fails the job.

- [ ] **Step 1: Write the failing test** `release_pipeline::windows_release_ships_chat_msix`: the workflow text contains the `derive-chat-manifest.ps1` call, `-PackageName Iqlusion.NearAIChat`, `NearAIChat.appinstaller` and the Chat MSIX upload.
- [ ] **Step 2:** Implement, and write the runbook subsection.
- [ ] **Step 3:** Commit "Release NEAR AI Chat as its own Windows MSIX".

### Task 10: Full verification

- [ ] **Step 1 (Mac):**
  - `turn.sh test "ffi" -- cargo test -p trace-commons-contributor-ffi`
  - `RUSTFLAGS="-D warnings" cargo test -p trace-commons-contributor --test it -- 'release_pipeline::'`
  - clippy with the repo allow-list
  - `cargo fmt --all -- --check`
- [ ] **Step 2 (zakiwindows):**
  - fetch the branch
  - `cargo build -p trace-commons-contributor-ffi`
  - `dotnet test windows/tests/TraceCommons.Interop.Tests`
  - build the app
  - Compare against a `main` baseline run on the same machine.
- [ ] **Step 3 (zakiwindows, by hand):** pack both MSIX files locally with a test certificate, or take them from a dispatched release build, and run the spec's four test scenarios. Record each result.
- [ ] **Step 4:** Whole-branch review, then a PR. No merge without Zaki's instruction.
