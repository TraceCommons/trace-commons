import SwiftUI

/// One glass pane: the app's outermost containment. Panes are set
/// into one window frame (`GlassFramedWindow`).
public struct GlassPane<Content: View>: View {
    private let insets: EdgeInsets
    private let isContent: Bool
    private let edge: [GlassShadow]?
    private let content: Content
    @Environment(\.glassPaneOnFrameMaterial) private var onFrameMaterial

    /// `padding` defaults to the pane padding; pass 0 for edge-to-edge
    /// content such as the Traces tree. `isContent` puts the pane in the
    /// content layer (the map): the opaque base, never Liquid Glass, so the
    /// glass controls floating on it are not glass on glass. `edge`
    /// replaces the pane's edge (a framed window's `chatPaneRidge`).
    public init(
        padding: CGFloat? = GlassTokens.Space.panePadding, isContent: Bool = false, edge: [GlassShadow]? = nil,
        @ViewBuilder content: () -> Content
    ) {
        let padding = padding ?? 0
        self.init(
            insets: EdgeInsets(top: padding, leading: padding, bottom: padding, trailing: padding),
            isContent: isContent, edge: edge, content: content)
    }

    /// A pane with its own insets on each side (the inspector's 16 by 18).
    public init(
        insets: EdgeInsets, isContent: Bool = false, edge: [GlassShadow]? = nil,
        @ViewBuilder content: () -> Content
    ) {
        self.insets = insets
        self.isContent = isContent
        self.edge = edge
        self.content = content()
    }

    public var body: some View {
        content
            .padding(insets)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .glassTier(.pane, edge: edge)
            .environment(\.glassPaneIsContent, isContent)
            // A pane given a ridge is set into a window frame and lies on
            // the frame's material (`GlassWindowBacking`).
            .environment(\.glassPaneOnFrameMaterial, onFrameMaterial || edge != nil)
    }
}

/// A pane drawn flush on its window's frosted backing
/// (`GlassWindowBacking.Ground.frosted`): no fill, edge or lip of its own,
/// so its content sits on the window's own glass. The Gateway's main and
/// inspector panes (Ron, 2026-12-14); only its map stays set in. Its
/// content is clipped to it, as a pane's is.
public struct GlassFlushPane<Content: View>: View {
    private let content: Content

    public init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    public var body: some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .clipped()
            // What a pane is to what it holds.
            .environment(\.glassGround, .pane)
            .environment(\.glassPaneIsContent, false)
    }
}

/// A pane's insets other than the uniform pane padding.
public enum GlassPaneInsets {
    /// The inspector's: #1146's `px-4 py-4.5`, 16 on the sides and 18 at
    /// the top and bottom.
    public static var inspector: EdgeInsets {
        EdgeInsets(
            top: GlassTokens.Space.inspectorPaddingVertical, leading: GlassTokens.Space.inspectorPaddingHorizontal,
            bottom: GlassTokens.Space.inspectorPaddingVertical, trailing: GlassTokens.Space.inspectorPaddingHorizontal)
    }
}

/// What a system `.popover` holds, on the popover's own frame tinted with
/// the popover fill (`glassPopoverSurface`).
///
/// One container for VoiceOver. Escape calls `onDismiss`; whoever presents
/// the popover closes it there and puts focus back on the control that
/// opened it (a SwiftUI `.popover` does both itself).
public struct GlassPopover<Content: View>: View {
    private let onDismiss: (() -> Void)?
    private let content: Content

    public init(onDismiss: (() -> Void)? = nil, @ViewBuilder content: () -> Content) {
        self.onDismiss = onDismiss
        self.content = content()
    }

    public var body: some View {
        content
            .padding(GlassTokens.Space.s5)
            .glassPopoverSurface()
            .focusSection()
            .onExitCommand { onDismiss?() }
            .accessibilityElement(children: .contain)
    }
}

/// A sheet's body, such as "Exactly what would be sent". A
/// padded column inside the pane or modal that holds it, with no tier of
/// its own (#1146 `.tc-sheet`): never a pane on a pane.
public struct GlassSheet<Content: View>: View {
    private let title: String
    private let subtitle: String?
    private let content: Content

    public init(title: String, subtitle: String? = nil, @ViewBuilder content: () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.content = content()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.cardGap) {
            VStack(alignment: .leading, spacing: GlassTokens.Space.s1) {
                Text(title).glassType(GlassTokens.TypeScale.title).foregroundStyle(GlassColor.textPrimary)
                if let subtitle {
                    Text(subtitle).glassType(GlassTokens.TypeScale.caption).foregroundStyle(GlassColor.textTertiary)
                }
            }
            content
        }
        .padding(GlassTokens.Space.panePadding)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A floating menu (view options, a row's menu). Items are `GlassMenuItem`.
///
/// One container for VoiceOver, and one focus section, so Tab and Full
/// Keyboard Access move through its items and the system focus ring shows
/// on each; Space or Return activates the focused item (it is a button).
/// Escape calls `onDismiss`; the presenter closes the menu there and puts
/// focus back on the control that opened it.
public struct GlassMenu<Content: View>: View {
    private let onDismiss: (() -> Void)?
    private let content: Content

    public init(onDismiss: (() -> Void)? = nil, @ViewBuilder content: () -> Content) {
        self.onDismiss = onDismiss
        self.content = content()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 0) { content }
            .padding(5)
            .frame(minWidth: 220, alignment: .leading)
            .glassPopoverSurface(.menu)
            .focusSection()
            .onExitCommand { onDismiss?() }
            .accessibilityElement(children: .contain)
    }
}

/// A menu row. `checked` makes it a checkbox item with a leading check.
public struct GlassMenuItem: View {
    private let title: String
    private let checked: Bool?
    private let action: () -> Void
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled

    public init(_ title: String, checked: Bool? = nil, action: @escaping () -> Void) {
        self.title = title
        self.checked = checked
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: GlassTokens.Space.s4) {
                if let checked {
                    Text(checked ? "✓" : "").frame(width: 12).accessibilityHidden(true)
                }
                Text(title)
                Spacer(minLength: 0)
            }
            .glassType(GlassTokens.TypeScale.body)
            // On the hover fill, the menu selection's text: white in light.
            .foregroundStyle(isEnabled ? (hovering ? GlassTokens.Color.menuHoverText.color : GlassColor.textPrimary) : GlassColor.textTertiary)
            .padding(.horizontal, GlassTokens.Space.s5)
            .padding(.vertical, GlassTokens.Space.s2)
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(hovering && isEnabled ? GlassTokens.Color.menuHover.color : .clear)
                    .glassPressedFill()
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(GlassPressStyle())
        .onHover { hovering = $0 }
        .accessibilityAddTraits(checked == true ? .isSelected : [])
    }
}

public struct GlassMenuSeparator: View {
    public init() {}

    public var body: some View {
        Rectangle()
            .fill(GlassTokens.Color.menuSeparator.color)
            .frame(height: 1)
            .padding(.horizontal, GlassTokens.Space.s4)
            .padding(.vertical, GlassTokens.Space.s2)
            .accessibilityHidden(true)
    }
}

/// A row in a menu-like panel whose rows are ordinary buttons (the
/// menu-bar panel): full width, the menu hover fill, and the pressed fill
/// 8% darker. The button's own label is drawn; this style authors no words.
public struct GlassMenuRowStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        GlassMenuRowBody(configuration: configuration)
    }
}

private struct GlassMenuRowBody: View {
    let configuration: ButtonStyleConfiguration
    @State private var hovering = false
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        configuration.label
            .glassType(GlassTokens.TypeScale.body)
            .foregroundStyle(hovering && isEnabled
                ? GlassTokens.Color.menuHoverText.color
                : (isEnabled ? GlassColor.textPrimary : GlassColor.textTertiary))
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, GlassTokens.Space.s4)
            .padding(.vertical, GlassTokens.Space.s2)
            // The menu selection: the accent, with the menu's hover ink on
            // it (white, or navy on the flat Dark's light blue).
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(hovering && isEnabled ? GlassTokens.Color.menuSelection.color : .clear)
                    .glassPressedFill()
            )
            .environment(\.glassPressed, configuration.isPressed && isEnabled)
            // Clear room above and below the selection, inside the button:
            // rows stack with no gap, so the pointer is always over one, and
            // the hit rect clears 28pt while the highlight keeps its size.
            .padding(.vertical, GlassTokens.Space.s2)
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
    }
}
