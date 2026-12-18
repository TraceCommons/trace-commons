# NEAR AI Chat on Windows, as its own app

Status: approved, 2026-12-17 (Zaki: "proceed as recommended"). Owner decisions are marked (Zaki, 2026-12-17);
everything marked "Claude's call" may be changed in review.

## Intent

On macOS, NEAR AI Chat ships as its own app (#2400, #2403): the same
build as the Gateway, re-identified as Chat, signed and released in a DMG
and cask of its own, and able to install the Gateway in one step (#2404).
Windows ships one MSIX, "Near AI Gateway", with chat as a window inside
it. Windows gets the same split.

- "Standalone, chat users shouldn't need the gateway" (Zaki, 2026-12-17).
- Windows Chat installs the Gateway from inside the app, as macOS Chat
  does (Zaki, 2026-12-17: "yes").
- Testing on the user's Windows machine, `zakiwindows`, reached with
  `rex -S zakiwindows` (Zaki, 2026-12-17). It has .NET 8 and 9, git,
  cargo, and Gateway 1.0.40 installed from its MSIX.

## Goals

- A second signed MSIX, "NEAR AI Chat", built from the same Windows app
  in the same release, with its own package identity, Start-menu entry
  and `.appinstaller` update feed.
- Chat works on a PC with no Gateway: sign-in, chat, history, its own
  updates.
- Chat and the Gateway installed together work together: one core, shared
  sign-in and chat history, either app openable at any time.
- From Chat, one Install action puts the Gateway on the PC and opens it.

## Non-goals

- Windows on ARM. The release builds x64 only, as today.
- A slimmer Chat binary. Chat carries the Gateway's code and hides it.
- Changes to the Gateway's own behaviour beyond what sharing the core
  needs.
- Linux, Tauri.

## Anti-goals

- Chat that silently does nothing, or falls back to the Monitor, because
  the Gateway is running. Today a second app on the same state directory
  is refused (`DaemonHost.cs:332-336`, `ChatRouting.cs:114-117`); that
  must not be what a Chat user sees.
- Installing anything that is not our signed Gateway package.
- Asking for an administrator password.
- A second copy of the sign-in, or of the state directory.

## Approaches considered

1. **The same app, packaged twice.** Chosen (Claude's call, 2026-12-17;
   Zaki did not object). The release builds `TraceCommons.App` once and
   packs it into two MSIX files. The Chat package has its own identity,
   and the app decides at launch which one it is. This is how macOS does
   it (`chat-bundle.sh`), so the two platforms stay in step and Chat fixes
   land in one codebase.
2. A separate, slimmer Chat WinUI project holding only `Chat/` and the
   interop layer. Smaller download, but a second app to keep in step, and
   it does not match macOS.
3. Chat as an optional extra inside the Gateway's package. Ruled out: it
   would still need the Gateway's package.

## Design

### 1. Identity and role

- Chat package identity (Claude's call): `Name="Iqlusion.NearAIChat"`,
  the same Publisher as the Gateway, DisplayName "NEAR AI Chat", the same
  version as the release, x64.
- The app knows its role from its own package identity: package name
  `Iqlusion.NearAIChat` means Chat. Any other name, or no package at all,
  means the Gateway, as today. This mirrors macOS, which reads the role
  from the bundle (`AppRole.swift`). Unpackaged debug builds take an
  override from `NEAR_AI_APP_ROLE=chat`, as macOS debug builds do.
- The Chat manifest is derived from `windows/packaging/Package.appxmanifest`
  at build time by a script beside `stamp-package-identity.ps1`, as
  `chat-bundle.sh` derives Chat's Info.plist. It changes identity,
  display names, logos if Chat has its own, and drops:
  - the `tracecommons` protocol (invites belong to the Gateway, as on
    macOS),
  - the StartupTask (Chat does not start at login; Claude's call),
  - the `ManagedSessionHelper` application and its
    `near-ai-gateway-helper.exe` alias (the Gateway's).
  It keeps `runFullTrust`, `packageManagement` (Chat installs the Gateway
  and updates itself) and the disabled file-system and registry write
  virtualization with `unvirtualizedResources`. That keeps
  `%LOCALAPPDATA%\trace-commons` and `%LOCALAPPDATA%\TraceCommons` real,
  so both packages see the same state directory.
- `ManifestBrandTests` gets the Chat variant.

### 2. What Chat shows

In the Chat role the app opens straight into the chat window and shows
nothing of the Gateway: no Monitor, no rail, no tray icon, no onboarding
beyond sign-in. It follows macOS Chat (`NearAIChatShell`), including the
chat-role gating in the top bar and sidebar. Closing the last Chat window
quits Chat (Claude's call, as macOS Chat quits with its window).

### 2a. Session folders: Chat runs the core without them

The core refuses to start until both the Claude and Codex session folders
are declared (`roots_declared`, `daemon/settings.rs:1971`; the FFI reports
`roots-not-declared`). Those folders serve the Gateway's contribution,
and a Chat user never sees the Gateway's first run, which asks for them.

Chat starts the core in a chat-only mode (Claude's call; Zaki,
2026-12-17: "proceed as recommended"):

- A new start option, passed by the Chat role at start, never stored,
  lets the core start with the roots undeclared. Undeclared sources build
  no adapter and scan nothing (`crate::source::Undeclared`, the property
  the fail-closed-roots rule turns on), so this scans nothing.
- Nothing is written to the shared settings. A Gateway installed later
  still finds the roots undeclared and asks for them in its own first run;
  once declared, Chat's core reads them too, as the Gateway's does.
- The roots gate itself (`roots_declared`) stays the single definition;
  the option is checked beside it in the FFI start path, and only skips
  the refusal. A test pins that the option starts a core whose sources are
  all undeclared and that it never writes a declaration.
- Chat asks for sign-in only. Terms and Join are Gateway steps and stay
  there (Claude's call): they enrol the device for contribution, which a
  chat-only core does not do.

### 3. One core between the two apps

Both apps run the contributor core in process today, and only one may
hold the state directory's lock. macOS solves this with attach plus
`CoreHandover.swift`; Windows has the Rust side already (the named pipe
`\\.\pipe\trace-commons-daemon-<digest>`, `tc_daemon_attach` in the FFI)
but the Windows app never attaches. Port the macOS model:

- **Start:** an app tries to run the core. If the lock is held, it
  attaches over the pipe instead of falling back to the Monitor.
- **The Gateway takes the core:** the Gateway, attached to a core Chat
  runs, asks for it; Chat stops its core when `core_handover_ready` says
  nothing would be cut off; the Gateway starts its own as soon as the lock
  frees; Chat re-attaches. Same steps and timings as `CoreHandover.swift`.
- **Host quits:** the app still open starts its own core.
- **Signals between the apps:** named kernel events in the user's session
  (`Local\`), keyed by a short digest of the state directory, never the
  path, carrying no data (builder's call on the exact mechanism, as long
  as it is per-user and per-session).
- Sign-in is shared already: Credential Manager is per user, not per
  package, and the records are bound to the shared state directory.

### 4. Chat installs the Gateway

Where it appears (Claude's call; Zaki, 2026-12-17: "proceed as
recommended"): Windows has no Explore screen, and this work does not add
one. Instead:

- the one-time offer on Chat's first open on a PC with no Gateway, as on
  macOS;
- a menu item in Chat, "Add the Gateway", shown while no Gateway is
  installed, which starts the same install. The label is the offer title
  Zaki approved for macOS.

All wording is macOS Chat's, already approved (see the macOS spec,
`2026-12-16-chat-installs-gateway-design.md`, "Wording").

"Gateway installed" means `PackageManager.FindPackagesForUser` finds a
package named `Iqlusion.TraceCommons` with the expected Publisher.

The install:

1. `PackageManager.AddPackageByAppInstallerFileAsync` (or
   `RequestAddPackageByAppInstallerFileAsync`) with the Gateway's feed,
   `https://storage.googleapis.com/tracecommons-flatpak/windows/NearAIGateway.appinstaller`,
   a constant in `AppRoles` (`AppRoles.GatewayFeed`), never read from the network.
   This registers the feed, so the Gateway keeps updating itself as
   today.
2. Windows itself refuses a package whose signature does not chain to a
   trusted certificate or whose identity does not match the feed's
   `MainPackage`. After the call, Chat confirms the installed package's
   name and Publisher equal the constants. A mismatch is a failure.
3. Progress (downloading, installing) from the operation's progress
   callback; Cancel cancels it.
4. Open the Gateway through its package's app entry
   (`AppListEntry.LaunchAsync`).

No administrator password is needed: per-user MSIX install. Failure shows
the macOS failure line and a "Download in browser" button. That button
opens `https://github.com/TraceCommons/trace-commons/releases/latest`
(Claude's call): `https://gateway.near.ai/download/latest` serves only the
macOS DMG, even to a Windows browser (checked 2026-12-17), and opening the
raw `.appinstaller` needs the `ms-appinstaller:` protocol, which Windows
turns off by default. Logging is label-only.

**Gateways older than this change** (1.0.40 and earlier) never attach and
never ask for the core, so opened beside a Chat that holds the core they
show their "start refused" screen. Accepted, not worked around (Claude's
call): the Gateway's feed checks for updates on launch, so an old Gateway
moves to a version that knows the handover. Chat's "Gateway installed"
check is name and Publisher only, with no version floor.

Non-production builds (an unpackaged or staging Chat) keep the browser
button, as on macOS.

### 5. Updates

Chat's `AppUpdater` uses Chat's own feed,
`.../windows/NearAIChat.appinstaller` (Claude's call on the name), chosen
by role. Same `OnLaunch` and background settings as the Gateway's. Chat's
"Update and restart" relaunches Chat's own app entry, never the Gateway
(Claude's call); `UpdateRelaunch` takes the package identity from the
running role.

### 6. Release

In `release-apps.yml`'s `windows-app` job, after the Gateway MSIX is
built:

- derive the Chat manifest, stamp its version and Publisher, and pack the
  same build output into a second MSIX (one msbuild of the app, two
  packages: builder's call on whether that is a second msbuild pack or
  `makeappx` over the same layout);
- sign it with the same Trusted Signing step;
- install it on the runner beside the Gateway and run the same checks the
  Gateway gets (not virtualized, launches);
- write `NearAIChat.appinstaller` with `make-appinstaller.ps1
  -PackageName Iqlusion.NearAIChat -FeedName NearAIChat.appinstaller`;
- upload both, and attach `NEAR-AI-Chat_<ver>_x64.msix` and its `.sha256`
  to the GitHub release; the release notes link Chat's feed beside the
  Gateway's.

As on macOS, any Chat failure fails the Windows job (Claude's call): once
the Gateway hides chat, a release without Chat would take chat away.
Until then (Windows Gateway still has its chat window) this is
conservative but not forced.

### 7. The Gateway's own chat window

macOS removed chat from the Gateway (#2400). On Windows, the Gateway
keeps its chat window in this work, but only while Chat is not installed
(Claude's call). With Chat installed, the Gateway's chat entry points open
Chat instead, as macOS does (`openInChatApp`), so one core never has two
chat windows. Chat toasts activate Chat when it is installed. Invite
links stay with the Gateway, since Chat drops the `tracecommons`
protocol. Removing the Gateway's own chat window entirely is a separate
change, made once Chat on Windows has shipped.

## Testing

- Unit tests (Interop test project): role from package name; manifest
  derivation (identity, dropped extensions, kept virtualization flags);
  attach-or-host decision; installed-Gateway detection.
- On `zakiwindows`, by hand, with both MSIX files from a dispatched
  release build (or locally packed and signed with a test certificate):
  1. Chat alone: install, sign in, chat, quit, reopen.
  2. Chat, then install the Gateway from Chat: the Gateway opens and takes
     the core; Chat keeps working without a restart.
  3. Gateway, then Chat: Chat attaches; quitting the Gateway leaves Chat
     working.
  4. Uninstall the Gateway: Chat still works.
- CI: the release job's install-and-launch check on both packages.

## Constraints

- No new dependency. WinRT `PackageManager`, `Windows.ApplicationModel`,
  the existing FFI.
- Wording: macOS Chat's approved strings only. Anything new needs Zaki's
  approval before it ships (repo rule 9).
- Builds and tests through `~/.claude/turn-locks/turn.sh` on the Mac; on
  `zakiwindows`, by hand through rex.

## Left to the builder

- The exact inter-app signal mechanism (section 3).
- One pack or two for the MSIX files (section 6).
- Chat's logos: reuse the macOS Chat icon art if it exists in the repo,
  otherwise the Gateway's.
