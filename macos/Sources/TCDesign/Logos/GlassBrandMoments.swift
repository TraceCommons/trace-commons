import SwiftUI

// NEAR AI brand moments for Chat (fork; Ron, 2026-12-08): the thinking mark
// and the glow behind the composer. Both are ported from the nearai-app
// project (`NearMarks.swift`, `Welcome.swift`), which ports the Private Chat
// reference. Their colours, strengths, sizes and paces are tokens taken from
// that project's `design/tokens.json`; the geometry below (the spine, the
// light's dash, the poses, how many lights and how they wander) is artwork
// and stays here, as it does there.

// MARK: - The thinking mark

/// Shown while the model works: the N dims and a light chases its spine as
/// the letter turns once and beats twice. Under Reduce Motion it is the
/// still N.
public struct GlassThinkingMark: View {
    private let size: CGFloat
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(size: CGFloat = GlassTokens.Size.glyph) {
        self.size = size
    }

    public var body: some View {
        Group {
            if reduceMotion {
                GlassNearMark()
            } else {
                // The shared clock: it slows out of focus and stops unseen.
                GlassAnimationTimeline(minimumInterval: 1 / 60) { date in
                    Canvas { context, canvasSize in
                        Self.draw(
                            in: &context, size: canvasSize, mark: size,
                            at: date.timeIntervalSinceReferenceDate)
                    }
                    // Room for the turn and the beat.
                    .frame(width: size * Art.canvas, height: size * Art.canvas)
                }
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private static func draw(
        in context: inout GraphicsContext, size canvasSize: CGSize, mark: CGFloat, at time: TimeInterval
    ) {
        guard let letterPath = GlassBrandMark.path(at: .zero, size: Art.grid) else { return }
        let blue = GlassNearWordmark.brandBlue.color
        let unit = mark / Art.grid
        let turn = time.truncatingRemainder(dividingBy: GlassTokens.Motion.thinkingTurn)
            / GlassTokens.Motion.thinkingTurn
        let pose = Art.pose(at: turn)

        var drawing = context
        drawing.translateBy(x: canvasSize.width / 2, y: canvasSize.height / 2)
        drawing.rotate(by: .degrees(pose.turns * 360))
        drawing.scaleBy(x: unit * pose.scale, y: unit * pose.scale)
        drawing.translateBy(x: -Art.grid / 2, y: -Art.grid / 2)

        var letter = drawing
        letter.opacity = GlassTokens.Opacity.thinkingDim
        letter.fill(letterPath, with: .color(blue))

        let chase = time.truncatingRemainder(dividingBy: GlassTokens.Motion.thinkingChase)
            / GlassTokens.Motion.thinkingChase
        var light = drawing
        light.clip(to: letterPath)
        light.addFilter(.shadow(color: blue, radius: Art.lightHalo * unit / 2))
        light.stroke(
            Art.spine,
            with: .color(blue),
            style: StrokeStyle(
                lineWidth: Art.lightWidth, lineCap: .round, lineJoin: .round,
                dash: [Art.lightLength, Art.lightPeriod - Art.lightLength],
                dashPhase: Art.lightPeriod * (1 - chase)))
    }

    /// The mark's artwork, on a 24 grid.
    private enum Art {
        static let grid: CGFloat = 24
        static let canvas: CGFloat = 2
        /// The path the light travels: down the left stem, up the diagonal,
        /// up the right stem.
        static let spine: Path = {
            var path = Path()
            path.move(to: CGPoint(x: 2.6, y: 22.2))
            path.addLine(to: CGPoint(x: 2.6, y: 2.4))
            path.addLine(to: CGPoint(x: 21.4, y: 21.6))
            path.addLine(to: CGPoint(x: 21.4, y: 1.8))
            return path
        }()
        static let lightWidth: CGFloat = 7
        static let lightLength: CGFloat = 10
        static let lightPeriod: CGFloat = 66
        static let lightHalo: CGFloat = 1.5
        /// The letter turns once, rests, then beats twice.
        static let poses: [(at: Double, turns: Double, scale: Double)] = [
            (0, 0, 1), (0.22, 1, 1), (0.50, 1, 1), (0.58, 1, 1.28),
            (0.66, 1, 0.98), (0.74, 1, 1.16), (0.82, 1, 1), (1, 1, 1),
        ]

        static func pose(at progress: Double) -> (turns: Double, scale: Double) {
            guard let next = poses.firstIndex(where: { $0.at >= progress }), next > 0 else {
                return (poses[0].turns, poses[0].scale)
            }
            let from = poses[next - 1]
            let to = poses[next]
            let part = (progress - from.at) / (to.at - from.at)
            let eased = part * part * (3 - 2 * part)
            return (from.turns + (to.turns - from.turns) * eased, from.scale + (to.scale - from.scale) * eased)
        }
    }
}

// MARK: - The composer's glow

/// The glow at the base of a new chat, behind the composer: an arch of light
/// over the bottom edge, a little wider than the pane and highest at its
/// middle, lit by a row of lights along that edge. Each light is a wide pool
/// with a bright core; it reaches well past its neighbours, and light adds to
/// light where they overlap, so the row blends into one smooth glow. Every
/// light is dim or full and passes between the kit's three blues at moments
/// of its own. It fades in once. Under Reduce Motion the lights rest; under
/// Increase Contrast it is not drawn.
public struct GlassComposerGlow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var shown: Bool

    /// `fadesIn: false` draws the glow already lit, where nothing should
    /// move into place.
    public init(fadesIn: Bool = true) {
        _shown = State(initialValue: !fadesIn)
    }

    public var body: some View {
        Group {
            if contrast == .increased {
                Color.clear
            } else if reduceMotion {
                row(at: 0)
            } else {
                // The lights move over seconds; 30 frames a second is enough.
                GlassAnimationTimeline(minimumInterval: 1 / 30) { date in
                    row(at: date.timeIntervalSinceReferenceDate)
                }
            }
        }
        .frame(height: GlassTokens.Size.chatGlowHeight)
        .clipped()
        .opacity(shown ? 1 : 0)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onAppear {
            guard !shown else { return }
            if reduceMotion {
                shown = true
            } else {
                // The ported curve, CSS ease-out, is SwiftUI's easeOut.
                withAnimation(
                    .easeOut(duration: GlassTokens.Motion.chatGlowFade)
                        .delay(GlassTokens.Motion.chatGlowDelay)
                ) { shown = true }
            }
        }
    }

    /// The row at `time`, drawn past the sides and below the bottom edge so
    /// the blur has light to draw on at every edge that shows.
    private func row(at time: TimeInterval) -> some View {
        GeometryReader { proxy in
            let size = proxy.size
            // From one light to the next.
            let step = size.width / Double(Lights.count)
            // How far a light reaches along the row.
            let reach = step * Lights.carry
            // The arch spans the row as drawn, one light past each side, and
            // stands as much higher than a light reaches as it is wider than
            // the pane, short of the glow's own height. The lights rise as
            // high.
            let span = size.width + step * 2
            let rise = min(reach * span / max(size.width, 1), size.height)

            Canvas { context, canvas in
                let frame = Path(CGRect(origin: .zero, size: canvas))
                let crown = Path(ellipseIn: CGRect(x: -rise, y: -rise, width: rise * 2, height: rise * 2))
                for part in Lights.Part.allCases {
                    let radius = rise * part.rise
                    let pool = Path(ellipseIn: CGRect(
                        x: -radius, y: -radius, width: radius * 2, height: radius * 2))
                    let overlap = part.overlap
                    context.drawLayer { layer in
                        // How strong the glow is in this appearance.
                        layer.clipToLayer { $0.fill(frame, with: .color(GlassTokens.Color.chatGlow.color)) }
                        // The arch: the lights show through an ellipse as wide
                        // as the row is drawn and as high as they rise.
                        layer.clipToLayer { arch in
                            arch.translateBy(x: canvas.width / 2, y: rise)
                            arch.scaleBy(x: span / 2 / rise, y: 1)
                            arch.fill(
                                crown,
                                with: .radialGradient(
                                    Lights.arch,
                                    center: .zero,
                                    startRadius: 0,
                                    endRadius: rise / GlassTokens.Size.chatGlowClearStop))
                        }
                        // Light adds to light where the lights overlap.
                        layer.blendMode = .plusLighter
                        for index in Lights.row {
                            var light = layer
                            light.translateBy(x: (Double(index) + 1.5) * step, y: rise)
                            light.scaleBy(x: reach / radius, y: 1)
                            light.opacity = Lights.level(of: index, at: time) / overlap
                            light.fill(
                                pool,
                                with: .radialGradient(
                                    Gradient(stops: part.stops(in: Lights.color(of: index, at: time))),
                                    center: .zero,
                                    startRadius: 0,
                                    endRadius: radius / GlassTokens.Size.chatGlowClearStop))
                        }
                    }
                }
            }
            .frame(width: span, height: rise + step)
            .position(x: size.width / 2, y: size.height + (step - rise) / 2)
            .blur(radius: Lights.blur)
        }
    }

    /// The row of lights and how each stands at a moment. How many there are,
    /// how they wander and the arch's easing are artwork; the rest is tokens.
    private enum Lights {
        /// Lights across the pane.
        static let count = 7

        /// How far a light reaches, in lights: the ported halo's width to its
        /// height, so it reaches past its neighbours and the ones after them.
        static let carry = Double(GlassTokens.Size.chatGlowHaloAspect)

        /// The lights that reach the pane: the ones across it and those past
        /// each side whose light still falls on it.
        static let row: ClosedRange<Int> = {
            let past = Int(carry.rounded(.up)) - 1
            return -past...(count - 1 + past)
        }()

        /// The ported blur, whole: the lights are meant to run together.
        static let blur = GlassTokens.Size.chatGlowBlur

        /// How much of the lights the arch lets through, from its middle to
        /// its rim: all of it as far as the halo's mid stop, then less,
        /// easing down to none at the rim. Only the strength counts.
        static let arch: Gradient = {
            let ink = GlassTokens.Color.chatGlowBody.color
            let rim = Double(GlassTokens.Size.chatGlowClearStop)
            let start = Double(GlassTokens.Size.chatGlowHaloMidStop) * rim
            let fade = (0...archSteps).map { step -> Gradient.Stop in
                let part = Double(step) / Double(archSteps)
                return .init(color: ink.opacity(1 - eased(part)), location: start + (rim - start) * part)
            }
            return Gradient(stops: [.init(color: ink, location: 0)] + fade)
        }()

        /// How finely the arch's fade is drawn.
        private static let archSteps = 12

        /// The hues a light passes between: the kit's three blues.
        static let hues: [GlassRGBA] = [
            GlassTokens.Color.chatGlowShade,
            GlassTokens.Color.chatGlowBody,
            GlassTokens.Color.chatGlowLight,
        ]

        enum Part: CaseIterable {
            case pool, core

            /// How high the layer rises, as a share of a light's rise.
            var rise: Double {
                switch self {
                case .pool: 1
                case .core: Double(GlassTokens.Size.chatGlowHaloAspect / GlassTokens.Size.chatGlowCoreAspect)
                }
            }

            func stops(in color: Color) -> [Gradient.Stop] {
                switch self {
                case .pool:
                    [
                        .init(color: color.opacity(GlassTokens.Opacity.chatGlowHaloCenter), location: 0),
                        .init(
                            color: color.opacity(GlassTokens.Opacity.chatGlowHaloMid),
                            location: GlassTokens.Size.chatGlowHaloMidStop),
                        .init(color: color.opacity(0), location: GlassTokens.Size.chatGlowClearStop),
                    ]
                case .core:
                    [
                        .init(color: color, location: 0),
                        .init(color: color.opacity(0), location: GlassTokens.Size.chatGlowClearStop),
                    ]
                }
            }

            /// The layer's strength at `far` along its reach (0 at the
            /// light's middle, 1 where it is clear), as a share of its
            /// strength at the middle: the same fall-off as `stops`.
            private func strength(at far: Double) -> Double {
                let clear = Double(GlassTokens.Size.chatGlowClearStop)
                let place = min(far, 1) * clear
                switch self {
                case .pool:
                    let middle = GlassTokens.Opacity.chatGlowHaloCenter
                    let mid = GlassTokens.Opacity.chatGlowHaloMid
                    let midStop = Double(GlassTokens.Size.chatGlowHaloMidStop)
                    let strength = place <= midStop
                        ? middle + (mid - middle) * place / midStop
                        : mid * (clear - place) / (clear - midStop)
                    return strength / middle
                case .core:
                    return 1 - place / clear
                }
            }

            /// How many times a light's own strength falls on its middle
            /// when every light is at one level. Each light is drawn that
            /// much fainter, so the glow is as strong along the base as one
            /// light alone was.
            var overlap: Double {
                Lights.row.reduce(0) { sum, index in
                    sum + strength(at: abs(Double(index - Lights.count / 2)) / Lights.carry)
                }
            }
        }

        /// A light is at its dimmest (the glow's middle strength) or at
        /// full, or on its way: each beat it stays or changes.
        static func level(of light: Int, at time: TimeInterval) -> Double {
            let dimmest = GlassTokens.Opacity.chatGlowHaloMid
            let way = way(light, stream: 0, at: time, pace: GlassTokens.Motion.chatGlowDim)
            let from = way.from.rounded()
            let to = way.to.rounded()
            return dimmest + (1 - dimmest) * (from + (to - from) * way.along)
        }

        /// A light's hue: on its way from one of the three blues to another.
        static func color(of light: Int, at time: TimeInterval) -> Color {
            let way = way(light, stream: 1, at: time, pace: GlassTokens.Motion.chatGlowHue)
            return mix(hue(way.from), hue(way.to), way.along)
        }

        /// The hue a pick from 0 to 1 lands on: each as likely as the next.
        private static func hue(_ pick: Double) -> GlassRGBA {
            hues[min(Int(pick * Double(hues.count)), hues.count - 1)]
        }

        private static func mix(_ from: GlassRGBA, _ to: GlassRGBA, _ part: Double) -> Color {
            Color(
                .sRGB,
                red: from.red + (to.red - from.red) * part,
                green: from.green + (to.green - from.green) * part,
                blue: from.blue + (to.blue - from.blue) * part)
        }

        /// Where a light is on its way: every `pace` it sets out from one
        /// random pick for the next and eases along; each light keeps its
        /// own beat.
        private static func way(
            _ light: Int, stream: Int, at time: TimeInterval, pace: TimeInterval
        ) -> (from: Double, to: Double, along: Double) {
            let beats = time / pace + pick(light, stream, .min)
            let beat = beats.rounded(.down)
            return (
                from: pick(light, stream, Int(beat)),
                to: pick(light, stream, Int(beat) + 1),
                along: eased(beats - beat))
        }

        private static func eased(_ part: Double) -> Double {
            part * part * (3 - 2 * part)
        }

        /// A hash to 0...1: the same for the same inputs, so the lights need
        /// no stored state.
        private static func pick(_ light: Int, _ stream: Int, _ beat: Int) -> Double {
            var bits = UInt64(bitPattern: Int64(beat)) &* 0x9E37_79B9_7F4A_7C15
            bits ^= UInt64(bitPattern: Int64(light &+ 1)) &* 0xBF58_476D_1CE4_E5B9
            bits ^= UInt64(bitPattern: Int64(stream &+ 1)) &* 0x94D0_49BB_1331_11EB
            bits ^= bits >> 30
            bits &*= 0xBF58_476D_1CE4_E5B9
            bits ^= bits >> 27
            bits &*= 0x94D0_49BB_1331_11EB
            bits ^= bits >> 31
            return Double(bits >> 11) / Double(1 << 53)
        }
    }
}
