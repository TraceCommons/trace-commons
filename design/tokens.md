# Tokens

This file is an index. The values live in the sources below and are not copied
here, so this page cannot drift from them.

| Source | Holds |
| --- | --- |
| `design-tokens/glass.tokens.json` | Every color, gradient, shadow, radius, space, size, opacity, type step and motion value, with the reason for a value in its `note`. The only file to edit. |
| `themes` in that file | What the flat Light and Dark themes change from the base values. |

`python3 scripts/design-tokens/generate.py` writes these from it. Never edit
one by hand:

| Generated file | For |
| --- | --- |
| `macos/Sources/TCDesign/Generated/GlassTokens.swift` | macOS: every token |
| `crates/trace-commons-contributor-gtk/src/ui/brand_tokens.rs` | Linux |
| `windows/src/TraceCommons.App/Themes/BrandTokens.xaml` | Windows |
| `windows/src/TraceCommons.Interop/Map/MapArt.g.cs` | Windows: the map's logos and inks |

`--check` fails when a generated file is out of date, and CI runs it.

## Using them

- `design/FOUNDATIONS.md` says which token to use for what.
- Text takes a step of the type ramp (`type`) as it is. A size between two
  steps, or a step scaled up, is a deviation: flag it.
- When no token fits, ask before adding one. A new token gets a `note` saying
  who asked for it, when and why.
