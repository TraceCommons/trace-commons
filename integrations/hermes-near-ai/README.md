# NEAR AI × Hermes Agent Integration Pack

This bundle provides the **Option 1** NEAR AI experience for [Hermes Agent](https://github.com/NousResearch/hermes-agent) and **Hermes Gateway**:

- `plugins/near-ai/` — Hermes plugin registering `near_ai_status`, `near_ai_proof`, `near_ai_models`, and `near_ai_pending_estimates`.
- `skills/near-ai/SKILL.md` — Progressive-disclosure Hermes skill for inspecting Private AI status, TEE attestation proofs, credit estimates, and safely previewing/applying Near.ai app settings.
- `SOUL.md` — Optional NEAR AI Private AI persona starter.

## Automatic Installation (Recommended)

With `near-ai` (or `Near.ai.app`) installed:

```sh
# Check Hermes discovery and routing status
near-ai hermes status

# Install the NEAR AI plugin and skill into ~/.hermes (or --profile <name>)
near-ai hermes install-plugin

# Optionally seed SOUL.md if one does not already exist
near-ai hermes install-plugin --with-soul

# Connect Hermes / Hermes Gateway to the local NEAR AI Private AI proxy (preview + commit)
near-ai hermes connect --preview
near-ai hermes connect
near-ai hermes connect --profile coder

# Inspect local state.db sessions (CLI-only by default; messaging gateways excluded)
near-ai hermes sessions

# Launch an isolated NEAR AI Private AI Hermes session without touching ~/.hermes
near-ai hermes launch --with-soul -- chat
```

To cleanly restore your previous `config.yaml` provider settings:

```sh
near-ai hermes disconnect
near-ai hermes disconnect --profile coder
```

See [docs/hermes-integration.md](../../docs/hermes-integration.md) for the full architecture and IPC reference.
