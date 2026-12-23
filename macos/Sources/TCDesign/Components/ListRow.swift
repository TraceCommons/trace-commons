import SwiftUI

/// Tree row: tool › folder › session. Indent grows 18pt a level; title
/// 13/600 (500 at a session), sub-line 11 tertiary, amber when flagged.
public struct GlassListRow: View {
    public enum Depth: Int, Sendable { case tool = 0, folder = 1, session = 2 }
    public enum Flag: Sendable, Equatable { case ask, on }

    /// The tree's top level (`glassTreeRoot`): rows at it sit flush left.
    @Environment(\.glassTreeRoot) private var treeRoot
    private let depth: Depth
    private let tile: GlassToolTile.Kind
    private let title: String
    private let sub: String?
    private let flag: Flag?
    private let selected: Bool
    private let off: Bool
    private let expanded: Bool?
    private let submitTitle: String?
    /// The Submit pill's tooltip; empty for none. On the pill alone, never
    /// the row, so it cannot cover the controls beside it.
    private let submitHelp: String
    private let submitDone: Bool
    private let submitFocusable: Bool
    private let watched: Binding<Bool>?
    private let watchDisabled: Bool
    private let accessory: AnyView?
    private let watchLabel: String
    private let expandLabel: String?
    private let menuLabel: String
    private let menuOpen: Bool
    private let onToggleExpand: (() -> Void)?
    private let onSelect: (() -> Void)?
    private let onSubmit: (() -> Void)?
    private let onMenu: (() -> Void)?
    @State private var hovering = false

    /// `accessory` is a control drawn before the row menu (a folder's mode
    /// picker). `watchDisabled` shows the switch's state without letting it
    /// change. `expanded` is nil for a row that cannot expand. `watched` is nil for
    /// a row with no switch of its own (a session). A nil `onSubmit` with a
    /// `submitTitle` shows the pill disabled. Every word is the caller's:
    /// `watchLabel` names the switch, `expandLabel` the chevron and
    /// `menuLabel` the row menu, from the core's copy; the components author no
    /// wording. A row menu with an empty `menuLabel` is not drawn, so it can
    /// never borrow the row's own name. `submitFocusable` false keeps the
    /// pill out of the keyboard's tab order, for a list whose focus roves
    /// with its selection (only the selected row's pill is a stop).
    public init(
        depth: Depth,
        tile: GlassToolTile.Kind,
        title: String,
        sub: String? = nil,
        flag: Flag? = nil,
        selected: Bool = false,
        off: Bool = false,
        expanded: Bool? = nil,
        submitTitle: String? = nil,
        submitHelp: String = "",
        submitDone: Bool = false,
        submitFocusable: Bool = true,
        watched: Binding<Bool>? = nil,
        watchDisabled: Bool = false,
        accessory: AnyView? = nil,
        watchLabel: String = "",
        expandLabel: String? = nil,
        menuLabel: String = "",
        menuOpen: Bool = false,
        onToggleExpand: (() -> Void)? = nil,
        onSelect: (() -> Void)? = nil,
        onSubmit: (() -> Void)? = nil,
        onMenu: (() -> Void)? = nil
    ) {
        self.depth = depth
        self.tile = tile
        self.title = title
        self.sub = sub
        self.flag = flag
        self.selected = selected
        self.off = off
        self.expanded = expanded
        self.submitTitle = submitTitle
        self.submitHelp = submitHelp
        self.submitDone = submitDone
        self.submitFocusable = submitFocusable
        self.watched = watched
        self.watchDisabled = watchDisabled
        self.accessory = accessory
        self.watchLabel = watchLabel
        self.expandLabel = expandLabel
        self.menuLabel = menuLabel
        self.menuOpen = menuOpen
        self.onToggleExpand = onToggleExpand
        self.onSelect = onSelect
        self.onSubmit = onSubmit
        self.onMenu = onMenu
    }

    /// The ink a selected row sets its title, sub-line and chevron in, on
    /// `GlassTokens.Color.selection`. Solid, so the sub-line keeps text
    /// contrast too (`SelectionContrastTests`).
    static let selectedInk = GlassTokens.Color.textOnAccent
    /// The sub-line's ink when selected: the same solid white. #1146's
    /// `.tc-list-row[aria-selected] .tc-list-row__sub` is white at 80%,
    /// which is 3.5:1 on the selection; the sub-line is text, so it keeps
    /// 4.5:1 (owner ruling, 2026-10-07: hold the WCAG floors).
    static let selectedSubInk = selectedInk

    /// The disclosure chevron's click target: as tall as the row, and wider
    /// than its 16pt column by the row's 8pt leading inset and most of the
    /// 8pt gap after it, centred on the glyph so the glyph does not move.
    static let chevronTarget = CGSize(width: 28, height: GlassTokens.Size.listRow)

    /// The watch switch's column, kept on every row (#1146 `38px`).
    static let watchColumn: CGFloat = GlassTokens.Size.watchSwitchWidth

    /// The row's fill: the selection, or the faint hover fill under the
    /// pointer (#1146 `.tc-list-row:hover`), never over a selected row.
    static func fill(selected: Bool, hovering: Bool) -> GlassRGBA? {
        if selected { return GlassTokens.Color.selection }
        return hovering ? GlassTokens.Color.rowHover : nil
    }

    /// An unflagged sub-line's ink: tertiary, on and off. An off row is no
    /// longer faded as a whole (#1146's `rowOff` 0.6 put a light off row's
    /// title at 4.32:1 and its sub-line at 3.02:1); its title steps down to
    /// the secondary ink instead, and only its tool tile keeps the fade, so
    /// every word on it clears 4.5:1 in both appearances (owner ruling,
    /// 2026-10-07: the floors win everywhere; TextContrastTests).
    static func plainSubInk(off: Bool) -> GlassRGBA {
        GlassTokens.Color.textTertiary
    }

    /// The title's ink: the selection's, else secondary on an off row.
    static func titleInk(selected: Bool, off: Bool) -> GlassRGBA {
        if selected { return selectedInk }
        return off ? GlassTokens.Color.textSecondary : GlassTokens.Color.textPrimary
    }

    public var body: some View {
        HStack(spacing: GlassTokens.Space.s4) {
            Group {
                if let expanded, let onToggleExpand {
                    // A tap, not a `Button` (`GlassTapControl`): one on every
                    // row put a focus walk of the whole window behind each
                    // row drawn. The arrow keys open and close a row.
                    Image(systemName: "chevron.right")
                        .glassGlyph(10, weight: .semibold)
                        .foregroundStyle(selected ? Self.selectedInk.color : GlassTokens.Color.statusOff.color)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                        .glassPressedFill()
                        // The target is the row's height and reaches into
                        // the row's leading inset and the gap before the
                        // tile (owner, 2026-10-19: the 10pt glyph alone was
                        // hard to hit). The glyph stays where it was drawn.
                        .frame(width: Self.chevronTarget.width, height: Self.chevronTarget.height)
                        .contentShape(Rectangle())
                        .glassTapControl(action: onToggleExpand)
                    // A native disclosure for assistive tech, so the system
                    // says expanded or collapsed in the person's language.
                    .accessibilityRepresentation {
                        DisclosureGroup(isExpanded: Binding(get: { expanded }, set: { _ in onToggleExpand() })) {
                            EmptyView()
                        } label: {
                            Text(expandLabel ?? title)
                        }
                    }
                } else {
                    Color.clear
                }
            }
            .frame(width: 16)

            // Decorative; the one part of an off row that still fades.
            GlassToolTile(tile)
                .opacity(off ? GlassTokens.Opacity.rowOff : 1)

            VStack(alignment: .leading, spacing: 0) {
                Text(title)
                    .glassType(GlassTokens.TypeScale.body.weight(depth == .session ? .medium : .semibold))
                    .foregroundStyle(Self.titleInk(selected: selected, off: off).color)
                    .lineLimit(1)
                if let sub {
                    // Wraps rather than clipping: it carries whole sentences
                    // (why a trace is held), and the row has a minimum height,
                    // not a fixed one. See ListRowSubLineTests.
                    Text(sub)
                        .glassType(GlassTokens.TypeScale.caption)
                        .foregroundStyle(subColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            // Every column is laid out on every row, empty or not (#1146's
            // grid `16 24 1fr auto 38 22`, with placeholders): a session's
            // Review pill lines up with its folder's Submit pill.
            if let submitTitle {
                // The tip sits on a wrapper that is not disabled: the pill is
                // often turned off, and a disabled button shows no tooltip.
                HStack(spacing: 0) {
                    Button(submitTitle) { onSubmit?() }
                        .buttonStyle(GlassButtonStyle(.submit(done: submitDone)))
                        // One line at its full width ("Submit all (12)" at the
                        // 360pt left pane): the title gives way, never the count.
                        .lineLimit(1)
                        .fixedSize()
                        .disabled(onSubmit == nil)
                        .focusable(submitFocusable)
                }
                .helpIfAny(submitHelp)
            } else {
                Color.clear.frame(width: 0, height: 0)
            }

            if let accessory {
                accessory
            }

            // A row's switch, when it has one, in #1146's `38px` column. No
            // placeholder for a row without one: the Traces tree has no
            // switches (owner, 2026-10-08), so its rows' Review and Submit
            // sit right beside the row menu, lined up with each other.
            if let watched {
                Toggle(watchLabel, isOn: watched)
                    .toggleStyle(GlassToggleStyle(.watch, showsLabel: false))
                    // A switch the person cannot change here is disabled, so
                    // assistive tech does not offer a control that does nothing.
                    .disabled(watchDisabled)
                    .frame(width: Self.watchColumn)
            }

            Group {
                // The kebab needs its own name: falling back to the row title
                // gave it the same VoiceOver name as the row it sits in.
                if let onMenu, !menuLabel.isEmpty {
                    GlassKebab(menuLabel, open: menuOpen, control: .tap, action: onMenu)
                } else {
                    Color.clear
                }
            }
            .frame(width: 22)
        }
        .foregroundStyle(selected ? Self.selectedInk.color : GlassColor.textPrimary)
        // A selected row is the selection to its controls, which take the
        // fill and ink that read on it (owner, 2026-10-22).
        .transformEnvironment(\.glassGround) { if selected { $0 = .selection } }
        .padding(.leading, Self.leadingInset(depth, root: treeRoot))
        .padding(.trailing, GlassTokens.Space.s3)
        .frame(minHeight: GlassTokens.Size.listRow)
        .background(
            RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
                .fill(Self.fill(selected: selected, hovering: hovering)?.color ?? Color.clear)
        )
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        // A click selects the row. The keyboard does not stop on each row:
        // the list holding the rows is one tab stop and the arrow keys move
        // its selection (spec, "Components": one list, not a tab stop per
        // row), as the Traces tree does. VoiceOver selects with the row's
        // default action.
        .onTapGesture { onSelect?() }
        .accessibilityAction { onSelect?() }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(title)
        .accessibilityValue(sub ?? "")
        .accessibilityAddTraits(selected ? [.isSelected, .isButton] : .isButton)
        // The tree's depth, for assistive tech: a tool row heads its
        // folders, a folder row its sessions, so the rotor and heading
        // navigation walk the levels as they are drawn.
        .accessibilityAddTraits(depth == .session ? [] : .isHeader)
        .accessibilityHeading(Self.heading(depth))
    }

    /// A row's leading inset: 8, and 18 for each level below the tree's
    /// top level. A tree without a tool level (the Traces tree, whose
    /// top level is folders) starts its folders flush left (owner,
    /// 2026-10-11), not one level in.
    static func leadingInset(_ depth: Depth, root: Depth) -> CGFloat {
        8 + CGFloat(max(0, depth.rawValue - root.rawValue)) * 18
    }

    static func heading(_ depth: Depth) -> AccessibilityHeadingLevel {
        switch depth {
        case .tool: .h1
        case .folder: .h2
        case .session: .unspecified
        }
    }

    private var subColor: Color {
        if selected { return Self.selectedSubInk.color }
        return switch flag {
        case .ask: GlassTokens.Color.statusAsk.color
        case .on: GlassTokens.Color.statusOn.color
        case nil: Self.plainSubInk(off: off).color
        }
    }
}

public extension EnvironmentValues {
    /// The depth a tree's top-level rows have: `.tool` by default, `.folder`
    /// for a tree with no tool level.
    @Entry var glassTreeRoot: GlassListRow.Depth = .tool
}

extension View {
    /// A hover tip, when there is text for one. An empty `.help("")` still
    /// takes the hover from an ancestor's tip, so none is applied.
    @ViewBuilder
    public func helpIfAny(_ text: String) -> some View {
        if text.isEmpty { self } else { help(text) }
    }
}
