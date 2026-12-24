# Design foundations

What governs fonts, the type ramp, color and themes, styling, spacing, layout
and motion in the client apps, for anyone changing how something looks. The
values are in `design-tokens/glass.tokens.json` (see `design/tokens.md`); this
page says which one to use for what. Taste rules are in
`design/CONVENTIONS.md`.

macOS leads, so the names below are its Swift names. "The other apps", near the
end, covers Windows and Linux.

## The short version

1. Use an existing component first, then a token. Write a raw value only when
   neither can do it, with a `design-ok` note saying why.
2. Never add a font, a type size, a color or a spacing step in a view.
3. Check Light and Dark, and the smallest window the screen allows.
4. Run `python3 scripts/design-tokens/audit.py` before opening a pull request.
5. Log what you decided in `design/DECISIONS.md`, and put before and after
   screenshots in the pull request.

## Fonts

- SF Pro for words, SF Mono for `mono`. Both are the system's, through macOS
  text styles, so text follows the person's text size.
- No bundled or custom font in an app. The website's brand faces stay on the
  website.
- Set text with `.glassType(_:)`, which carries the size, weight, line height
  and tracking together. `.font(...)` on words loses the last two.
- `.glassGlyph(_:)` sizes a symbol inside a fixed control. Never use it for
  words.

## Type ramp

Eleven steps, `GlassTokens.TypeScale`. Pick by the job, not by the size.

| Step | For |
| --- | --- |
| `number` | A figure that is the point of the screen, and a first run's Welcome title |
| `display` | The title of a full-window step or an empty state |
| `heading` | The title of a pane or an inspector |
| `title` | The lead line of a card, a sheet's title, a lede |
| `bodyStrong` | A row's or a small card's name, and buttons in an action bar |
| `body` | Running text |
| `label` | Buttons and controls inside cards and rows |
| `caption` | Notes, sub-lines and metadata |
| `eyebrow` | The small uppercase name of a group. It names a section, never sits over a title |
| `micro` | Counts and initials inside a badge or a tile |
| `mono` | Paths, code, hashes and identifiers |

- Do not scale a step up or down, and do not invent one between two others. If
  a line looks too big, take the next step down.
- A line and its note should be one or two steps apart: `title` over `caption`,
  or `bodyStrong` over `caption`.
- Changing a step's weight is fine where the design calls for it
  (`.weight(.regular)`). Changing its size is not.

## Color

- A color is a role, not a hue. Take the role that describes the use
  (`textSecondary`, `cardHover`, `statusAskText`), even when another role has
  the same value today.
- Text: `textPrimary`, then `textSecondary`, then `textTertiary`, through
  `GlassColor`, which also handles Increase Contrast.
- One accent per surface, for its one main action and the current selection.
- Status is a dot and words, never a fill and never color alone. Status drawn
  as text takes the `...Text` role.
- A control's fill follows its ground: on a menu, a card or a selected row it
  takes `controlOnMenu`, `controlOnCard` or `controlOnSelection`.
- Contrast floors: 4.5:1 for text, 3:1 for glyphs, control edges and chart
  marks, in both appearances. `TCDesignTests` measures them.

## Themes

- The apps ship the flat glass theme in Light and Dark. The person picks Light,
  Dark or System in Settings. The classic theme is the base the flat one
  overrides, and what the design tests measure.
- A view never asks which theme or appearance it is in to choose a color. It
  names a token and the token resolves. If a role needs another value in Light,
  change the token.
- A new color needs a dark and a light value, and a `flatDark` or `flatLight`
  entry only where the flat theme differs.
- Look at every change in Light and in Dark, over a bright desktop and a dark
  one: the glass lets the desktop through. Then check Increase Contrast and
  Reduce Transparency in System Settings.

## Styling

- Surfaces come from `TCDesign`: `GlassPane`, `GlassCard`, `GlassWell`,
  `GlassPopover`, `GlassModal`, `GlassSheet`. Do not build one from a rounded
  rectangle and a fill.
- Radius follows what the shape is: `pane`, `card`, `cardQuiet`, `control`,
  `tile`, `checkbox`, `pill`. A shape inside another has the smaller radius.
- Edges and shadows come from the `shadow` tokens through `glassEdge`. No
  border drawn around a card, and `hairline` only between rows in a list.
- Buttons are `GlassButtonStyle`:

| Kind | For |
| --- | --- |
| `.primary` | The one main action on a surface |
| `.glass` | Any other button |
| `.submit` | The send pill on a tree row |
| `.link` | A quiet action or a way out, with no container |
| `.destructive` | What cannot be undone. Never the default action |

- Button size follows the place: `.inline` inside cards and rows, `.bar` in the
  action bar of a window, sheet or modal, `.stage` in the first run.
- Disabled is `opacity.disabled` for every control. An action that can never
  run in a row or card is left out, not dimmed.

## Spacing

- `GlassTokens.Space.s1` to `s10` is the ramp, in 2pt steps at the small end:
  2, 4, 6, 8, 10, 12, 14, 16, 20, 24. Every gap and padding is one of them, or
  a named one below.
- Named spaces win where they apply: `cardPaddingVertical`,
  `cardPaddingHorizontal`, `cardGap`, `inlineGap`, `panePadding`, `modalInset`.
- Gaps grow outward: least inside a control, more between rows, more between
  cards, most between sections.
- Line things up on a shared left edge. Rows, headings and cards in a pane
  start on the same one.

## Layout

The apps have no column grid. Layout is panes on the spacing ramp.

- **Window.** One continuous frame with its panes `GlassFramedWindow.inset`
  (`space.s4`) from its edges and from each other.
- **Gateway.** `GlassPaneLayout` is the one place that works out widths: the
  main pane, the map and the inspector, which opens which, and who gives up
  room first. Do not set a pane's width in a view.
- **Chat.** A resizable sidebar beside the chat, whose text column stops at
  `size.chatColumnMaxWidth`.
- **Breakpoints and limits** are `size` tokens (`mapBreakpoint`,
  `inspectorBreakpoint`, `windowMinWidth`, `windowMinHeight`). Do not add one
  in a view.
- **First run.** Every step fits the first-run window at full text size.
- **Reading width.** Text stops at a readable measure instead of running the
  width of the window.
- Test the smallest window, a wide one, and the longest real text: a long
  project name, five tools, a four-digit count.

## Motion

- Use `GlassMotion` (`fast`, `standard`, `timed`, `spatial`, `expressive`) with
  the view's Reduce Motion setting. It returns no animation when the person has
  asked for less.
- Motion explains a change or marks a real event. Nothing loops for decoration
  while its window can't be seen.

## The other apps

- **Windows.** `Themes/GlassTokens.xaml` and `Themes/BrandTokens.xaml` are
  generated from the same JSON. Views use the `Tc...TextStyle` styles and theme
  resources in `Themes/DesignSystem.xaml`, never `FontSize="13"` or a hex color.
  Fonts are the Windows system faces.
- **Linux.** `brand_tokens.rs` is generated from the same JSON.
  `src/ui/style.css` uses its named colors (`@tc_ink`), never a hex color.
  Fonts are the desktop's own.
- Match the Mac's roles, hierarchy and states. Use the platform's own controls
  where a person expects them.

## When nothing fits

Do not decide a new font, size, color, button kind or layout in a pull request.
Ask Ron (`rdisandro` on GitHub) with this, in the pull request or an issue:

```
Need:        what is missing
Where:       the screen it is on
Closest now: the nearest token or component, and why it falls short
Suggested:   the smallest addition that would cover it
```

If a raw value really is right, such as a point on a drawing, say so on its
line or the line above. The check then skips it:

```swift
// design-ok: the launch pad's path, in its own 24pt box
.frame(width: 17)
```

## What is checked for you

`scripts/design-tokens/audit.py` lists raw fonts, type sizes, colors, radii,
spacing and durations in the macOS, Windows and Linux views. What was there
when it was added is in `scripts/design-tokens/audit-baseline.json`; CI fails
when a file gains more. After removing some, run it with `--update` to lower
the baseline. Never raise the baseline to get a change through: use a token, or
a `design-ok` note with a reason.

It cannot judge hierarchy, alignment, or whether a screen looks right. That is
what the screenshots and the review are for.
