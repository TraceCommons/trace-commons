using System.Collections.Generic;

namespace TraceCommons.Interop.Shell;

/// <summary>
/// The one table of SF Symbols the Mac app draws and the Segoe icon glyph
/// Windows draws for each (spec W5-D2 (a)): the Mac's own glyph paths are
/// exported (<see cref="GlassGlyphs"/>); the SF Symbols, which are Apple's
/// only, map to a code point of Segoe Fluent Icons, falling back to Segoe
/// MDL2 Assets, which carries the same code points for these glyphs on
/// Windows 10 (<see cref="FontFamily"/>).
/// </summary>
/// <remarks>
/// <para>
/// The names are every literal <c>systemName:</c> and <c>systemImage:</c> in
/// macos/Sources outside the Gallery at d7b011e83 (46), the symbols the Mac
/// names through a constant: <c>chevron.up</c>,
/// <c>exclamationmark.triangle.fill</c>, <c>magnifyingglass</c>,
/// <c>line.3.horizontal.decrease</c> and <c>hourglass</c>, and the Chat slice's names chosen in a
/// ternary or through <c>.symbol(...)</c>: <c>doc.on.doc</c>,
/// <c>eye.slash</c>, <c>eye.slash.fill</c>, <c>pin</c>, <c>pin.slash</c> and
/// <c>bubble.left.and.bubble.right</c>.
/// </para>
/// <para>
/// A glyph marked <see cref="SymbolGlyph.Nearest"/> has no like-for-like
/// Segoe glyph; it is the nearest in meaning and is listed for the owner.
/// </para>
/// </remarks>
public static class SymbolGlyphs
{
    /// <summary>The icon font, with the Windows 10 font as its fallback.</summary>
    public const string FontFamily = "Segoe Fluent Icons, Segoe MDL2 Assets";

    public static readonly IReadOnlyDictionary<string, SymbolGlyph> Table = new Dictionary<string, SymbolGlyph>
    {
        ["arrow.clockwise"] = new(0xE72C),
        // Down, Up (Segoe Fluent Icons table, learn.microsoft.com, 2026-12-06).
        ["arrow.down"] = new(0xE74B),
        ["arrow.right"] = new(0xE72A),
        ["arrow.up"] = new(0xE74A),
        // OpenInNewWindow: an arrow leaving a window.
        ["arrow.up.forward.app"] = new(0xE8A7),
        // No up-right arrow; OpenInNewWindow, the starter that leaves Chat.
        ["arrow.up.right"] = new(0xE8A7, Nearest: true),
        // ChatBubbles: two bubbles, the rail's Chat tile (plan 5.3.6).
        ["bubble.left.and.bubble.right"] = new(0xE8F2, Nearest: true),
        ["bell"] = new(0xEA8F),
        ["binoculars"] = new(0xE721, Nearest: true),
        ["checklist"] = new(0xE9D5),
        ["checkmark"] = new(0xE73E),
        ["chevron.down"] = new(0xE70D),
        ["chevron.left"] = new(0xE76B),
        ["chevron.right"] = new(0xE76C),
        ["chevron.up"] = new(0xE70E),
        ["circle.fill"] = new(0xEA3B),
        ["clock"] = new(0xE823),
        ["creditcard"] = new(0xE8C7),
        ["doc.on.doc"] = new(0xE8C8),
        ["doc.text"] = new(0xE8A5),
        ["dollarsign.circle"] = new(0xE8C7, Nearest: true),
        ["exclamationmark.circle.fill"] = new(0xE783),
        ["exclamationmark.triangle.fill"] = new(0xE7BA),
        // FolderFill, filled as the symbol; the outline Folder (E8B7) was
        // the launch art's largest pixel difference from the Mac (#2207).
        // Hide: the struck eye; Segoe has no filled variant.
        ["eye.slash"] = new(0xED1A),
        ["eye.slash.fill"] = new(0xED1A, Nearest: true),
        ["folder.fill"] = new(0xE8D5),
        ["gearshape"] = new(0xE713),
        ["hand.thumbsup"] = new(0xE8E1),
        ["hand.thumbsup.fill"] = new(0xE8E1),
        // The Summary's pending line (SummaryInspector.swift:113, a
        // constant): the clock stands in, nearest in meaning.
        ["hourglass"] = new(0xE823, Nearest: true),
        ["info.circle"] = new(0xE946),
        ["lightbulb"] = new(0xEA80),
        ["line.3.horizontal.decrease"] = new(0xE71C),
        ["lock"] = new(0xE72E),
        ["lock.fill"] = new(0xE72E),
        ["lock.shield"] = new(0xEA18, Nearest: true),
        ["magnifyingglass"] = new(0xE721),
        ["minus"] = new(0xE738),
        ["nosign"] = new(0xE733),
        ["person.crop.circle.badge.checkmark"] = new(0xE77B, Nearest: true),
        ["pin"] = new(0xE718),
        ["pin.fill"] = new(0xE841),
        ["pin.slash"] = new(0xE77A),
        ["plus"] = new(0xE710),
        ["power"] = new(0xE7E8),
        // TwoPage: two panes side by side, Split view.
        ["rectangle.split.2x1"] = new(0xE89A, Nearest: true),
        ["shield.lefthalf.filled"] = new(0xEA18),
        // DockLeft: a window with its left pane marked.
        ["sidebar.left"] = new(0xE90C, Nearest: true),
        ["sparkles"] = new(0xE734, Nearest: true),
        ["star.fill"] = new(0xE735),
        ["stop.fill"] = new(0xEE95),
        ["terminal"] = new(0xE756),
        ["testtube.2"] = new(0xE9F9, Nearest: true),
        ["trash"] = new(0xE74D),
        ["tray"] = new(0xE896, Nearest: true),
        ["tray.and.arrow.down"] = new(0xE896),
        ["xmark"] = new(0xE711),
    };

    /// <summary>The glyph for an SF Symbol name, or null when the table has none.</summary>
    public static SymbolGlyph? For(string symbol) => Table.TryGetValue(symbol, out SymbolGlyph glyph) ? glyph : null;
}

/// <summary>A Segoe icon code point; <paramref name="Nearest"/> when it is not like for like.</summary>
public readonly record struct SymbolGlyph(int CodePoint, bool Nearest = false)
{
    /// <summary>The glyph as the one-character string a FontIcon takes.</summary>
    public string Text => char.ConvertFromUtf32(CodePoint);
}
