#!/usr/bin/env python3
"""Check every model on Windows and the Mac, as the code is and with the candidate fix.

Usage: check.py FLOW_PROMISES_SKILL_DIR NEW_OUTPUT_DIR [MODEL ...]
Set TLA2TOOLS and JAVA when mise is not installed. The models are copied; only the two switches change.
"""
import json, pathlib, re, shutil, subprocess, sys

here = pathlib.Path(__file__).resolve().parent
skill, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
out.mkdir(parents=True)
results = {}
for qnt in sorted((here / "models").glob("*.qnt")):
    name = qnt.stem
    if sys.argv[3:] and name not in sys.argv[3:]:
        continue
    for platform in ("windows", "mac"):
        for variant in ("today", "fixed"):
            run = out / f"{name}-{platform}-{variant}"
            run.mkdir()
            text = qnt.read_text()
            for switch, value in (("WINDOWS", platform == "windows"), ("FIXED", variant == "fixed")):
                text, n = re.subn(rf"pure val {switch} = \w+", f"pure val {switch} = {str(value).lower()}", text)
                assert n == 1, (name, switch)
            (run / qnt.name).write_text(text)
            for ext in (".cfg", ".view.mts"):
                shutil.copy(qnt.with_name(name + ext), run)
            for _ in range(3):  # the shared Quint backend can refuse a compile while another one runs
                p = subprocess.run([skill / "scripts/check", run / qnt.name, "--view", run / f"{name}.view.mts", "--out", run / "out"],
                                   capture_output=True, text=True)
                if "does not compile" not in p.stderr:
                    break
            (run / "check.log").write_text(p.stdout + p.stderr)
            report = run / "out/report.md"
            text = report.read_text() if report.exists() else ""
            breaks = re.findall(r"^## (\w+) breaks", text, re.M)
            holds = re.search(r"## Rules that hold\n(.*)", text)
            unchecked = re.search(r"## Rules not checked\n(.*)", text)
            states = re.search(r"TLC reached ([\d,]+) states", text)
            results[run.name] = dict(exit=p.returncode, states=states and states[1], breaks=breaks,
                                     holds=holds[1].split(", ") if holds else [], unchecked=unchecked and unchecked[1])
            print(run.name, json.dumps(results[run.name]), flush=True)
(out / "results.json").write_text(json.dumps(results, indent=2) + "\n")
