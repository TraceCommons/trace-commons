# NEAR AI × Hermes Agent / Hermes Gateway Integration

> **Runtime feature flag (`hermes_integration`, default `false`):** The Hermes integration is gated behind Gateway's live environment feature flag `hermes_integration` (`registry_version` 7, capability `hermes_integration_v1`). It ships disabled by default in production, staging, and testing, and can be enabled without rebuilding via a signed environment manifest or locally via:
>
> ```sh
> near-ai feature-flags set hermes_integration on
> # or for a single daemon/CLI process:
> TRACE_COMMONS_FEATURE_FLAGS='{"hermes_integration":true}' near-ai hermes status
> ```

Trace Commons / `Near.ai.app` integrates with [Hermes Agent](https://github.com/NousResearch/hermes-agent) (MIT) and **Hermes Gateway** across three layers:

1. **Persistent Gateway Routing (`config.yaml` preview-and-commit)** — routes an existing `~/.hermes` or named `~/.hermes/profiles/<name>` profile through the local NEAR AI Private AI IronWire proxy without touching `.env` or Telegram/Discord/Slack/WhatsApp credentials.
2. **Bundled NEAR AI Hermes Plugin, Skill & `SOUL.md` Pack** (`integrations/hermes-near-ai/`) — gives Hermes in-chat tools (`near_ai_status`, `near_ai_proof`, `near_ai_models`, `near_ai_pending_estimates`) and a progressive-disclosure `near-ai` skill across Telegram, Discord, and terminal sessions.
3. **Native Read-Only `state.db` Reader & Isolated Launches** — bounded SQLite session discovery (`trace_commons_contributor_sources::source::hermes_db`) with **CLI-only default privacy** (excluding personal messaging gateways unless explicitly opted in), plus `near-ai hermes launch` for isolated `HERMES_HOME` sessions.

---

## CLI Quickstart (`near-ai hermes`)

```sh
# 1. Inspect Hermes discovery, profiles, routing state, and plugin installation
near-ai hermes status
near-ai hermes status --profile coder

# 2. Install the bundled NEAR AI plugin, skill, and optional SOUL.md starter
near-ai hermes install-plugin
near-ai hermes install-plugin --profile coder --with-soul

# 3. Preview and commit persistent Private AI routing for Hermes / Gateway
near-ai hermes connect --preview
near-ai hermes connect
near-ai hermes connect --profile coder

# 4. Cleanly disconnect and restore previous config.yaml provider/model settings
near-ai hermes disconnect
near-ai hermes disconnect --profile coder

# 5. Inspect local Hermes state.db sessions (CLI-only by default)
near-ai hermes sessions
near-ai hermes sessions --allow-channels cli,telegram

# 6. Launch an isolated NEAR AI Private AI Hermes session (never touches ~/.hermes)
near-ai hermes launch --with-soul -- chat
```

All commands accept `--json` for structured machine output.

---

## Safety & Privacy Invariants

- **Never edits `.env` or messaging tokens:** Persistent routing writes only `model.{provider,base_url,api_mode,default}` and `providers.custom.{base_url,api_key,transport}` in `config.yaml`, using a non-secret local placeholder (`trace-commons-local`) because the local IronWire proxy owns authentication.
- **Exact Disconnect restoration:** Every changed slot and newly created container is recorded in a private (`0600`) channel-scoped receipt (`.trace-commons-hermes-routing.json`) alongside `config.yaml`, with an atomic lock and `.yaml.bak` backup. Unparseable YAML or concurrent edits refuse without writing.
- **Channel-aware `state.db` privacy:** `HermesSource` opens `state.db` read-only with symlink refusal, `immutable=1` / WAL snapshot checks, and byte/record/VM work budgets. It queries only `sessions` and `messages` (skipping `system` prompts) and defaults to `ChannelPolicy::CliOnly`, excluding `telegram`, `discord`, `slack`, `whatsapp`, `signal`, and `cron` sessions unless explicitly allowed.
- **Isolated launches:** `near-ai hermes launch` creates a `0700` `HERMES_HOME` under `<config-dir>/managed-hermes/<profile>`, strips inherited third-party API keys (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `OPENROUTER_API_KEY`, etc.), seeds `config.yaml` + the NEAR AI plugin/skill, and never touches `~/.hermes`.

---

## Daemon IPC Methods

In addition to standard `harness_list`, `harness_plan` (accepting optional `profile` when `id == "hermes"`), and `harness_commit`:

- `hermes_status` *(read-only, dry-run safe)* — params `{ "profile"?: string }`, returns discovery, routing, profiles, and plugin/skill/`SOUL.md` status.
- `hermes_install_plugin` — params `{ "profile"?: string, "with_soul"?: bool, "force_soul"?: bool }`, installs the embedded NEAR AI plugin pack into the target Hermes directory.

Native macOS bindings live in `DaemonClient.swift` (`hermesStatus`, `hermesInstallPlugin`) and `HarnessListView.swift`.

---

## Windows Support

- **Hermes home resolution:** Honors `%HERMES_HOME%` when set and absolute; otherwise defaults to `%LOCALAPPDATA%\hermes` (falling back to `%USERPROFILE%\.hermes` if only that directory exists).
- **Atomic writes & binary resolution:** `config.yaml`, routing receipts, and bundled plugin files use the shared owner-only atomic writer (`write_atomic_0600`) with Windows rename retry; `near-ai.exe hermes launch` resolves `hermes.exe` on `PATH`.
- **Python plugin:** Automatically probes `near-ai.exe`, `%LOCALAPPDATA%\Near.ai\near-ai.exe`, and `%LOCALAPPDATA%\Programs\Near.ai\near-ai.exe` on Windows.
- **C# Windows shell (`windows/`):** `TraceCommons.Interop` exposes `DaemonProtocol.Methods.HermesStatus`, `DaemonProtocol.Methods.HermesInstallPlugin`, `HermesSurface` (`SerializeStatus`, `SerializeInstallPlugin`, `ParseStatus`, `ParseInstallReport`), and `HarnessSurface.SerializePlan(id, action, profile)`.
