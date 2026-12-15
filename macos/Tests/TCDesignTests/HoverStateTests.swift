import SwiftUI
import XCTest

@testable import TCDesign

/// The hover, selected, expanded and disabled states taken from #1146.
final class HoverStateTests: XCTestCase {
    func test_aHoverFillShowsOnlyUnderThePointerAndEnabled() {
        XCTAssertTrue(GlassHover.shows(hovering: true, enabled: true))
        XCTAssertFalse(GlassHover.shows(hovering: true, enabled: false))
        XCTAssertFalse(GlassHover.shows(hovering: false, enabled: true))
    }

    /// The glass pill and the destructive pill take the control hover; a
    /// selected glass button keeps its purple; the CTAs, the submit pill and
    /// the link have none (the link underlines).
    @MainActor
    func test_buttonHoverFills() {
        XCTAssertEqual(GlassButtonStyle.hoverFill(.glass), GlassTokens.Color.controlHover)
        XCTAssertEqual(GlassButtonStyle.hoverFill(.destructive), GlassTokens.Color.controlHover)
        XCTAssertNil(GlassButtonStyle.hoverFill(.glass, selected: true))
        for kind: GlassButtonKind in [.primary, .secondary, .submit(done: false), .submit(done: true), .link] {
            XCTAssertNil(GlassButtonStyle.hoverFill(kind), "\(kind)")
        }
    }

    /// Every button kind dims by the one shared disabled opacity but the
    /// submit pill, which #1146 dims to 0.55; checkboxes and radios dim to
    /// 0.7 (#1146 `.tc-btn--submit:disabled`, `.tc-checkbox:disabled`).
    @MainActor
    func test_everyKindDimsByTheSharedDisabledOpacity() {
        for kind: GlassButtonKind in [.primary, .secondary, .glass, .link, .destructive] {
            XCTAssertEqual(GlassButtonStyle.disabledOpacity(kind), GlassTokens.Opacity.disabled, "\(kind)")
        }
        XCTAssertEqual(GlassTokens.Opacity.disabled, 0.45)
        XCTAssertEqual(GlassButtonStyle.disabledOpacity(.submit(done: false)), 0.55)
        XCTAssertEqual(GlassTokens.Opacity.disabledSubmit, 0.55)
        XCTAssertEqual(GlassTokens.Opacity.disabledCheck, 0.7)
    }

    /// A hover fill replaces the tier's own fill, as #1146's `:hover`
    /// background does, and never shows on a disabled control.
    func test_aHoverFillReplacesTheTierFill() {
        let hover = GlassTokens.Color.controlHover
        XCTAssertEqual(GlassTierFill.choose(hover: hover, hovering: true, enabled: true), .hover(hover))
        XCTAssertEqual(GlassTierFill.choose(hover: hover, hovering: false, enabled: true), .tier)
        XCTAssertEqual(GlassTierFill.choose(hover: hover, hovering: true, enabled: false), .tier)
        XCTAssertEqual(GlassTierFill.choose(hover: nil, hovering: true, enabled: true), .tier)
        // #1146's values: 16% white on a control, 10% on an interactive card.
        XCTAssertEqual(hover.alpha, 0.16, accuracy: 0.0001)
        XCTAssertEqual(GlassTokens.Color.cardHover.alpha, 0.1, accuracy: 0.0001)
    }

    /// The disabled dimming of checkboxes and radios is wired.
    func test_checkboxesAndRadiosDimByTheirOwnOpacity() throws {
        let sources = Dictionary(uniqueKeysWithValues: try DesignSources.components())
        let controls = try XCTUnwrap(sources["Controls.swift"])
        let checkbox = try XCTUnwrap(controls.range(of: "struct GlassCheckboxStyle").map { String(controls[$0.lowerBound...].prefix(1500)) })
        XCTAssertTrue(checkbox.contains("GlassPressStyle(disabledOpacity: GlassTokens.Opacity.disabledCheck)"))
        let forms = try XCTUnwrap(sources["Forms.swift"])
        let radio = try XCTUnwrap(forms.range(of: "struct GlassRadioGroup").map { String(forms[$0.lowerBound...].prefix(3000)) })
        XCTAssertTrue(radio.contains("GlassPressStyle(disabledOpacity: GlassTokens.Opacity.disabledCheck)"))
    }

    /// The submit pill keeps its statusOff ink when it cannot be used.
    @MainActor
    func test_theSubmitInk() {
        XCTAssertEqual(GlassButtonStyle.submitInk(done: false, enabled: false), GlassTokens.Color.statusOff)
        XCTAssertEqual(GlassButtonStyle.submitInk(done: false, enabled: true), GlassTokens.Color.textPrimary)
        XCTAssertEqual(GlassButtonStyle.submitInk(done: true, enabled: true), GlassTokens.Color.statusOnText)
    }

    /// The destructive label clears text contrast on the control fill over
    /// the pane, in both appearances.
    @MainActor
    func test_theDestructiveLabelClearsTextContrast() {
        let fill = GlassTokens.Gradient.controlFill.stops[0].color
        let ink = GlassButtonStyle.destructiveInk
        let dark = ToolbarGlyphContrastTests.over(fill.dark, GlassTokens.Color.paneBase.dark)
        XCTAssertGreaterThanOrEqual(SwitchContrastTests.contrast(ink.dark, dark), 4.5)
        let light = ToolbarGlyphContrastTests.over(fill.light, GlassTokens.Color.paneOpaque.light)
        XCTAssertGreaterThanOrEqual(SwitchContrastTests.contrast(ink.light, light), 4.5)
    }

    @MainActor
    func test_theToolbarButtonsExpandedFill() {
        XCTAssertEqual(GlassToolbarButton.fill(expanded: true), GlassTokens.Color.toolbarExpanded)
        XCTAssertNil(GlassToolbarButton.fill(expanded: false))
        XCTAssertNil(GlassToolbarButton.fill(expanded: nil))
    }

    @MainActor
    func test_theKebabLightsOpenOrUnderThePointer() {
        XCTAssertTrue(GlassKebab.lit(open: true, hovering: false))
        XCTAssertTrue(GlassKebab.lit(open: false, hovering: true))
        XCTAssertFalse(GlassKebab.lit(open: false, hovering: false))
    }

    /// A row's hover never draws over its selection.
    @MainActor
    func test_aListRowsHoverNeverCoversTheSelection() {
        XCTAssertEqual(GlassListRow.fill(selected: true, hovering: true), GlassTokens.Color.selection)
        XCTAssertEqual(GlassListRow.fill(selected: false, hovering: true), GlassTokens.Color.rowHover)
        XCTAssertNil(GlassListRow.fill(selected: false, hovering: false))
    }

    @MainActor
    func test_onlyAnInteractiveCardLifts() {
        XCTAssertEqual(GlassCard<EmptyView>.hoverFill(interactive: true), GlassTokens.Color.cardHover)
        XCTAssertNil(GlassCard<EmptyView>.hoverFill(interactive: false))
    }

    /// A notice is a tinted box with its tone's icon, its title 4pt over
    /// its body (owner, 2026-10-12: notices read as notifications).
    @MainActor
    func test_theNoticeIsAnIconBox() {
        XCTAssertEqual(GlassNotice<EmptyView>.titleGap, 4)
        XCTAssertEqual(GlassNotice<EmptyView>.icon(.outside), "exclamationmark.triangle.fill")
        XCTAssertEqual(GlassNotice<EmptyView>.icon(.ask), "exclamationmark.circle.fill")
        XCTAssertEqual(GlassNotice<EmptyView>.icon(.off), "info.circle.fill")
    }

    /// The pointer reaches the tabs, the crumbs, the round, pill-icon and
    /// toolbar buttons, and the picker pill; the option row dims by the
    /// shared opacity alone.
    func test_hoverIsWiredWhereTheDesignAsksForIt() throws {
        let sources = Dictionary(uniqueKeysWithValues: try DesignSources.components())
        let navigation = try XCTUnwrap(sources["Navigation.swift"])
        for name in ["struct GlassSegmentedTabs", "struct GlassRuleTabs", "struct GlassBreadcrumb"] {
            let start = try XCTUnwrap(navigation.range(of: name))
            let end = navigation.range(of: "\npublic struct ", range: start.upperBound..<navigation.endIndex)?.lowerBound
                ?? navigation.endIndex
            let body = String(navigation[start.lowerBound..<end])
            XCTAssertTrue(body.contains(".onHover"), "\(name) has no hover")
        }
        let controls = try XCTUnwrap(sources["Controls.swift"])
        // A control with a fill takes the hover in its place; the toolbar
        // glyph has no fill, so its hover is a fill of its own.
        for name in ["struct GlassRoundButton", "struct GlassPillIconButton", "struct GlassPickerPill", "struct GlassFolderButton",
                     "struct GlassIconMenu"] {
            let body = try XCTUnwrap(controls.range(of: name).map { String(controls[$0.lowerBound...].prefix(2000)) })
            XCTAssertTrue(body.contains("hover: GlassTokens.Color.controlHover"), "\(name) has no hover")
        }
        let toolbar = try ComponentContractTests.structBody("struct GlassToolbarButton", in: controls)
        XCTAssertTrue(toolbar.contains(".glassHover(GlassTokens.Color.controlHover"), "the toolbar button has no hover")
        // Bare, its hover is the shared bare control's, the same fill.
        XCTAssertTrue(toolbar.contains(".glassBareControl(in: Circle())"), "the bare toolbar button has no hover")
        let bare = try ComponentContractTests.structBody("func glassBareControl", in: controls, upTo: "\n}")
        XCTAssertTrue(bare.contains(".glassHover(GlassTokens.Color.controlHover"), "the bare control has no hover")
        let buttons = try XCTUnwrap(controls.range(of: "private struct GlassButtonBody").map { String(controls[$0.lowerBound...].prefix(5000)) })
        XCTAssertFalse(buttons.contains("Capsule().fill(hoverFill)"), "a glass button's hover stacks on its fill")
        let containers = try XCTUnwrap(sources["Containers.swift"])
        XCTAssertTrue(containers.contains("hover: Self.hoverFill(interactive: interactive)"))
        // Read the option row alone: other views in the file (the strip's
        // credit burst) use 0.55 for their own reasons.
        let panel = try XCTUnwrap(sources["MenuBarPanel.swift"])
        let rowStart = try XCTUnwrap(panel.range(of: "public struct GlassOptionRow"))
        let rowEnd = panel.range(of: "\npublic struct ", range: rowStart.upperBound..<panel.endIndex)?.lowerBound
            ?? panel.endIndex
        let row = String(panel[rowStart.lowerBound..<rowEnd])
        XCTAssertTrue(row.contains(".buttonStyle(GlassPressStyle())"), "the option row lost the shared disabled opacity")
        XCTAssertFalse(row.contains(".opacity(isEnabled"), "the option row dims twice")
        XCTAssertFalse(row.contains("0.55"), "the option row dims twice")
    }
}
