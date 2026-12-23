#!/usr/bin/env python3
"""Find design values written into views instead of taken from the tokens.

    python3 scripts/design-tokens/audit.py            # what CI runs
    python3 scripts/design-tokens/audit.py --list     # every one, with its line
    python3 scripts/design-tokens/audit.py --update   # lower the baseline

A raw font, type size, colour, radius, spacing or duration in a view is a
stray (design/FOUNDATIONS.md). Those that were there when this was added are
counted per file and rule in audit-baseline.json. The check fails when a file
has more than its count, so new strays are caught and old ones can go in their
own time. `--update` lowers counts and drops files; it never raises one, except
with `--accept-new`, for when a file is moved or a rule is added.

A line that is right as it is says why, on it or on the line above:

    // design-ok: a point on the drawing, not spacing

This reads text, not syntax: it does not follow a constant to its value.
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
BASELINE = Path(__file__).with_name("audit-baseline.json")
OK = "design-ok:"

# rule: (pattern, what to use instead)
SWIFT = {
    "font": (r"\.font\(\s*\.(?:system|largeTitle|title[23]?|headline|subheadline|body|callout|caption2?|footnote)\b"
             r"|\bFont\.(?:system|custom)\(|\bNSFont\.\w*(?:[sS]ystemFont|preferredFont)|\bNSFont\(name",
             "glassType(_:) for words, glassGlyph(_:) for a symbol"),
    "color": (r"\b(?:Color|NSColor)\((?:red|white|hue|srgbRed|calibrated\w+|device\w+|displayP3Red|\.sRGB|\.displayP3)\b"
              r"|\b(?:foregroundStyle|foregroundColor|fill|stroke|strokeBorder|background|tint)\(\s*(?:Color)?\."
              r"(?:red|orange|yellow|green|mint|teal|cyan|blue|indigo|purple|pink|brown|gray|white|black)\b",
              "a GlassTokens.Color role"),
    "radius": (r"\bcornerRadius:\s*[1-9]", "a GlassTokens.Radius step"),
    "space": (r"\bspacing:\s*[1-9]|\.padding\(\s*(?:\.\w+\s*,\s*|\[[^\]]*\]\s*,\s*)?-?[1-9]",
              "a GlassTokens.Space step"),
    "motion": (r"\bduration:\s*(?:0?\.\d*[1-9]|[1-9])", "GlassMotion.fast or .standard"),
}
XAML = {
    "font": (r'\bFontSize="[0-9]|\bFontFamily="(?!\{)', "a Tc...TextStyle style"),
    "color": (r'"#[0-9A-Fa-f]{3,8}"', "a theme resource"),
    "radius": (r'\bCornerRadius="[1-9]', "a radius resource"),
}
CSS = {
    "color": (r"#[0-9a-fA-F]{3,8}\b(?=[^{]*;)|\brgba?\(", "a named color such as @tc_ink"),
}

# (rules, tracked files, files left out)
SETS = [
    (SWIFT, "macos/Sources/*.swift", ("/Generated/", "/Gallery/", "/TCDesignGallery/")),
    (XAML, "windows/src/*.xaml", ("/Themes/",)),
    (CSS, "crates/trace-commons-contributor-gtk/src/ui/*.css", ()),
]


def strays(text: str, rules: dict) -> list[tuple[int, str, str]]:
    """(line number, rule, line) for every stray in `text`."""
    found = []
    above = ""
    for number, line in enumerate(text.splitlines(), 1):
        code = line.strip()
        comment = code.startswith(("//", "/*", "*", "<!--"))
        if not comment and OK not in line and OK not in above:
            for rule, (pattern, _) in rules.items():
                found += [(number, rule, code)] * len(re.findall(pattern, line))
        above = line
    return found


def scan(repo: Path = REPO) -> dict[str, list[tuple[int, str, str]]]:
    out = {}
    for rules, glob, skipped in SETS:
        listed = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", glob],
            cwd=repo, capture_output=True, text=True, check=True).stdout.split("\0")
        for name in sorted(filter(None, listed)):
            path = repo / name
            if any(part in "/" + name for part in skipped) or not path.is_file():
                continue
            if found := strays(path.read_text(encoding="utf-8"), rules):
                out[name] = found
    return out


def advice(name: str, rule: str) -> str:
    rules = SWIFT if name.endswith(".swift") else XAML if name.endswith(".xaml") else CSS
    return rules[rule][1]


def compare(counts: dict, baseline: dict) -> list[tuple[str, str, int, int]]:
    """(file, rule, now, allowed) wherever a file has more than its baseline."""
    return [(name, rule, now, baseline.get(name, {}).get(rule, 0))
            for name, rules in counts.items() for rule, now in sorted(rules.items())
            if now > baseline.get(name, {}).get(rule, 0)]


def lowered(counts: dict, baseline: dict) -> dict:
    """The baseline with every count that has fallen brought down to it."""
    out = {}
    for name, rules in baseline.items():
        kept = {rule: min(n, counts.get(name, {}).get(rule, 0)) for rule, n in rules.items()}
        if kept := {rule: n for rule, n in kept.items() if n}:
            out[name] = kept
    return out


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("--list", action="store_true", help="print every stray and stop")
    parser.add_argument("--update", action="store_true", help="lower the baseline to today's counts")
    parser.add_argument("--accept-new", action="store_true", help="with --update, also take higher counts")
    args = parser.parse_args(argv)

    found = scan()
    if args.list:
        for name, items in found.items():
            for number, rule, code in items:
                print(f"{name}:{number}: {rule}: {code}")
        return 0

    counts = {name: dict(sorted(Counter(rule for _, rule, _ in items).items())) for name, items in found.items()}
    baseline = json.loads(BASELINE.read_text()) if BASELINE.exists() else {}
    if args.update:
        baseline = counts if args.accept_new else lowered(counts, baseline)
        BASELINE.write_text(json.dumps(baseline, indent=2, sort_keys=True) + "\n")

    over = compare(counts, baseline)
    for name, rule, now, allowed in over:
        print(f"{name}: {now} raw {rule} value(s), {allowed} allowed. Use {advice(name, rule)}.")
        for number, kind, code in found[name]:
            if kind == rule:
                print(f"    {number}: {code}")
    if over:
        print("\nSee design/FOUNDATIONS.md. If a value is right as it is, say why with `design-ok:`.")
        return 1
    total = sum(sum(rules.values()) for rules in counts.values())
    spare = sum(sum(rules.values()) for rules in baseline.values()) - total
    print(f"design values: no new strays ({total} from before the check)")
    if spare:
        print(f"{spare} fewer than the baseline: run with --update to keep it that way")
    return 0


if __name__ == "__main__":
    sys.exit(main())
