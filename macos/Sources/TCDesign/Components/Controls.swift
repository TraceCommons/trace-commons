import AppKit
import SwiftUI

// MARK: - Buttons

/// The button kinds of the glass system.
public enum GlassButtonKind: Sendable, Equatable {
    /// The one purple action on a surface.
    case primary
    /// Dark purple (Download).
    case secondary
    /// Glass pill (Check Now, Review permission).
    case glass
    /// The 24pt pill on tree rows ("Submit · 3"); `done` reads "Sent".
    case submit(done: Bool)
    /// Accent text, no container.
    case link
    /// A glass pill whose label reads in the outside red: the action that
    /// cannot be undone (delete, sign out). Never the default action.
    case destructive
}

/// Where a button sits, which sets its size (owner ruling, 2026-10-08).
///
/// In a window's action bar -- the footer row that holds the primary CTA,
/// in a window, a sheet or a modal -- every button is the primary CTA's
/// size. Only inline buttons, inside cards, rows, fields, popovers and
/// toolbars, take the smaller size. Text about taking the bar's action sits
/// directly above the bar (`GlassActionBar`).
public enum GlassButtonSize: Sendable, Equatable {
    /// Everywhere but an action bar: each kind's own compact size (the glass
    /// and destructive pills are `size.controlLarge`, the label type, 12pt
    /// of padding). The default.
    case inline
    /// A window's action bar, beside the primary CTA: the CTA's height
    /// (`size.cta`), its type size and its horizontal padding, so Back,
    /// Cancel or Customize stand as tall as Continue. Each kind keeps its
    /// own fill, edge, ink, weight, hover, pressed and disabled look.
    /// `.primary` is bar-sized already and reads the same either way.
    case bar
    /// The animated first run's action bar (Ron's 2026-10-21 canvas,
    /// `.btn`): every kind at the CTA's height in the 13pt type at
    /// semibold, with 20pt of padding (14pt for the link), so the stage's
    /// Continue reads lighter than the app's bold CTA (Ron, 2026-10-22).
    case stage
}

/// The box a button kind draws its label in: minimum height, horizontal
/// padding and type. `nil` is none (the link has no container).
struct GlassButtonMetrics: Equatable {
    let minHeight: CGFloat?
    let horizontalPadding: CGFloat?
    let type: GlassTypeStyle
}

/// `Button("Start watching") {}.buttonStyle(GlassButtonStyle(.primary))`.
///
/// Size: `.primary` is the action bar's CTA. Any other button in the same
/// action bar takes `size: .bar` (`GlassButtonStyle(.glass, size: .bar)`);
/// every button anywhere else stays `.inline`, the default. `small` is the
/// compact CTA (a card's or a modal's): a `.bar` button with `small` matches
/// the small CTA, never the full one.
public struct GlassButtonStyle: ButtonStyle {
    private let kind: GlassButtonKind
    private let size: GlassButtonSize
    private let small: Bool
    private let selected: Bool

    /// `selected` is a glass button that is the chosen one of a set (#1146's
    /// `aria-pressed`): it reads purple, the CTA fill and white label, and
    /// says selected to assistive tech. Other kinds ignore it.
    public init(_ kind: GlassButtonKind, size: GlassButtonSize = .inline, small: Bool = false, selected: Bool = false) {
        self.kind = kind
        self.size = size
        self.small = small
        self.selected = selected
    }

    /// The small CTA's height and padding (#1146 `.tc-btn--sm`).
    static let smallCTAHeight: CGFloat = 30
    static let smallCTAPadding: CGFloat = 14
    /// The full CTA's horizontal padding (#1146 `.tc-btn--primary`).
    static let ctaPadding: CGFloat = 16
    /// An inline pill's horizontal padding (#1146 `.tc-btn--glass`).
    static let inlinePadding: CGFloat = 12
    /// The first run's bar buttons' padding, and its link's (canvas `.btn`,
    /// `.btn.clink`).
    static let stagePadding: CGFloat = 20
    static let stageLinkPadding: CGFloat = 14
    /// The submit pill's horizontal padding.
    static let submitPadding: CGFloat = 10

    /// The CTA's box, full or small: what `.primary` draws and what every
    /// `.bar` button matches.
    static func ctaMetrics(small: Bool, weight: GlassWeight = .bold) -> GlassButtonMetrics {
        small
            ? GlassButtonMetrics(minHeight: smallCTAHeight, horizontalPadding: smallCTAPadding,
                                 type: GlassTokens.TypeScale.label.weight(weight))
            : GlassButtonMetrics(minHeight: GlassTokens.Size.cta, horizontalPadding: ctaPadding,
                                 type: GlassTokens.TypeScale.bodyStrong.weight(weight))
    }

    /// A kind's box at a size. A `.bar` button takes the CTA's box in its
    /// own weight; an `.inline` one keeps the kind's own.
    static func metrics(_ kind: GlassButtonKind, size: GlassButtonSize, small: Bool = false) -> GlassButtonMetrics {
        switch (kind, size) {
        case (.link, .stage):
            return GlassButtonMetrics(minHeight: GlassTokens.Size.cta, horizontalPadding: stageLinkPadding,
                                      type: GlassTokens.TypeScale.bodyStrong.weight(.semibold))
        case (.primary, .stage), (.secondary, .stage), (.glass, .stage), (.destructive, .stage):
            return GlassButtonMetrics(minHeight: GlassTokens.Size.cta, horizontalPadding: stagePadding,
                                      type: GlassTokens.TypeScale.bodyStrong.weight(.semibold))
        case (.primary, _), (.secondary, .bar):
            return ctaMetrics(small: small)
        case (.secondary, .inline):
            let cta = ctaMetrics(small: small)
            return GlassButtonMetrics(minHeight: cta.minHeight, horizontalPadding: smallCTAPadding, type: cta.type)
        case (.glass, .bar), (.destructive, .bar), (.link, .bar):
            return ctaMetrics(small: small, weight: .semibold)
        case (.glass, .inline), (.destructive, .inline):
            return GlassButtonMetrics(minHeight: GlassTokens.Size.controlLarge, horizontalPadding: inlinePadding,
                                      type: GlassTokens.TypeScale.label.weight(.semibold))
        case (.link, .inline):
            return GlassButtonMetrics(minHeight: nil, horizontalPadding: nil,
                                      type: GlassTokens.TypeScale.label.weight(.semibold))
        case (.submit, _):
            // The tree row's pill; never in an action bar.
            return GlassButtonMetrics(minHeight: GlassTokens.Size.submitPill, horizontalPadding: submitPadding,
                                      type: GlassTokens.TypeScale.caption.weight(.bold))
        }
    }

    public func makeBody(configuration: Configuration) -> some View {
        GlassButtonBody(
            kind: kind, metrics: Self.metrics(kind, size: size, small: small), selected: selected,
            stage: size == .stage, configuration: configuration)
    }

    /// The fill a kind gets under the pointer, in place of its own fill
    /// (#1146 `.tc-btn--glass:hover`): the glass pill's control hover. The
    /// CTAs, the submit pill and the link have none (the link underlines
    /// instead); a selected glass button keeps its purple.
    static func hoverFill(_ kind: GlassButtonKind, selected: Bool = false) -> GlassRGBA? {
        switch kind {
        case .glass where !selected, .destructive: GlassTokens.Color.controlHover
        default: nil
        }
    }

    /// The destructive pill's label ink: the outside red, lifted for the
    /// control fill.
    static let destructiveInk = GlassTokens.Color.destructiveText

    /// The submit pill's label ink: green once sent, `statusOff` while it
    /// cannot be used (on top of the shared disabled dimming), text otherwise.
    /// On a selected row, the row's own ink whatever its state (owner,
    /// 2026-10-22: the white label sat at 3.5:1 on the dark theme's light
    /// blue), so the label reads on the deeper pill there.
    static func submitInk(done: Bool, enabled: Bool, ground: GlassGround = .pane) -> GlassRGBA {
        if ground == .selection { return ground.controlInk }
        if done { return GlassTokens.Color.statusOnText }
        return enabled ? GlassTokens.Color.textPrimary : GlassTokens.Color.statusOff
    }

    /// Every kind dims by the one shared disabled opacity, except the submit
    /// pill, which #1146 dims less (`.tc-btn--submit:disabled`, 0.55): its
    /// `statusOff` ink already says it cannot be used.
    static func disabledOpacity(_ kind: GlassButtonKind) -> Double {
        if case .submit = kind { return GlassTokens.Opacity.disabledSubmit }
        return GlassTokens.Opacity.disabled
    }
}

private struct GlassButtonBody: View {
    let kind: GlassButtonKind
    let metrics: GlassButtonMetrics
    let selected: Bool
    /// On the first run's stage, the glass pill is the canvas's light glass
    /// (`firstRunControl`) rather than the flat theme's dark well.
    let stage: Bool
    let configuration: ButtonStyleConfiguration
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.glassGround) private var ground
    @State private var hovering = false

    var body: some View {
        label
            // Pressed is the fill 8% darker (`GlassPress`), not a fade: a
            // faded consent button reads as disabled. The label keeps its
            // contrast; the fill reads `glassPressed`.
            .environment(\.glassPressed, configuration.isPressed && isEnabled)
            .opacity(isEnabled ? 1 : GlassButtonStyle.disabledOpacity(kind))
            .contentShape(Capsule())
            .onHover { hovering = $0 }
            .accessibilityAddTraits(kind == .glass && selected ? .isSelected : [])
    }

    @ViewBuilder
    private var label: some View {
        switch kind {
        case .primary:
            box
                .foregroundStyle(GlassTokens.Color.textOnAccent.color)
                .background(Capsule().fill(GlassTokens.Gradient.ctaFill.linear).glassPressedFill())
                .glassEdge(isEnabled ? GlassTokens.Shadow.ctaEdge : Array(GlassTokens.Shadow.ctaEdge.prefix(2)), in: Capsule())
        case .secondary:
            box
                .foregroundStyle(GlassTokens.Color.textOnAccent.color)
                .background(Capsule().fill(GlassTokens.Gradient.ctaSecondaryFill.linear).glassPressedFill())
                .glassEdge(GlassTokens.Shadow.ctaSecondaryEdge, in: Capsule())
        case .glass where selected:
            // One of a set, chosen: the CTA's purple (#1146 glass.css,
            // `.tc-btn--glass[aria-pressed="true"]`).
            box
                .foregroundStyle(GlassTokens.Color.textOnAccent.color)
                .background(Capsule().fill(GlassTokens.Gradient.ctaFill.linear).glassPressedFill())
                .glassEdge(GlassTokens.Shadow.ctaEdge, in: Capsule())
        case .glass where stage:
            box
                .foregroundStyle(GlassColor.textPrimary)
                .background(
                    Capsule()
                        .fill((hovering && isEnabled ? GlassTokens.Color.firstRunControlHover : GlassTokens.Color.firstRunControl).color)
                        .glassPressedFill())
        case .glass:
            box
                .foregroundStyle(ground.controlInk.color)
                .glassSurface(.control, hover: GlassButtonStyle.hoverFill(kind, selected: selected))
        case let .submit(done):
            box
                .foregroundStyle(GlassButtonStyle.submitInk(done: done, enabled: isEnabled, ground: ground).color)
                .glassSurface(.control)
        case .destructive:
            box
                .foregroundStyle(GlassButtonStyle.destructiveInk.color)
                .glassSurface(.control, hover: GlassButtonStyle.hoverFill(kind, selected: selected))
        case .link:
            // No fill to darken: the text takes the press instead, and the
            // pointer underlines it.
            box
                .foregroundStyle(GlassTokens.Color.linkText.color)
                .underline(hovering && isEnabled)
                .glassPressedFill()
        }
    }

    /// The label in its kind's box at its size (`GlassButtonStyle.metrics`).
    private var box: some View {
        configuration.label
            .glassType(metrics.type)
            .padding(.horizontal, metrics.horizontalPadding ?? 0)
            .frame(minHeight: metrics.minHeight)
    }
}

/// What an icon-only control draws: an SF Symbol, or one of #1146's own
/// glyphs at its own size.
public enum GlassIcon: Sendable, Equatable {
    case symbol(String)
    case glyph(GlassGlyph)
    /// A chat bubble drawn with a dashed outline: a temporary chat (Ron,
    /// 2026-12-08). No SF Symbol draws one.
    case temporaryChat
    /// A window with a sidebar, in outline: a rounded frame and its divider,
    /// without the SF Symbol's rows of detail (Ron, 2026-12-09).
    case sidebar
    /// The temporary chat's bubble with a whole outline and a plus in it: a
    /// new chat (Ron, 2026-12-09).
    case newChat
}

/// The icon inside an icon-only control: an SF Symbol at `symbolSize`, or a
/// glyph at #1146's size.
private struct GlassIconView: View {
    let icon: GlassIcon
    let symbolSize: CGFloat
    var weight: GlassWeight = .regular

    var body: some View {
        switch icon {
        case let .symbol(name): Image(systemName: name).glassGlyph(symbolSize, weight: weight)
        case let .glyph(glyph): GlassGlyphView(glyph)
        case .temporaryChat: GlassTemporaryChatGlyph(side: symbolSize + 2)
        // Drawn on 16 units, wider than tall; at +4 it stands as tall as
        // the symbols beside it.
        case .sidebar: GlassSidebarGlyph(side: symbolSize + 4)
        case .newChat: GlassNewChatGlyph(side: symbolSize + 4)
        }
    }
}

/// A round glass button with an icon. Icon-only, so `label` names it.
/// Under the pointer the control hover replaces its fill (#1146
/// `.tc-btn--round:hover`).
///
/// Given `isOn`, it is a toggle (owner, 2026-11-02: the Traces toolbar's
/// Automatic eye): on, it sits on the selected fill with the selected ink;
/// off, it is the plain button. It says it is a toggle, and which way, to
/// assistive tech. `help` is its tooltip, the label when nil.
public struct GlassRoundButton: View {
    private let label: String
    private let icon: GlassIcon
    private let small: Bool
    private let isOn: Bool?
    private let help: String?
    /// A nudge, at the large size, that puts a lopsided glyph's weight on
    /// the circle's centre rather than its bounding box's (scaled down for
    /// the small size).
    private let opticalOffset: CGSize
    private let symbolRotation: Angle
    private let action: () -> Void
    @Environment(\.glassBareControls) private var bare

    /// The glyph's size at each button size.
    public static func symbolSize(small: Bool) -> CGFloat { small ? 11 : 13 }

    public var body: some View {
        let side = small ? GlassTokens.Size.control : GlassTokens.Size.controlLarge
        let scale = Self.symbolSize(small: small) / Self.symbolSize(small: false)
        Button(action: action) {
            let glyph = GlassIconView(icon: icon, symbolSize: Self.symbolSize(small: small), weight: .medium)
                .rotationEffect(symbolRotation)
                .offset(x: opticalOffset.width * scale, y: opticalOffset.height * scale)
            if bare {
                glyph
                    .foregroundStyle(Self.bareGlyph(isOn: isOn).color)
                    .frame(width: side, height: side)
                    .glassBareControl(in: Circle())
            } else {
                glyph
                    .foregroundStyle(Self.onGlyph(isOn: isOn)?.color ?? GlassColor.textPrimary)
                    .frame(width: side, height: side)
                    .background(Circle().fill(Self.fill(isOn: isOn)?.color ?? .clear))
                    .glassSurface(.control, radius: side / 2, hover: GlassTokens.Color.controlHover)
            }
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityLabel(label)
        .accessibilityAddTraits(Self.traits(isOn: isOn))
        .help(help ?? label)
    }
}

public extension EnvironmentValues {
    /// Round buttons drawn as their icon alone, with no fill at rest (the
    /// Chat app; Ron, 2026-12-09). A toggle is full white while on and grey
    /// while off, in place of the selected fill (Ron, 2026-12-14, as the
    /// Gateway's toolbar draws its toggles).
    @Entry var glassBareControls: Bool = false
}

public extension View {
    /// A control with no container: nothing at rest, the control hover in
    /// `shape` under the pointer, and the press wash.
    func glassBareControl<S: Shape>(in shape: S) -> some View {
        glassPressedWash(shape)
            .glassHover(GlassTokens.Color.controlHover, in: shape)
            .contentShape(shape)
    }
}

/// A round button's initializers and its toggle state (`isOn`),
/// kept apart so the button's own body reads first.
extension GlassRoundButton {
    init(
        _ label: String, icon: GlassIcon, small: Bool, opticalOffset: CGSize, symbolRotation: Angle = .zero,
        isOn: Bool? = nil, help: String? = nil, action: @escaping () -> Void
    ) {
        self.label = label
        self.icon = icon
        self.small = small
        self.opticalOffset = opticalOffset
        self.symbolRotation = symbolRotation
        self.isOn = isOn
        self.help = help
        self.action = action
    }

    public init(
        _ label: String, systemImage: String, small: Bool = false, isOn: Bool? = nil, help: String? = nil,
        action: @escaping () -> Void
    ) {
        self.init(label, icon: .symbol(systemImage), small: small, isOn: isOn, help: help, action: action)
    }

    public init(
        _ label: String, icon: GlassIcon, small: Bool = false, isOn: Bool? = nil, help: String? = nil,
        action: @escaping () -> Void
    ) {
        self.init(label, icon: icon, small: small, opticalOffset: .zero, isOn: isOn, help: help, action: action)
    }

    /// A bare round button's ink: full white while a toggle is on, grey
    /// while it is off, the text colour for a button that is no toggle.
    static func bareGlyph(isOn: Bool?) -> GlassRGBA {
        switch isOn {
        case true?: GlassTokens.Color.bareToggleOn
        case false?: GlassTokens.Color.toolbarGlyphHidden
        case nil: GlassTokens.Color.textPrimary
        }
    }

    /// The fill under the glyph: the selected fill while a toggle is on,
    /// none otherwise (the control surface shows).
    static func fill(isOn: Bool?) -> GlassRGBA? {
        isOn == true ? GlassTokens.Color.controlSelected : nil
    }

    /// The glyph's ink on the selected fill; nil keeps the plain ink.
    static func onGlyph(isOn: Bool?) -> GlassRGBA? {
        isOn == true ? GlassTokens.Color.textOnSelected : nil
    }

    /// What assistive tech is told: a toggle, selected while on.
    static func traits(isOn: Bool?) -> AccessibilityTraits {
        guard let isOn else { return [] }
        return isOn ? [.isToggle, .isSelected] : .isToggle
    }
}

/// A 30×26 pill with an icon (the graph's period controls). Under the
/// pointer the control hover replaces its fill (#1146 `.tc-btn--pill-icon`).
public struct GlassPillIconButton: View {
    private let label: String
    private let systemImage: String?
    private let glyph: String?
    private let ink: GlassRGBA?
    private let action: () -> Void

    public init(_ label: String, systemImage: String, ink: GlassRGBA? = nil, action: @escaping () -> Void) {
        self.label = label
        self.systemImage = systemImage
        self.glyph = nil
        self.ink = ink
        self.action = action
    }

    /// A pill whose icon is a text glyph (#1146's graph controls: ‹ − + › ›|).
    /// `label` names it; the glyph is never read.
    public init(_ label: String, glyph: String, ink: GlassRGBA? = nil, action: @escaping () -> Void) {
        self.label = label
        self.systemImage = nil
        self.glyph = glyph
        self.ink = ink
        self.action = action
    }

    @ViewBuilder
    private var icon: some View {
        if let name = systemImage ?? glyph.flatMap(Self.symbol(for:)) {
            Image(systemName: name).glassGlyph(11, weight: .semibold)
        } else {
            Text(glyph ?? "").glassGlyph(14, weight: .medium)
        }
    }

    public var body: some View {
        Button(action: action) {
            icon
                .foregroundStyle(ink?.color ?? GlassColor.textPrimary)
                .frame(width: 30, height: GlassTokens.Size.control)
                .glassSurface(.control, hover: GlassTokens.Color.controlHover)
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityLabel(label)
        .help(label)
    }
}

extension GlassPillIconButton {
    /// The symbol drawn for a known text glyph. A text glyph sits on its
    /// font's baseline, so it reads low or off-centre in the pill; a symbol
    /// is drawn optically centred (owner, 2026-10-12). The glyph stays the
    /// core's word for the control; this is only how it is drawn.
    static func symbol(for glyph: String) -> String? {
        switch glyph {
        case "\u{2039}", "<": "chevron.left"
        case "\u{203A}", ">": "chevron.right"
        case "\u{2212}", "-": "minus"
        case "+": "plus"
        case "\u{203A}|", ">|": "chevron.right.to.line"
        default: nil
        }
    }
}

/// A toolbar icon inside a grouped glass capsule (view, graph, map,
/// inspector). `pressed` dims it when its panel is hidden; `expanded` is a
/// button whose menu is open (the View menu), drawn on a solid fill.
public struct GlassToolbarButton: View {
    private let label: String
    private let icon: GlassIcon
    private let pressed: Bool?
    private let expanded: Bool?
    private let action: () -> Void
    @Environment(\.glassBareControls) private var bare

    public init(
        _ label: String, systemImage: String, pressed: Bool? = nil, expanded: Bool? = nil,
        action: @escaping () -> Void
    ) {
        self.init(label, icon: .symbol(systemImage), pressed: pressed, expanded: expanded, action: action)
    }

    /// `icon` is one of #1146's toolbar glyphs (`.glyph(.viewMenu)`), or a
    /// symbol.
    public init(
        _ label: String, icon: GlassIcon, pressed: Bool? = nil, expanded: Bool? = nil,
        action: @escaping () -> Void
    ) {
        self.label = label
        self.icon = icon
        self.pressed = pressed
        self.expanded = expanded
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            if bare {
                // Bare, as the Chat app's round buttons are (Ron,
                // 2026-12-14: the Gateway's toolbar matches them): the glyph
                // alone, the control hover in a circle under the pointer.
                // Full white while its pane is shown or its menu open, grey
                // while hidden (Ron, the same day).
                GlassIconView(icon: icon, symbolSize: 13)
                    .foregroundStyle(Self.bareGlyph(pressed: pressed, expanded: expanded).color)
                    .frame(width: GlassTokens.Size.controlLarge, height: GlassTokens.Size.controlLarge)
                    .glassBareControl(in: Circle())
            } else {
                contained
            }
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityLabel(label)
        .accessibilityAddTraits(pressed == true ? .isSelected : [])
        .help(label)
    }

    /// A bare toolbar glyph's ink: full white while on, grey while its
    /// pane is hidden (the shared disabled fade goes over it where the pane
    /// cannot open), the text colour for a button with no on or off.
    static func bareGlyph(pressed: Bool?, expanded: Bool? = nil) -> GlassRGBA {
        if pressed == true || expanded == true { return GlassTokens.Color.bareToggleOn }
        return pressed == false ? GlassTokens.Color.toolbarGlyphHidden : GlassTokens.Color.textPrimary
    }

    private var contained: some View {
            GlassIconView(icon: icon, symbolSize: 13)
                .foregroundStyle(Self.glyph(pressed: pressed, expanded: expanded).color)
                .frame(width: 28, height: 24)
                // A glyph has no fill: the press darkens a wash behind it,
                // never the glyph, which keeps its contrast.
                .glassPressedWash(Capsule())
                .background(Capsule().fill(Self.fill(expanded: expanded)?.color ?? .clear))
                // No fill of its own, so the hover is the whole fill
                // (#1146 `.tc-btn--icon:hover`).
                .glassHover(GlassTokens.Color.controlHover, in: Capsule())
                .contentShape(Capsule())
    }

    /// The glyph's ink, as #1146 draws it: `toolbarGlyph`, dimmed to
    /// `toolbarGlyphHidden` while its pane is hidden (owner ruling,
    /// 2026-10-07: #1146 wins for theming). Dimmed, it still clears the
    /// 3:1 glyph floor on the control fill (ToolbarGlyphContrastTests).
    /// While its menu is open the glyph sits on `toolbarExpanded`, the
    /// accent in the flat theme, and takes the ink drawn on a selection.
    static func glyph(pressed: Bool?, expanded: Bool? = nil) -> GlassRGBA {
        if expanded == true { return GlassTokens.Color.textOnSelected }
        return pressed == false ? GlassTokens.Color.toolbarGlyphHidden : GlassTokens.Color.toolbarGlyph
    }

    /// The fill behind the glyph: `toolbarExpanded` while its menu is open
    /// (#1146 `.tc-btn--icon[aria-expanded="true"]`), none otherwise.
    static func fill(expanded: Bool?) -> GlassRGBA? {
        expanded == true ? GlassTokens.Color.toolbarExpanded : nil
    }
}

/// The capsule that groups toolbar buttons. Where controls are bare
/// (`glassBareControls`) the buttons stand in a row with no capsule.
public struct GlassToolbarGroup<Content: View>: View {
    private let content: Content
    @Environment(\.glassBareControls) private var bare

    public init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    public var body: some View {
        if bare {
            HStack(spacing: GlassTokens.Space.s1) { content }
        } else {
            HStack(spacing: GlassTokens.Space.s1) { content }
                .padding(GlassTokens.Space.s1)
                .glassSurface(.control)
        }
    }
}

/// The folder chooser (#1146 `FolderButton`): #1146's 13pt folder outline
/// and "…" on a control pill, 10pt sides, bold; the help text carries the
/// full label. Under the pointer the control hover replaces its fill.
public struct GlassFolderButton: View {
    private let label: String
    private let action: () -> Void

    public init(_ label: String, action: @escaping () -> Void) {
        self.label = label
        self.action = action
    }

    /// The pill's sides and the label's type (#1146 `.tc-btn--folder`).
    static let horizontalPadding: CGFloat = 10
    static let type = GlassTokens.TypeScale.label.weight(.bold)

    public var body: some View {
        Button(action: action) {
            HStack(spacing: GlassTokens.Space.s2) {
                GlassGlyphView(.folder)
                Text("…").accessibilityHidden(true)
            }
            .glassType(Self.type)
            .foregroundStyle(GlassColor.textPrimary)
            .padding(.horizontal, Self.horizontalPadding)
            .frame(minHeight: GlassTokens.Size.controlLarge)
            .glassSurface(.control, hover: GlassTokens.Color.controlHover)
        }
        .buttonStyle(GlassPressStyle())
        .accessibilityLabel(label)
        .help(label)
    }
}

/// The "⋮" row-menu trigger.
public struct GlassKebab: View {
    private let label: String
    private let open: Bool
    private let control: Control
    private let action: () -> Void
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.glassGround) private var ground

    /// What the kebab is made of. A `Button` everywhere it stands alone; a
    /// tap (`GlassTapControl`) on a list row, where one on every row put a
    /// focus walk of the whole window behind each row drawn. Both read as
    /// a button to VoiceOver, with the same name and press.
    public enum Control: Sendable {
        case button
        case tap
    }

    /// `label` names the button for VoiceOver and the help tag, from the
    /// core's copy.
    public init(_ label: String, open: Bool = false, control: Control = .button, action: @escaping () -> Void) {
        self.label = label
        self.open = open
        self.control = control
        self.action = action
    }

    /// Open or under the pointer, the kebab lights: the glyph in the text
    /// colour on a faint fill (#1146 `.tc-btn--kebab:hover`); otherwise a
    /// `statusOff` glyph with no fill.
    static func lit(open: Bool, hovering: Bool) -> Bool {
        open || hovering
    }

    /// The glyph's ink and the lit fill: on a selected row, the row's own
    /// ink and the control's fill on the selection (owner, 2026-10-22: the
    /// grey glyph sat at 1.2:1 on the dark theme's light blue).
    static func ink(lit: Bool, ground: GlassGround) -> GlassRGBA {
        if ground == .selection { return ground.controlInk }
        return lit ? GlassTokens.Color.textPrimary : GlassTokens.Color.statusOff
    }

    static func litFill(ground: GlassGround) -> Color {
        ground == .selection ? GlassTokens.Color.controlOnSelection.color : GlassColor.ink(0.14)
    }

    public var body: some View {
        switch control {
        case .button:
            Button(action: action) { dots }
                .buttonStyle(GlassPressStyle())
                .onHover { hovering = $0 }
                .accessibilityLabel(label)
                .help(label)
        case .tap:
            dots
                .glassTapControl(action: action)
                .onHover { hovering = $0 }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(label)
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { if isEnabled { action() } }
                .help(label)
        }
    }

    private var dots: some View {
        let lit = Self.lit(open: open, hovering: hovering && isEnabled)
        // #1146's three 1.6pt dots in a 4×14 box.
        return GlassGlyphView(.kebab)
            .foregroundStyle(Self.ink(lit: lit, ground: ground).color)
            .frame(width: 22, height: 24)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(lit ? Self.litFill(ground: ground) : .clear)
            )
            .glassPressedFill()
            .contentShape(Rectangle())
    }
}

/// A chevron that turns 90° when open, then a label. No container. A
/// symbol rather than a text "›", so it turns about its own centre.
public struct GlassExpander: View {
    private let title: String
    @Binding private var isOpen: Bool

    public init(_ title: String, isOpen: Binding<Bool>) {
        self.title = title
        self._isOpen = isOpen
    }

    /// #1146's `.tc-expander` padding: 6 above, 2 on the other sides.
    static let padding = EdgeInsets(top: 6, leading: 2, bottom: 2, trailing: 2)

    public var body: some View {
        Button {
            withAnimation(GlassMotion.fast(GlassMotion.systemReducesMotion)) { isOpen.toggle() }
        } label: {
            HStack(spacing: GlassTokens.Space.s4) {
                Image(systemName: "chevron.right")
                    .glassGlyph(10, weight: .semibold)
                    .foregroundStyle(GlassColor.textTertiary)
                    .rotationEffect(.degrees(isOpen ? 90 : 0))
                    .glassPressedFill()
                    .frame(width: 12)
                Text(title)
                    .glassType(GlassTokens.TypeScale.label.weight(.semibold))
                    .foregroundStyle(GlassColor.textPrimary)
                Spacer(minLength: 0)
            }
            .padding(Self.padding)
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        // A native disclosure for assistive tech, so the system says
        // expanded or collapsed in the person's language.
        .accessibilityRepresentation {
            DisclosureGroup(isExpanded: $isOpen) { EmptyView() } label: { Text(title) }
        }
    }
}

// MARK: - Picker

/// An option for `GlassPicker`.
public struct GlassPickerOption<Value: Hashable>: Identifiable {
    public let value: Value
    public let title: String
    public let dot: GlassStatus?
    /// The heading `GlassPicker` lists it under. Neighbouring options with
    /// the same heading share one; none lists it without a heading.
    public let section: String?
    /// What the dot means, in words, spoken after the title: a dot is never
    /// the only signal. Already in the person's language, from the core.
    public let detail: String?
    /// A tooltip for the option: for a title that stands in for something
    /// longer, such as a display name for an id. None draws no tooltip.
    public let help: String?
    public var id: Value { value }

    public init(_ title: String, value: Value, dot: GlassStatus? = nil, section: String? = nil, detail: String? = nil, help: String? = nil) {
        self.help = help
        self.title = title
        self.value = value
        self.dot = dot
        self.section = section
        self.detail = detail
    }
}

/// An option's dot as a menu item's image. A menu draws a template image in
/// its own monochrome, so this one is not a template: it keeps the status
/// colour, resolved for the menu's light or dark appearance when drawn.
///
/// One image per status, made once (#1798 review): a picker rebuilds its
/// options on every render, and a new closure-backed image each time is an
/// allocation per option and an image SwiftUI cannot see is unchanged.
@MainActor
enum GlassPickerDot {
    private static var images: [GlassStatus: NSImage] = [:]

    static func image(_ status: GlassStatus) -> NSImage {
        if let image = images[status] { return image }
        let side = GlassTokens.Size.dot
        let color = status.rgba.dynamicNSColor
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            color.setFill()
            NSBezierPath(ovalIn: rect).fill()
            return true
        }
        image.isTemplate = false
        images[status] = image
        return image
    }
}

/// A run of neighbouring `GlassPickerOption`s under one heading, or none.
struct GlassPickerRun<Value: Hashable>: Identifiable {
    let id: Int
    let section: String?
    var options: [GlassPickerOption<Value>]

    /// `options` cut where the heading changes, in order. Neighbouring
    /// runs therefore never share a heading, and no two headless runs touch.
    static func runs(_ options: [GlassPickerOption<Value>]) -> [GlassPickerRun] {
        var runs: [GlassPickerRun] = []
        for option in options {
            if let last = runs.last, last.section == option.section {
                runs[runs.count - 1].options.append(option)
            } else {
                runs.append(GlassPickerRun(id: runs.count, section: option.section, options: [option]))
            }
        }
        return runs
    }
}

/// A native menu dressed as a glass pill: dot, label, chevron. With no
/// value it shows the caller's `placeholder` and no dot.
public struct GlassPicker<Value: Hashable>: View {
    private let label: String
    @Binding private var selection: Value?
    private let options: [GlassPickerOption<Value>]
    private let placeholder: String
    /// Whether the open menu draws each option's dot and detail. Off by
    /// default, so only a picker that asks for them changes (#1798 review).
    let menuDots: Bool

    /// `placeholder` is shown while nothing is chosen, from the core's copy.
    public init(_ label: String, selection: Binding<Value?>, options: [GlassPickerOption<Value>], placeholder: String,
                menuDots: Bool = false) {
        self.label = label
        self._selection = selection
        self.options = options
        self.placeholder = placeholder
        self.menuDots = menuDots
    }

    private var current: GlassPickerOption<Value>? {
        options.first { $0.value == selection }
    }

    /// An option as assistive tech speaks it: its title, then its detail.
    static func spoken(_ option: GlassPickerOption<Value>) -> String {
        option.detail.map { option.title + ", " + $0 } ?? option.title
    }

    /// The subtitle of an option's menu item: its detail, unless a heading
    /// above it in the menu already says the same. None where a menu item
    /// has no subtitle (`subtitles` false: before macOS 14.4, where
    /// `NSMenuItem.subtitle` arrived), so nothing is joined onto the title.
    static func menuDetail(_ option: GlassPickerOption<Value>, subtitles: Bool) -> String? {
        subtitles && option.section == nil ? option.detail : nil
    }

    /// Whether this Mac draws a menu item's subtitle.
    static var menuSubtitles: Bool {
        if #available(macOS 14.4, *) { return true }
        return false
    }

    /// With `menuDots`, each item draws its dot as the closed pill does, and
    /// an option with no heading above it carries its detail as the item's
    /// subtitle where the system draws one. Each item has one accessibility
    /// label, its title and detail, so the detail is read once whether or
    /// not a subtitle is drawn.
    private func buttons(_ options: [GlassPickerOption<Value>]) -> some View {
        ForEach(options) { option in
            if menuDots {
                Button {
                    selection = option.value
                } label: {
                    Label {
                        Text(option.title)
                        if let detail = Self.menuDetail(option, subtitles: Self.menuSubtitles) {
                            Text(detail)
                        }
                    } icon: {
                        if let dot = option.dot {
                            Image(nsImage: GlassPickerDot.image(dot))
                                .renderingMode(.original)
                        }
                    }
                }
                .accessibilityLabel(Self.spoken(option))
                .help(option.help ?? "")
            } else {
                Button(option.title) { selection = option.value }
                    .help(option.help ?? "")
            }
        }
    }

    public var body: some View {
        Menu {
            // Every run is a native menu section, so the menu separates runs
            // itself, a headless one with a rule and no heading.
            ForEach(GlassPickerRun.runs(options)) { run in
                if let section = run.section {
                    Section(section) { buttons(run.options) }
                } else {
                    Section { buttons(run.options) }
                }
            }
        } label: {
            GlassPickerPill(title: current?.title ?? placeholder, dot: current?.dot)
        }
        // A button-style menu draws the label as given (the borderless
        // style keeps only its text, tinted, and drops the pill), and
        // GlassPressStyle darkens the pill's fill while it is pressed.
        .menuStyle(.button)
        .buttonStyle(GlassPressStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(label)
        .accessibilityValue(current.map(Self.spoken) ?? placeholder)
        .help(current?.help ?? "")
    }
}

/// A one-of-few choice behind an icon (owner, 2026-10-11): the round glass
/// control with the icon, and a native menu of the options with a
/// checkmark on the left of the chosen one. Icon-only, so `label` names it
/// for assistive tech and in its tooltip; the chosen option is its value.
public struct GlassIconMenu<Value: Hashable, More: View>: View {
    private let label: String
    private let icon: GlassIcon
    @Binding private var selection: Value?
    private let options: [GlassPickerOption<Value>]
    private let more: More

    /// `more` is drawn after the choices, under a divider: a checkable
    /// `Toggle` there shows the system's checkmark as the choices do.
    public init(
        _ label: String, systemImage: String, selection: Binding<Value?>, options: [GlassPickerOption<Value>],
        @ViewBuilder more: () -> More
    ) {
        self.label = label
        self.icon = .symbol(systemImage)
        self._selection = selection
        self.options = options
        self.more = more()
    }

    private var current: GlassPickerOption<Value>? {
        options.first { $0.value == selection }
    }

    @Environment(\.glassBareControls) private var bare

    public var body: some View {
        let side = GlassTokens.Size.controlLarge
        Menu {
            // The system's check mark beside the chosen one, in the
            // leading gutter, once (`GlassMenuChoices`).
            GlassMenuChoices(options, chosen: selection) { selection = $0 }
            if More.self != EmptyView.self {
                Divider()
                more
            }
        } label: {
            let glyph = GlassIconView(icon: icon, symbolSize: 13, weight: .medium)
                .foregroundStyle(GlassColor.textPrimary)
                .frame(width: side, height: side)
            // Bare, as a bare round button is (`glassBareControls`).
            if bare {
                glyph.glassBareControl(in: Circle())
            } else {
                glyph.glassSurface(.control, radius: side / 2, hover: GlassTokens.Color.controlHover)
            }
        }
        .menuStyle(.button)
        .buttonStyle(GlassPressStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(label)
        .accessibilityValue(current?.title ?? "")
        .help(label)
    }
}

/// A round glass icon button that opens a traditional dropdown menu of the
/// caller's items (owner, 2026-10-19: the menu bar's Watching), the system's
/// own menu in place of a list sliding open inside the panel. The same 28pt
/// round glass control as `GlassRoundButton`; named by `label` for
/// assistive tech and in its tooltip.
public struct GlassRoundMenu<Content: View>: View {
    private let label: String
    private let icon: GlassIcon
    private let content: Content

    public init(_ label: String, systemImage: String, @ViewBuilder content: () -> Content) {
        self.label = label
        self.icon = .symbol(systemImage)
        self.content = content()
    }

    @Environment(\.glassBareControls) private var bare

    public var body: some View {
        let side = GlassTokens.Size.controlLarge
        Menu {
            content
        } label: {
            let glyph = GlassIconView(icon: icon, symbolSize: 13, weight: .medium)
                .foregroundStyle(GlassColor.textPrimary)
                .frame(width: side, height: side)
            // Bare, as a bare round button is (`glassBareControls`).
            if bare {
                glyph.glassBareControl(in: Circle())
            } else {
                glyph.glassSurface(.control, radius: side / 2, hover: GlassTokens.Color.controlHover)
            }
        }
        .menuStyle(.button)
        .buttonStyle(GlassPressStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(label)
        .help(label)
    }
}

extension GlassIconMenu where More == EmptyView {
    public init(_ label: String, systemImage: String, selection: Binding<Value?>, options: [GlassPickerOption<Value>]) {
        self.init(label, systemImage: systemImage, selection: selection, options: options, more: { EmptyView() })
    }
}

/// A glass pill with two parts (owner, 2026-10-10): the action on the
/// left, and a chevron on the right that opens a menu of variants of it.
/// The inline glass button's box, split by a hairline. The chevron is
/// named by `menuLabel` for assistive tech; the action by its title.
///
/// With `onMenu`, the chevron opens the caller's own menu panel instead of
/// a system menu (owner, 2026-10-19: in the glass menus' look), and
/// `menuOpen` turns it while that panel is open.
public struct GlassSplitButton<MenuContent: View>: View {
    private let title: String
    private let menuLabel: String
    private let action: () -> Void
    private let menu: MenuContent
    private let onMenu: (() -> Void)?
    private let menuOpen: Bool
    private var actionTip = ""
    @Environment(\.glassGround) private var ground

    /// A hover tip for the action half alone; the chevron keeps its own
    /// name, so the tip does not claim what the menu does.
    public func actionHelp(_ text: String) -> Self {
        var copy = self
        copy.actionTip = text
        return copy
    }

    public init(
        _ title: String, menuLabel: String, action: @escaping () -> Void,
        @ViewBuilder menu: () -> MenuContent
    ) {
        self.title = title
        self.menuLabel = menuLabel
        self.action = action
        self.menu = menu()
        self.onMenu = nil
        self.menuOpen = false
    }

    fileprivate init(_ title: String, menuLabel: String, menuOpen: Bool, onMenu: @escaping () -> Void,
                     action: @escaping () -> Void, menu: MenuContent) {
        self.title = title
        self.menuLabel = menuLabel
        self.action = action
        self.menu = menu
        self.onMenu = onMenu
        self.menuOpen = menuOpen
    }

    public var body: some View {
        let metrics = GlassButtonStyle.metrics(.glass, size: .inline)
        HStack(spacing: 0) {
            Button(action: action) {
                Text(title)
                    .lineLimit(1)
                    .padding(.leading, metrics.horizontalPadding ?? 0)
                    .padding(.trailing, GlassTokens.Space.s4)
                    .frame(minHeight: metrics.minHeight)
                    .contentShape(Rectangle())
            }
            .buttonStyle(GlassPressStyle())
            .helpIfAny(actionTip)
            Rectangle()
                .fill(ground == .selection ? GlassTokens.Color.textOnAccent.color.opacity(0.3) : GlassColor.ink(0.14))
                .frame(width: 1)
                .padding(.vertical, GlassTokens.Space.s3)
                .accessibilityHidden(true)
            if let onMenu {
                Button(action: onMenu) {
                    chevron(minHeight: metrics.minHeight)
                        .rotationEffect(.degrees(menuOpen ? 180 : 0))
                }
                .buttonStyle(GlassPressStyle())
                .fixedSize()
                .accessibilityLabel(menuLabel)
                .helpIfAny(menuLabel)
            } else {
                Menu {
                    menu
                } label: {
                    chevron(minHeight: metrics.minHeight)
                }
                .menuStyle(.button)
                .buttonStyle(GlassPressStyle())
                .menuIndicator(.hidden)
                .fixedSize()
                .accessibilityLabel(menuLabel)
                .helpIfAny(menuLabel)
            }
        }
        .glassType(metrics.type)
        .foregroundStyle(ground.controlInk.color)
        .glassSurface(.control)
        .fixedSize()
    }

    private func chevron(minHeight: CGFloat?) -> some View {
        GlassGlyphView(.chevronDown)
            // On a selected row, the row's own ink (owner, 2026-10-22).
            .foregroundStyle(ground == .selection ? ground.controlInk.color : GlassColor.textSecondary)
            .padding(.leading, GlassTokens.Space.s3)
            .padding(.trailing, GlassTokens.Space.s4)
            .frame(minHeight: minHeight)
            .contentShape(Rectangle())
    }
}

extension GlassSplitButton where MenuContent == EmptyView {
    /// A split button whose chevron calls `onMenu`, for a menu panel the
    /// caller draws; `menuOpen` says whether it is open.
    public init(
        _ title: String, menuLabel: String, menuOpen: Bool, onMenu: @escaping () -> Void,
        action: @escaping () -> Void
    ) {
        self.init(title, menuLabel: menuLabel, menuOpen: menuOpen, onMenu: onMenu, action: action, menu: EmptyView())
    }
}

/// The picker's pill: dot, label, #1146's 10pt chevron, on the control
/// tier, with the control hover in place of its fill. `invalid` adds the
/// outside-red ring (`GlassSelect`). `trailing` is the inset after the
/// chevron: 8 on the picker (#1146 `.tc-picker`), 10 on the select, whose
/// chevron #1146 pins 10 from the pill's end (`.tc-select`).
struct GlassPickerPill: View {
    let title: String
    let dot: GlassStatus?
    var invalid = false
    var trailing: CGFloat = 8

    var body: some View {
        HStack(spacing: GlassTokens.Space.inlineGap) {
            if let dot {
                GlassStatusDot(dot, size: GlassTokens.Size.dot)
            }
            Text(title)
            GlassGlyphView(.chevronDown)
                .foregroundStyle(GlassColor.textTertiary)
        }
        .glassType(GlassTokens.TypeScale.label.weight(.semibold))
        .foregroundStyle(GlassColor.textPrimary)
        .padding(.leading, GlassTokens.Space.s5)
        .padding(.trailing, trailing)
        .frame(minHeight: GlassTokens.Size.controlLarge)
        .overlay {
            if let ring = GlassTextField.ring(invalid: invalid) {
                Capsule().strokeBorder(ring.color, lineWidth: 1)
            }
        }
        .glassSurface(.control, hover: GlassTokens.Color.controlHover)
    }
}

// MARK: - Toggles and checkboxes

/// The switch variants: the 40×24 toggle (blue on, purple in Settings) and
/// the 38×22 watch switch on tree rows (green when watching).
public enum GlassSwitchKind: Sendable, Equatable {
    case standard, settings, watch
}

/// `Toggle("Start at login", isOn: $on).toggleStyle(GlassToggleStyle(.settings))`.
public struct GlassToggleStyle: ToggleStyle {
    private let kind: GlassSwitchKind
    private let showsLabel: Bool

    /// `showsLabel: false` draws the switch alone; the label still names it
    /// for VoiceOver. `.labelsHidden()` does not reach a custom style before
    /// macOS 15, so this is the way to hide it.
    public init(_ kind: GlassSwitchKind = .standard, showsLabel: Bool = true) {
        self.kind = kind
        self.showsLabel = showsLabel
    }

    /// The track colour when on. The watch switch takes the Settings
    /// accent, as every switch matches (owner, 2026-10-08): its knob lost
    /// the dark ring that let a white knob read on the bright watch green,
    /// and white on that green is about 1.8:1, under the 3:1 floor.
    static func onColor(_ kind: GlassSwitchKind) -> GlassRGBA {
        switch kind {
        case .standard: GlassTokens.Color.toggleOn
        case .settings, .watch: GlassTokens.Color.toggleOnSettings
        }
    }

    /// The knob, with no ring (owner, 2026-10-08). Off, it is white on
    /// every track; on, it takes the accent's own ink, `textOnAccent`, as
    /// the NEAR AI design system's switch draws it (owner, 2026-10-20: its
    /// accent replaces the purple). That ink is white on the light
    /// appearance's accent and navy on the dark one's light blue, where
    /// white would be about 2:1.
    static func knob(_ kind: GlassSwitchKind, isOn: Bool) -> GlassRGBA {
        isOn ? GlassTokens.Color.textOnAccent : GlassTokens.Color.toggleKnobOff
    }

    /// How long the knob takes to slide: #1146's `--tc-dur` (220ms) for a
    /// toggle, 150ms for the watch switch (`glass.css` .tc-watch).
    static func duration(_ kind: GlassSwitchKind) -> Double {
        kind == .watch ? GlassTokens.Motion.fast : GlassTokens.Motion.standard
    }

    public func makeBody(configuration: Configuration) -> some View {
        let watch = kind == .watch
        let width = watch ? GlassTokens.Size.watchSwitchWidth : GlassTokens.Size.toggleWidth
        let height = watch ? GlassTokens.Size.watchSwitchHeight : GlassTokens.Size.toggleHeight
        let inset: CGFloat = watch ? 2 : 3
        let onColor = Self.onColor(kind)
        return HStack(spacing: showsLabel ? GlassTokens.Space.s6 : 0) {
            // Hidden or not, the native toggle below carries the label to
            // VoiceOver.
            // A Settings switch sits on the section's trailing edge, so a
            // column of them lines up whatever their labels' lengths, and a
            // long label wraps on the left (Ron, 2026-10-09).
            if showsLabel {
                configuration.label
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: kind == .settings ? .infinity : nil, alignment: .leading)
            }
            Button {
                withAnimation(GlassMotion.systemReducesMotion ? nil : .easeOut(duration: Self.duration(kind))) {
                    configuration.isOn.toggle()
                }
            } label: {
                ZStack(alignment: configuration.isOn ? .trailing : .leading) {
                    Capsule()
                        .fill(configuration.isOn ? onColor.color : GlassTokens.Color.toggleOff.color)
                        .glassPressedFill()
                    Circle()
                        .fill(Self.knob(kind, isOn: configuration.isOn).color)
                        .frame(width: 18, height: 18)
                        .padding(inset)
                }
                .frame(width: width, height: height)
            }
            .buttonStyle(GlassPressStyle())
        }
        // A native toggle for assistive tech, so the system states its
        // value in the person's language.
        .accessibilityRepresentation {
            Toggle(isOn: configuration.$isOn) { configuration.label }
        }
    }
}

/// The 15pt rounded checkbox: purple gradient and a white check when on, a
/// dark well when off. Use as a `ToggleStyle`.
///
/// A group checkbox is a native `Toggle(sources:isOn:)`: the style reads its
/// mixed state from `configuration.isMixed`, so callers pass no flag and no
/// wording, and VoiceOver says the system's own "mixed".
public struct GlassCheckboxStyle: ToggleStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        let mixed = configuration.isMixed
        return Button {
            configuration.isOn.toggle()
        } label: {
            HStack(alignment: .firstTextBaseline, spacing: GlassTokens.Space.s4) {
                GlassCheckMark(checked: configuration.isOn, mixed: mixed)
                    .glassPressedFill()
                configuration.label
                    .glassType(GlassTokens.TypeScale.label.weight(.regular))
                    .foregroundStyle(GlassColor.textPrimary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle(disabledOpacity: GlassTokens.Opacity.disabledCheck))
        .accessibilityRepresentation {
            // A native toggle, so the system states the value -- checked,
            // unchecked or mixed -- in the person's language. A mixed box is
            // represented by two sources that disagree; both write through to
            // the caller's binding, which sets every child.
            Toggle(sources: Self.sources(configuration.$isOn, mixed: mixed), isOn: \.self) {
                configuration.label
            }
        }
    }

    /// The representation's sources: the caller's binding alone, or with its
    /// negation beside it when the group is mixed.
    static func sources(_ isOn: Binding<Bool>, mixed: Bool) -> [Binding<Bool>] {
        guard mixed else { return [isOn] }
        return [isOn, Binding(get: { !isOn.wrappedValue }, set: { isOn.wrappedValue = $0 })]
    }
}

/// The checkbox's look for a state the person reads but does not change
/// here (a folder is set, a scan is configured). Hidden from assistive
/// tech: the row's text must say the state.
public struct GlassCheckMark: View {
    private let checked: Bool
    private let mixed: Bool

    public init(checked: Bool, mixed: Bool = false) {
        self.checked = checked
        self.mixed = mixed
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: GlassTokens.Radius.checkbox, style: .continuous)
        ZStack {
            if checked || mixed {
                shape.fill(GlassTokens.Gradient.checkboxOnFill.linear)
            } else {
                shape.fill(GlassTokens.Color.wellFill.color)
            }
            if mixed {
                Image(systemName: "minus").glassGlyph(8, weight: .heavy).foregroundStyle(GlassTokens.Color.textOnAccent.color)
            } else if checked {
                Image(systemName: "checkmark").glassGlyph(8, weight: .heavy).foregroundStyle(GlassTokens.Color.textOnAccent.color)
            }
        }
        .frame(width: GlassTokens.Size.checkbox, height: GlassTokens.Size.checkbox)
        .glassEdge(GlassTokens.Shadow.checkboxEdge, in: shape)
        .accessibilityHidden(true)
    }
}

/// A labelled field: eyebrow label over a dark inset field (#1146
/// `.tc-input`): the field fill with the well's inner edge, the prompt in
/// the placeholder ink, and the shared disabled dimming. Focus is the system's
/// ring.
///
/// `secure` hides what is typed (a passphrase). `invalid` draws a 1pt ring
/// in the outside red inside the field; say why in words beside it, from
/// the core's copy. `showsLabel: false` drops the eyebrow for a field whose
/// label is drawn elsewhere; `label` still names it for VoiceOver.
public struct GlassTextField: View {
    private let label: String
    private let prompt: String?
    private let secure: Bool
    private let invalid: Bool
    private let showsLabel: Bool
    private let focus: FocusState<Bool>.Binding?
    @Binding private var text: String
    @Environment(\.isEnabled) private var isEnabled

    /// `focus` binds the field's keyboard focus, for a caller that moves
    /// focus into it (a search field taking Command-F).
    public init(
        _ label: String, text: Binding<String>, prompt: String? = nil, secure: Bool = false,
        invalid: Bool = false, showsLabel: Bool = true, focus: FocusState<Bool>.Binding? = nil
    ) {
        self.label = label
        self._text = text
        self.prompt = prompt
        self.secure = secure
        self.invalid = invalid
        self.showsLabel = showsLabel
        self.focus = focus
    }

    /// The ring an invalid entry draws inside the field, or none.
    static func ring(invalid: Bool) -> GlassRGBA? {
        invalid ? GlassTokens.Color.statusOutside : nil
    }

    /// The prompt's ink: #1146's white placeholder, raised from 30% so it
    /// clears 4.5:1 on the field fill (owner ruling, 2026-10-07: hold the
    /// WCAG floors; FormControlTests).
    static let promptInk = GlassTokens.Color.placeholder

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            if showsLabel {
                Text(label).glassType(GlassTokens.TypeScale.eyebrow).foregroundStyle(GlassColor.textTertiary)
            }
            focused(field)
                .textFieldStyle(.plain)
                .glassType(GlassTokens.TypeScale.label.weight(.regular))
                .foregroundStyle(GlassColor.textPrimary)
                .padding(.horizontal, GlassTokens.Space.s5)
                .frame(minHeight: GlassTokens.Size.controlLarge)
                .glassFieldWell(invalid: invalid)
                .labelsHidden()
                .opacity(isEnabled ? 1 : GlassTokens.Opacity.disabled)
        }
    }

    @ViewBuilder
    private func focused(_ field: some View) -> some View {
        if let focus {
            field.focused(focus)
        } else {
            field
        }
    }

    @ViewBuilder
    private var field: some View {
        let shownPrompt = prompt.map { Text($0).foregroundStyle(Self.promptInk.color) }
        if secure {
            SecureField(label, text: $text, prompt: shownPrompt)
        } else {
            TextField(label, text: $text, prompt: shownPrompt)
        }
    }
}

public extension View {
    /// The field well under a text field or text area: the field fill, the
    /// well's inner edge, and the invalid ring when there is one.
    func glassFieldWell(invalid: Bool) -> some View {
        let shape = RoundedRectangle(cornerRadius: GlassTokens.Radius.control, style: .continuous)
        return background(shape.fill(GlassTokens.Color.fieldFill.color))
            .glassEdge(GlassTokens.Shadow.wellEdge, in: shape)
            .overlay {
                if let ring = GlassTextField.ring(invalid: invalid) {
                    shape.strokeBorder(ring.color, lineWidth: 1)
                }
            }
    }
}

/// A speech bubble whose outline is dashed, the mark of a chat that is not
/// kept. Its shape, stroke and dash are artwork, on a 16 grid; it takes the
/// foreground style like the other glyphs.
struct GlassTemporaryChatGlyph: View {
    let side: CGFloat

    var body: some View {
        let unit = side / 16
        GlassChatBubble()
            .stroke(style: StrokeStyle(
                lineWidth: 1.4 * unit, lineCap: .round, lineJoin: .round,
                // Seven dashes to the 42.6 outline, so they meet evenly where it
                // closes. The round caps take 1.4 of each gap: drawn, a dash
                // is 4.2 long and a gap 1.9 (Ron, 2026-12-09).
                dash: [2.8 * unit, 3.284 * unit]))
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}

/// The new chat button's icon (`GlassIcon.newChat`).
struct GlassNewChatGlyph: View {
    let side: CGFloat

    var body: some View {
        GlassChatBubble(plus: true)
            .stroke(style: StrokeStyle(lineWidth: 1.3 * side / 16, lineCap: .round, lineJoin: .round))
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }
}

/// A chat bubble on a 16 grid: a rounded body with a tail at its lower
/// left, and a plus in the body when asked.
private struct GlassChatBubble: Shape {
    var plus = false

    func path(in rect: CGRect) -> Path {
        let unit = rect.width / 16
        func p(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.minX + x * unit, y: rect.minY + y * unit)
        }
        let (left, right, top, bottom, radius): (CGFloat, CGFloat, CGFloat, CGFloat, CGFloat) = (1.5, 14.5, 2, 12, 4.5)
        var path = Path()
        path.move(to: p(left + radius, top))
        path.addArc(tangent1End: p(right, top), tangent2End: p(right, bottom), radius: radius * unit)
        path.addArc(tangent1End: p(right, bottom), tangent2End: p(left, bottom), radius: radius * unit)
        path.addLine(to: p(7, bottom))
        path.addLine(to: p(3, 14.8))
        path.addQuadCurve(to: p(left, bottom - radius + 1), control: p(left + 0.4, bottom))
        path.addArc(tangent1End: p(left, top), tangent2End: p(right, top), radius: radius * unit)
        path.closeSubpath()
        if plus {
            let (x, y, arm): (CGFloat, CGFloat, CGFloat) = ((left + right) / 2, (top + bottom) / 2, 2.4)
            path.move(to: p(x - arm, y))
            path.addLine(to: p(x + arm, y))
            path.move(to: p(x, y - arm))
            path.addLine(to: p(x, y + arm))
        }
        return path
    }
}

/// The sidebar button's icon: a rounded frame with a divider, nothing more
/// (`GlassIcon.sidebar`).
struct GlassSidebarGlyph: View {
    let side: CGFloat

    var body: some View {
        Frame()
            .stroke(style: StrokeStyle(lineWidth: 1.3 * side / 16, lineCap: .round, lineJoin: .round))
            .frame(width: side, height: side)
            .accessibilityHidden(true)
    }

    private struct Frame: Shape {
        func path(in rect: CGRect) -> Path {
            let unit = rect.width / 16
            let box = CGRect(
                x: rect.minX + 1.5 * unit, y: rect.minY + 3 * unit, width: 13 * unit, height: 10 * unit)
            var path = Path(roundedRect: box, cornerRadius: 2.75 * unit, style: .continuous)
            path.move(to: CGPoint(x: box.minX + 4.5 * unit, y: box.minY))
            path.addLine(to: CGPoint(x: box.minX + 4.5 * unit, y: box.maxY))
            return path
        }
    }
}
