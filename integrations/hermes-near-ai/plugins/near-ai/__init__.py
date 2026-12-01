"""NEAR AI Private AI plugin for Hermes Agent.

Provides read-only status, TEE attestation proof summaries, live NEAR AI model
discovery, and pending trace value estimates by talking to the local `near-ai`
CLI and the loopback IronWire control API. Never reads or logs credentials,
prompts, or completions.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

DEFAULT_CLI_CANDIDATES = (
    "near-ai",
    "/Applications/Near.ai.app/Contents/MacOS/near-ai",
    "trace-commons-contributor",
)
CLI_TIMEOUT_SECONDS = 10
HTTP_TIMEOUT_SECONDS = 3


def _cli_candidates() -> list[str]:
    if os.name == "nt":
        candidates = ["near-ai.exe", "near-ai", "trace-commons-contributor.exe"]
        local_app = os.environ.get("LOCALAPPDATA")
        if local_app:
            candidates.append(os.path.join(local_app, "Near.ai", "near-ai.exe"))
            candidates.append(os.path.join(local_app, "Programs", "Near.ai", "near-ai.exe"))
        return candidates
    return list(DEFAULT_CLI_CANDIDATES)


def _find_cli() -> str | None:
    override = os.environ.get("NEAR_AI_CLI")
    if override and os.path.isfile(override) and os.access(override, os.X_OK):
        return override
    for candidate in _cli_candidates():
        if os.path.isabs(candidate):
            if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
                return candidate
        else:
            found = shutil.which(candidate)
            if found:
                return found
    return None


def _run_cli(args: list[str]) -> dict[str, Any]:
    cli = _find_cli()
    if not cli:
        return {
            "ok": False,
            "error": "near-ai CLI not found on PATH or in /Applications/Near.ai.app",
        }
    cmd = [cli]
    config_dir = os.environ.get("NEAR_AI_CONFIG_DIR") or os.environ.get(
        "TRACE_COMMONS_CONFIG_DIR"
    )
    if config_dir:
        cmd.extend(["--config-dir", config_dir])
    cmd.append("--json")
    cmd.extend(args)
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=CLI_TIMEOUT_SECONDS,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return {"ok": False, "error": f"failed to run near-ai CLI: {exc}"}

    stdout = proc.stdout.strip()
    if not stdout:
        return {
            "ok": False,
            "exit_code": proc.returncode,
            "error": proc.stderr.strip() or "empty response from near-ai CLI",
        }
    try:
        payload = json.loads(stdout)
    except json.JSONDecodeError:
        return {
            "ok": False,
            "exit_code": proc.returncode,
            "error": "non-JSON output from near-ai CLI",
        }
    return {"ok": proc.returncode == 0, "data": payload}


def _ironwire_home() -> Path:
    env_home = os.environ.get("IRONWIRE_HOME")
    if env_home:
        return Path(env_home)
    return Path.home() / ".ironwire"


def _ironwire_port_and_token() -> tuple[int | None, str | None]:
    home = _ironwire_home()
    port: int | None = None
    for pointer_name in ("port", "proxy.json", "pointer.json"):
        pointer = home / pointer_name
        if not pointer.is_file():
            continue
        try:
            raw = pointer.read_text(encoding="utf-8").strip()
            if raw.isdigit():
                port = int(raw)
                break
            parsed = json.loads(raw)
            if isinstance(parsed, dict) and isinstance(parsed.get("port"), int):
                port = parsed["port"]
                break
        except (OSError, ValueError, json.JSONDecodeError):
            continue

    token: str | None = None
    token_path = home / "control.token"
    if token_path.is_file():
        try:
            token = token_path.read_text(encoding="utf-8").strip() or None
        except OSError:
            token = None
    return port, token


def _ironwire_get(path: str, *, authenticated: bool = False) -> dict[str, Any]:
    port, token = _ironwire_port_and_token()
    if port is None:
        return {
            "ok": False,
            "error": "local IronWire proxy port not found; ensure Near.ai Private AI is running",
        }
    url = f"http://127.0.0.1:{port}{path}"
    headers = {"Accept": "application/json"}
    if authenticated and token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=HTTP_TIMEOUT_SECONDS) as resp:
            body = resp.read().decode("utf-8")
            return {"ok": True, "port": port, "data": json.loads(body)}
    except (urllib.error.URLError, OSError, json.JSONDecodeError) as exc:
        return {"ok": False, "port": port, "error": f"IronWire request failed: {exc}"}


def near_ai_status(_args: dict[str, Any] | None = None) -> dict[str, Any]:
    """Return Near.ai daemon status and Private AI summary."""
    return _run_cli(["daemon", "status"])


def near_ai_proof(_args: dict[str, Any] | None = None) -> dict[str, Any]:
    """Return recent TEE attestation proof summary from the local IronWire proxy."""
    res = _ironwire_get("/_ironwire/summary", authenticated=True)
    if res.get("ok"):
        return res
    return _run_cli(["daemon", "status"])


def near_ai_models(_args: dict[str, Any] | None = None) -> dict[str, Any]:
    """List models currently served by the local NEAR AI Private AI proxy."""
    res = _ironwire_get("/openai/v1/models", authenticated=False)
    if not res.get("ok"):
        res = _ironwire_get("/v1/models", authenticated=False)
    if not res.get("ok"):
        return res
    raw_models = res.get("data", {}).get("data", [])
    models = [
        {
            "id": m.get("id"),
            "name": m.get("name"),
            "context_length": m.get("context_length"),
            "max_output_length": m.get("max_output_length"),
        }
        for m in raw_models
        if isinstance(m, dict) and m.get("id")
    ]
    return {"ok": True, "port": res.get("port"), "models": models}


def near_ai_pending_estimates(_args: dict[str, Any] | None = None) -> dict[str, Any]:
    """Return pending local trace queue rows and estimated NEAR AI credit ranges."""
    return _run_cli(["daemon", "pending"])


def register(ctx: Any) -> None:
    """Register NEAR AI Private AI tools with Hermes Agent."""
    empty_schema = {"type": "object", "properties": {}, "additionalProperties": False}
    tools = [
        (
            "near_ai_status",
            "Inspect Near.ai / Trace Commons daemon status, Private AI proxy state, and setup readiness.",
            empty_schema,
            near_ai_status,
        ),
        (
            "near_ai_proof",
            "Inspect recent NEAR AI Private AI calls and TEE attestation verification counts.",
            empty_schema,
            near_ai_proof,
        ),
        (
            "near_ai_models",
            "List chat models currently available through the local NEAR AI Private AI proxy.",
            empty_schema,
            near_ai_models,
        ),
        (
            "near_ai_pending_estimates",
            "List pending local coding traces and estimated NEAR AI inference credit ranges.",
            empty_schema,
            near_ai_pending_estimates,
        ),
    ]
    for name, description, schema, handler in tools:
        ctx.register_tool(
            name=name,
            description=description,
            parameters=schema,
            handler=handler,
        )
