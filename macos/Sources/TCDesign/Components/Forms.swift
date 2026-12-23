import SwiftUI

// MARK: - Select

/// A choice that always has a value, dressed as the glass picker pill
/// (#1146 `Select`): the replacement for a stock `Picker`. The menu is a
/// native inline picker, so the chosen option carries the system's check
/// and VoiceOver reads a native menu. `GlassPicker` is the variant with no
/// value yet and a placeholder.
///
/// Every word is the caller's: `label` names it for VoiceOver, the options
/// title themselves. `invalid` rings the pill in the outside red.
public struct GlassSelect<Value: Hashable>: View {
    private let label: String
    @Binding private var selection: Value
    private let options: [GlassPickerOption<Value>]
    private let invalid: Bool

    public init(_ label: String, selection: Binding<Value>, options: [GlassPickerOption<Value>], invalid: Bool = false) {
        self.label = label
        self._selection = selection
        self.options = options
        self.invalid = invalid
    }

    /// The option the pill shows: the selection's, or none when the caller
    /// passed a value no option has.
    static func current(_ selection: Value, in options: [GlassPickerOption<Value>]) -> GlassPickerOption<Value>? {
        options.first { $0.value == selection }
    }

    public var body: some View {
        let current = Self.current(selection, in: options)
        Menu {
            GlassMenuChoices(options, chosen: selection) { selection = $0 }
        } label: {
            GlassPickerPill(title: current?.title ?? "", dot: current?.dot, invalid: invalid, trailing: 10)
        }
        .menuStyle(.button)
        .buttonStyle(GlassPressStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .accessibilityLabel(label)
        .accessibilityValue(current?.title ?? "")
    }
}

/// A menu's choices, with one check mark beside the chosen one (owner,
/// 2026-10-20: an inline `Picker` in a `Menu` drew two). Each is a toggle
/// that can only be turned on, so choosing the chosen one again keeps it.
struct GlassMenuChoices<Value: Hashable>: View {
    let options: [GlassPickerOption<Value>]
    let chosen: Value?
    let choose: (Value) -> Void

    init(_ options: [GlassPickerOption<Value>], chosen: Value?, choose: @escaping (Value) -> Void) {
        self.options = options
        self.chosen = chosen
        self.choose = choose
    }

    /// The toggle's binding for one option: on when it is chosen; turning
    /// it on chooses it, turning it off does nothing.
    static func isOn(_ value: Value, chosen: Value?, choose: @escaping (Value) -> Void) -> Binding<Bool> {
        Binding(get: { chosen == value }, set: { if $0 { choose(value) } })
    }

    var body: some View {
        ForEach(options) { option in
            Toggle(option.title, isOn: Self.isOn(option.value, chosen: chosen, choose: choose))
        }
    }
}

// MARK: - Radio

/// One choice of a `GlassRadioGroup`.
public struct GlassRadioOption<Value: Hashable>: Identifiable {
    public let value: Value
    public let title: String
    public let sub: String?
    public let isEnabled: Bool
    public var id: Value { value }

    public init(_ title: String, value: Value, sub: String? = nil, isEnabled: Bool = true) {
        self.title = title
        self.value = value
        self.sub = sub
        self.isEnabled = isEnabled
    }
}

/// The radio's look: a 15pt round well, the checkbox's purple with a white
/// dot when chosen (#1146 `.tc-radio`). Hidden from assistive tech; the
/// group speaks for it.
public struct GlassRadio: View {
    private let checked: Bool

    public init(checked: Bool) {
        self.checked = checked
    }

    public var body: some View {
        ZStack {
            if checked {
                Circle().fill(GlassTokens.Gradient.checkboxOnFill.linear)
                Circle().fill(GlassTokens.Color.textOnAccent.color)
                    .frame(width: GlassTokens.Size.radioDot, height: GlassTokens.Size.radioDot)
            } else {
                Circle().fill(GlassTokens.Color.wellFill.color)
            }
        }
        .frame(width: GlassTokens.Size.radio, height: GlassTokens.Size.radio)
        .glassEdge(GlassTokens.Shadow.checkboxEdge, in: Circle())
        .accessibilityHidden(true)
    }
}

/// One choice of several, as a column of radios with their words (#1146
/// `RadioGroup`). The group is one keyboard stop and the arrow keys move
/// the choice between the enabled options, as a native radio group does.
/// To assistive tech it is a native radio-group picker, so the system says
/// the choice and the count in the person's language.
public struct GlassRadioGroup<Value: Hashable>: View {
    private let label: String
    @Binding private var selection: Value
    private let options: [GlassRadioOption<Value>]

    public init(_ label: String, selection: Binding<Value>, options: [GlassRadioOption<Value>]) {
        self.label = label
        self._selection = selection
        self.options = options
    }

    /// The value an arrow key moves to: the next enabled option in
    /// `step`'s direction, wrapping, or the selection when none is enabled.
    static func moved(_ selection: Value, by step: Int, in options: [GlassRadioOption<Value>]) -> Value {
        let enabled = options.filter(\.isEnabled)
        guard !enabled.isEmpty else { return selection }
        guard let at = enabled.firstIndex(where: { $0.value == selection }) else {
            return (step < 0 ? enabled.last : enabled.first)!.value
        }
        return enabled[(at + step + enabled.count) % enabled.count].value
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s3) {
            ForEach(options) { option in
                Button {
                    selection = option.value
                } label: {
                    HStack(alignment: .top, spacing: GlassTokens.Space.s4) {
                        GlassRadio(checked: option.value == selection)
                            .glassPressedFill()
                            .padding(.top, 1)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(option.title)
                                .glassType(GlassTokens.TypeScale.label.weight(.regular))
                                .foregroundStyle(GlassColor.textPrimary)
                            if let sub = option.sub {
                                Text(sub)
                                    .glassType(GlassTokens.TypeScale.caption)
                                    .foregroundStyle(GlassColor.textTertiary)
                            }
                        }
                        .fixedSize(horizontal: false, vertical: true)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(GlassPressStyle(disabledOpacity: GlassTokens.Opacity.disabledCheck))
                .focusable(false)
                .disabled(!option.isEnabled)
            }
        }
        .focusable()
        .onMoveCommand { direction in
            switch direction {
            case .down, .right: selection = Self.moved(selection, by: 1, in: options)
            case .up, .left: selection = Self.moved(selection, by: -1, in: options)
            @unknown default: break
            }
        }
        .accessibilityRepresentation {
            Picker(label, selection: $selection) {
                ForEach(options) { option in
                    Text(option.title).tag(option.value)
                }
            }
            .pickerStyle(.radioGroup)
        }
    }
}

// MARK: - Radio row

/// One choice of a few short ones, as radios in a row (owner, 2026-10-10):
/// an optional answer, so nothing is chosen until the person picks one,
/// and picking the chosen one again clears it. One keyboard stop; the
/// arrow keys move the choice, and Space or Return presses the chosen one
/// again, as the pointer does. To assistive tech it is a native
/// radio-group picker with a "none" choice, so the system says the choice
/// and the answer can be taken back.
public struct GlassRadioRow<Value: Hashable>: View {
    private let label: String
    private let selection: Value?
    private let options: [GlassRadioOption<Value>]
    private let none: String
    private let choose: (Value) -> Void

    /// `choose` receives the option pressed; the caller decides what a
    /// press on the chosen one does. `none` names the picker's empty
    /// choice for assistive tech.
    public init(
        _ label: String, selection: Value?, options: [GlassRadioOption<Value>], none: String,
        choose: @escaping (Value) -> Void
    ) {
        self.label = label
        self.selection = selection
        self.options = options
        self.none = none
        self.choose = choose
    }

    /// One of the picker's choices: "none" (`value` nil) or an answer.
    struct Choice: Hashable {
        let title: String
        let value: Value?
    }

    /// The picker's choices: "none" first, then each answer.
    static func choices(none: String, options: [GlassRadioOption<Value>]) -> [Choice] {
        [Choice(title: none, value: nil)] + options.map { Choice(title: $0.title, value: $0.value) }
    }

    /// What Space or Return sends to `choose`: the chosen answer again,
    /// which the caller takes back, or nothing when none is chosen.
    static func keyPressed(_ selection: Value?) -> Value? { selection }

    /// What the picker's change sends to `choose`: the answer picked, or
    /// for "none" the chosen answer again, which the caller takes back;
    /// nothing when the pick is no change.
    static func picked(_ picked: Value?, selection: Value?) -> Value? {
        picked == selection ? nil : picked ?? selection
    }

    /// What an arrow key sends to `choose`: the next enabled answer, or
    /// with nothing chosen the first enabled one.
    static func moved(_ selection: Value?, by step: Int, in options: [GlassRadioOption<Value>]) -> Value? {
        guard let current = selection ?? options.first(where: \.isEnabled)?.value else { return nil }
        return GlassRadioGroup.moved(current, by: selection == nil ? 0 : step, in: options)
    }

    public var body: some View {
        HStack(spacing: GlassTokens.Space.s6) {
            ForEach(options) { option in
                Button {
                    choose(option.value)
                } label: {
                    HStack(spacing: GlassTokens.Space.s3) {
                        GlassRadio(checked: option.value == selection)
                            .glassPressedFill()
                        Text(option.title)
                            .glassType(GlassTokens.TypeScale.label.weight(.regular))
                            .foregroundStyle(GlassColor.textPrimary)
                            .lineLimit(1)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(GlassPressStyle(disabledOpacity: GlassTokens.Opacity.disabledCheck))
                .focusable(false)
                .disabled(!option.isEnabled)
            }
            Spacer(minLength: 0)
        }
        .focusable()
        // Keyboard focus moves through it, with no ring drawn round the
        // row (owner, 2026-10-11).
        .focusEffectDisabled()
        .onMoveCommand { direction in
            let step: Int
            switch direction {
            case .down, .right: step = 1
            case .up, .left: step = -1
            @unknown default: return
            }
            if let next = Self.moved(selection, by: step, in: options) { choose(next) }
        }
        .onKeyPress(keys: [.space, .return]) { _ in
            guard let pressed = Self.keyPressed(selection) else { return .ignored }
            choose(pressed)
            return .handled
        }
        .accessibilityRepresentation {
            Picker(label, selection: Binding<Value?>(
                get: { selection },
                set: { if let value = Self.picked($0, selection: selection) { choose(value) } })) {
                ForEach(Self.choices(none: none, options: options), id: \.self) { choice in
                    Text(choice.title).tag(choice.value)
                }
            }
            .pickerStyle(.radioGroup)
        }
    }
}

// MARK: - Check row

/// A checkbox with its sentence beside it, wrapping under its own width
/// (#1146 `CheckRow`): a consent or an option written out in full. The
/// sentence names the checkbox for VoiceOver.
public struct GlassCheckRow: View {
    private let title: String
    @Binding private var isOn: Bool

    public init(_ title: String, isOn: Binding<Bool>) {
        self.title = title
        self._isOn = isOn
    }

    public var body: some View {
        Toggle(isOn: $isOn) {
            Text(title)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .toggleStyle(GlassCheckboxStyle())
    }
}

// MARK: - Text area

/// A multi-line field: the text field's well, at least
/// `size.textAreaMinHeight` tall, growing with its text (#1146
/// `textarea.tc-input`). The replacement for a stock `TextEditor`.
///
/// `prompt` shows while it is empty, in tertiary text. `invalid` rings it in
/// the outside red. `showsLabel: false` drops the eyebrow; `label` still
/// names it for VoiceOver.
public struct GlassTextArea: View {
    private let label: String
    private let prompt: String?
    private let invalid: Bool
    private let showsLabel: Bool
    @Binding private var text: String
    @Environment(\.isEnabled) private var isEnabled

    public init(
        _ label: String, text: Binding<String>, prompt: String? = nil, invalid: Bool = false,
        showsLabel: Bool = true
    ) {
        self.label = label
        self._text = text
        self.prompt = prompt
        self.invalid = invalid
        self.showsLabel = showsLabel
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: GlassTokens.Space.s2) {
            if showsLabel {
                Text(label).glassType(GlassTokens.TypeScale.eyebrow).foregroundStyle(GlassColor.textTertiary)
            }
            TextEditor(text: $text)
                .scrollContentBackground(.hidden)
                .glassType(GlassTokens.TypeScale.label.weight(.regular))
                .foregroundStyle(GlassColor.textPrimary)
                .overlay(alignment: .topLeading) {
                    if text.isEmpty, let prompt {
                        // The editor insets its text by the line fragment
                        // padding; the prompt sits where the text will.
                        Text(prompt)
                            .glassType(GlassTokens.TypeScale.label.weight(.regular))
                            .foregroundStyle(GlassTextField.promptInk.color)
                            .padding(.leading, 5)
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .padding(.vertical, GlassTokens.Space.s4)
                .padding(.horizontal, 5)
                .frame(minHeight: GlassTokens.Size.textAreaMinHeight, alignment: .topLeading)
                .glassFieldWell(invalid: invalid)
                .accessibilityLabel(label)
                .opacity(isEnabled ? 1 : GlassTokens.Opacity.disabled)
        }
    }
}
