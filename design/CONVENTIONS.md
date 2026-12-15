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
- In the Gateway's main window, only the flow map is set in as a pane; the
  main column and the inspector sit flush on the window's frosted glass,
  with no frame or lip of their own. (Ron, 2026-12-14; wording confirmed
  the same day. Code: `GlassFlushPane`, `GlassWindowBacking.Ground.frosted`.)
- An inset border has no lit edge: a set-in pane's sunken ridge, and any
  soft inset shade, is darkest at the edge itself, with no lighter line
  round it. A framed window has one glass, the frame's, which the panes set
  into it lie on. (Ron, 2026-12-14; wording to confirm. Code:
  `GlassEdgeModifier`, `GlassWindowBacking`, `glassPaneOnFrameMaterial`.)
- Two flush panes side by side are parted by a crease scored down the gap:
  a dark line with a faint lit line beside it, never a light rule. A pane
  set in between them parts them already, so then there is no crease. (Ron,
  2026-12-14; wording to confirm. Code: `GlassCrease`, `GlassThreePane`;
  tokens: `crease`, `creaseLight`.)
- A window is one continuous frame. Panes in it are 8pt apart with the frame
  between them, never detached with the desktop showing through, and the
  window's buttons and toolbar sit on the frame above them. (Ron, 2026-12-09;
  wording to confirm. Code: `GlassFramedWindow`, `GlassWindowBacking`.)
- A popover, menu or panel that macOS frames is one surface: our tint fills the system's frame edge to edge, arrow included, and we draw no card, corner or rim inside it. (Ron, 2026-12-09; wording confirmed the same day. Code: `glassPopoverSurface`; tokens: `popoverFill`, `menuFill`.)
- In the Chat app, Send reverses out under the pointer: an accent circle
  with the arrow cut out of it, so what is behind shows through the arrow.
  (Ron, 2026-12-14; wording to confirm. Code: `ChatSendArrow`; token:
  `controlSelected`.)
- The Gateway's window toolbar, its Traces heading row and the menu-bar
  panel have no containers:
  their buttons are glyphs alone with a hover circle, as the Chat app's
  are. In both apps a bare toggle is full white while on and grey while
  off or disabled. Controls floating on the map keep theirs. A panel
  section's name and its link arrow are one button. (Ron, 2026-12-14;
  wording confirmed the same day.
  Code: `glassBareControls`, `GlassToolbarButton`, `GlassRoundButton`,
  `GlassIconMenu`, `GlassRoundMenu`; tokens: `bareToggleOn`, `toolbarGlyphHidden`.)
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

- A field's prompt is grey: every theme takes the classic `placeholder`
  value, and a prompt never names a model ("Ask anything"). (Ron,
  2026-12-14; wording confirmed the same day. Token: `placeholder`.)
- An app never lists or links to itself in its own Explore. (Ron,
  2026-12-14; wording confirmed the same day. Code: `ExploreCards`.)
- The menu-bar panel is grouped by app: a section for each, its name with
  its Open on the first row, and no app cards. (Ron, 2026-12-14; wording
  confirmed the same day. Code: `SuiteMenuSection`.)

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
- The Apps Manager is retired (Ron, 2026-12-14):
  `NearAISuite.hasAppsManager = false` (`Suite/AppRole.swift`) treats any
  copy as not installed, and `macos/scripts/make-suite-bundles.sh` builds
  Chat only. Its list is Explore (`Suite/ExploreView.swift`): a sidebar row
  in Chat and the last card on the Gateway's Home. The Gateway draws the
  menu-bar item and the edge rail, and its panel has a section per app
  (`Suite/SuiteMenuSections.swift`). `NearAISuite.hostsLauncher` stays false
  for the Gateway, so upstream's Apps window, launcher button and rail mini
  chat never show there. Upstream's launcher code stays, off.
- The launcher's words keep the fork's "Apps Manager" ("Open Apps Manager")
  in the core's `crates/trace-commons-contributor/src/apps_manager_copy.rs`,
  where upstream says "Apps"; the fork adds `explore`, `open_chat_app` and
  `chat_placeholder` there.
- The menu-bar item draws no bars beside the N mark (Ron, 2026-12-14;
  `MenuBarStripInputs` in `Views/Monitor/MenuBarGlassPanel.swift`).
- No notice that another app runs the core
  (`macos/Sources/TraceCommonsApp/Views/Monitor/MonitorNotices.swift`,
  `macos/Sources/TraceCommonsApp/Views/ShellNotices.swift`).
- The Gateway takes the shared core when it opens: the app running it hands
  it over once no chat reply is streaming, no temporary chat is open and no
  coding session runs on the NEAR AI sign-in, and the rest attach to the
  Gateway. Upstream's core stays with whichever app opened first
  (`macos/Sources/TraceCommonsApp/Suite/CoreHandover.swift`,
  `crates/trace-commons-contributor/src/daemon/handover.rs`).
