# Near AI Gateway — Chat-First Main Experience Engineering Plan

**Date:** 2026-12-04  
**Status:** Implementation-ready engineering plan (pending owner approval on copy & notice items in §4.5)  
**Reference Design:** `docs/design/chat-main-experience/README.md` & `docs/design/chat-main-experience/index.html`  
**Governance:** `AGENTS.md`, `CLAUDE.md`, `docs/ui-copy-guide.md`, `docs/trace-commons.md`, `docs/near-ai-and-subscription-routing.md`

---

## Executive Summary

Promote **Near AI Gateway Chat** to the primary desktop window while preserving **Gateway Monitor** (`Home`, `Private AI`, `Traces`, `Insights`) as a first-class, on-demand secondary window and keeping the **Menu Bar** popover and **Edge Rail** visually and behaviorally intact.

- **Primary / Secondary Window Shift**: Generic app launch, Dock reopen, Menu Bar `Open Near AI Gateway`, and the Edge Rail blue mark open **Chat** (`WindowID.chat`) when `chat_main_experience` is enabled. Section/tool deep links (`Private AI`, `Traces`, `Insights`, `Home`, coding-tool launches, notifications) continue opening **Monitor** (`WindowID.monitor`), which adds a `← Chat` titlebar pill and returns focus cleanly to Chat on close.
- **Privacy & Attestation First**: Chat routes exclusively through a daemon-owned embedded IronWire instance (`ChatRoute`) in `mode = "full"` with `trusted_backends = ["nearai"]`, `bodies = false`, and `receipts = true` verified by `NearAiQuoteAttestor` + `PinProvider`. Chats stay strictly on-device (`0600` WAL SQLite); `Temporary` threads never touch disk; `Collect trace` is off by default and always ask-first (`NotifyOnly`).
- **Lead Platform & Parity (`#1173 D1`)**: Native macOS SwiftUI (`macos/`) is the lead client and parity target, followed by Linux GTK (`crates/trace-commons-contributor-gtk/`) and Windows WinUI (`windows/`). **Zero new Tauri work** is planned.
- **Licensing & Dependency Invariants (`AGENTS.md`)**: Every touched crate (`trace-commons-protocol`, `trace-commons-contributor-sources`, `trace-commons-contributor`, `trace-commons-contributor-ffi`, `trace-commons-contributor-gtk`, `macos/`, `windows/`) remains strictly **`MIT OR Apache-2.0`** with **zero AGPL dependencies**, **zero AGPL file headers**, and **zero new third-party Cargo dependencies** (`rusqlite`, `reqwest`, `tokio`, `serde_json`, `sha2`, `uuid`, `chrono`, `ironwire_proxy`, and `trace-commons-attestation` are already in `crates/trace-commons-contributor/Cargo.toml`).

---

## 1. Architecture & System Boundaries

```text
+------------------------------------------------------------------------------+
|  macOS SwiftUI Shell (macos/) — Lead Client (GTK & WinUI mirror in Phase 3)  |
|  +-----------------------+    +-------------------------+  +---------------+ |
|  | ChatWindowView (Main) |<-->| MonitorWindowView (2nd) |  | MenuBar &     | |
|  |  ChatStore (@Obs)     |    |  Inference/Traces/Home  |  | EdgeRail      | |
|  +-----------+-----------+    +------------+------------+  +-------+-------+ |
|              |                             |                       |         |
|  TCShellCore (ChatModels, ChatCopy, ScreenState, LaunchRouting)    |         |
|  TCBridge (tc_call, tc_subscribe_with_accepts, tc_chat_copy_json,  |         |
|            tc_chat_tier_disclosure_line)                           |         |
+--------------|-----------------------------|-----------------------|---------+
               v  C ABI (in-process EmbeddedDaemon or 0700 Unix socket/pipe)
+------------------------------------------------------------------------------+
|  Rust Contributor Daemon (crates/trace-commons-contributor, MIT/Apache-2.0)  |
|                                                                              |
|  IPC (9 chat_* methods)          Isolated chat_events (broadcast 1024)       |
|  Control events (broadcast 256)  <-- EVENT_INFERENCE_CALL_ADDED / USAGE      |
|         |                                     ^                              |
|         v                                     |                              |
|  ChatService                                  |                              |
|   |-- ChatStore (0600 WAL chat.sqlite) / EphemeralStore (RAM-only Temporary) |
|   |-- trace_export --> TRAJECTORY_STAGING_SUBDIR (Letta v1, NotifyOnly)      |
|   |                    --> watcher --> queue (redacted title) --> preview    |
|   |                    --> envelope::build_redactor (fail-closed) --> Submit |
|   `-- ChatRoute (embedded IronWire, 127.0.0.1:0, <state_dir>/chat-route/)    |
|        |-- mode="full", trusted_backends=["nearai"], bodies=false            |
|        |-- NearAiQuoteAttestor + DaemonShared::near_ai_pins (DCAP + pins)    |
|        `-- ChatLedger (SOURCE_GATEWAY_CHAT="gateway-chat", ID offset 1<<48)  |
|             `--> merged into inference_map, network_data, insights_glance,   |
|                  insights_week (live feed to Monitor, Menu Bar, Insights)    |
+------------------------------------------------------------------------------+
                                     |
                                     v  HTTPS OpenAI Chat Completions (SSE)
                         NEAR AI Gateway (channel::NEAR_AI_INFERENCE_BASE)
```

### System Boundary Invariants
- **Single source of truth in Rust**: Model catalog (`managed/models.rs`), privacy tier classification (`ModelTier::ORDER`), balance preflight (`MIN_LAUNCH_BALANCE_NANOS`), TDX verification (`NearAiQuoteAttestor`), local storage, trace redaction, feature flags (`registry.json`), and UI copy (`chat_copy.rs`) live exclusively in Rust. Shells never fetch `/v1/models`, compute trust tiers, or author prose.
- **Control-plane isolation**: Streaming SSE deltas emit on a dedicated `DaemonShared::chat_events` (`broadcast::channel(1024)`) opt-in bus, never on `DaemonShared::events` (`broadcast::channel(256)`), so heavy streaming can never lag Monitor, Menu Bar, or queue notifications.
- **Automatic Private AI Ledger unification**: `ChatRoute` writes content-free exchange accounting rows into `<state_dir>/chat-route/ledger.sqlite`. `ChatLedger` merges these rows into Monitor → `Private AI`, Monitor → `Insights`, and Menu Bar glance immediately on turn completion and receipt settlement.

---

## 2. Rust Contributor Daemon & C FFI Contract

### 2.1 Model Catalog, Dedicated `ChatRoute` & TDX Receipt Evidence

1. **Model Catalog & Selection (`crates/trace-commons-contributor/src/managed/models.rs`)**:
   - Reuse `chat_models`, `ChatModel`, `EXCLUDED`, `fetch`, `ModelTier` (`NearAi`, `External`, `Incognito`, `Unknown`), `ModelTier::ORDER` (`[NearAi, External, Incognito]`), and `DaemonShared::model_catalogue` (`CatalogueCache`, 15m TTL, `<state_dir>/managed-model-catalogue.json`).
   - Add `pub fn default_for_chat(models: &[ChatModel]) -> Option<&ChatModel>`: picks the most private tier strictly below `Incognito` (`NearAi`, else `External`), matches `PRIVATE_PREFERRED` (`Qwen/Qwen3.8-27B`, `z-ai/glm-5.3`, `deepseek-ai/DeepSeek-V4.1-Flash-1017`, `z-ai/glm-5.3-flash`, `Qwen/Qwen3.6-27B-FP8`, then External `moonshotai/kimi-k3`, `z-ai/glm-5`, `deepseek/deepseek-v3.2`), falling back to the first model in that pool, and only falls back to `Incognito` if no TEE model exists in the catalog.
   - Add `pub fn select_for_chat(requested: Option<&str>, models: &[ChatModel]) -> Result<&ChatModel, ManagedError>`: fail-closed (`Err(ManagedError::ModelUnavailable)`) if a user-requested model is absent; never silently substitutes or downgrades a `NearAi`/`External` selection to `Incognito`.

2. **Dedicated Embedded IronWire `ChatRoute` (`crates/trace-commons-contributor/src/daemon/chat/route.rs`)**:
   - Modeled on `ManagedRoute` (`managed/route.rs`) and `claude_desktop::Connection` (`daemon/claude_desktop.rs`); decoupled from the coding-tool `private_inference` toggle so Chat works whenever NEAR AI sign-in is active (even if `private_inference` is `Off` or `RunningElsewhere`).
   - Uses `managed::route::ironwire_config` + `embed_options` with `capture.enabled = true`, `capture.bodies = false`, `capture.receipts = true`, `privacy.mode = "full"`, `trusted_backends = ["nearai"]`, and `base_url = managed::route::near_ai_base_url()` (`channel::NEAR_AI_INFERENCE_BASE`). Never enables `CredentialFiles::Discover` (cannot leak to local Claude/Codex subscriptions or env API keys).
   - Attaches `NearAiQuoteAttestor` via `attach_signer_attestor` sharing `DaemonShared::near_ai_pins`.
   - Sends OpenAI Chat Completions (`POST http://127.0.0.1:{chat_port}/openai/v1/chat/completions`, `"stream": true`, `"stream_options": {"include_usage": true}`), which yields `signature_kind: "provider_tee"` receipts for TEE models.
   - Binds lazily on `port = 0` inside `<state_dir>/chat-route/` (`0700`), rebuilds automatically when `near_ai_credential_changes` increments, and shuts down inside `EmbeddedDaemon::close`.
   - Preflight checks before streaming: NEAR AI sign-in via `nearai_credential::session::runtime_snapshot` (refuse `chat-near-ai-sign-in-required`) and fresh balance check reusing `managed::funds_for_first_calls` (`MIN_LAUNCH_BALANCE_NANOS = 100_000_000`, refuse `chat-near-ai-balance-too-low`; `null` uncapped balance or `BalanceReport::Unavailable` never falsely refuses).

3. **Verified Quote Evidence (`crates/trace-commons-contributor/src/routing/proof_attestor.rs`)**:
   - Add `pub struct VerifiedModelEvidence { pub quote_sha256: String, pub mrtd: String, pub verified_at_unix: u64 }`.
   - Populate from `VerifiedQuote` inside `NearAiQuoteAttestor::earn`, cached alongside `(model, pins_digest)` with identical `FRESH_TTL` / `pins.digest` invalidation. Expose `pub fn verified_evidence(&self, model: &str) -> Option<VerifiedModelEvidence>`.
   - After SSE completion, bind the exchange row from `chat-route/ledger.sqlite` by `upstream_id` (`chat_id`), attach `quote_sha256` and `mrtd` **only** when `proof == ProofStatus::Verified`, persist into `chat_receipts` (or RAM for `Temporary`), and emit `chat_receipt_updated`.

4. **Automatic Ledger Integration (Monitor, Menu Bar, Insights)**:
   - Add `pub const SOURCE_GATEWAY_CHAT: &str = "gateway-chat";` in `crates/trace-commons-contributor-sources/src/source/mod.rs` (matches `[a-z0-9-]` required by `trajectory::validate_source_name`).
   - Add `ToolSpec` in `daemon/inference_map.rs::TOOLS` with `source: SOURCE_GATEWAY_CHAT`, `name: "Gateway Chat"`, `harness: None`, `family: None`, `endpoints: &[]` (empty `endpoints` prevents misattributing third-party `/v1/chat/completions` traffic on the shared proxy).
   - Wrap `ChatRoute`'s ledger in `ChatLedger` (live `IronWireLedger` + read-only SQLite fallback when idle). Tag merged rows with `AttributedExchange { row: RoutedExchange, origin: LedgerOrigin }` and offset `GatewayChat` row IDs by `const CHAT_LEDGER_ID_OFFSET: i64 = 1_i64 << 48;` (strictly `> 0` as required by `network_data::handle_proof`, disjoint from shared SQLite rowids, and reversible for proof lookups).
   - Merge `ChatLedger` into all four readers:
     - `daemon/inference_map.rs::ledger_rows` (`inference_calls`, `inference_activity`, `tool_destinations`)
     - `daemon/network_data.rs::handle_summary` (via `managed_history::merge`) & `handle_proof`
     - `daemon/insights_glance.rs::handle_glance` (Menu Bar live glance)
     - `daemon/insights_week.rs::fold_ledger_after_refresh` (Monitor → `Insights`)
   - Immediately after turn completion and receipt settlement, call `chat_ledger.refresh().await` and publish `EVENT_INFERENCE_CALL_ADDED`, `EVENT_USAGE_CHANGED`, and `EVENT_STATUS_CHANGED`.

### 2.2 Local Persistence (`chat.sqlite`), `EphemeralStore` & Opt-In Trace Staging

- **SQLite layout (`crates/trace-commons-contributor/src/config.rs` & `daemon/chat/store.rs`)**:
  - `pub const DAEMON_CHAT_DB_FILE: &str = "chat.sqlite";` inside `ConfigStore::dir()` (`0700`, respecting `TRACE_COMMONS_CONTRIBUTOR_DIR`, `trace-commons-staging`, and `TC_DEV_DRY_RUN`).
  - Opened `0600` in WAL mode (`PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;`) with `SQLITE_OPEN_NOFOLLOW` + ancestor/sidecar `symlink_metadata` checks (matching `routing/managed_history.rs`).
  - Included in `ConfigStore::wipe()` (`chat.sqlite`, `-wal`, `-shm`, `chat-route/`, `chat-attachments/`); deliberately excluded from `ENROLLMENT_FILES` so Trace Commons `unenroll` does not erase local chats.
  - Attachments read via `trace_commons_contributor_platform::local_files::open_import_file` (refuses symlinks/FIFOs/devices), bounded to UTF-8 (`MAX_ATTACHMENT_BYTES = 256 KiB`, `MAX_TURN_ATTACHMENTS_BYTES = 1 MiB`, `MAX_ATTACHMENTS_PER_TURN = 8`), storing only basename (`display_name`, never full paths).

```sql
-- PRAGMA user_version = 1
CREATE TABLE chat_threads (
    id             TEXT PRIMARY KEY,              -- UUIDv4
    title          TEXT NOT NULL,                 -- derived from first user turn (<= 120 chars)
    model_id       TEXT NOT NULL,
    pinned         INTEGER NOT NULL DEFAULT 0,    -- 0 | 1
    collect_trace  INTEGER NOT NULL DEFAULT 0,    -- opt-in; ALWAYS 0 by default
    created_at     TEXT NOT NULL,                 -- RFC 3339 UTC
    updated_at     TEXT NOT NULL                  -- RFC 3339 UTC
);
CREATE TABLE chat_messages (
    id             TEXT PRIMARY KEY,              -- UUIDv4
    thread_id      TEXT NOT NULL REFERENCES chat_threads(id) ON DELETE CASCADE,
    seq            INTEGER NOT NULL,              -- 1-based monotonic per thread
    role           TEXT NOT NULL,                 -- 'user' | 'assistant'
    content        TEXT NOT NULL,
    model_id       TEXT,
    tier           TEXT,                          -- 'near_ai' | 'external' | 'incognito' | 'unknown'
    status         TEXT NOT NULL,                 -- 'streaming' | 'complete' | 'cancelled' | 'error'
    error_label    TEXT,                          -- fixed content-free error label
    created_at     TEXT NOT NULL,
    UNIQUE(thread_id, seq)
);
CREATE TABLE chat_attachments (
    id             TEXT PRIMARY KEY,
    message_id     TEXT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    display_name   TEXT NOT NULL,                 -- basename only
    media_type     TEXT NOT NULL,
    byte_len       INTEGER NOT NULL,
    content_sha256 TEXT NOT NULL,
    content_text   TEXT NOT NULL                  -- bounded UTF-8 (<= 256 KiB)
);
CREATE TABLE chat_receipts (
    message_id      TEXT PRIMARY KEY REFERENCES chat_messages(id) ON DELETE CASCADE,
    chat_id         TEXT,                         -- upstream chatcmpl-* id
    ledger_row_id   INTEGER,                      -- namespaced inference_calls id
    model_id        TEXT NOT NULL,
    tier            TEXT NOT NULL,
    proof_status    TEXT NOT NULL,                -- ProofStatus::as_str() | 'unrecorded'
    signature_kind  TEXT,                         -- 'provider_tee' | 'gateway' | 'unrecognised'
    signing_algo    TEXT,                         -- 'ed25519'
    signing_address TEXT,
    quote_sha256    TEXT,                         -- non-null ONLY when proof_status == 'verified'
    mrtd            TEXT,                         -- non-null ONLY when proof_status == 'verified'
    request_sha256  TEXT,
    response_sha256 TEXT,
    input_tokens    INTEGER,
    output_tokens   INTEGER,
    priced_micros   INTEGER,
    verified_at     TEXT
);
CREATE TABLE chat_trace_exports (
    thread_id         TEXT PRIMARY KEY REFERENCES chat_threads(id) ON DELETE CASCADE,
    last_exported_seq INTEGER NOT NULL,
    staged_filename   TEXT NOT NULL,
    exported_at       TEXT NOT NULL
);
CREATE INDEX idx_chat_threads_updated ON chat_threads(pinned DESC, updated_at DESC);
CREATE INDEX idx_chat_messages_thread_seq ON chat_messages(thread_id, seq);
```

- **`EphemeralStore` (`temporary: true`)**: Leaf `Mutex<HashMap<Uuid, EphemeralThread>>` (never held across `.await`, capped at `MAX_EPHEMERAL_THREADS = 16`). Zero writes to `chat.sqlite`, `chat-attachments/`, or `TRAJECTORY_STAGING_SUBDIR`; `ChatRoute` runs with `bodies = false` (metadata-only ledger rows remain for billing/proof transparency). Switching an existing persistent thread to temporary (or vice versa) is disallowed. `collect_trace: true` on a temporary thread is hard-rejected with `ERR_BAD_PARAMS` (`"chat-temporary-cannot-collect"`). Dropped immediately on `chat_delete_thread` or daemon shutdown.
- **Opt-In `Collect trace` Pipeline (`daemon/chat/trace_export.rs`)**:
  1. Off by default (`collect_trace = false` on every new thread; cannot be remotely enabled via feature flag).
  2. When enabled on a non-temporary thread with completed turns, writes Letta Trajectory v1 JSONL (`{"role":"meta","source":"gateway-chat","model":"...","timestamp":"..."}` followed by completed `user`/`assistant` turns, including inline attachment context sent to the model so redaction scrubs it) atomically (`config::write_atomic_0600`) to `<state_dir>/<TRAJECTORY_STAGING_SUBDIR>/gateway-chat-{thread_id}.jsonl`.
  3. Scoped watcher refresh discovers the file via `TrajectorySource` (`ProjectMode::NotifyOnly` always — never auto-armed), runs `queue::title_of` (`envelope::build_deterministic_preview_redactor`), and enqueues `QueueState::Pending` in Monitor → `Traces`.
  4. User inspects via `preview` / `tc_preview_open` and explicitly clicks `Submit` (`approve`), which runs fail-closed `envelope::build_redactor` (`DeterministicTraceRedactor` + optional `sidecar`/`self-hosted` `PrivacyFilterAdapter`; retired client-side `near-ai` second scan ignored), builds `TraceContributionEnvelope` (`ironclaw.trace_contribution.v1`, clamped to `MAX_ENVELOPE_BYTES`, carrying `witness_provenance_class`: `provider_tee_final_call` / `gateway_final_call` / `unattested`), and uploads only when Terms are not held.
  5. Toggling `collect_trace` back to `false` or calling `chat_delete_thread` unlinks the staged `.jsonl` and marks any still-`Pending` queue entry `Superseded` (already-submitted history uses the existing `withdraw` flow).

### 2.3 Canonical IPC Contract & Isolated Streaming Events (`daemon/ipc.rs`)

All 9 methods are registered in `METHODS`, `ASYNC_ONLY_METHODS`, and dispatched in `handle_request_async` -> `super::chat::handle_async`. All params use `#[serde(deny_unknown_fields)]`.

| IPC Method | Dry-Run Local? | Request Params (JSON) | Result Payload (JSON) |
| --- | --- | --- | --- |
| `chat_list_models` | Yes (`cache_only: true`) | `{ "cache_only"?: bool }` | `{ "models": [ChatModel], "default": string\|null, "tier_order": ["near_ai","external","incognito"], "favorites": [string] }` |
| `chat_list_threads` | Yes | `{ "query"?: string, "limit"?: u32, "cursor"?: string }` | `{ "threads": [ChatThreadSummary], "next_cursor": string\|null }` |
| `chat_get_thread` | Yes | `{ "thread_id": uuid }` | `{ "thread": ChatThreadSummary, "messages": [ChatMessage] }` |
| `chat_create_thread` | Yes | `{ "model_id"?: string, "temporary"?: bool, "collect_trace"?: bool }` | `{ "thread": ChatThreadSummary }` |
| `chat_update_thread` | Yes | `{ "thread_id": uuid, "title"?: string, "model_id"?: string, "pinned"?: bool, "collect_trace"?: bool }` | `{ "thread": ChatThreadSummary }` (handles rename, model switch, pin/unpin, and `collect_trace` stage/unstage) |
| `chat_send_message` | **No** (network) | `{ "thread_id"?: uuid, "model_id"?: string, "temporary"?: bool, "collect_trace"?: bool, "content": string, "attachments"?: [{ "display_name", "media_type", "content_text"?, "path"? }], "regenerate_message_id"?: uuid }` | `{ "thread_id": uuid, "user_message_id": uuid, "assistant_message_id": uuid, "stream_id": uuid, "model_id": string, "tier": string }` |
| `chat_cancel_stream` | Yes | `{ "stream_id": uuid }` | `{ "cancelled": bool }` (triggers stream `watch`/cancellation token; finalizes partial message as `"cancelled"`) |
| `chat_delete_thread` | Yes | `{ "thread_id": uuid }` | `{ "deleted": bool }` (cancels active stream, deletes DB/ephemeral entry, unstages pending trajectory) |
| `chat_get_receipt` | Yes | `{ "message_id": uuid }` | `{ "found": bool, "receipt": ChatReceipt\|null }` |

**Canonical Wire Shapes** (shared 1:1 between Rust serde and Swift `TCShellCore` `CodingKeys`):
- `ChatThreadSummary`: `{ id, title, model_id, tier, pinned, collect_trace, temporary, message_count, created_at, updated_at, last_proof }`
- `ChatMessage`: `{ id, seq, role, content, model_id, tier, status ("streaming"|"complete"|"cancelled"|"error"), error_label, created_at, attachments: [{ id, display_name, media_type, byte_len, content_sha256? }], receipt_summary: { proof, model_id, tier, priced_micros, input_tokens, output_tokens }|null }`
- `ChatReceipt`: `{ message_id, chat_id, ledger_row_id, model_id, tier, proof, signature_kind, signing_algo, signing_address, quote_sha256, mrtd, request_sha256, response_sha256, input_tokens, output_tokens, priced_micros, verified_at }`
- **Fixed Content-Free Error Labels (`IpcError.message`)**: `chat-near-ai-sign-in-required`, `chat-near-ai-balance-too-low`, `chat-model-unavailable`, `chat-thread-not-found`, `chat-stream-already-active`, `chat-temporary-cannot-collect`, `chat-attachment-too-large`, `chat-attachment-invalid`, `chat-storage-unavailable`, `chat-upstream-failed`, `chat-upstream-rate-limited`, `chat-upstream-timeout`.

**Isolated Opt-In Streaming Bus (`DaemonShared::chat_events: broadcast::Sender<Event>`, capacity `1024`)**:
Register 5 constants in `OPT_IN_EVENTS`. Both `serve_connection` and `tc_subscribe_with_accepts` (`subscribe_inner`) `tokio::select!` on `chat_events` **only** when the subscriber explicitly opts in via `accepts`. SSE deltas are coalesced every `30 ms` or `256 B` on UTF-8 char boundaries (staying well under `MAX_LINE_BYTES` 1 MiB):

| Event Name (`OPT_IN_EVENTS`) | Payload Fields |
| --- | --- |
| `chat_stream_delta` | `{ "stream_id", "thread_id", "message_id", "seq": u64, "delta": string }` |
| `chat_stream_done` | `{ "stream_id", "thread_id", "message_id", "status": "complete"\|"cancelled", "model_id", "tier", "proof": "pending"\|..., "input_tokens", "output_tokens", "priced_micros" }` |
| `chat_stream_error` | `{ "stream_id", "thread_id", "message_id", "error_label" }` |
| `chat_receipt_updated` | `{ "thread_id", "message_id", "proof", "tier", "model_id", "ledger_row_id", "quote_sha256"?, "mrtd"? }` |
| `chat_threads_changed` | `{ "thread_id", "reason": "created"\|"updated"\|"deleted" }` |

### 2.4 C ABI Exports & Centralized Copy (`crates/trace-commons-contributor-ffi/` & `chat_copy.rs`)

Because `tc_call` and `tc_subscribe_with_accepts` already carry all 9 IPC methods and 5 opt-in events across embedded and attached handles, Chat adds **zero new opaque handle types** (`AllocKind` unchanged) and exactly **two** handle-free C ABI exports in `crates/trace-commons-contributor-ffi/src/lib.rs`, `crates/trace-commons-contributor-ffi/include/trace_commons.h`, and `macos/Sources/CTraceCommons/include/trace_commons.h`:

```c
/* Gateway Chat words (chat_copy::chat_copy). Free with tc_string_free. NULL only on caught panic. */
char* tc_chat_copy_json(void);

/* 1-line composer tier disclosure for "near_ai" | "external" | "incognito" (unknown/NULL fails closed
 * to the "incognito" line, which claims the least). Free with tc_string_free. */
char* tc_chat_tier_disclosure_line(const char* tier);
```

- **`crates/trace-commons-contributor/src/chat_copy.rs`** (exported as `pub mod chat_copy;` in `lib.rs`):
  - Defines `ChatCopy` (`#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]`), `CHAT_PLACEHOLDERS: &[&str] = &["model", "count", "tool", "tier", "title", "language", "file_name", "proof"]`, `chat_copy() -> ChatCopy`, and `tier_disclosure(ModelTier) -> &'static str`.
  - **Reuses existing tables (Rule 8)**: model group headings from `managed/copy.rs` (`model_group_near_ai`, `model_group_external`, `model_group_incognito`), proof labels from `preview_copy.rs` (`proof_verified`, `proof_gateway_only`, `proof_unattested`, `proof_pending`, `proof_unavailable`, `proof_failed`, `proof_unrecorded`), Monitor tabs from `MonitorScreensCopy`, and tool names / auth copy from `managed/copy.rs`.
  - **Platform-neutral disclosures (Rule 3)**: All four composer disclosures use **`"this computer"`** (matching `managed/copy.rs:266,288,335` and `private_inference_copy.rs:141`), never hardcoded `"this Mac"`. All new keys carry `DRAFT, NEEDS APPROVAL` doc markers until §4.5 owner sign-off; unit tests assert zero `"private inference"` substrings.
  - **Ratchet updates (`crates/trace-commons-contributor-ffi/tests/swift_copy_surface_is_central.rs`)**: chain `chat_copy::CHAT_PLACEHOLDERS` into `placeholders()`, add `chat_copy::chat_copy()` to `pinned_sentences()`, register `tc_chat_copy_json` & `tc_chat_tier_disclosure_line` in `SURFACES`, and verify `swift_never_says_private_inference_to_a_contributor` stays green.

---

## 3. macOS Native SwiftUI Architecture

### 3.1 Window Topology, Launch Policy & Navigation Routing

1. **Scenes & `WindowID` (`macos/Sources/TraceCommonsApp/TraceCommonsAppMain.swift`)**:
   - Add `WindowID.chat = "trace-commons-chat"` alongside `monitor`, `firstRun`, `settings`, `menuPreview`, `about`.
   - Generalize `MonitorLaunchPolicy` → `PrimaryWindowLaunchPolicy` (`PrimaryLaunchAutomatic` on macOS 14; `PrimaryLaunchSuppressed` using `.defaultLaunchBehavior(.suppressed)` on macOS 15+) and apply a secondary suppressed policy to `MonitorScene`, `FirstRun`, `Settings`, `About`.
   - Reorder `TraceCommonsShell.body`:
     1. `MenuBarExtra` (`MenuBarGlassPanel` + `Launcher`) — unchanged.
     2. `PrimaryLaunch.launch(ChatScene(...))` — `id: WindowID.chat`, title `ChatWords.windowTitle`, `.windowStyle(.hiddenTitleBar)`, `.defaultSize(width: GlassTokens.Size.chatWindowWidth, height: GlassTokens.Size.chatWindowHeight)` (`1160 × 760`), `.windowResizability(.contentMinSize)`, `.windowBreadcrumb(.chat)`, `.commands { GatewayCommands(...) }`.
     3. `MonitorScene(...)` — `id: WindowID.monitor`, secondary launchable window keeping `GlassThreePane.defaultWidth × GlassTokens.Size.windowHeight` and `.windowBreadcrumb(.monitor)`.
   - **macOS 14 flag-off safety (`chat_main_experience == false`)**: On macOS 15+, both Chat and Monitor are `.suppressed` so `Launcher.openAtLaunch` opens only the active primary window (zero flash). On macOS 14 (`PrimaryLaunchAutomatic`), `Launcher.openAtLaunch` dismisses the auto-opened `WindowID.chat` whenever routing to `.firstRun`, `.monitor`, or `.focusedMonitor` (matching existing `.firstRun` dismissal at `TraceCommonsAppMain.swift:624-632`).
   - **`GatewayCommands`** (evolving `MonitorCommands`): keeps `PrivateInferenceMenuItem` isolated from daemon polls; adds `Cmd-N` (new chat), `Cmd-0` (focus Chat), preserves `Cmd-1..4` (Monitor tabs), `Cmd-Shift-M` (Private AI off-only toggle), `Cmd-,` (Settings), `About`, and `CliToolMenuItem`.

2. **Routing & Navigation (`MonitorNavigation.swift`, `MainWindowNavigation.swift`, `WindowBreadcrumb.swift`)**:
   - Add `MonitorDestination.chat(threadId: String?)` (`var isChat: Bool`) and `WindowBreadcrumb.Scene.chat` (`label: "chat"`, logs `window resized: chat WxH` only).
   - Expand `LaunchRouting.Window` (`firstRun`, `chat`, `monitor`) and `LaunchRouting.LaunchOpening` (`wait`, `nothing`, `firstRun`, `chat`, `focusedChat`, `monitor`, `focusedMonitor`), parameterized by `chatPrimary: Bool` wired from `model.featureIsEnabled("chat_main_experience")` (fails closed to `false` before snapshot decode):
     - `.background` / `.quiet` (onboarded) → `.nothing` (preserves R-44 quiet login-item & `near-ai login --background-launch`).
     - `requiresOnboarding` + `.inference` → `.monitor` (preserves R-38); any other destination → `.firstRun`.
     - `startup == .refused` → `chatPrimary ? .chat : .monitor` (renders `StartupRefusedBanner` without stealing focus).
     - Onboarded `nil` or `.chat` → `chatPrimary ? .chat : .monitor`; `.home`/`.inference`/`.traces`/`.idleSessions`/`.insights` → `.monitor`; `.settings(...)` → `WindowID.settings` alone.
     - `LaunchRouting.handOff(pending:chatPrimary:)` → `pending ?? (chatPrimary ? .chat(threadId: nil) : .home(.overview))`.
     - `LaunchRouting.monitorConsumes` returns `false` for `.chat`.
   - Extend `MainWindowNavigation` with `pendingChatThreadId`, `chatRequests`, `newChatRequests`, `leaveChat(threadId:)`, `requestNewChat()`, guarding `leave(_:)` against `.chat` and `.settings` so pending Monitor deep links are preserved.

| Entry Point | Existing Call | Target (`chatPrimary: true`) |
| --- | --- | --- |
| Cold foreground launch / Dock reopen / Initial activation | `OpenMonitor.request(nil)` | **Chat** (`WindowID.chat`) |
| Menu Bar `Open Near AI Gateway` (`MenuBarGlassPanel.swift:266`) | `open(nil)` | **Chat** (`WindowID.chat`) |
| Edge Rail blue `GlassNearMark` (`EdgeRailView.swift:110`) | `OpenMonitor.request(nil)` | **Chat** (`WindowID.chat`) |
| First Run completion (no pending deep link) | `LaunchRouting.handOff(pending:)` | **Chat** (`WindowID.chat`) |
| Monitor `← Chat` titlebar pill / `Cmd-0` / `Cmd-N` | `OpenMonitor.request(.chat(threadId: nil))` | **Chat** (`WindowID.chat`) |
| Chat `Monitor` pill / Sidebar `Home` | `OpenMonitor.request(.home(.overview))` | **Monitor** (`Home`) |
| Chat `Private AI` pill / Receipt `Open ledger` / `Cmd-2` | `OpenMonitor.request(.inference)` | **Monitor** (`Private AI`) |
| Menu Bar & Edge Rail tool launchers (Chat has none: its Tools menu and launcher starter were removed, owner decision 2026-12-07) | `model.pendingManagedLaunch = tool; OpenMonitor.request(.inference)` | **Monitor** (`Private AI` + `ManagedFolderExplainerSheet`) |
| Chat `Traces` pill / Digest / Nudge / Edge Rail `Traces` | `OpenMonitor.request(.traces(entryId:))` / `.idleSessions` | **Monitor** (`Traces`) |
| Chat `Insights` pill / `Cmd-4` | `OpenMonitor.request(.insights)` | **Monitor** (`Insights`) |
| Settings gear / `Cmd-,` / Quit refusal | `OpenMonitor.request(.settings(...))` | **Settings** (`WindowID.settings` alone) |

3. **`MonitorWindowView` Return Control & Unchanged Menu Bar / Edge Rail**:
   - Add `onReturnToChat: () -> Void` to `MonitorMainPane` (`MonitorWindowView.swift:923-973`) rendering a `← Chat` `GlassButtonStyle(.glass, size: .inline)` pill after traffic-light clearance (`GlassTokens.Space.windowControlsWidth - MonitorWindowView.mainInset`), invoking `OpenMonitor.request(.chat(threadId: nil))` without resetting Monitor `@SceneStorage`.
   - Attach a `WindowNotificationObservers` listener for `NSWindow.willCloseNotification` on `MonitorWindowView`: when Monitor closes while `NSApp.isActive` and not quitting, bring any visible `WindowID.chat` window forward on the next run-loop turn (`GlassWindowFrame.onNextTurn`). Never auto-reopen Chat if the user already closed it; never mutate frames during layout passes (`#1402`/`#1517`).
   - **`MenuBarGlassPanel.swift` & `EdgeRailView.swift` / `EdgeRailController.swift`**: **zero visual, layout, or geometry changes**. Generic open already passes `nil` (now routing to Chat); all deep links and `pendingManagedLaunch` paths remain untouched.

### 3.2 `TCShellCore`, `TCBridge`, `TCDesign` & `ChatStore`

- **`TCShellCore/DataContract/ChatModels.swift`** (zero AppKit/dylib deps; absent-is-unknown optionals, explicit snake_case `CodingKeys` matching §2.3):
  - `DaemonData.ChatModel`, `ChatModelCatalog` (`defaultModelId` -> `"default"`, `tierOrder` -> `"tier_order"`, `favorites`), `ChatThreadSummary`, `ChatThread`, `ChatMessage` (`ChatMessageStatus`: `streaming`, `complete`, `cancelled`, `error`), `ChatAttachment`, `ChatAttachmentInput`, `ChatSendAck` (`threadId`, `userMessageId`, `assistantMessageId`, `streamId`, `modelId`, `tier`), `ChatReceiptSummary`, `ChatReceipt` (`var isVerifiedTEE: Bool { proofLabel == .verified && (tier == "near_ai" || tier == "external") }`).
  - Pure helpers: `ChatThreadGrouping.group(_:query:now:calendar:)` (`Pinned`, `Today`, `Yesterday`, `Previous 7 days`, `Older`) and `ChatMarkdownBlock.parse(_:)` (deterministic `.prose` / `.codeBlock(language:code:)`, handles unclosed streaming fences, never executes HTML or loads remote URLs).
- **`DaemonDataClient` & `DaemonDataEvent` (`DaemonDataClient.swift`, `LiveDaemonClient.swift`, `SampleDaemonClient.swift`)**:
  - Add 9 protocol methods matching §2.3 (`chatListModels`, `chatListThreads`, `chatGetThread`, `chatCreateThread`, `chatUpdateThread`, `chatSendMessage`, `chatCancelStream`, `chatDeleteThread`, `chatGetReceipt`) with default `notAvailableYet` extension stubs.
  - Extend `DaemonDataEvent` & `DaemonDataEventParser.parse(_:)` with all **5** canonical opt-in events (`chatStreamDelta`, `chatStreamDone`, `chatStreamError`, `chatReceiptUpdated`, `chatThreadsChanged`), and pass them in `LiveDaemonClient`'s `tc_subscribe_with_accepts` filter list.
- **`TCBridge/TCCoreCopy.swift` & `TCShellCore/ChatCopy.swift`**:
  - Add `TCCoreCopy.chatCopyJSON() -> String?` (`tc_chat_copy_json`) and `TCCoreCopy.chatTierDisclosureLine(_ tier: String?) -> String?` (`tc_chat_tier_disclosure_line`).
  - Decode in `TCShellCore.ChatCopy` (`consumedFields`, `consumedTables`, zero Swift fallback prose) and expose via `Views/Chat/ChatWords.swift`.
- **`design-tokens/glass.tokens.json`** (regenerate with `scripts/design-tokens/generate.py` to keep `TokenDriftTests` green):
  - Add 7 layout tokens: `size.chatSidebarWidth: 256`, `size.chatColumnMaxWidth: 720`, `size.chatReceiptDrawerWidth: 340`, `size.chatWindowWidth: 1160`, `size.chatWindowHeight: 760`, `size.chatWindowMinWidth: 760`, `size.chatWindowMinHeight: 560`.
  - **Tier tone separation**: Keep `ManagedFolderOptions.tierDot` untouched (preserving `ManagedModelPickerTierTests`). Add a dedicated `ChatTierTone` helper mapping `near_ai` (`Verified TEE`) → `GlassTag.Tone.on` (green), `external` (`3P TEE`) → `GlassTag.Tone.accent` (blue `#0091FD`), `incognito` (`Gateway only`) → `GlassTag.Tone.ask` (amber), and failed proof → `GlassTag.Tone.failed` (red outlined), verified in `ChatContrastTests` across `flatDark` and `flatLight`.
- **`ChatStore` (`Views/Chat/ChatStore.swift`)**:
  - `@MainActor @Observable`, mirroring `InferenceStore`: generation-guarded `attach(_:awaiting:)` dropping stale pre-restart replies; `client == nil && !awaiting` enters `.failed(.unreachable)`; `selectedModelId` persisted in `UserDefaults` (`"chat.selectedModelId"`, reconciled against `catalog.defaultModelId`, never downgraded to Incognito); never persists search queries, drafts, or attachment paths in `UserDefaults`/`@AppStorage`.
  - `temporaryChat` toggles an in-memory thread and forces `collectTrace = false`; `collectTrace` defaults strictly to `false`.
  - Streaming lifecycle: `send` appends optimistic user + `.streaming` assistant messages; `chatStreamDelta` appends on `@MainActor`; `chatStreamDone` marks `.complete` with initial `proof` (`pending` or settled); `chatReceiptUpdated` updates the turn pill and open receipt drawer live; `chatStreamError` marks `.error` with fixed `error_label`; `stopStreaming()` cancels `streamTask`, marks `.cancelled`, and fires best-effort `chatCancelStream(streamId:)`.

### 3.3 SwiftUI View Hierarchy (`macos/Sources/TraceCommonsApp/Views/Chat/`) & Captures

| File | Wireframe Role & Reused `TCDesign` Primitives |
| --- | --- |
| `ChatWindowView.swift` | Root `.glassWindow()` (`1160×760`, min `760×560`) with one window frame (`GlassFramedWindow`): collapsible sidebar on the frame + inset main `GlassPane` + `340pt` inset trailing `AttestationReceiptDrawer`, `.glassModalHost()`, `.modifier(TermsHoldPresenter())`, `.starting` (`SettingsAwaiting`) & `.refused` (`StartupRefusedBanner`). |
| `ChatSidebarView.swift` | `256pt` column on the window's frame (`@AppStorage("chat.showsSidebar")`): `GlassNearWordmark` (`16pt`), `+ New chat`, `Search chats` (`GlassTextField`), grouped `LazyVStack`, pinned **Gateway Monitor Launcher Card** (`GlassCard(quiet: true)` + `PrivateAIStatusLabel` + `GlassBadge(count: model.decisionsOwed)` + 4 tab pills), and **Account Footer** (handle, known balance or `—`, Settings gear). |
| `ChatTopBarView.swift` | The window's bar (`ChatWindowBar`: sidebar button and chat title), `ChatModelPickerView`, clickable TEE/Privacy pill, `Temporary` toggle, persistent `Monitor` pill with live `GlassBadge`. |
| `ChatModelPickerView.swift` | `GlassPopover` grouped strictly by `catalog.tierOrder` (`ModelTier::ORDER`), reusing `ManagedModelPrivacy` and `AppModel.managedText(...)` group headers. |
| `ChatEmptyStateView.swift` | Centered `GlassNearMark` (`36×36pt`), `ChatWords.emptyHeading`, active model/tier summary, two-column `GlassCard(quiet: true, interactive: true)` starter grid of three prompt cards (the third sits alone in the second row; the Claude Code launcher card was removed, owner decision 2026-12-07). |
| `ChatThreadView.swift` | `ScrollViewReader` + `LazyVStack` (`maxWidth: 720pt`). User bubbles (`GlassCard(quiet: true)`, attachment chips, `Text(verbatim:)`). Assistant full-width `ChatMarkdownView` (`AttributedString(markdown:)` + `chartSurface` `mono` code blocks with per-block `Copy`) + compact action/proof footer (`Copy`, `Regenerate`, model, clickable proof pill). |
| `AttestationReceiptDrawer.swift` | `340pt` slide-over (`.accessibilityReduceMotion`-aware, Escape via `.onExitCommand`): `InferenceWords.proof`, model & tier, copyable TDX quote hash, `MRTD`, prompt/response SHA-256 hashes, `InferenceTokenWords.line`, priced cost, `Open ledger` (`OpenMonitor.request(.inference)`). For `gateway_only`, shows `No provider TEE` with no quote/MRTD rows. |
| `ChatComposerView.swift` | Centered `720pt` `GlassCard` with `NSViewRepresentable` `NSTextView` (`Return` sends, `Shift+Return` newline, auto-grows `38–180pt`), attachment chips, `+ Attach` (`NSOpenPanel`), `Collect trace` toggle (off by default, disabled in Temporary), tier dot, `Send`/`Stop` button, and 1-line `TCCoreCopy.chatTierDisclosureLine` beneath. |
| `ChatWords.swift` | Static `ChatCopy` decoder (`TCCoreCopy.chatCopyJSON()`); empty string on decode failure, zero fallback literals. |

- **`SampleDaemonData.swift` & `DebugScreenshot.swift` (`#if DEBUG`)**: Seed 3-tier catalog (`near_ai`, `external`, `incognito`), grouped sample threads (verified TEE + Markdown/code + quote/MRTD, and Incognito `gateway_only`), deterministic chunked `chat_stream_delta` → `chat_stream_done` → `chat_receipt_updated` → `inference_call_added` playback (with cancellation), and `ChatWindowView.Capture` rendering `<set>-chat-{empty,thread,receipt,collapsed}-{light,dark}.png` inside `CaptureSuite` isolation.
- **Wording Ratchet Registration**: Add all 10 new Swift files (`TCShellCore/ChatCopy.swift`, `Views/Chat/ChatWords.swift`, and the 8 view files) to `ShellWordingTests.rustOwnedSurfaces` — **never** to `wordingBaseline`.

---

## 4. Privacy, Attestation, Error States & Copy Governance

### 4.1 Fail-Closed TEE Verification & Truthful Proof Mapping

1. **4-Step Cryptographic Chain (`routing/proof_attestor.rs` & `routing/receipt.rs`)**:
   - Nonced `GET {gateway}/attestation/report?model=..&signing_algo=ed25519&nonce=..` → Intel DCAP quote check (`trace_commons_attestation::quote::verify_quote` + `REQUIRED_TCB_STATUS` + collateral) → measurement pin check (`PinProvider`: production `/v1/contributors/me/near-ai-measurements` or `TRACE_COMMONS_NEAR_AI_EXPECTED_MEASUREMENTS`; `near-ai-staging` signed `STAGING_PIN_URL` + RTMR3 event-log replay & `compose_manager_attestation`; missing/expired `PIN_TTL = 3600s` fails closed) → `quote_bound_keys` binding proving per-model `provider_tee` Ed25519 key (never gateway key) signed `{model}:{requestHash}:{responseHash}`.
   - **Honest scope limit**: NEAR AI model enclaves share image measurements and report the model name alongside the quote; `verified` proves execution inside a pinned NEAR AI model enclave, not hardware-enforced model identity beyond the enclave's signed statement. Never overstate this in copy.
   - **Auxiliary-call monotonicity**: Any future helper call (e.g., auto-titling) must run at or above the thread's privacy tier, never on a less-private tier.

| `ModelTier` | Daemon `proof` | Top-Bar / Turn Pill | Tone Token | Attestation Receipt Drawer |
| --- | --- | --- | --- | --- |
| `NearAi` | `verified` (`provider_tee` TDX) | `Verified TEE` | Green (`Tone.on`) | `Verified` — quote SHA-256, `MRTD`, prompt/response SHA-256, tokens, priced cost |
| `External` | `verified` (`Attested 3P` TDX) | `3P TEE` | Blue (`Tone.accent`) | `Verified` — 3P quote SHA-256, `MRTD`, prompt/response SHA-256, tokens, priced cost |
| `NearAi` / `External` | `pending` | `Pending` | Neutral | Verification in progress; never green `Verified` |
| `NearAi` / `External` | `gateway_only` | `Gateway only` | Amber (`Tone.ask`) | Gateway receipt only; no verified provider TEE (`quote_sha256`/`mrtd` null) |
| `NearAi` / `External` | `unattested` / `unavailable` / `failed` / `unrecorded` | Verbatim `InferenceWords.proof` | Amber / Red (`Tone.failed`) | Explicit non-verified status + label-only reason; never promoted to `Verified` |
| `Incognito` | `gateway_only` (expected) | `Incognito` | Amber (`Tone.ask`) | `Gateway only` · `No provider TEE`; `quote_sha256` & `mrtd` always `null` |
| Any | `outside` | `External` | Red (`Tone.failed`) | Refused by `mode = "full"`; if ever observed on corrupt row, render unverified |

### 4.2 Hash-Only Logging, Panic Safety & IPC Content Exemption

- **Rust diagnostics (`daemon/diagnostics_log.rs`)**: `daemon-errors.log` & `daemon-panics.log` (`0600`, 1 MiB cap); panic hook logs only `file:line:col`, thread name, timestamp (never payloads). `daemon::chat` logs only fixed reason labels, `sha256(thread_id)` / `sha256(message_id)`, and non-sensitive scalars (HTTP status, latency ms, token counts, `ModelTier`, `ProofStatus`). Never format `reqwest`/`rusqlite`/`serde_json`/`anyhow` errors into logs or IPC messages.
- **IPC / FFI Content Exemption**: Document explicitly in `daemon/ipc.rs` and `trace_commons.h` (parallel to `tc_preview_body`): only `chat_get_thread`, `chat_send_message`, and opted-in `chat_stream_delta` carry chat text within the local `0700` socket / in-process FFI boundary; never logged, audited, or broadcast to non-chat subscribers. New Rust code obeys `unsafe_code = "deny"` / `unsafe_op_in_unsafe_fn = "forbid"` (`unsafe_boundary.rs`).
- **Swift diagnostics**: `NSLog` / `WindowBreadcrumb` emit fixed labels only; never persist queries, drafts, or file paths in `UserDefaults`/`@AppStorage`.

### 4.3 Onboarding, Signed-Out, Balance, `ScreenState` & `TermsHold`

- **First-Run Onboarding**: Follows `LaunchRouting.LaunchKind` (`.background`/`.quiet` stay silent; `.needsRoots`/`requiresOnboarding` opens `WindowID.firstRun`; pre-onboarding `Collect trace` & `Traces` write affordances remain disabled per `WriteSurfacesBeforeOnboardingTests`; R-38 keeps Monitor → `Private AI` reachable).
- **Signed-Out NEAR AI (`NearAiSignInOffer.balanceOffers`)**: Local threads remain readable and `/v1/models` browsable; composer disables `Send` and shows inline `NearAiSignInButton` (`sign_in_near_ai`, **no login-provider dropdown** per 2026-11-02 ruling & `NearAiSignInNamesNoProviderTests`); footer shows `Sign in` instead of fake `$0.00`.
- **Insufficient Balance (`balance_too_low`)**: Fresh-read `MIN_LAUNCH_BALANCE_NANOS` (`$0.10`) check; uncapped (`null`) or `Unavailable` never blocks. Refusal (`chat-near-ai-balance-too-low`) shows inline composer message + `FundingRow(style: .addFunds)`. `NoCreditNotice` stays exclusively on Monitor → `Home` (Rule 9/10).
- **`ScreenState` Precedence (`coreDown` > `loading` > `paused` > `unknown` > `ready`)**:
  - `.loading` (`startup == .starting` / initial load): `SettingsAwaiting`, composer disabled, Monitor card shows `—` (never "No chats yet" or `0 waiting`).
  - `.coreDown` (`startup == .refused` or IPC `.unreachable`): `StartupRefusedBanner` or non-dismissible failure line over stale thread; `Send` disabled; active stream aborts cleanly.
  - `.unknown`: core failure line + `—` for unread counts/balance (never `0` or `$0.00`).
  - `.paused` (watching paused): Chat inference stays `.ready` & usable; Monitor launcher card explicitly shows `Paused`.
- **Terms of Service Hold (`status.termsHold`)**: Chat inference stays usable; opted-in `Collect trace` envelopes stay locally queued until Terms are accepted via `terms_accept`. `ChatWindowView` attaches `.modifier(TermsHoldPresenter())` so Menu Bar `reviewNewTermsFromMenu()` opens `TermsHoldSheet` over whichever window is frontmost.

### 4.4 Copy Rules Audit (`docs/ui-copy-guide.md` Rules 1–10)

- **Rules 1–2**: Action-named 1–2 word buttons (`New chat`, `Send`, `Stop`, `Attach`, `Copy`, `Regenerate`, `Pin`, `Delete`, `Monitor`, `Sign in`, `Add funds`). Shorten receipt CTA visible label to `Open ledger` (with accessible name `Open in Private AI ledger`) unless owner approves a 5-word Rule 1 exception.
- **Rule 3**: Context beside action using platform-neutral `"this computer"`; inline scope hints beside `Temporary` / `Collect trace` when active/focused (not tooltip-only).
- **Rule 4**: Distinct keys for dialog/drawer titles vs button triggers vs accessible names.
- **Rule 5**: Every repeated control takes a templated Rust accessible name containing its visible verb (`Copy response`, `Copy {language} code block`, `Copy quote hash`, `Copy enclave MRTD`, `Copy prompt hash`, `Copy response hash`, `Regenerate response`, `Delete chat {title}`, `Pin chat {title}`, `Remove {file_name}`, `Inspect {proof} receipt for {model}`).
- **Rules 6–8**: Reuse `MonitorWords.table?.shell` & `managed/copy.rs` headings; author all new text in `chat_copy.rs`; update references to `Open Near AI Gateway` where tests assume Monitor.
- **Rules 9–10**: **Zero** new notices, banners, welcome cards, or OS notifications; empty state limited to NEAR mark, 1 short heading, active tier pill, and 4 starter cards; tier disclosure shown once beneath composer.

### 4.5 Consolidated Owner-Approval Checklist (Required Before Shipping)

Mark all new constants in `chat_copy.rs` `DRAFT, NEEDS APPROVAL` until the owner signs off on both existence and exact wording:

- [ ] **Privacy-claim strings in `chat_copy.rs`** (requires explicit ruling + sweep test per `private_inference_copy.rs:91-103`): empty-state heading (`"Private chat on NEAR AI"`), composer placeholder (`"Ask privately…"`), and starter card titles/prompts.
- [ ] **Tier badges, platform-neutral composer disclosures & receipt labels**: top-bar/turn pills (`"Verified TEE"`, `"3P TEE"`, `"Incognito"`), four `"this computer"` disclosure lines (`"Verified in NEAR AI Confidential TEE · Chats stay on this computer"`, `"Verified in 3P Confidential TEE · Chats stay on this computer"`, `"Routed via NEAR AI gateway · No provider TEE · Chats stay on this computer"`, `"Temporary chat · Not saved on this computer"`), Receipt Drawer field labels (`"Attestation receipt"`, `"No provider TEE"`), and `"Open ledger"` (Rule 1 compliant) vs `"Open in Private AI ledger"` (5-word Rule 1 exception).
- [ ] **Remaining `chat_copy.rs` chrome & Rule 5 accessible names**: sidebar (`"Search chats"`, `"Pinned"`, `"Today"`, `"Yesterday"`, `"Previous 7 days"`, `"Older"`, `"Gateway Monitor"`, `"← Chat"`), `Delete this chat?` confirmation copy, `Temporary` / `Collect trace` inline scope hints, fixed `chat-*` inline error messages, and all VoiceOver/ATK/UIAutomation accessible names.
- [ ] **Existing unapproved draft copy reused by Chat**: `managed/copy.rs` `balance_too_low` (approve shared line or chat-specific `"Add funds to your NEAR AI balance to send a message."`) and `first_run_copy.rs` `terms_hold`.
- [ ] **Rule 9 Notice Governance confirmation**: confirm **zero** new notices/migration banners and no `NoCreditNotice` in Chat; confirm `TermsHoldSurface` remains in Monitor → `Home` + Menu Bar only (recommended default, with `TermsHoldPresenter` sheet attached to `ChatWindowView`).
- [ ] **Zero new Rust dependencies confirmation**: plan requires zero new crates; if any future PR adds a crate, obtain human approval and pass all 4 `cargo deny check licenses` runs first.

---

## 5. Phased Implementation Plan (Ordered Executable Slices)

### 5.1 Feature Flag & Staged Rollout (`chat_main_experience`)

Add to `crates/trace-commons-contributor/feature-flags/registry.json` (bump `registry_version` `7` → `8`) and `profiles/{testing,staging,production}.json`:

```json
"chat_main_experience": {
  "description": "Make Near AI Gateway Chat the primary launch window while keeping Gateway Monitor launchable on demand.",
  "owner": "private-ai",
  "class": "product",
  "default": false,
  "required_capabilities": ["chat_main_experience_v1"],
  "timing": "next_start"
}
```

- **Semantics**: `class: "product"` permits remote rollout/rollback without touching privacy/consent (`PrivacySensitive`); `timing: "next_start"` latches at startup so an open Monitor window never flips mid-session. All shells read the single daemon evaluator (`AppModel.featureIsEnabled`, GTK `feature_flags.rs`, Windows `FeatureFlags.cs`), failing closed to `false`.
- **Opt-in & Rollback**: Dev override `TRACE_COMMONS_FEATURE_FLAGS='{"chat_main_experience":true}'` or persistent `trace-commons-contributor flags set chat_main_experience on|off|default`. Stage in `testing.json` → `staging.json` → signed production manifest (`scripts/feature-flags/publish.py`, 7d validity, instant kill-switch rollback) → flip `default: true` post-GA.

### 5.2 Ordered Executable Phases

| Phase | Ordered Tasks & Exact Files | Dependencies & Exit Criteria |
| --- | --- | --- |
| **Phase 0: Rust Core, Flag, IPC & C FFI** | 1. **Flag & slug/models**: `feature-flags/registry.json` + `profiles/*.json`; `crates/trace-commons-contributor-sources/src/source/mod.rs` (`SOURCE_GATEWAY_CHAT`); `crates/trace-commons-contributor/src/managed/models.rs` (`default_for_chat`, `select_for_chat`).<br>2. **Attestation evidence & copy**: `routing/proof_attestor.rs` (`VerifiedModelEvidence`, `verified_evidence`); new `chat_copy.rs` + `lib.rs`.<br>3. **Persistence**: `config.rs` (`DAEMON_CHAT_DB_FILE`, `wipe()`); new `daemon/chat/store.rs` (`ChatStore` `0600` WAL `SQLITE_OPEN_NOFOLLOW`, `EphemeralStore`).<br>4. **Route, streaming & ledger**: new `daemon/chat/{route,stream,mod}.rs` (`ChatRoute` `mode="full"`, 30ms/256B SSE coalescing, cancellation, receipt binding); merge `ChatLedger` (`CHAT_LEDGER_ID_OFFSET`) in `daemon/{inference_map,network_data,insights_glance,insights_week}.rs`.<br>5. **IPC & FFI**: `daemon/ipc.rs` + `daemon/mod.rs` (9 `chat_*` methods, `chat_events(1024)`, 5 `OPT_IN_EVENTS`, shutdown); `crates/trace-commons-contributor-ffi/{src/lib.rs,include/trace_commons.h,tests/swift_copy_surface_is_central.rs}` (`tc_chat_copy_json`, `tc_chat_tier_disclosure_line`, dual `select!` in `subscribe_inner`). | **Depends on**: nothing.<br>**Exit**: `RUSTFLAGS="-D warnings"` tests, `license_boundary::`, `unsafe_boundary::`, `header::`, `abi`, `msrv-floor.sh`, and `test-feature-profiles.sh` all green. |
| **Phase 1: macOS Native SwiftUI Chat & Secondary Monitor** | 1. **Tokens & Bridge**: `design-tokens/glass.tokens.json` (7 `chat*` tokens + `generate.py`); `macos/Sources/CTraceCommons/include/trace_commons.h`; `TCBridge/TCCoreCopy.swift`.<br>2. **Core models & copy**: `TCShellCore/DataContract/ChatModels.swift`, `TCShellCore/ChatCopy.swift`, `DaemonDataClient.swift`, `LiveDaemonClient.swift`, `SampleDaemonClient.swift`, `SampleDaemonData.swift`.<br>3. **Routing & Monitor return**: `TraceCommonsAppMain.swift` (`WindowID.chat`, `PrimaryWindowLaunchPolicy`, `GatewayCommands`, `Launcher`), `MonitorNavigation.swift`, `MainWindowNavigation.swift`, `WindowBreadcrumb.swift`, `Views/MonitorWindowView.swift` (`← Chat` + `willCloseNotification`).<br>4. **Chat UI & Captures**: `Views/Chat/{ChatStore,ChatWords,ChatWindowView,ChatSidebarView,ChatTopBarView,ChatModelPickerView,ChatEmptyStateView,ChatThreadView,AttestationReceiptDrawer,ChatComposerView}.swift`; `DebugScreenshot.swift`.<br>5. **Swift tests**: `TCShellCoreTests/{ChatModelsWire,ChatThreadGrouping,ChatCopy,ChatMarkdownParser,ShellWording}Tests.swift`; `TCBridgeTests/ChatCopyExportTests.swift`; `TCDesignTests/ChatContrastTests.swift`; `TraceCommonsAppTests/{ChatStore,LaunchRouting,ChatWindowRouting,MenuBarEdgeRailChatRouting,ChatModelPickerTier,ChatRender}Tests.swift`. | **Depends on**: Phase 0 + §4.5 owner copy sign-off.<br>**Exit**: `swift test -Xswiftc -warnings-as-errors`, `swift build -c release -Xswiftc -warnings-as-errors`, `swift_copy_surface_is_central::`, `macOS 15 fallback tests`, and staging soak green. |
| **Phase 2: Opt-In Trace Collection & Receipt Polish** | 1. **Trajectory staging**: `daemon/chat/trace_export.rs` (Letta v1 JSONL to `TRAJECTORY_STAGING_SUBDIR`, scoped watcher refresh, revoke/unstage on toggle-off/delete).<br>2. **End-to-end redaction & provenance**: verify `envelope::build_redactor` (fail-closed) + `witness_provenance_class` (`provider_tee_final_call` / `gateway_final_call` / `unattested`) + Monitor → `Traces` preview/approve round-trip.<br>3. **Receipt polish**: deep-link `Open ledger` directly to `ledger_row_id` in Monitor → `Private AI`, copyable hash confirmation states, attachment redaction tests. | **Depends on**: Phase 1.<br>**Exit**: Zero unredacted secrets/paths in queue; `Temporary` writes 0 bytes & rejects `collect_trace` (`chat-temporary-cannot-collect`); receipt verification matches `NearAiQuoteAttestor`. |
| **Phase 3: Cross-Platform Parity (GTK & WinUI)** | 1. **Linux GTK (`crates/trace-commons-contributor-gtk/`)**: re-export `chat_copy` in `src/copy.rs` (`COPY-MIGRATED` block); wire `chat_main_experience` in `src/feature_flags.rs`; add `src/ui/chat/` primary window + `← Chat` in `src/ui/monitor/`; update `src/ui/edge_surfaces.rs` generic open to Chat (zero visual changes to GNOME extension); extend `scripts/weston-portal-verify.sh`.<br>2. **Windows WinUI (`windows/`)**: bind `tc_chat_copy_json` & `tc_chat_tier_disclosure_line` in `TraceCommons.Interop/NativeMethods.cs` + `ChatCopy.cs`/`ChatSurface.cs`/`FeatureFlags.cs`; add `ChatWindow.xaml(.cs)` gated by `DaemonHost.cs` + `← Chat` in `MainWindow.xaml`; route `TrayFlyoutWindow.cs` & `EdgeRailWindow.cs` generic open to Chat; add `TraceCommons.Interop.Tests` & Win2D `TraceCommons.RenderTests`.<br>3. **Tauri (`#1173 D1`)**: **zero new Tauri work** (touch `tauri-desktop/` only if a shared Rust signature requires build compatibility). | **Depends on**: Phase 1 (and Phase 2 for `Collect trace`).<br>**Exit**: GTK `shell_wording` + `weston-portal-verify.sh` green; Windows `Interop.Tests` + `RenderTests` + `verify-pipe-acl.ps1` green. |

---

## 6. Verification & CI Gate Matrix

### 6.1 Local Pre-PR Commands

Per `AGENTS.md` and `CLAUDE.md`, run tests and CI gates once at the end of a multi-task slice with `RUSTFLAGS="-D warnings"` and `CARGO_INCREMENTAL=0`:

```bash
export CARGO_INCREMENTAL=0
export RUSTFLAGS="-D warnings"

# 1. Formatting, feature-flag profiles & design tokens
cargo fmt --all -- --check
cargo fmt --manifest-path crates/trace-commons-contributor-gtk/Cargo.toml -- --check
scripts/ci/test-feature-profiles.sh
python3 scripts/design-tokens/generate.py --check

# 2. Split-license, unsafe & centralized-copy ratchets (never edit expected sets)
cargo test -p trace-commons-server --test it -- 'license_boundary::'
cargo test -p trace-commons-server --test it -- 'unsafe_boundary::'
cargo test -p trace-commons-contributor-ffi --test it -- 'swift_copy_surface_is_central::'
cargo test -p trace-commons-contributor-ffi --test it -- 'header::'
cargo test -p trace-commons-contributor-ffi --test abi

# 3. Permissive standalone checks, clippy & crate tests
cargo check -p trace-commons-protocol --no-default-features
cargo check -p trace-commons-contributor --no-default-features
cargo check -p trace-commons-contributor-ffi --no-default-features
cargo test -p trace-commons-attestation --features receipt
cargo test -p trace-commons-contributor-sources --lib 'source::trajectory::'
cargo test -p trace-commons-contributor --lib 'managed::models::'
cargo test -p trace-commons-contributor --lib 'routing::proof_attestor::'
cargo test -p trace-commons-contributor --lib 'chat_copy::'
cargo test -p trace-commons-contributor --lib 'daemon::chat::'
cargo test -p trace-commons-contributor --lib 'daemon::inference_map::'
cargo test -p trace-commons-contributor --lib 'daemon::ipc::'
cargo clippy -p trace-commons-contributor-sources -p trace-commons-contributor -p trace-commons-contributor-ffi --all-targets

# 4. Dependency license gate (mandatory if any Cargo.toml/Cargo.lock changes)
cargo deny check licenses
cargo deny --features near-ai-scorer check licenses
cargo deny --features local-gpu-models check licenses
cargo deny --all-features check licenses

# 5. macOS SwiftUI build & tests (always rebuild FFI dylib first!)
cargo build -p trace-commons-contributor-ffi
(cd macos && TRACE_COMMONS_TERMS_DOCUMENT=none swift test -Xswiftc -warnings-as-errors)
(cd macos && swift build -c release -Xswiftc -warnings-as-errors)
```

### 6.2 CI Workflow Matrix

| Workflow | Jobs & What They Gate for Gateway Chat |
| --- | --- |
| **`.github/workflows/ci.yml`** *(13 required checks blocking `main` & merge queue)* | `cargo fmt --check` (incl. `test-feature-profiles.sh`, release credential/staging guards), `cargo clippy` (`--workspace --all-targets -D warnings` + `near-ai-staging`), `cargo check (default features)`, `cargo check (permissive crates, standalone)` (`--no-default-features`), `cargo check (local-gpu-models, non-CUDA)`, `cargo check (near-ai-scorer)`, `builds at the declared MSRV floor` (`scripts/ci/msrv-floor.sh`), `cargo test (default features)` (`license_boundary::`, `unsafe_boundary::`, `swift_copy_surface_is_central::`, contributor/sources/attestation), `staging channel tests` (signed staging pin + RTMR3 replay), `wallet SDK and production CSP`, `pilot-bootstrap smoke`, `database suites against a real PostgreSQL`, `trace-commons-ingest tests, whole bin, against PostgreSQL`. |
| **`.github/workflows/cargo-deny.yml`** | `cargo deny licences, bans and sources (all features)`, `cargo deny advisories (all features)`, GTK & Tauri `cargo deny`, and `cargo audit` across all 3 lockfiles. |
| **`.github/workflows/clients.yml`** *(advisory — must be green before merging client PRs)* | **macOS**: `macOS app tests` (`macos-26`: FFI build, entitlements, token check, `swift test -Xswiftc -warnings-as-errors`, `swift build -c release`), `macOS contributor crates and Tauri desktop`, `macOS 15 fallback tests` (`macos-15` + Xcode 26 SDK — extend filter to include Chat routing/surface tests).<br>**Linux**: `linux-shell desktop entry and metainfo`, `linux-shell desktop integration (weston + portal)` (GTK `shell_wording`, clippy, `weston-portal-verify.sh`).<br>**Windows**: `windows contributor crates (tests, named-pipe ACL, update conformance)` (`verify-pipe-acl.ps1`, `+crt-static` DLL), `windows contributor app` (`TraceCommons.Interop.Tests`, MSIX/unpackaged, Win2D `TraceCommons.RenderTests` with `TC_RENDER_TESTS_REQUIRED=1`). |
