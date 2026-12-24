# Design conventions

The taste rules for the client apps, which came from feedback, and where each
source of truth is. Read `design/FOUNDATIONS.md` first, then this,
`design/tokens.md`, `design/DECISIONS.md` and `design/refs/`, before proposing
or writing UI. The working method is the skill in
`.claude/skills/design-continuity-protocol/`: plain Markdown, for people and for
any agent.

## Where things live

| What | Where |
| --- | --- |
| Values: color, type, spacing, radius, size, opacity, motion | `design-tokens/glass.tokens.json`, indexed in `design/tokens.md` |
| Which value to use for what: fonts, type ramp, color, themes, styling, spacing, layout, motion | `design/FOUNDATIONS.md` |
| Taste rules | This file |
| Decisions and what was rejected | `design/DECISIONS.md` |
| Rulings from before the log | `macos/Tests/TraceCommonsAppTests/DesignRulings*Tests.swift`, and dated comments beside the code |
| Product text | `docs/ui-copy-guide.md` |
| Which client leads | `CLAUDE.md`: native macOS leads; GTK and Windows match it |
| References and design notes | `design/refs/`, `docs/design/` |

## Adding a rule

- A rule starts from feedback on a design, never from memory or a guess.
- Write what to do, then who said it and when, then the code and tokens that
  carry it.
- Confirm the wording with whoever gave the feedback, and with Ron (`rdisandro`
  on GitHub), who owns the design. Until then, end the rule
  with "wording to confirm".
- Log the decision behind it in `design/DECISIONS.md` in the same change.
- When a new rule replaces an old one, change the old one here. The log keeps
  the history.

## Windows and panes

- **A pane is milled into its window.** It stands 8pt in from the window's edge
  on a darker frame, and its lip is a tight, soft wall of shade a few points
  wide, deeper at the top and sides. No lit line, and no gradient that reaches
  the pane's content. (Ron, 2026-12-08. Tokens: `shadow.chatPaneRidge`,
  `space.s4`.)
- **In the Gateway's main window, only the flow map is set in as a pane.** The
  main column and the inspector sit flush on the window's frosted glass, with
  no frame or lip of their own. (Ron, 2026-12-14. Code: `GlassFlushPane`,
  `GlassWindowBacking.Ground.frosted`.)
- **A popover, menu or panel that macOS frames is one surface.** Our tint fills
  the system's frame edge to edge, arrow included, and we draw no card, corner
  or rim inside it. (Ron, 2026-12-09. Code: `glassPopoverSurface`; tokens:
  `popoverFill`, `menuFill`.)
- **A NEAR AI suite app titles its window with the NEAR AI logo, a thin
  vertical divider and the app's name**, on one row in that order. The logo is
  16pt high, the divider is as tall as the logo with 8pt on each side, and the
  row starts on the same left edge as the headings below it. This is a default,
  not a hard rule, and it does not affect the Gateway, whose UI has no NEAR AI
  logo. (Ron, 2026-12-09. Code: `SuiteAppTitle`; tokens: `space.s8`,
  `space.s4`, `hairlineHighContrast`.)

## Lists

- **A list item that carries an action sits in its own card.** Rows never sit
  bare on a window. (Ron, 2026-12-08.)
- **An app never lists or links to itself in its own Explore.** (Ron,
  2026-12-14. Code: `ExploreCards`.)
- **The menu-bar panel is grouped by app**: a section for each, its name with
  its Open on the first row, and no app cards. (Ron, 2026-12-14. Code:
  `SuiteMenuSection`.)

## Controls

- **Toolbars, heading rows and the menu-bar panel have no containers.** In the
  Gateway's window toolbar, its Traces heading row and the menu-bar panel, a
  button is a glyph alone with a hover circle, as in the Chat app. In both apps
  a bare toggle is full white while on and grey while off or disabled. Controls
  floating on the map keep their containers. A panel section's name and its
  link arrow are one button. (Ron, 2026-12-14. Code: `glassBareControls`,
  `GlassToolbarButton`, `GlassRoundButton`, `GlassIconMenu`, `GlassRoundMenu`;
  tokens: `bareToggleOn`, `toolbarGlyphHidden`.)
- **In the Chat app, standalone icon buttons and the model picker have no
  container at rest.** A fill appears only on hover. A button that floats over
  text keeps its container. (Ron, 2026-12-09. Code: `glassBareControls`,
  `glassBareControl`; token: `controlHover`.)
- **A field's prompt is grey, and never names a model** ("Ask anything"). Every
  theme takes the classic `placeholder` value. (Ron, 2026-12-14. Token:
  `placeholder`.)

## Audit before calling design work done

- `python3 scripts/design-tokens/generate.py --check` passes.
- `python3 scripts/design-tokens/audit.py` passes. Any raw value that has to
  stay carries a `design-ok` note with the reason.
- Text sits on the type ramp.
- The change was looked at in the running app, in Light and Dark.
- Every decision made on the way is in the log.
