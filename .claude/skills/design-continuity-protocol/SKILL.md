---
name: "design-continuity-protocol"
description: "Use for any front-end, UI or design-system task, and after any context compaction or new session on such work, to keep tokens, decisions and taste rules in files and prevent design drift."
---

# Design continuity protocol

Context compaction keeps what was decided and loses why, the exact values, the visual references and the user's taste calibration. This protocol keeps all of that in files so it can be re-read instead of remembered.

## Files

- `design/FOUNDATIONS.md`: what governs fonts, the type ramp, color, themes, styling, spacing, layout and motion: which token or component to use for what.
- `design/tokens.md`: an index of where the exact values live. It copies none of them.
- `design/CONVENTIONS.md`: the design guidelines. Taste rules, and how to add one.
- `design/DECISIONS.md`: the decision log.
- `design/refs/`: screenshots, mockups and reference images.

## Rules

1. **Files are the source of truth, never chat.** Any value or convention agreed in conversation is written to its file in the same turn.
2. **Log every design decision when it is made.** One line each in `design/DECISIONS.md`: `date | choice | reason | alternatives rejected`.
3. **Turn taste feedback into rules.** When someone reacts to a design ("tighter", "less corporate"), write an explicit rule in `design/CONVENTIONS.md` and confirm the wording with them.
4. **Work in phases: system, then components, then pages.** At each phase boundary, update the files and say that it is a good point to compact or start a new session.
5. **Re-read before designing.** At session start and after any compaction, read the files above before proposing or writing UI. If a reference is no longer visible and fidelity matters, ask for it again.
6. **Audit before calling a phase done.** Check new work against the tokens and conventions. List every hardcoded value and deviation, and fix or flag each one.

## Hard constraints

- Never invent a color, spacing, type or motion value. If it is not in the tokens, ask, then add it to the tokens.
- Never re-propose an option recorded as rejected in the decision log without saying so and giving a new reason.
- If a request conflicts with a logged decision or convention, point out the conflict and ask which wins; update the file with the answer.

## In this repository

- Values are edited in `design-tokens/glass.tokens.json` only, never in a generated file. Then run `python3 scripts/design-tokens/generate.py`; CI runs it with `--check`.
- `python3 scripts/design-tokens/audit.py` fails on raw values added to a view. Use a token, or a `design-ok` note with a reason; never raise its baseline to get a change through.
- Ron (`rdisandro` on GitHub) owns the design. "When nothing fits" in `design/FOUNDATIONS.md` says how to ask for something new.
- Product text follows `docs/ui-copy-guide.md`. A new notice needs explicit approval (its rule 9), even when a rule or a mockup calls for one.
- Native macOS (`macos/`) is the lead client. Settle a design there; GTK and Windows match it.
- Rulings from before the log are pinned by `macos/Tests/TraceCommonsAppTests/DesignRulings*Tests.swift` and by dated comments beside the code. Search for both before changing how something looks.
- Look at the result in the running app before calling it done. A passing test is not a visual check.
