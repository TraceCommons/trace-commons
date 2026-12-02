"""Unit tests for the NEAR AI Hermes Agent plugin."""

from __future__ import annotations

import importlib.util
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

PLUGIN_PATH = Path(__file__).resolve().parents[1] / "plugins" / "near-ai" / "__init__.py"


def _load_plugin():
    spec = importlib.util.spec_from_file_location("near_ai_hermes_plugin", PLUGIN_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class _FakeContext:
    def __init__(self) -> None:
        self.tools: dict[str, dict] = {}

    def register_tool(self, *, name, description, parameters, handler) -> None:
        self.tools[name] = {
            "description": description,
            "parameters": parameters,
            "handler": handler,
        }


class NearAiHermesPluginTests(unittest.TestCase):
    def setUp(self) -> None:
        self.plugin = _load_plugin()

    def test_register_exposes_all_four_tools(self) -> None:
        ctx = _FakeContext()
        self.plugin.register(ctx)
        self.assertEqual(
            set(ctx.tools.keys()),
            {
                "near_ai_status",
                "near_ai_proof",
                "near_ai_models",
                "near_ai_pending_estimates",
            },
        )

    def test_near_ai_status_parses_cli_json(self) -> None:
        fake_proc = mock.Mock(returncode=0, stdout=json.dumps({"daemon_running": True}), stderr="")
        with (
            mock.patch.object(self.plugin, "_find_cli", return_value="/usr/local/bin/near-ai"),
            mock.patch.object(self.plugin.subprocess, "run", return_value=fake_proc) as run_mock,
        ):
            res = self.plugin.near_ai_status()
        self.assertTrue(res["ok"])
        self.assertEqual(res["data"]["daemon_running"], True)
        called_cmd = run_mock.call_args[0][0]
        self.assertIn("--json", called_cmd)
        self.assertEqual(called_cmd[-2:], ["daemon", "status"])

    def test_ironwire_port_and_token_reads_pointer_and_token(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            Path(tmp, "pointer.json").write_text(json.dumps({"port": 8463}), encoding="utf-8")
            Path(tmp, "control.token").write_text("tok-secret\n", encoding="utf-8")
            with mock.patch.dict(os.environ, {"IRONWIRE_HOME": tmp}):
                port, token = self.plugin._ironwire_port_and_token()
        self.assertEqual(port, 8463)
        self.assertEqual(token, "tok-secret")

    def test_near_ai_models_normalizes_openai_v1_models(self) -> None:
        fake_payload = {
            "ok": True,
            "port": 8463,
            "data": {
                "data": [
                    {
                        "id": "deepseek-ai/DeepSeek-V3.1",
                        "name": "DeepSeek V3.1",
                        "context_length": 128000,
                        "max_output_length": 16384,
                    }
                ]
            },
        }
        with mock.patch.object(self.plugin, "_ironwire_get", return_value=fake_payload) as get_mock:
            res = self.plugin.near_ai_models()
        get_mock.assert_called_once_with("/openai/v1/models", authenticated=False)
        self.assertTrue(res["ok"])
        self.assertEqual(len(res["models"]), 1)
        self.assertEqual(res["models"][0]["id"], "deepseek-ai/DeepSeek-V3.1")

    def test_windows_cli_candidates_include_exe_and_localappdata(self) -> None:
        with (
            mock.patch.object(self.plugin.os, "name", "nt"),
            mock.patch.dict(os.environ, {"LOCALAPPDATA": r"C:\Users\alice\AppData\Local"}),
        ):
            candidates = self.plugin._cli_candidates()
        self.assertIn("near-ai.exe", candidates)
        self.assertTrue(any("Near.ai" in c and c.endswith("near-ai.exe") for c in candidates))


if __name__ == "__main__":
    unittest.main()
