# The NEAR AI launcher inside the Gateway: Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The production Gateway 1.0.36 hosts the NEAR AI launcher, with Chat, the launcher and the proof seal on by default.

**Architecture:** Flag defaults flip in the registry and the production profile gains the two capabilities. The launcher's words move to a core copy table exported over the C ABI. A Gateway with no Apps Manager bundle installed hosts the Apps window, the panel's app rows and the rail's mini chat itself.

**Tech Stack:** Rust (contributor, FFI), Swift/SwiftUI (macOS 14+), bash/python CI checks.

**Spec:** `docs/superpowers/specs/2026-12-09-launcher-in-gateway-design.md`

## Global Constraints

- macOS 14 floor; no new dependencies.
- No new notices (copy guide rule 9).
- `make-suite-bundles.sh` keeps refusing production builds.
- Run builds and heavy tests through `~/.claude/turn-locks/turn.sh build|test`.
- Per this repo's CLAUDE.md, tests run once after the last task.

## Review Focus

1. The Monitor offers a way to Chat and to the Apps window whenever each is available.
2. A Gateway with only itself installed: no card, row or menu item that opens nothing (Chat card hidden while Chat is off).
3. A dev suite with the Apps Manager bundle beside the Gateway: the Gateway still hands the shared surfaces to the Apps Manager and does not also host the launcher.
4. The Apps window never opens by itself at launch, on macOS 14 or 15.
5. A copy table that fails to decode leaves the launcher wordless rather than crashing (`?? ""` like the other tables).
6. An offline first launch of 1.0.36: the three flags are on with no manifest.

---

### Task 1: Flags on by default in production

**Files:**
- Modify: `crates/trace-commons-contributor/feature-flags/registry.json`, `profiles/{production,staging,testing}.json`
- Modify: `crates/trace-commons-contributor/src/feature_flags/tests.rs` (the `suite_and_proof_seal_flags_...` test)
- Modify: `crates/trace-commons-contributor-ffi/tests/build_channel.rs` (`feature_profile_capability_getter_matches_embedded_profile`)
- Modify: `docs/operator/feature-flags.md`, the plist fixtures if `test-macos-channel-plist.sh` asks

- [ ] Rewrite the Rust test as `chat_suite_and_proof_seal_are_on_by_default_everywhere`: for `chat_main_experience`, `near_ai_apps_suite`, `chat_proof_seal`, `def.default` is true; every profile's capabilities hold the flag's capability; no profile's `remote_enable` holds the flag; `build_profile_has_capability` is true for all three capabilities in every build.
- [ ] FFI test: `expected_suite` becomes 1 for every channel.
- [ ] Registry: the three default true; `registry_version` 10 in the registry and every profile. Production gains `chat_proof_seal_v1`, `near_ai_apps_suite_v1`. The three leave every `remote_enable`.
- [ ] Docs: one paragraph in `feature-flags.md` saying the three ship on by default from registry 10, and why they are not remote switches.

### Task 2: The launcher's words in a core table

**Files:**
- Create: `crates/trace-commons-contributor/src/apps_manager_copy.rs` (+ `pub mod` in `lib.rs`)
- Modify: `crates/trace-commons-contributor-ffi/src/lib.rs` (`tc_apps_manager_copy`), both `trace_commons.h` copies, `crates/trace-commons-contributor-ffi/tests/abi.rs`
- Create: `macos/Sources/TCBridge/TCAppsManager.swift`
- Modify: `macos/Sources/TraceCommonsApp/Suite/AppsManagerCatalog.swift`, `Suite/EdgeRailMiniChat.swift`

**Interfaces:**
- Produces: `apps_manager_copy() -> AppsManagerCopy` (Serialize, `&'static str` fields named as `AppsManagerWords`' in snake case, plus `chat_empty_heading`, `chat_placeholder_with_model` holding `{model}`, and `partners: Vec<PartnerCopy { id, name, line }>` for the five partner ids). `tc_apps_manager_copy() -> *mut c_char`. Swift `TCAppsManager.copy() -> Copy?`.

- [ ] ABI test `apps_manager_copy_crosses_whole`: decode the JSON, every string non-empty, partners ids are exactly `recordless, phone, market, financial-agent, cloud`, placeholder contains `{model}`.
- [ ] Rust module with today's Swift wording, verbatim.
- [ ] Swift: `AppsManagerWords` members read `TCAppsManager.copy()` (cached in a `static let table`, `?? ""` per member, as `MonitorWords.table` does); `AppsManagerEntry.partners` takes name/line from the table by id and keeps icons, partner tag and URLs in Swift; `ChatAppWords` reads the two chat strings.

### Task 3: The Gateway hosts the launcher

**Files:**
- Modify: `macos/Sources/TraceCommonsApp/Suite/AppRole.swift`, `Suite/SuiteApps.swift`, `Suite/AppsManagerView.swift`, `TraceCommonsAppMain.swift`, `Views/Monitor/MenuBarGlassPanel.swift`, `Views/EdgeRail/EdgeRailView.swift`
- Test: `macos/Tests/TraceCommonsAppTests/SuiteFeatureFlagsTests.swift`

**Interfaces:**
- Produces: `NearAISuite.hostsLauncher(role: AppRole = .current, suiteEnabled: Bool, appsManagerInstalled: Bool? = nil) -> Bool`: true for `.appsManager`; for `.gateway`, `suiteEnabled && drawsSharedSurfaces(...)`; false for `.chat`.
- Produces: `AppsManagerCards.onThisMac(role: AppRole, installed: [AppRole: Bool], chatInProcess: Bool) -> [AppsManagerCards.Card]` with `Card` cases `.chat, .menuBar, .gateway`. Chat shows when its bundle is installed, or in the Gateway when `chatInProcess`; Gateway shows when installed (always for the Gateway itself).

- [ ] Table tests: `hostsLauncher` over role x suiteEnabled x appsManagerInstalled; `onThisMac` over Gateway with chat on/off, Apps Manager with/without Chat and Gateway bundles.
- [ ] Gateway scenes: add the Apps window (`AppsManagerWindowScene` without its own `.commands`), suppressed at launch on macOS 15 and declared after the primary windows on 14.
- [ ] `OpenAppsManagerMenuItem`: in a Gateway that hosts the launcher, opens the Apps window in-process; the menu item shows when `hostsLauncher` or the bundle is installed.
- [ ] Panel: `SuiteMenuApps` shows where `hostsLauncher`; in the Gateway its Chat row opens `OpenMonitor.request(.chat(threadId: nil))` and its Gateway row opens the Monitor.
- [ ] Rail: the mini chat shows where `hostsLauncher`.
- [ ] `AppsManagerView` uses `onThisMac`; its Chat card in the Gateway opens the Chat window.
- [ ] Monitor top row (owner, 2026-12-09: "no navigation to app launcher or the chat app"): beside the existing Return to Chat button (shown while Chat is enabled), an Apps button, shown where `hostsLauncher`, opens the Apps window. Same inline glass style; label `AppsManagerWords.shortName` from the copy table, accessibility name `AppsManagerWords.open`.

### Verification (after Task 3)

- `RUSTFLAGS="-D warnings" cargo test -p trace-commons-contributor` and `-p trace-commons-contributor-ffi`, plus `--features near-ai-staging` for the FFI build_channel test.
- `cargo clippy` (repo allow-list), `cargo fmt --all -- --check`.
- `bash scripts/ci/test-feature-profiles.sh`, `bash scripts/ci/test-macos-channel-plist.sh`.
- FFI build, then full `swift test`.
- Production `.app` build launched from `.build`, checked through the accessibility API for the File menu item and the Apps window (no screen capture).
