//! The tray icon's states: the Mac's menu-bar item, drawn for a
//! `StatusNotifierItem`.
//!
//! A port of `GlassMenuBarStrip` (`macos/Sources/TCDesign/Components/MenuBarPanel.swift`)
//! and the parts of `MenuPanelStatus` and `NudgeSurface.mark` that decide
//! what it draws (`Views/Monitor/MenuBarGlassPanel.swift`,
//! `TCShellCore/NudgeSurface.swift`): the NEAR AI N in the logo kit's single
//! ink, the decisions-owed badge cut out of that ink (99+ past 99), the news
//! dot while the badge's slot is empty on a live strip, and the halo around
//! a drawn badge while some of the decisions owed are idle sessions. The dot
//! and halo are the core's: it lights `status.nudge.mark` only after its own
//! mute (`menu_bar_mark_enabled`), cooldowns and news window, so this module
//! never decides to light one, only whether a lit one has its slot.
//!
//! Not drawn here: the 24-hour bars (the Mac leaves them out until traces
//! fall on at least 3 of the last 7 days, and nothing on Linux reads the
//! columns yet) and the attention capsule, which the owner's decision for the tray
//! does not name. The condition still keeps the dot off whenever the Mac
//! would draw that capsule in the slot.
//!
//! ## Layout
//!
//! Every length is in the Mac's points on its 22-point item, scaled to the
//! pixmap. The Mac's item is a row: the 14-point mark, then the slot. A
//! tray icon is a square cell, so the mark keeps its 14 points centred in a
//! 22-point square and the slot moves onto its corners, touching the
//! cell's edges: the badge on the bottom-right one, and the news dot on the
//! top-right one, level with the mark's top as the Mac draws it. The Mac pads the item by
//! the halo's reach so its halo is never clipped; in a 22-point square
//! that padding would push the badge over the middle of the N, so here the
//! badge stays on the corner and the cell's edge cuts the halo on its two
//! outer sides. The mark is cut away under the slot with the Mac's
//! `markOnlyGap` (2) to spare, as the Mac's badge clears the mark rather
//! than touching it, and past the halo's outer edge while a halo is drawn. The
//! badge's figure is a hand-drawn pixel face
//! (no font is guaranteed in a tray host), cut out of the badge as the Mac
//! cuts its figure out.

use gtk::cairo;

use crate::model::{Nudge, NudgeMarkText};
use crate::ui::mark::{self, Scheme};

/// What the strip can say about the data behind it
/// (`GlassMenuBarStrip.Condition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Live,
    Paused,
    Attention,
    Unavailable,
    Loading,
}

/// The re-engagement mark (`GlassMenuBarStrip.Mark`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    /// Something new to look at: a small solid dot, level with the mark's
    /// top. The Mac's hollow ring in the badge's slot read as a badge that
    /// had lost its figure (owner, 2026-12-01).
    News,
    /// Some decisions owed are idle sessions: a halo around the badge.
    Ready,
}

/// Everything the icon draws. Equal inputs draw the same pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub condition: Condition,
    pub badge: Option<u64>,
    pub mark: Mark,
}

impl Strip {
    /// Before the first status reply: nothing known yet.
    pub const LOADING: Strip = Strip {
        condition: Condition::Loading,
        badge: None,
        mark: Mark::None,
    };
}

/// The item's height, and the side of the square the tray draws in.
pub const HEIGHT: f64 = 22.0;
/// The mark's side.
pub const MARK_SIZE: f64 = 14.0;
/// The badge's height and least width, its figure's size and inset.
pub const BADGE_SIZE: f64 = 11.0;
pub const BADGE_GLYPH: f64 = 7.0;
pub const BADGE_INSET: f64 = 2.5;
/// The halo: inset past the badge's edge, line width, and so its reach.
pub const HALO_INSET: f64 = 2.5;
pub const HALO_LINE: f64 = 2.0;
pub const HALO_REACH: f64 = HALO_INSET + HALO_LINE / 2.0;
/// The news dot's diameter (`newsDot`).
pub const DOT_SIZE: f64 = 6.0;
/// How far the slot clears the mark (`markOnlyGap`).
pub const MARK_GAP: f64 = 2.0;
/// The badge figure's pixel face: cells across and down for one character,
/// and the cell gap between characters. Five cells down is the cap height
/// of the Mac's 7-point bold figure.
pub const FACE_COLUMNS: usize = 3;
pub const FACE_ROWS: usize = 5;

/// The pixel sizes handed to the host. It picks the nearest.
pub const PIXMAP_SIZES: [i32; 7] = [16, 22, 24, 32, 44, 48, 64];

/// `MenuPanelStatus.condition`: never live unless everything is.
pub fn condition(
    decisions_owed: Option<u64>,
    unhealthy: bool,
    paused: bool,
    available: bool,
    stale: bool,
    status_answered: bool,
) -> Condition {
    if !available || stale {
        return Condition::Unavailable;
    }
    if unhealthy {
        return Condition::Attention;
    }
    if !status_answered {
        return Condition::Loading;
    }
    if decisions_owed.is_none() {
        return Condition::Attention;
    }
    if paused {
        Condition::Paused
    } else {
        Condition::Live
    }
}

/// `MenuPanelStatus.badge`: decisions owed when there are any.
pub fn badge(decisions_owed: Option<u64>) -> Option<u64> {
    decisions_owed.filter(|n| *n > 0)
}

/// `NudgeSurface.mark`: only `news` and `ready`, and neither while the icon
/// cannot vouch for what it shows.
pub fn lit_mark(nudge: Option<&Nudge>, available: bool) -> Mark {
    if !available {
        return Mark::None;
    }
    match nudge.and_then(|n| n.mark.as_deref()) {
        Some("news") => Mark::News,
        Some("ready") => Mark::Ready,
        _ => Mark::None,
    }
}

/// `GlassMenuBarStrip.shownBadge`: none while unavailable or loading.
pub fn shown_badge(badge: Option<u64>, condition: Condition) -> Option<u64> {
    if matches!(condition, Condition::Unavailable | Condition::Loading) {
        return None;
    }
    badge.filter(|n| *n > 0)
}

/// `GlassMenuBarStrip.shownMark`: the dot only with no badge on a live
/// strip, the halo only around a badge that is drawn.
pub fn shown_mark(mark: Mark, badge: Option<u64>, condition: Condition) -> Mark {
    let badge_shown = shown_badge(badge, condition).is_some();
    match mark {
        Mark::News if !badge_shown && condition == Condition::Live => Mark::News,
        Mark::Ready if badge_shown => Mark::Ready,
        _ => Mark::None,
    }
}

/// `GlassMenuBarStrip.badgeText`: two digits at most, 99+ past them.
pub fn badge_text(badge: u64) -> String {
    if badge > 99 {
        "99+".to_string()
    } else {
        badge.to_string()
    }
}

/// `MenuPanelStatus.markWords`: the core's words for the mark the icon
/// draws, or none while it draws none.
pub fn mark_words(
    nudge: Option<&Nudge>,
    available: bool,
    badge: Option<u64>,
    condition: Condition,
) -> Option<&NudgeMarkText> {
    let lit = lit_mark(nudge, available);
    if shown_mark(lit, badge, condition) == Mark::None {
        return None;
    }
    nudge?.mark_text.as_ref()
}

/// The pixel face of one badge character, rows top to bottom, a set bit
/// per filled cell from the left.
fn face(c: char) -> Option<[u8; FACE_ROWS]> {
    Some(match c {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        _ => return None,
    })
}

/// The figure's width in cells: three per character, one between them.
fn face_width(text: &str) -> usize {
    let n = text.chars().count();
    if n == 0 {
        0
    } else {
        n * FACE_COLUMNS + (n - 1)
    }
}

/// The badge's width for `text`: the figure and its inset on each side,
/// never narrower than it is tall.
pub fn badge_width(text: &str, cell: f64) -> f64 {
    (face_width(text) as f64 * cell + 2.0 * BADGE_INSET).max(BADGE_SIZE)
}

/// The slot's geometry, in points: the badge's rectangle (x, y, w, h), and
/// for the news dot its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub badge: Option<(f64, f64, f64, f64)>,
    pub halo: bool,
    pub dot: Option<(f64, f64)>,
}

/// Where the slot's contents sit for `strip`, with a figure cell of `cell`
/// points: the badge on the square's bottom-right corner, or the news dot
/// on its top-right one, level with the mark's top. A halo is drawn at its
/// own inset around the badge and the cell's edge cuts it on the two outer
/// sides.
pub fn slot(strip: &Strip, cell: f64) -> Slot {
    let shown = shown_mark(strip.mark, strip.badge, strip.condition);
    if let Some(n) = shown_badge(strip.badge, strip.condition) {
        let w = badge_width(&badge_text(n), cell);
        return Slot {
            badge: Some((HEIGHT - w, HEIGHT - BADGE_SIZE, w, BADGE_SIZE)),
            halo: shown == Mark::Ready,
            dot: None,
        };
    }
    if shown == Mark::News {
        let radius = DOT_SIZE / 2.0;
        return Slot {
            badge: None,
            halo: false,
            dot: Some((HEIGHT - radius, (HEIGHT - MARK_SIZE) / 2.0 + radius)),
        };
    }
    Slot {
        badge: None,
        halo: false,
        dot: None,
    }
}

fn capsule(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    let r = (h / 2.0).min(w / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, FRAC_PI_2);
    cr.arc(x + r, y + r, r, FRAC_PI_2, PI + FRAC_PI_2);
    cr.close_path();
}

/// The accent the news dot and halo are drawn in: `purpleText`, as the flat
/// theme resolves it.
pub fn accent(scheme: Scheme) -> &'static str {
    use crate::ui::style::brand_tokens::map;
    match scheme {
        Scheme::Light => map::light::PURPLE_TEXT.0,
        Scheme::Dark => map::dark::PURPLE_TEXT.0,
    }
}

/// Draws `strip` into a square `px` pixels across.
pub fn draw(cr: &cairo::Context, strip: &Strip, scheme: Scheme, px: f64) {
    draw_at(cr, strip, scheme, px, None);
}

/// [`draw`], `burst` seconds into a credit arrival's celebration
/// (`GlassMenuBarStrip.creditBurst`), or at rest for `None`.
pub fn draw_at(cr: &cairo::Context, strip: &Strip, scheme: Scheme, px: f64, burst: Option<f64>) {
    draw_mark(cr, scheme, px, burst);
    draw_slot(cr, strip, scheme, px);
}

/// `t` when it falls inside a celebration, the only time the mark moves.
fn celebrating(burst: Option<f64>) -> Option<f64> {
    burst.filter(|t| (0.0..credit::DURATION_SECONDS).contains(t))
}

/// The mark alone, at rest or `burst` seconds into a celebration: the one
/// part of the strip that moves.
fn draw_mark(cr: &cairo::Context, scheme: Scheme, px: f64, burst: Option<f64>) {
    let unit = px / HEIGHT;
    let ink = mark::ink(scheme);
    let _ = cr.save();
    cr.scale(unit, unit);
    let inset = (HEIGHT - MARK_SIZE) / 2.0;
    match celebrating(burst) {
        // The Mac's strip without its graph is the mark's own 14-point
        // canvas; here that is the mark's column of the square.
        Some(t) => {
            let _ = cr.save();
            cr.translate(inset, 0.0);
            credit::draw(cr, t, MARK_SIZE, HEIGHT, MARK_SIZE, ink);
            let _ = cr.restore();
        }
        None => {
            mark::set_source(cr, ink);
            mark::fill_n(cr, (inset, inset), MARK_SIZE);
        }
    }
    let _ = cr.restore();
}

/// The slot over the mark: the mark cleared under it with the gap to
/// spare, then the badge or news dot. It does not move with the mark.
fn draw_slot(cr: &cairo::Context, strip: &Strip, scheme: Scheme, px: f64) {
    cr.set_operator(cairo::Operator::DestOut);
    cut_slot(cr, strip, px);
    cr.set_operator(cairo::Operator::Over);
    draw_slot_figure(cr, strip, scheme, px);
}

/// Fills where the mark is cleared under the slot, in whatever operator
/// `cr` holds.
fn cut_slot(cr: &cairo::Context, strip: &Strip, px: f64) {
    let unit = px / HEIGHT;
    let cell_px = unit.round().max(1.0);
    let cell = cell_px / unit;
    let slot = slot(strip, cell);
    let _ = cr.save();
    cr.scale(unit, unit);
    cr.set_source_rgb(0.0, 0.0, 0.0);
    if let Some((x, y, w, h)) = slot.badge {
        // The gap past the badge, and past the halo's outer edge while one
        // rings it: the Mac's `markOnlyGap + haloReach`.
        let out = if slot.halo {
            MARK_GAP + HALO_REACH
        } else {
            MARK_GAP
        };
        capsule(cr, x - out, y - out, w + 2.0 * out, h + 2.0 * out);
        let _ = cr.fill();
    }
    if let Some((cx, cy)) = slot.dot {
        cr.arc(
            cx,
            cy,
            DOT_SIZE / 2.0 + MARK_GAP,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = cr.fill();
    }
    let _ = cr.restore();
}

/// The badge with its figure cut out, its halo, or the news dot: what the
/// slot draws on the cleared ground.
fn draw_slot_figure(cr: &cairo::Context, strip: &Strip, scheme: Scheme, px: f64) {
    let unit = px / HEIGHT;
    // The figure's cell: one point, snapped to whole pixels so the face is
    // crisp at every size the host asks for.
    let cell_px = unit.round().max(1.0);
    let cell = cell_px / unit;
    let slot = slot(strip, cell);
    let ink = mark::ink(scheme);
    let _ = cr.save();
    cr.scale(unit, unit);
    if let Some((x, y, w, h)) = slot.badge {
        mark::set_source(cr, ink);
        capsule(cr, x, y, w, h);
        let _ = cr.fill();
        // The figure, cut out so whatever is behind the icon shows through.
        let n = shown_badge(strip.badge, strip.condition).unwrap_or(0);
        let text = badge_text(n);
        let fw = face_width(&text) as f64 * cell;
        // Whole pixels, so every cell lands on the device grid.
        let left = ((x + (w - fw) / 2.0) * unit).round() / unit;
        let top = ((y + (h - FACE_ROWS as f64 * cell) / 2.0) * unit).round() / unit;
        cr.set_operator(cairo::Operator::DestOut);
        cr.set_source_rgb(0.0, 0.0, 0.0);
        for (i, c) in text.chars().enumerate() {
            let Some(rows) = face(c) else { continue };
            let cx = left + (i * (FACE_COLUMNS + 1)) as f64 * cell;
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..FACE_COLUMNS {
                    if bits & (1 << (FACE_COLUMNS - 1 - col)) != 0 {
                        cr.rectangle(cx + col as f64 * cell, top + row as f64 * cell, cell, cell);
                    }
                }
            }
        }
        let _ = cr.fill();
        cr.set_operator(cairo::Operator::Over);
        if slot.halo {
            mark::set_source(cr, accent(scheme));
            cr.set_line_width(HALO_LINE);
            capsule(
                cr,
                x - HALO_INSET,
                y - HALO_INSET,
                w + 2.0 * HALO_INSET,
                h + 2.0 * HALO_INSET,
            );
            let _ = cr.stroke();
        }
    }
    if let Some((cx, cy)) = slot.dot {
        mark::set_source(cr, accent(scheme));
        cr.arc(cx, cy, DOT_SIZE / 2.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    }
    let _ = cr.restore();
}

/// `strip` as one `StatusNotifierItem` pixmap `px` pixels square: ARGB32
/// in network byte order, not premultiplied, as the protocol carries it.
pub fn pixmap(strip: &Strip, scheme: Scheme, px: i32) -> Option<(i32, i32, Vec<u8>)> {
    pixmap_at(strip, scheme, px, None)
}

/// [`pixmap`], `burst` seconds into a credit arrival's celebration.
pub fn pixmap_at(
    strip: &Strip,
    scheme: Scheme,
    px: i32,
    burst: Option<f64>,
) -> Option<(i32, i32, Vec<u8>)> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, px, px).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        match celebrating(burst) {
            // A celebration's frame: only the mark is drawn anew; the slot
            // over it comes from the layers drawn once for this strip.
            Some(_) => {
                draw_mark(&cr, scheme, f64::from(px), burst);
                base::compose(&cr, strip, scheme, px)?;
            }
            None => draw_at(&cr, strip, scheme, f64::from(px), None),
        }
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let mut out = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px as usize {
        for x in 0..px as usize {
            let i = y * stride + x * 4;
            let word = u32::from_ne_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            out.extend_from_slice(&unpremultiply(word).to_be_bytes());
        }
    }
    Some((px, px, out))
}

/// The strip's parts a celebration does not move, drawn once per strip,
/// scheme and size and kept on this thread: the 41 frames of a burst then
/// draw only the mark.
mod base {
    use std::cell::RefCell;

    use gtk::cairo;

    use super::{Scheme, Strip};

    /// Where the mark is cleared (alpha is how much), and what the slot
    /// draws on the cleared ground.
    struct Layers {
        px: i32,
        cut: cairo::ImageSurface,
        figure: cairo::ImageSurface,
    }

    thread_local! {
        static KEPT: RefCell<Option<(Strip, Scheme, Vec<Layers>)>> = const { RefCell::new(None) };
        static DRAWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// How many times the layers have been drawn on this thread.
    #[cfg(test)]
    pub fn drawn() -> usize {
        DRAWN.with(std::cell::Cell::get)
    }

    fn layers(strip: &Strip, scheme: Scheme, px: i32) -> Option<Layers> {
        let size = f64::from(px);
        let cut = cairo::ImageSurface::create(cairo::Format::ARgb32, px, px).ok()?;
        {
            let cr = cairo::Context::new(&cut).ok()?;
            super::cut_slot(&cr, strip, size);
        }
        let figure = cairo::ImageSurface::create(cairo::Format::ARgb32, px, px).ok()?;
        {
            let cr = cairo::Context::new(&figure).ok()?;
            super::draw_slot_figure(&cr, strip, scheme, size);
        }
        DRAWN.with(|n| n.set(n.get() + 1));
        Some(Layers { px, cut, figure })
    }

    /// Lays the slot over the mark `cr` has drawn: clears the mark under
    /// it, then draws the badge or news dot.
    pub fn compose(cr: &cairo::Context, strip: &Strip, scheme: Scheme, px: i32) -> Option<()> {
        KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            if !matches!(&*kept, Some((s, sc, _)) if s == strip && *sc == scheme) {
                *kept = Some((*strip, scheme, Vec::new()));
            }
            let (_, _, all) = kept.as_mut()?;
            if !all.iter().any(|layers| layers.px == px) {
                all.push(layers(strip, scheme, px)?);
            }
            let layers = all.iter().find(|layers| layers.px == px)?;
            cr.set_operator(cairo::Operator::DestOut);
            cr.set_source_surface(&layers.cut, 0.0, 0.0).ok()?;
            cr.paint().ok()?;
            cr.set_operator(cairo::Operator::Over);
            cr.set_source_surface(&layers.figure, 0.0, 0.0).ok()?;
            cr.paint().ok()?;
            Some(())
        })
    }
}

/// Cairo's premultiplied ARGB word as a straight-alpha one.
fn unpremultiply(word: u32) -> u32 {
    let a = word >> 24;
    if a == 0 {
        return 0;
    }
    let channel = |shift: u32| {
        let c = (word >> shift) & 0xFF;
        ((c * 255 + a / 2) / a).min(255)
    };
    (a << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Every size the host may pick from.
pub fn pixmaps(strip: &Strip, scheme: Scheme) -> Vec<(i32, i32, Vec<u8>)> {
    pixmaps_at(strip, scheme, None)
}

/// [`pixmaps`], `burst` seconds into a credit arrival's celebration.
pub fn pixmaps_at(strip: &Strip, scheme: Scheme, burst: Option<f64>) -> Vec<(i32, i32, Vec<u8>)> {
    PIXMAP_SIZES
        .iter()
        .filter_map(|px| pixmap_at(strip, scheme, *px, burst))
        .collect()
}

/// The credit arrival's gleam, hop and mini coins on the mark
/// (`GlassMenuBarStrip` "Credit arrival burst", #2197).
pub mod credit {
    use std::f64::consts::{PI, TAU};

    use gtk::cairo;

    use crate::ui::hero_art::Rgb;
    use crate::ui::hero_art::coins::{
        Coin, DURATION, FLASH_DURATION, GOLD, GOLD_LIGHT, SPARK, draw_coin, opacity,
    };
    use crate::ui::mark;

    pub const COIN_COUNT: usize = 10;
    pub const DRAG: f64 = 3.8;
    pub const GRAVITY: f64 = 10.0;
    pub const HOP_DURATION: f64 = 0.35;
    pub const HOP_PEAK: f64 = 2.0;
    /// `GlassCoinBurst.duration`: past it the strip is at rest.
    pub const DURATION_SECONDS: f64 = DURATION;

    /// `stripCoins`: fanned mostly rightward across the strip
    /// (-0.44 pi .. +0.44 pi), a little jitter each, on the burst's noise.
    pub fn coins() -> Vec<Coin> {
        use crate::ui::hero_art::coins::noise;
        (0..COIN_COUNT)
            .map(|index| {
                let slot = index as f64 / (COIN_COUNT - 1).max(1) as f64 - 0.5;
                Coin {
                    angle: slot * 0.88 * PI + (noise(index, 21.0) - 0.5) * 0.14,
                    speed: 44.0 + noise(index, 22.0) * 58.0,
                    diameter: 2.4 + noise(index, 23.0) * 1.2,
                    spin: 1.8 + noise(index, 24.0) * 2.0,
                    phase: noise(index, 25.0),
                    tilt: (noise(index, 26.0) - 0.5) * 1.0,
                    delay: noise(index, 27.0) * 0.08,
                }
            })
            .collect()
    }

    /// `creditGleam(at:)`: how strongly the mark gleams gold.
    pub fn gleam(t: f64) -> f64 {
        if !(0.0..DURATION).contains(&t) {
            return 0.0;
        }
        let (rise, hold_until) = (0.15, 0.7);
        if t < rise {
            return t / rise;
        }
        if t < hold_until {
            return 1.0;
        }
        (1.0 - (t - hold_until) / (DURATION - hold_until)).max(0.0)
    }

    /// `markHop(at:)`: the mark's rise, negative upward; none at the
    /// reduced-motion moment (0.45 s).
    pub fn hop(t: f64) -> f64 {
        if t <= 0.0 || t >= HOP_DURATION {
            return 0.0;
        }
        -HOP_PEAK * (PI * t / HOP_DURATION).sin()
    }

    /// `stripCoinOffset(_:at:)`: a coin's place from the mark's centre.
    pub fn offset(coin: &Coin, t: f64) -> (f64, f64) {
        let flown = (t - coin.delay).max(0.0);
        let reach = coin.speed * (1.0 - (-DRAG * flown).exp()) / DRAG;
        let fall = 0.5 * GRAVITY * flown * flown;
        (
            coin.angle.cos() * reach,
            coin.angle.sin() * reach * 0.45 + fall,
        )
    }

    /// `stripCoinOffset(_:at:sideways:)`: the same, with its reach to the
    /// right, the side the canvas's edge cuts off, shortened by `sideways`,
    /// and only that.
    pub fn offset_within(coin: &Coin, t: f64, sideways: f64) -> (f64, f64) {
        let (dx, dy) = offset(coin, t);
        (if dx > 0.0 { dx * sideways } else { dx }, dy)
    }

    /// `stripSideways(width:)`: how much of its reach a coin flies to the
    /// right in a canvas `width` wide whose mark is `mark` wide, so that no
    /// coin passes the edge. The tray's canvas is the mark alone, so the
    /// burst shrinks to it rather than losing the coins that would pass it.
    pub fn sideways(width: f64, mark: f64) -> f64 {
        let coins = coins();
        let farthest = coins.iter().map(|c| c.speed).fold(0.0, f64::max) / DRAG;
        let widest = coins.iter().map(|c| c.diameter).fold(0.0, f64::max);
        // The canvas draws a coin only 1pt inside its edge.
        let room = width - 1.0 - mark / 2.0;
        ((room - widest) / farthest).clamp(0.0, 1.0)
    }

    /// The mark's canvas `t` seconds in, `width` by `height` points with
    /// the mark at `(0, (height - mark) / 2)`, drawn as the Mac's Canvas
    /// draws it: the flash, the mark in `ink` lifted by the hop, the gold
    /// over it, then the coins and their sparks. Nothing leaves the canvas.
    pub fn draw(cr: &cairo::Context, t: f64, width: f64, height: f64, mark: f64, ink: &str) {
        let _ = cr.save();
        cr.rectangle(0.0, 0.0, width, height);
        cr.clip();
        let centre = (mark / 2.0, height / 2.0);
        if t < FLASH_DURATION {
            let f = t / FLASH_DURATION;
            let left = 1.0 - f;
            let radius = (height / 2.0) * (0.45 + 0.55 * f);
            let glow =
                cairo::RadialGradient::new(centre.0, centre.1, 0.0, centre.0, centre.1, radius);
            let (light, gold) = (Rgb::hex(GOLD_LIGHT), Rgb::hex(GOLD));
            glow.add_color_stop_rgba(0.0, light.0, light.1, light.2, 0.85 * left);
            glow.add_color_stop_rgba(0.5, gold.0, gold.1, gold.2, 0.35 * left);
            glow.add_color_stop_rgba(1.0, gold.0, gold.1, gold.2, 0.0);
            let _ = cr.set_source(&glow);
            cr.arc(centre.0, centre.1, radius, 0.0, TAU);
            let _ = cr.fill();
        }
        let origin = (0.0, (height - mark) / 2.0 + hop(t));
        mark::set_source(cr, ink);
        mark::fill_n(cr, origin, mark);
        let shine = gleam(t);
        if shine > 0.0 {
            Rgb::hex(GOLD).source(cr, shine);
            mark::fill_n(cr, origin, mark);
        }
        if t < 0.3 {
            Rgb::hex(GOLD_LIGHT).source(cr, (1.0 - t / 0.3) * 0.55);
            mark::fill_n(cr, origin, mark);
        }
        cr.push_group();
        let spark = Rgb::hex(SPARK);
        let sideways = sideways(width, mark);
        for coin in coins() {
            let flown = t - coin.delay;
            if flown <= 0.0 {
                continue;
            }
            let (dx, dy) = offset_within(&coin, t, sideways);
            let point = (centre.0 + dx, centre.1 + dy);
            // Side to side the reach already fits the canvas; this drops
            // only a coin that has fallen or risen past the bar's height.
            if point.0 < 1.0 || point.0 > width - 1.0 || point.1 < 1.0 || point.1 > height - 1.0 {
                continue;
            }
            if flown < 0.45 {
                let (bx, by) = offset_within(&coin, (t - 0.04).max(0.0), sideways);
                let dot = coin.diameter * 0.38;
                spark.source(cr, 0.75 * (1.0 - flown / 0.45));
                cr.arc(centre.0 + bx, centre.1 + by, dot / 2.0, 0.0, TAU);
                let _ = cr.fill();
            }
            draw_coin(cr, &coin, point, coin.phase + coin.spin * flown);
        }
        let _ = cr.pop_group_to_source();
        let _ = cr.paint_with_alpha(opacity(t));
        let _ = cr.restore();
    }
}

#[cfg(test)]
#[path = "tray_icon_tests.rs"]
mod tests;
