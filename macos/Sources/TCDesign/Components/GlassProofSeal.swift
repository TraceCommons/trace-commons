import SwiftUI

/// The proof seal (fork; Ron, 2026-12-08): one fixed ten-lobed badge that
/// marks the status beside it. It takes a status, never a key, and a status
/// with nothing verified behind it shows a dashed ring, so it never borrows
/// a seal it has not earned.
///
/// Ported from the nearai-app project's `ProofSeal.swift`, which ports the
/// Private Chat reference. The geometry is artwork in a 200-unit box around
/// the origin; colours, sizes and timing are tokens. The words beside it
/// carry the meaning: the seal is hidden from assistive technology.
public struct GlassProofSeal: View {
    public enum Status: Equatable, Sendable {
        /// A check is running.
        case checking
        /// Every check passed.
        case verified
        /// Only the Gateway's part was attested.
        case gatewayOnly
        /// A check ran and did not match.
        case failed
        /// Nothing was checked.
        case none
    }

    private let status: Status
    private let size: CGFloat
    private let isDetailed: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// `isDetailed` adds the woven strands, for a seal large enough to show
    /// them (`GlassTokens.Size.proofSealLarge`).
    public init(_ status: Status, size: CGFloat = GlassTokens.Size.proofSeal, isDetailed: Bool = false) {
        self.status = status
        self.size = size
        self.isDetailed = isDetailed
    }

    private var unit: CGFloat { size / Art.box }

    // Roles, as the source names them.
    private var proofText: Color { GlassTokens.Color.proofText.color }
    private var proofTint: Color { GlassTokens.Color.proofTint.color }
    private var rule: Color { GlassTokens.Color.rule.color }
    private var caution: Color { GlassTokens.Color.statusAsk.color }
    private var textCaution: Color { GlassTokens.Color.statusAskText.color }
    private var critical: Color { GlassTokens.Color.statusOutside.color }
    private var textCritical: Color { GlassTokens.Color.statusOutsideText.color }

    public var body: some View {
        ZStack {
            if isDetailed { detailed } else { glyph }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    // MARK: Beside a name

    @ViewBuilder
    private var glyph: some View {
        let isSealed = status == .verified

        switch status {
        case .checking, .failed:
            ForEach(0..<Art.segments.count, id: \.self) { index in
                SealShape(path: Art.segments[index])
                    .stroke(rule, style: StrokeStyle(lineWidth: Art.segmentWidth * unit, lineCap: .round))
            }
        case .none:
            emptyRing
        case .verified, .gatewayOnly:
            EmptyView()
        }

        SealShape(path: Art.badge)
            .fill(proofText)
            .scaleEffect(isSealed ? 1 : Art.unsealedScale)
            .opacity(isSealed ? 1 : 0)
            .animation(reduceMotion ? nil : .easeOut(duration: GlassTokens.Motion.standard), value: isSealed)

        switch status {
        case .verified:
            mark(Art.check, in: Art.box, width: Art.checkWidth, color: proofTint)
        case .gatewayOnly:
            mark(Art.clock, in: Art.box, width: Art.clockWidth, color: textCaution)
        case .checking:
            spinner(Art.spinner, in: Art.innerBox, width: Art.spinnerWidth)
        case .failed:
            mark(Art.cross, in: Art.innerBox, width: Art.innerWidth, color: textCritical)
        case .none:
            mark(Art.dash, in: Art.innerBox, width: Art.innerWidth, color: GlassColor.textSecondary)
        }
    }

    // MARK: Heading a drawer

    @ViewBuilder
    private var detailed: some View {
        switch status {
        case .verified:
            strands(band: proofText, rose: GlassTokens.Color.purpleSoft.color)
        case .gatewayOnly:
            strands(band: caution, rose: caution)
        case .checking, .failed, .none:
            emptyRing
        }

        ZStack {
            switch status {
            case .verified:
                SealShape(path: Art.badge).fill(proofText)
                mark(Art.check, in: Art.box, width: Art.detailWidth, color: proofTint)
            case .gatewayOnly:
                SealShape(path: Art.badge).fill(caution)
                mark(
                    Art.detailClock, in: Art.box, width: Art.detailClockWidth,
                    color: GlassTokens.Color.textOnStatus.color)
            case .failed:
                SealShape(path: Art.badge).fill(GlassTokens.Color.tintOutside.color)
                SealShape(path: Art.badge).stroke(critical, lineWidth: Art.ringWidth)
                mark(Art.detailCross, in: Art.box, width: Art.detailWidth, color: textCritical)
            case .checking:
                spinner(Art.detailSpinner, in: Art.box, width: Art.detailSpinnerWidth)
            case .none:
                mark(Art.detailDash, in: Art.box, width: Art.detailWidth, color: GlassColor.textSecondary)
            }
        }
        .frame(width: size * Art.badgeShare, height: size * Art.badgeShare)
    }

    private func strands(band: Color, rose: Color) -> some View {
        ZStack {
            SealShape(path: Art.band).stroke(band, lineWidth: Art.strandWidth)
            SealShape(path: Art.rose).stroke(rose, lineWidth: Art.strandWidth)
        }
    }

    // MARK: Parts

    /// The place of a seal nobody has earned yet.
    private var emptyRing: some View {
        SealShape(path: Art.ring)
            .stroke(rule, style: StrokeStyle(lineWidth: Art.ringWidth, dash: Art.ringDash))
    }

    /// A stroked glyph. `box` is the square, in seal units, that its 16-unit
    /// drawing fills.
    private func mark(_ path: Path, in box: CGFloat, width: CGFloat, color: Color) -> some View {
        GeometryReader { proxy in
            let scale = proxy.size.width / Art.box * box / Art.glyphBox
            SealShape(path: Art.placed(path, in: box))
                .stroke(color, style: StrokeStyle(lineWidth: width * scale, lineCap: .round, lineJoin: .round))
        }
    }

    /// The waiting state: an arc that turns once every `motion.spin`, and
    /// rests under Reduce Motion.
    private func spinner(_ path: Path, in box: CGFloat, width: CGFloat) -> some View {
        GlassAnimationTimeline(minimumInterval: 1 / 60, paused: reduceMotion) { date in
            let turns = date.timeIntervalSinceReferenceDate / GlassTokens.Motion.spin
            mark(path, in: box, width: width, color: GlassColor.textSecondary)
                .rotationEffect(reduceMotion ? .zero : .degrees(turns.truncatingRemainder(dividingBy: 1) * 360))
        }
    }
}

/// A path drawn in the seal's 200-unit box around the origin, fitted to the
/// view.
private struct SealShape: Shape {
    let path: Path

    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / Art.box
        return path.applying(
            CGAffineTransform(translationX: rect.midX, y: rect.midY).scaledBy(x: scale, y: scale))
    }
}

/// The seal's artwork: geometry of the cited implementation, not interface
/// values.
private enum Art {
    static let box: CGFloat = 200
    static let glyphBox: CGFloat = 16
    static let innerBox: CGFloat = 96
    static let badgeShare: CGFloat = 0.4
    static let unsealedScale: CGFloat = 0.5

    static let segmentWidth: CGFloat = 12
    static let checkWidth: CGFloat = 1.8
    static let clockWidth: CGFloat = 2
    static let spinnerWidth: CGFloat = 2
    static let innerWidth: CGFloat = 2.2
    static let detailWidth: CGFloat = 1.7
    static let detailClockWidth: CGFloat = 1.2
    static let detailSpinnerWidth: CGFloat = 1.8
    static let strandWidth: CGFloat = 0.9
    static let ringWidth: CGFloat = 1.2
    static let ringDash: [CGFloat] = [3, 4]

    /// The ten-lobed badge: round lobes with a notch at the top.
    static let badge: Path = closedCurve(steps: 180) { angle in
        90.4 * (1 + 0.05394 * cos(10 * angle - .pi) + 0.0019 * cos(20 * angle + 0.064))
    }

    /// Arcs around the badge.
    static let segments: [Path] = (0..<4).map { index in
        var path = Path()
        let gap: CGFloat = 6
        let start = CGFloat(index) * 90 + gap - 90
        path.addArc(
            center: .zero, radius: 90,
            startAngle: .degrees(start), endAngle: .degrees(start + 90 - gap * 2),
            clockwise: false)
        return path
    }

    /// Two woven bands near the rim.
    static let band: Path = {
        var path = Path()
        for strand in 0..<2 {
            path.addPath(closedCurve(steps: 240) { angle in
                84 + 4.2 * sin(20 * angle + 0.394 + CGFloat(strand) * .pi)
            })
        }
        return path
    }()

    /// Three rose petals inside the bands, clear of the badge.
    static let rose: Path = {
        var path = Path()
        for petal in 0..<3 {
            let turn = CGFloat(petal) * 2 * .pi / 21
            path.addPath(closedCurve(steps: 240) { angle in
                58 + 12.3 * sin(7 * (angle + turn)) * (0.65 + 0.35 * cos(4 * angle + 2.981))
            })
        }
        return path
    }()

    static let ring = Path(ellipseIn: CGRect(x: -84, y: -84, width: 168, height: 168))

    // Glyphs, in the 16-unit box.
    static let check = lines([[5.6, 8.1], [7.3, 9.8], [10.5, 6.4]])
    static let cross = lines([[5, 5], [11, 11]], [[11, 5], [5, 11]])
    static let dash = lines([[4.5, 8], [11.5, 8]])
    static let detailCross = lines([[5.5, 5.5], [10.5, 10.5]], [[10.5, 5.5], [5.5, 10.5]])
    static let detailDash = lines([[5, 8], [11, 8]])
    static let clock = clockFace(radius: 5.5, hands: [[8, 5.2], [8, 8.2], [10, 9.6]])
    static let detailClock = clockFace(radius: 3.6, hands: [[8, 5.9], [8, 8.1], [9.4, 9.1]])
    static let spinner = threeQuarterArc(radius: 4.5)
    static let detailSpinner = threeQuarterArc(radius: 5.5)

    static func placed(_ glyph: Path, in box: CGFloat) -> Path {
        let scale = box / glyphBox
        return glyph.applying(
            CGAffineTransform(translationX: -box / 2, y: -box / 2).scaledBy(x: scale, y: scale))
    }

    /// A closed curve around the origin, `radius` giving its distance at
    /// each angle, measured clockwise from the top.
    private static func closedCurve(steps: Int, radius: (CGFloat) -> CGFloat) -> Path {
        var path = Path()
        for step in 0..<steps {
            let angle = CGFloat(step) / CGFloat(steps) * 2 * .pi
            let distance = radius(angle)
            let point = CGPoint(x: distance * sin(angle), y: -distance * cos(angle))
            if step == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        path.closeSubpath()
        return path
    }

    private static func lines(_ strokes: [[CGFloat]]...) -> Path {
        var path = Path()
        for stroke in strokes {
            path.addLines(stroke.map { CGPoint(x: $0[0], y: $0[1]) })
        }
        return path
    }

    private static func clockFace(radius: CGFloat, hands: [[CGFloat]]) -> Path {
        var path = Path(ellipseIn: CGRect(
            x: glyphBox / 2 - radius, y: glyphBox / 2 - radius,
            width: radius * 2, height: radius * 2))
        path.addPath(lines(hands))
        return path
    }

    private static func threeQuarterArc(radius: CGFloat) -> Path {
        var path = Path()
        path.addArc(
            center: CGPoint(x: glyphBox / 2, y: glyphBox / 2), radius: radius,
            startAngle: .degrees(-90), endAngle: .degrees(180), clockwise: false)
        return path
    }
}

/// A reply's or a model's proof as a pill: the seal, then the proof word.
/// Larger than a tag, and the label of the button that opens the proof. A
/// passed proof is `proofText` on `proofTint`, never the success green.
public struct GlassProofTag: View {
    private let word: String
    private let status: GlassProofSeal.Status
    private let isProminent: Bool

    /// `isProminent` is the top bar's pill: the seal at
    /// `GlassTokens.Size.proofSeal` in a pill as tall as a large control.
    public init(_ word: String, status: GlassProofSeal.Status, isProminent: Bool = false) {
        self.word = word
        self.status = status
        self.isProminent = isProminent
    }

    public var body: some View {
        let (fill, ink): (Color, Color) = switch status {
        case .verified: (GlassTokens.Color.proofTint.color, GlassTokens.Color.proofText.color)
        case .gatewayOnly: (GlassTokens.Color.tintAsk.color, GlassTokens.Color.statusAskText.color)
        case .failed: (GlassTokens.Color.tintOutside.color, GlassTokens.Color.statusOutsideText.color)
        case .checking, .none: (GlassTokens.Color.tintNeutral.color, GlassColor.textSecondary)
        }
        HStack(spacing: GlassTokens.Space.s3) {
            GlassProofSeal(status, size: isProminent ? GlassTokens.Size.proofSeal : GlassTokens.Size.glyph)
            Text(word)
                .glassType(GlassTokens.TypeScale.label)
                .lineLimit(1)
        }
        .foregroundStyle(ink)
        .padding(.leading, GlassTokens.Space.s2)
        .padding(.trailing, GlassTokens.Space.s5)
        .frame(minHeight: isProminent ? GlassTokens.Size.controlLarge : GlassTokens.Size.submitPill)
        .background(Capsule().fill(fill))
        // A failed check shares its hue with an outside call; the outline
        // keeps them apart, as on GlassTag.
        .overlay(Capsule().strokeBorder(ink, lineWidth: status == .failed ? 1 : 0))
    }
}
