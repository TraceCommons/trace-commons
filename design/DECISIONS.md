# Design decisions

One line per decision, written when it is made and landing with the change it
describes:

`date | choice | reason | alternatives rejected`

Append at the end, and never edit a past line: a later decision that replaces
one says so. Do not propose a rejected alternative again without saying it was
rejected and giving a new reason. The rules that came out of these are in
`design/CONVENTIONS.md`.

The log starts with the decisions behind those rules. Earlier rulings are
pinned by `macos/Tests/TraceCommonsAppTests/DesignRulings*Tests.swift` and by
dated comments beside the code.

- 2026-12-08 | A list item that carries an action sits in its own card | Ron: bare rows on the window read as floating text | bare list rows on the pane
- 2026-12-08 | A set-in pane is sunk into its window with a soft wall of shade about 3pt wide and no lit line (`shadow.chatPaneRidge`) | Ron, with a photo of a laptop's milled keyboard well: the lit edge was too bright | a raised, lit lip with a drop shadow; a lit line at the foot of the recess
- 2026-12-09 | A system popover is one surface: `popoverFill` or `menuFill` tints its own frame edge to edge, and the app draws no card, blur or edge inside it | Ron: menus and popovers looked like a container inset within another glass container | matching our corner radius to the system's, which changes by macOS version
- 2026-12-09 | The Chat app's standalone controls have no container at rest and take the control hover under the pointer; Jump to latest keeps its container, since it floats over text | Ron: remove containment backgrounds from standalone icon buttons | no hover fill either
- 2026-12-09 | A suite app's window title is the NEAR AI logo, a vertical divider and the app's name on one row, the divider in `hairlineHighContrast` | Ron: one treatment for every suite app but the Gateway | the name under the logo; `rule` for the divider, too faint at that length
- 2026-12-09 | Every app window is one continuous frame, never detached panes with the desktop between them | Ron: use the Chat app's window in the Gateway and drop the detached pattern | none
- 2026-12-14 | The Gateway's main window sits on frosted glass with its main column and inspector flush; only the flow map is set in | Ron: keep the inset for the flow map only, and bring back the original frosted ground | the darker frame with flush panes
- 2026-12-14 | Every text field's prompt takes the classic `placeholder` value (white 46% in Dark, black 57% in Light) | Ron: grey out the placeholder text, in every field; it can fall under 4.5:1 over a bright desktop, which Ron accepted | the Chat composer only, on a new token; keeping the flat themes' 80% and 64%
- 2026-12-14 | A chat field's prompt is "Ask anything", with no model's name | Ron: remove the model name | none
- 2026-12-14 | Each app leaves itself out of its own Explore | Ron: no link to the same app in either app's Explore | none
- 2026-12-14 | The menu-bar panel has a section per app, its name with its Open on the first row | Ron: separate sections for Gateway and Chat in place of the app cards | headings without Open; the cards' descriptions kept as subtitles
- 2026-12-14 | The Gateway's toolbar, Traces heading row and menu-bar panel buttons are glyphs alone with a hover circle | Ron: remove the containment and match the Chat app | containers on the toolbar and heading buttons
- 2026-12-14 | A bare toggle is full white while on (`bareToggleOn`) and grey while off (`toolbarGlyphHidden`), in the Gateway and Chat | Ron: change the blue selected color to full white, and grey out the off state | the accent for on; `textPrimary` for on, which is not full white
- 2026-12-22 | This repository follows the design continuity protocol: `design/`, and a skill in `.claude/skills/` | Ron: the same guidelines, skill and decision log as the NEAR AI website, as a general practice; sessions otherwise lose exact values, reasons and taste rules | a copied token table, which would drift from the JSON; a session-start hook in shared settings, which would run for every contributor when `CLAUDE.md` already says it
- 2026-12-22 | Fonts, type ramp, color, themes, styling, spacing, layout and motion are governed by `design/FOUNDATIONS.md`, and a check fails on raw values added to a view | Ron: the guidance has to work for other people contributing to the repository | rules for agents only; failing on the values already there, which would block every contributor at once; a SwiftLint dependency, which covers one of three clients
- 2026-12-23 | Gateway and Chat open first run with a 760 × 640 content area plus native window chrome | Keep text at full size and make room for more tools by shrinking the diagram first | Shrinking the entire 860 × 760 canvas
- 2026-12-23 | Search saved conversations before showing up to five matches in the Chat rail, with New chat beside search | An older conversation stays reachable without opening Chat first | Searching only the five recent conversations and keeping a separate Open Chat row
- 2026-12-23 | Keep the existing sign-in and low-balance messages beside their actions in the composer | People can see how to continue without losing the draft | Separate caption and action rows
- 2026-12-23 | Let people dismiss the Insights card on this device independently of campaign cards | Home should remember which suggestion a person has closed | A permanent promotion or a shared dismissal for unrelated cards
