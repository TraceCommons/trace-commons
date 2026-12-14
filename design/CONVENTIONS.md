# Design conventions

Fork-only (see `FORK.md`). This file says where the design sources of truth
are in this repository, and holds taste rules once Ron has confirmed their
wording. Do not add one from memory.

## Taste rules

- A list item that carries an action sits in its own card; rows never sit
  bare on a window. (Ron, 2026-12-08, on the Apps Manager concept.)
- A pane is milled into its window: it stands 8pt in from the window's edge
  on a darker frame, and its lip is a tight, soft wall of shade a few points
  wide, deeper at the top and sides. No lit line, and no gradient that
  reaches the pane's content. (Ron, 2026-12-08, for Chat; wording confirmed
  the same day. Every app since 2026-12-09. Tokens: `shadow.chatPaneRidge`,
  `space.s4`.)
- A window is one continuous frame. Panes in it are 8pt apart with the frame
  between them, never detached with the desktop showing through, and the
  window's buttons and toolbar sit on the frame above them. (Ron, 2026-12-09;
  wording to confirm. Code: `GlassFramedWindow`, `GlassWindowBacking`.)
- A popover, menu or panel that macOS frames is one surface: our tint fills the system's frame edge to edge, arrow included, and we draw no card, corner or rim inside it. (Ron, 2026-12-09; wording confirmed the same day. Code: `glassPopoverSurface`; tokens: `popoverFill`, `menuFill`.)
- In the Chat app, standalone icon buttons and the model picker have no
  container at rest; a fill appears only on hover. A button that floats over
  text keeps its container. (Ron, 2026-12-09; wording confirmed the same day.
  Code: `glassBareControls`, `glassBareControl`; token: `controlHover`.)
- A NEAR AI suite app titles its window with the NEAR AI logo, a thin
  vertical divider and the app's name, on one row in that order. The logo is
  16pt high, the divider is as tall as the logo with 8pt on each side, and
  the row starts on the same left edge as the headings below it. This is a
  default, not a hard rule, and it does not affect the Gateway, whose UI has
  no NEAR AI logo. (Ron, 2026-12-09, for the Apps Manager and Chat; wording
  confirmed the same day. Code: `SuiteAppTitle`; tokens: `space.s8`,
  `space.s4`, `hairlineHighContrast`.)

## Where things live

- **Tokens.** `design-tokens/glass.tokens.json` is the only source of colour,
  type, spacing, radius, size, opacity and motion values. Change it there,
  then run `python3 scripts/design-tokens/generate.py`; CI runs it with
  `--check`. Never write a value that is not in the tokens.
- **Product text.** `docs/ui-copy-guide.md`. No new notice without explicit
  approval (rule 9).
- **Rulings already made.** `macos/Tests/TraceCommonsAppTests/DesignRulings*Tests.swift`
  pin them, and the code carries a dated comment beside each (for example
  "Ron, 2026-11-09" or "owner, 2026-10-22").
- **Decisions from 2026-12-07 on.** `design/DECISIONS.md`.
- **Parity.** Native macOS is the lead client; GTK, Windows and Tauri match
  it (`CLAUDE.md`).
- **Design notes and references.** `docs/design/`.

## Where the fork differs from upstream

Kept on purpose through every upstream merge; each has a line in
`design/DECISIONS.md`:

- Tabs lift on a held press (`macos/Sources/TCDesign/Components/Navigation.swift`,
  `macos/Tests/TraceCommonsAppTests/TabOrderTests.swift`).
- The flow map's wrapped dash phase
  (`macos/Sources/TraceCommonsApp/Views/Monitor/FlowMapView.swift`).
- The Gateway has no chat window; Chat is its own app. Upstream's Gateway
  chat code (Chat as the main window, New Chat, the rail's Chat peek, Return
  to Chat) stays in the tree, off, behind `NearAISuite.gatewayHasChat = false`
  (`macos/Sources/TraceCommonsApp/Suite/AppRole.swift`), read through
  `LaunchRouting.chatPrimary` (`MonitorNavigation.swift`). Flip that one
  switch, never delete upstream's branches.
- The NEAR AI launcher lives in the Apps Manager only:
  `NearAISuite.hostsLauncher` is false for the Gateway, so it never shows the
  Apps window, the apps in its menu-bar panel, the rail's mini chat or a
  launcher button in the Monitor's bar.
- The launcher is called "Apps Manager" ("Open Apps Manager"), in the core's
  `crates/trace-commons-contributor/src/apps_manager_copy.rs`; upstream says
  "Apps".
- No notice that another app runs the core
  (`macos/Sources/TraceCommonsApp/Views/Monitor/MonitorNotices.swift`,
  `macos/Sources/TraceCommonsApp/Views/ShellNotices.swift`).
- The Gateway takes the shared core when it opens: the app running it hands
  it over once no chat reply is streaming, no temporary chat is open and no
  coding session runs on the NEAR AI sign-in, and the rest attach to the
  Gateway. Upstream's core stays with whichever app opened first
  (`macos/Sources/TraceCommonsApp/Suite/CoreHandover.swift`,
  `crates/trace-commons-contributor/src/daemon/handover.rs`).
