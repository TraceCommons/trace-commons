---
name: near-ai
description: Check NEAR AI Private AI status, verify hardware TEE attestation proofs, list attested models, inspect pending trace credit estimates, and safely preview/apply Near.ai app settings.
---

# NEAR AI Private AI Skill

Use this skill when the user asks about their NEAR AI Private AI connection,
TEE attestation proofs, available NEAR AI models, earned/estimated inference
credits from Trace Commons, or configuring the Near.ai desktop app.

## Quick Read-Only Tools (Prefer These First)

If the `near-ai` plugin is installed, call its tools directly:
- `near_ai_status` — daemon health, enrollment, Private AI proxy state.
- `near_ai_proof` — recent attested call counts (`verified`, `gateway_only`, `unattested`).
- `near_ai_models` — live chat models served through the local NEAR AI Private AI proxy.
- `near_ai_pending_estimates` — pending local traces and estimated inference credit ranges (in USD micros; divide by `1_000_000` to show dollars, and always label them as **estimated inference credit**, never guaranteed payouts).

## Configuring Near.ai Safely via CLI

When the user asks to change Near.ai app settings or folder upload policies, use
the `near-ai` CLI (`near-ai` on `PATH` or `/Applications/Near.ai.app/Contents/MacOS/near-ai`):

1. Inspect before changing:
   ```sh
   near-ai --json config schema
   near-ai --json config show
   near-ai --json daemon projects
   ```
2. Always **preview before applying** any settings patch:
   ```sh
   near-ai --json config preview --file /tmp/near-ai-patch.json
   near-ai --json config apply --file /tmp/near-ai-patch.json
   near-ai --json config show
   ```
3. Never copy the full output of `config show` into a patch file—write only the
   specific keys the user asked to change.
4. Never print, copy, or transmit raw API keys, `.env` files, or messaging
   platform tokens.
5. Never enable automatic trace uploads for personal chat folders/channels
   without explicit user confirmation.
