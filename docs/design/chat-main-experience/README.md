# Near AI Gateway — Chat-First Main Experience

Design specification and information-architecture contract for shifting Near AI Gateway to a ChatGPT-inspired primary workspace while preserving Gateway Monitor as a launchable secondary window and keeping the macOS Menu Bar and Edge Rail unchanged.

---

## 1. Information Architecture Shift

| Surface | Role | Launch & Focus Behavior | Source Reference |
| --- | --- | --- | --- |
| **Gateway Main (Chat)** | **Primary window** (default launch) | Opens on app start, Dock primary icon click, Menu Bar `Open Near AI Gateway`, and Edge Rail blue `N` tile. | New primary shell |
| **Gateway Monitor** | **Secondary window** (launchable on demand) | Opens via Chat sidebar launcher, Chat top-bar `Monitor` pill, `Tools` menu, Receipt `Open ledger`, Dock Monitor icon, or Menu Bar/Edge Rail deep links. | [`MonitorWindowView.swift`](../../../macos/Sources/TraceCommonsApp/Views/MonitorWindowView.swift) |
| **Menu Bar Strip & Popover** | **Unchanged OS surface** (`285px`) | Lives in the macOS top menu bar; provides live activity glance, pause/resume, tool quick-launch, and `Open Near AI Gateway` (focuses Chat). | [`MenuBarGlassPanel.swift`](../../../macos/Sources/TraceCommonsApp/Views/Monitor/MenuBarGlassPanel.swift) |
| **Right Edge Rail** | **Unchanged OS surface** (`3×72px` handle → `56px` rail + `336px` peek) | Pinned flush to the right screen edge; peeks `Private AI` and `Traces`; blue `N` tile raises Chat. | [`EdgeRailView.swift`](../../../macos/Sources/TraceCommonsApp/Views/EdgeRail/EdgeRailView.swift), [`EdgeRailController.swift`](../../../macos/Sources/TraceCommonsApp/Views/EdgeRail/EdgeRailController.swift) |

### Window Routing & Split View

- **Single focus by default**: Gateway launches with **Chat** focused and **Monitor** closed (`monitorOpen: false`), keeping day-to-day private inference front and center.
- **Floating or tiled Split View**: Opening Monitor floats it cleanly over the desktop (`activeWindow: 'monitor'`) with native macOS inactive dimming (`--inactive-dim`) on the background window, or tiles Chat and Monitor side-by-side when Split View is enabled.
- **Return path**: Monitor exposes a persistent `← Chat` return pill in its titlebar (and closing Monitor via its red window control returns focus directly to Chat).

---

## 2. ChatGPT-Inspired Main Window Anatomy & States

1. **Collapsible Left Sidebar (`256px`)**
   - Header: `near AI` wordmark, sidebar collapse control, and `New chat` button.
   - Instant `Search chats` filter across saved local threads.
   - Grouped local thread list: `Pinned`, `Today`, `Yesterday`, `Previous 7 days`.
   - **Gateway Monitor Launcher Card** (docked above account footer): displays live `Private AI · On` indicator + waiting-session badge count (`N waiting`), plus 4 direct destination pills (`Home`, `Private AI`, `Traces`, `Insights`).
   - Account footer: signed-in identity (`@alex.near`), live balance (`$14.80`), and Settings gear (opens Monitor → `Private AI`).

2. **Chat Top Bar**
   - Left: sidebar expand button (when collapsed) and **Model Picker** dropdown button showing the active model name, privacy tier icon, and chevron.
   - Right: clickable **TEE / Privacy Pill** (`Verified TEE`, `3P TEE`, or `Incognito` — opens the Attestation Receipt drawer), **Temporary chat** toggle (disables local thread persistence for ephemeral chats), persistent **Monitor** pill with live waiting badge, and **Split view** toggle.

3. **Empty / New Chat State**
   - Centered NEAR `N` mark, heading `Private chat on NEAR AI`, active model & tier summary, and 4 starter prompt cards:
     - 3 starter prompts populate and stream a simulated private conversation.
     - 1 coding-session card (`Launch Claude Code in Private AI`) launches `Gateway Monitor` at `Private AI` with the tool pre-selected.

4. **Active Thread (`720px` centered column)**
   - User turns render in subtle right-aligned glass bubbles (with optional attached file chip). All user-entered text is HTML-escaped prior to DOM insertion.
   - Assistant turns render full-width structured content (paragraphs, lists, inline code, and syntax-styled code blocks with per-block `Copy`), followed by a compact action/proof footer (`Copy`, `Regenerate`, model label, and clickable turn attestation pill).
   - Live streaming reveals tokens incrementally with an active `Stop` control and records completed calls to the shared ledger (`Gateway Chat` source, model, tier, proof status, token count, price, quote hash).

5. **Floating Bottom Composer**
   - Rounded composer input (`Ask privately…`; `Enter` sends, `Shift+Enter` inserts newline).
   - Inline toolbar: `+ Attach` (adds/removes local file context chip), `Tools` dropdown (`Claude Code`, `Codex`, `OpenCode` → launches Monitor → `Private AI`), opt-in `Collect trace` toggle (**off by default** per repository privacy contract), tier indicator dot, and `Send` / `Stop` button.
   - One-line dynamic footer disclosure beneath the composer reflecting the active tier:
     - `nearai`: `Verified in NEAR AI Confidential TEE · Chats stay on this Mac`
     - `external`: `Verified in 3P Confidential TEE · Chats stay on this Mac`
     - `incognito`: `Routed via NEAR AI gateway · No provider TEE · Chats stay on this Mac`

6. **Attestation Receipt Slide-Over Drawer**
   - Opens on the right side of the Chat window when clicking either the top-bar privacy pill or a turn's proof pill.
   - Displays proof status (`Verified` vs `Gateway only`), model ID & privacy tier, copyable TDX quote hash, enclave `MRTD` measurement, SHA-256 prompt/response hashes, tokens & priced cost, and an `Open in Private AI ledger` button routing to Monitor → `Private AI`.

---

## 3. NEAR Private AI 3-Tier Model Catalog & TDX Attestation Receipts

The model picker strictly orders groups **most-private-first**, matching `ModelTier::ORDER` in [`crates/trace-commons-contributor/src/managed/models.rs`](../../../crates/trace-commons-contributor/src/managed/models.rs) and the group headings in [`crates/trace-commons-contributor/src/managed/copy.rs`](../../../crates/trace-commons-contributor/src/managed/copy.rs):

| Order | Group Heading | Tier Key | Badge / Pill | Tone Token | Included Models | Hardware / Proof Guarantee |
| --- | --- | --- | --- | --- | --- | --- |
| **1** | `NEAR AI private models` | `nearai` | `Confidential TEE` / `Verified TEE` | Green (`--status-on`) | `Qwen/Qwen3.8-27B` (Default), `z-ai/glm-5.3` (Reasoning), `deepseek-ai/DeepSeek-V4.1-Flash-1017` (Fast), `z-ai/glm-5.3-flash` (Fast) | NEAR AI-hosted GPUs inside Intel TDX / H100 TEE; full quote & `MRTD` verification. |
| **2** | `External private models` | `external` | `3P Confidential TEE` / `3P TEE` | Blue (`--brand-blue`) | `moonshotai/kimi-k3` (256K), `z-ai/glm-5` (Balanced), `deepseek/deepseek-v3.2` (Code) | Third-party attested TDX enclaves (`Attested 3P`); verified provider receipt. |
| **3** | `Incognito models` | `incognito` | `Vendor via NEAR AI gateway` / `Incognito` | Amber (`--status-ask`) | `anthropic/claude-sonnet-5-5` (200K), `openai/gpt-6-sol` (400K) | Proxied via NEAR AI gateway under NEAR AI's account. **No provider TEE** — produces `Gateway only` signed receipt rather than enclave proof. |

### Receipt & Trace Collection Contract

- Per [`crates/trace-commons-contributor/src/routing/receipt.rs`](../../../crates/trace-commons-contributor/src/routing/receipt.rs), verified TEE calls bind `{model}:{requestHash}:{responseHash}` under the enclave's Ed25519 signing key matched against its TDX attestation report.
- `Collect trace` in the Chat composer is **opt-in and off by default**; chats remain local on the user's Mac unless explicitly collected and later reviewed/submitted in Monitor → `Traces`.

---

## 4. Launch Paths into Gateway Monitor & Return Path

| Monitor Tab | Internal Key | Entry Points | Primary Content & Return Path |
| --- | --- | --- | --- |
| **Home** | `home` | Chat sidebar `Home` pill, Chat top-bar `Monitor` pill, Dock Monitor icon | Watching status (`N sessions waiting for you ›`), `WAITING` / `CONTRIBUTED` / `CREDIT` tiles, `Private AI` summary, `MISSIONS`, `HISTORY`. Return via `← Chat` or close button. |
| **Private AI** | `inference` | Chat sidebar `Private AI` pill, Chat Settings gear, Chat `Tools` dropdown (`Claude Code`, `Codex`, `OpenCode`), Chat starter card, Receipt drawer `Open in Private AI ledger`, Menu Bar / Edge Rail tool buttons | `Private AI · On` card, coding tool launchers + inline launch confirmation sheet (with default model & `Launch` / `Cancel`), 24h totals (`Calls`, `Verified`, `Priced`), real-time **Calls Ledger** (including live `Gateway Chat` entries), `$14.80` balance, and `Private AI` flow map. |
| **Traces** | `traces` | Chat sidebar `Traces` pill, Menu Bar / Monitor nudge row (`N sessions waiting for you ›`), Edge Rail `Traces` peek | Expandable watched folder tree (`payments-api`, `dotfiles`, `trace-commons`), `Review` (opens Inspector) and `Submit` actions, toggleable 11-day `Shared / Kept` bar graph footer, and interactive `Traces` flow map. |
| **Insights** | `insights` | Chat sidebar `Insights` pill, Monitor segmented tab bar | `Private usage` summary, multi-series chart on `--bg-chart` (`Private AI` `#0091fd`, `Subscriptions` `#d95926`), and top models breakdown. |

---

## 5. Unchanged Menu Bar & Edge Rail Contracts

Both OS-level surfaces preserve their existing native SwiftUI structure and write boundaries:

- **Menu Bar Strip & Popover** ([`MenuBarGlassPanel.swift`](../../../macos/Sources/TraceCommonsApp/Views/Monitor/MenuBarGlassPanel.swift))
  - Strip renders the monochrome NEAR `N` mark, dual-axis mini activity bars (dimmed when paused), and the red decisions-owed badge when waiting sessions > 0.
  - Popover (`285px` wide) renders: top row (`near AI` wordmark + `Watching`, `Settings`, `Quit`), `PRIVATE AI` card with quick tool buttons (`Claude Code`, `Codex`, `OpenCode`), nudge & settlement estimate rows, `Shared / Kept` legend + 11-day bar graph, today's routed-calls glance (updating live as `Gateway Chat` calls complete), and `Open Near AI Gateway` (now focusing the primary Chat window) + `Check for Updates`.
  - **Write boundary**: Nothing is submitted from the popover; its only state write is pausing/resuming watching (`1 hour`, `Until morning`, `Until resumed`, `Resume`).

- **Right Edge Rail** ([`EdgeRailView.swift`](../../../macos/Sources/TraceCommonsApp/Views/EdgeRail/EdgeRailView.swift), [`EdgeRailController.swift`](../../../macos/Sources/TraceCommonsApp/Views/EdgeRail/EdgeRailController.swift))
  - Closed state: `3px × 72px` translucent vertical handle pinned at the right desktop edge (`edgeRailZoneWidth: 4`, `edgeRailHandleHeight: 72`).
  - Open state: `56px` icon rail (Shield → `Private AI` peek, 4-node T → `Traces` peek, horizontal rule, blue `N` mark → closes rail and focuses primary Chat window) paired with a `336px` peek card (`edgeRailPeekWidth` in native, scaled cleanly in wireframe).

---

## 6. UI Copy Guide & Design Token Compliance

- **Copy Rules** ([`docs/ui-copy-guide.md`](../../ui-copy-guide.md)):
  - **Rule 1–2 (Immediate-action verb labels)**: Buttons use 1–2 word verb/verb-object labels (`New chat`, `Copy`, `Regenerate`, `Send`, `Stop`, `Attach`, `Open in Private AI ledger`, `Launch`, `Cancel`, `Submit`, `Review`).
  - **Rule 3 & 10 (Context beside action; layout explains the screen)**: TEE/Incognito routing scope is shown in a single inline disclosure directly under the composer and inside the model picker/receipt drawer; no explanatory prose walls or duplicate chrome disclosures.
  - **Rule 6 (Navigation & values)**: Navigation items name sections (`Home`, `Private AI`, `Traces`, `Insights`); pause durations name values (`1 hour`, `Until morning`, `Until resumed`).
  - **Rule 9 (No unapproved notices)**: Zero unsolicited onboarding banners, alert cards, or persistent warning notices are added to the Chat or Monitor chrome.

- **Design Tokens** ([`design-tokens/glass.tokens.json`](../../../design-tokens/glass.tokens.json)):
  - Wireframe tokens are scoped strictly on `.gw-root` (`data-theme="dark"` matching `flatDark` and `data-theme="light"` matching `flatLight`), avoiding `:root` overrides.
  - Supports two review fidelities: **Flat Glass** (`data-fidelity="glass"`, translucent frosted panes and subtle depth) and **Wireframe** (`data-fidelity="wireframe"`, flat blueprint surfaces with `1.5px` structural rules and zero blur).
