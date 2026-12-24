//! Surfaces: shapes computed per pixel around a center, with no memory.
//! Everything here is `fmath` and plain arithmetic, so a frame of surfaces
//! alone has the same bytes on every target.

use super::blend::{self, Blender, Pixel};
use super::{on_target, tile_bounds, Renderer, Viewport};
use crate::fmath::{cos_turns, least, most, sin_turns, turns};
use crate::schema::BlendMode;
use crate::surface::{Figure, SurfaceShape, MAX_SURFACE_SYMMETRY};

/// The least half-width of a ring's line, in device pixels.
const LINE_FLOOR: f32 = 1.25;
/// The least width of a finer line, in device pixels.
const HAIRLINE: f32 = 0.8;
/// How far light spills outside a ring's line, as a fraction of `thickness`.
const HALO: f32 = 0.45;
/// Under half a level, so a pixel this faint rounds to no change.
const INVISIBLE: f32 = 1.0 / 512.0;

/// 1 at 0, easing to exactly 0 at 1, so a ring has an edge to clip to.
#[inline(always)]
fn bump(q: f32) -> f32 {
    let k = most(1.0 - q * q, 0.0);
    k * k
}

/// A glowing line: 1 on it, falling off over `width`.
#[inline(always)]
fn line(d: f32, width: f32) -> f32 {
    let q = d / width;
    let k = 1.0 / (1.0 + q * q);
    k * k
}

/// 0 at `lo`, 1 at `hi`, easing at both. `lo` may be the larger.
#[inline(always)]
fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `x` less the nearest whole number, -0.5..=0.5.
#[inline(always)]
fn fold(x: f32) -> f32 {
    x - (x + 0.5).floor()
}

/// A shape, sized in device pixels.
trait Shade {
    /// Nothing is drawn beyond the first radius, or within the second.
    fn reach(&self) -> (f32, f32);
    /// Brightness, 0..=1, and how far the color is from primary to
    /// secondary, at offsets from the center along a row.
    fn shade(&self, dx: &Batch, dy: f32) -> (Batch, Batch);
}

/// Neighboring pixels, shaded together so the compiler can use vector
/// instructions where the target has them.
type Batch = [f32; 16];

/// `f` of each index.
#[inline(always)]
fn batch(f: impl Fn(usize) -> f32) -> Batch {
    let mut out = [0.0; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = f(i);
    }
    out
}

impl Renderer {
    /// Draws `figure` over what the frame already holds. A no-op until a
    /// viewport is set.
    pub(crate) fn draw_figure(&mut self, figure: &Figure, mode: BlendMode) {
        let Some(vp) = self.viewport else { return };
        match figure.shape {
            SurfaceShape::Ring => self.draw_shade(&Ring::new(figure, vp.scale), figure, mode, vp),
            SurfaceShape::Seal => self.draw_shade(&Seal::new(figure, vp.scale), figure, mode, vp),
            SurfaceShape::Petals => self.draw_shade(&Petals::new(figure, vp.scale), figure, mode, vp),
        }
    }

    fn draw_shade(&mut self, shade: &impl Shade, figure: &Figure, mode: BlendMode, vp: Viewport) {
        let reach = shade.reach().0 + 1.0;
        let Some(area) = tile_bounds(&vp, figure.cx * vp.scale, figure.cy * vp.scale, reach) else { return };
        on_target!(self, area, pixels => blend::dispatch_blend!(mode, B => rows::<B, _>(pixels, vp, shade, figure)));
    }
}

fn rows<B: Blender, P: Pixel>(pixels: &mut [P], vp: Viewport, shade: &impl Shade, figure: &Figure) {
    let (cx, cy) = (figure.cx * vp.scale, figure.cy * vp.scale);
    let (outer, inner) = shade.reach();
    let width = vp.width as usize;
    let y0 = (cy - outer).floor().max(0.0) as usize;
    let y1 = (cy + outer).ceil().clamp(0.0, vp.height as f32) as usize;
    let clip = |x: f32| x.clamp(0.0, vp.width as f32) as usize;
    for y in y0..y1 {
        let dy = y as f32 + 0.5 - cy;
        // Half-widths of the outer and inner circles on this row. Between
        // the inner ones there is nothing to draw.
        let reach = (outer * outer - dy * dy).max(0.0).sqrt();
        let hole = (inner * inner - dy * dy).max(0.0).sqrt();
        let (left, right) = (clip((cx - reach).floor()), clip((cx + reach).ceil()));
        let (hole_left, hole_right) = (clip((cx - hole).ceil()).max(left), clip((cx + hole).floor()).min(right));
        let row = &mut pixels[y * width..][..width];
        if hole_left < hole_right {
            span::<B, P>(&mut row[left..hole_left], left as f32 + 0.5 - cx, dy, shade, figure);
            span::<B, P>(&mut row[hole_right..right], hole_right as f32 + 0.5 - cx, dy, shade, figure);
        } else if left < right {
            span::<B, P>(&mut row[left..right], left as f32 + 0.5 - cx, dy, shade, figure);
        }
    }
}

/// Its own function so one long loop nest is not compiled as a whole.
#[inline(never)]
fn span<B: Blender, P: Pixel>(row: &mut [P], dx0: f32, dy: f32, shade: &impl Shade, figure: &Figure) {
    let (primary, secondary) = (figure.primary, figure.secondary);
    for (n, pixels) in row.chunks_mut(16).enumerate() {
        // Whole numbers from the first pixel, so a pixel has the same offset
        // whichever batch it is in.
        let (light, hot) = shade.shade(&batch(|i| dx0 + (n * 16 + i) as f32), dy);
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let k = light[i] * figure.alpha;
            if k < INVISIBLE {
                continue;
            }
            let mix = |c: usize| (primary[c] + (secondary[c] - primary[c]) * hot[i]) * k;
            P::composite::<B>([mix(0), mix(1), mix(2), k], pixel);
        }
    }
}

/// A bright line with a glow trailing inward.
struct Ring {
    radius: f32,
    tail: f32,
    line: f32,
    halo: f32,
    turn: f32,
    lobes: f32,
}

impl Ring {
    fn new(figure: &Figure, scale: f32) -> Self {
        let tail = figure.thickness * scale;
        // The line is a fraction of the glow, but never thinner than a pixel.
        let line = (tail * 0.16).max(LINE_FLOOR);
        let halo = (tail * HALO).max(line);
        Self { radius: figure.radius * scale, tail: tail.max(line), line, halo, turn: figure.turn, lobes: figure.symmetry as f32 }
    }
}

impl Shade for Ring {
    fn reach(&self) -> (f32, f32) {
        (self.radius + self.halo, (self.radius - self.tail).max(0.0))
    }

    #[inline(always)]
    fn shade(&self, dx: &Batch, dy: f32) -> (Batch, Batch) {
        let d = batch(|i| (dx[i] * dx[i] + dy * dy).sqrt() - self.radius);
        let hot = batch(|i| bump(least((d[i] / self.line).abs(), 1.0)));
        let light = batch(|i| {
            // Quadratic toward the line, so the glow hugs it, and a shorter
            // one outside. The two meet at the line, where both are 1.
            let k = most(1.0 - if d[i] < 0.0 { -d[i] / self.tail } else { d[i] / self.halo }, 0.0);
            0.72 * (k * k) + 0.28 * hot[i]
        });
        if self.lobes == 0.0 {
            return (light, hot);
        }
        let sweep = batch(|i| 0.55 + 0.45 * cos_turns((turns(dy, dx[i]) - self.turn) * self.lobes));
        (batch(|i| light[i] * sweep[i]), hot)
    }
}

/// A shape's radius, and its lines' width as a fraction of it. Both are
/// bounded so that a shape growing from nothing never divides by zero.
fn fine_lines(figure: &Figure, scale: f32) -> (f32, f32) {
    let radius = (figure.radius * scale).max(1.0);
    (radius, ((figure.thickness * scale).max(HAIRLINE) / radius).min(MAX_WIDTH))
}

/// The widest a fine line gets, as a fraction of the radius.
const MAX_WIDTH: f32 = 0.2;
/// What a line's glow spreads past a shape's radius, in line widths.
const SKIRT: f32 = 6.0;

/// A magic circle: a rim of tick marks, a band of small circles, and a star
/// that turns the other way. All of it repeats after a whole phase.
struct Seal {
    radius: f32,
    /// Fractions of the radius from here on.
    width: f32,
    edge: f32,
    /// Which way each of the star's lines faces.
    normals: [[f32; 2]; MAX_SURFACE_SYMMETRY as usize],
    points: usize,
    /// How far the star's lines pass from the center.
    chord: f32,
    /// How far the rim is turned, and how many circles and ticks it has.
    rim_turn: f32,
    circles: f32,
    ticks: f32,
    phase: f32,
}

impl Seal {
    /// The circle the star's points are on.
    const STAR: f32 = 0.66;
    const CIRCLES: f32 = 0.79;
    const CIRCLE: f32 = 0.05;

    fn new(figure: &Figure, scale: f32) -> Self {
        let (radius, width) = fine_lines(figure, scale);
        let points = figure.symmetry as usize;
        // Every part has the star's symmetry or a multiple of it, so a turn
        // of one point is a whole loop.
        let step = figure.phase / points.max(1) as f32;
        // Each line joins a point to the one this many further round, which
        // makes a pentagram of five and a hexagram of six.
        let skip = ((points * 2) / 5).max(1);
        let mut normals = [[0.0; 2]; MAX_SURFACE_SYMMETRY as usize];
        for (i, normal) in normals[..points].iter_mut().enumerate() {
            // A point is straight up when the seal is not turned.
            let angle = (i as f32 + 0.5 * skip as f32) / points as f32 - 0.25 + figure.turn - step;
            *normal = [cos_turns(angle), sin_turns(angle)];
        }
        let circles = if points == 0 { 12 } else { points * (12usize.div_ceil(points)) };
        Self {
            radius,
            width,
            edge: 1.0 + SKIRT * width,
            normals,
            points,
            chord: Self::STAR * cos_turns(0.5 * skip as f32 / points.max(1) as f32),
            rim_turn: figure.turn + step,
            circles: circles as f32,
            ticks: (circles * 6) as f32,
            phase: figure.phase,
        }
    }
}

impl Shade for Seal {
    fn reach(&self) -> (f32, f32) {
        (self.radius * self.edge, 0.0)
    }

    #[inline(always)]
    fn shade(&self, dx: &Batch, dy: f32) -> (Batch, Batch) {
        const ARC: f32 = std::f32::consts::TAU;
        let w = self.width;
        let y = dy / self.radius;
        let x = batch(|i| dx[i] / self.radius);
        let r = batch(|i| (x[i] * x[i] + y * y).sqrt());

        let mut light = batch(|i| line(r[i] - 0.97, w) + 0.6 * line(r[i] - 0.9, w * 0.8) + 0.8 * line(r[i] - Self::STAR, w));
        if r.iter().any(|&r| r > Self::STAR) {
            let angle = batch(|i| turns(y, x[i]) - self.rim_turn);
            // Between two of the rim's circles, and exactly 0 elsewhere.
            let mut ticks = [0.0; 16];
            if r.iter().any(|&r| r > 0.9 && r < 0.97) {
                ticks = batch(|i| {
                    let tick = fold(angle[i] * self.ticks) * r[i] * ARC / self.ticks;
                    0.7 * line(tick, w * 0.8) * smooth(0.9, 0.915, r[i]) * smooth(0.97, 0.955, r[i])
                });
            }
            let circles = batch(|i| {
                let across = fold(angle[i] * self.circles) * r[i] * ARC / self.circles;
                let along = r[i] - Self::CIRCLES;
                let d = (across * across + along * along).sqrt();
                0.9 * line(d - Self::CIRCLE, w) + line(d, w * 2.0)
            });
            light = batch(|i| if r[i] > Self::STAR { light[i] + ticks[i] + circles[i] } else { light[i] });
        }
        if self.points > 0 && r.iter().any(|&r| r <= Self::STAR) {
            let mut nearest = [f32::MAX; 16];
            for normal in &self.normals[..self.points] {
                let across = y * normal[1];
                nearest = batch(|i| least(nearest[i], (x[i] * normal[0] + across - self.chord).abs()));
            }
            let star = batch(|i| line(nearest[i], w) + 0.6 * line(r[i] - self.chord * 0.72, w));
            light = batch(|i| if r[i] > Self::STAR { light[i] } else { light[i] + star[i] });
        }

        let light = batch(|i| {
            let pulse = 0.88 + 0.12 * cos_turns(self.phase - r[i]);
            least((least(light[i], 1.0) + 0.05 * smooth(0.0, 1.0, r[i])) * pulse * smooth(self.edge, 1.0, r[i]), 1.0)
        });
        (light, batch(|i| light[i] * light[i]))
    }
}

/// Three rings of petals around a bright heart, the nearer ones veiling
/// those behind. They breathe, and repeat after a whole phase.
struct Petals {
    radius: f32,
    /// Fractions of the radius from here on.
    width: f32,
    edge: f32,
    tiers: [Tier; 3],
}

/// One ring of petals.
struct Tier {
    count: f32,
    length: f32,
    turn: f32,
    /// How far, in turns, a petal bends by its tip.
    curl: f32,
}

impl Petals {
    fn new(figure: &Figure, scale: f32) -> Self {
        let (radius, width) = fine_lines(figure, scale);
        let count = figure.symmetry.max(1) as f32;
        let breath = |later: f32| sin_turns(figure.phase + later);
        // A petal is straight up when the flower is not turned.
        let turn = figure.turn - 0.25;
        let sway = 0.01 * breath(0.1);
        let tier = |length, turn, curl| Tier { count, length, turn, curl };
        Self {
            radius,
            width,
            edge: 1.0 + SKIRT * width,
            tiers: [
                tier(0.96 + 0.03 * breath(0.0), turn + sway, 0.03),
                tier(0.71 + 0.03 * breath(0.2), turn + 0.5 / count - sway, -0.035),
                tier(0.44 + 0.03 * breath(0.4), turn + 2.0 * sway, 0.05),
            ],
        }
    }
}

impl Tier {
    /// The light of the petals at a radius and an angle, and how much they
    /// cover what is behind them.
    #[inline(always)]
    fn at(&self, r: f32, angle: f32, width: f32) -> (f32, f32) {
        let v = r / self.length;
        // -1..=1 across one petal, and what one of that is in distance.
        let u = 2.0 * fold((angle - self.turn - self.curl * v * v) * self.count);
        let unit = r * std::f32::consts::PI / self.count;
        // Half-width along the petal: narrow at the heart, full past the
        // middle, pointed at the tip.
        let along = least(v, 1.0);
        let cube = along * along * along;
        let (root, taper) = (along.sqrt(), 1.0 - cube);
        let half = 1.02 * root * taper;
        // The distance across to the outline, divided by the outline's slope
        // so the rim is as wide at the tip as at the sides.
        let slope = 1.02 * (0.5 * taper - 3.0 * cube) / most(root, 0.05) * unit / most(r, 1e-6) * v;
        let d = (u.abs() - half) * unit / (1.0 + slope * slope).sqrt();
        let fade = bump(least(most(v - 1.0, 0.0) / (4.0 * width), 1.0));
        let cover = smooth(0.6 * width, -1.2 * width, d) * fade;
        let rim = (line(d, width) + 0.22 * line(d, width * 4.0)) * fade;
        let vein = line(u * unit, width * 0.8) * (1.0 - 0.9 * along);
        let q = u / (half + 0.05);
        let silk = 0.07 + 0.3 * cube + 0.12 * least(q * q, 1.0);
        (rim * (0.35 + 0.65 * along) + cover * (silk + 0.4 * vein), cover)
    }
}

impl Shade for Petals {
    fn reach(&self) -> (f32, f32) {
        (self.radius * self.edge, 0.0)
    }

    #[inline(always)]
    fn shade(&self, dx: &Batch, dy: f32) -> (Batch, Batch) {
        let r = batch(|i| (dx[i] * dx[i] + dy * dy).sqrt() / self.radius);
        let angle = batch(|i| turns(dy, dx[i]));
        let mut light = [0.0; 16];
        for (tier, veil) in self.tiers.iter().zip([0.0, 0.72, 0.78]) {
            // Past the tips there is nothing, and it covers nothing.
            let end = 1.0 + 4.0 * self.width;
            if r.iter().any(|&r| r / tier.length <= end) {
                light = batch(|i| {
                    let (nearer, cover) = tier.at(r[i], angle[i], self.width);
                    light[i] * (1.0 - veil * cover) + nearer
                });
            }
        }
        let heart = batch(|i| line(r[i], 0.1) + 0.3 * line(r[i], 0.28));
        let light = batch(|i| least(light[i] + heart[i], 1.0) * smooth(self.edge, 1.0, r[i]));
        // The heart and the brightest rims take the secondary color.
        (light, batch(|i| least(heart[i] + 0.6 * light[i] * light[i], 1.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: Figure = Figure {
        shape: SurfaceShape::Ring,
        cx: 50.0,
        cy: 50.0,
        radius: 30.0,
        thickness: 10.0,
        alpha: 1.0,
        turn: 0.0,
        symmetry: 0,
        phase: 0.0,
        primary: [1.0, 0.0, 0.0],
        secondary: [1.0, 1.0, 1.0],
    };

    fn draw(ring: Figure, mode: BlendMode, scale: f32) -> Renderer {
        let mut renderer = Renderer::new();
        renderer.set_viewport(100, 100, scale).unwrap();
        renderer.draw_figure(&ring, mode);
        renderer
    }

    fn pixel(renderer: &Renderer, x: usize, y: usize) -> [u8; 4] {
        let at = (y * renderer.frame_width() as usize + x) * 4;
        renderer.frame()[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_ring_is_brightest_on_its_line_and_empty_inside_and_out() {
        let frame = draw(RING, BlendMode::SourceOver, 1.0);
        let row = |x: usize| pixel(&frame, x, 50);
        assert!(row(80)[3] > 200 && row(80)[1] > 150, "the line is the secondary color: {:?}", row(80));
        assert!(row(75)[3] > 20 && row(75)[1] < 10, "the glow is the primary color: {:?}", row(75));
        assert!(row(82)[3] > 0, "some light spills outside");
        assert_eq!([row(50), row(68), row(86)], [[0; 4]; 3]);
    }

    #[test]
    fn lobes_turn_with_the_ring() {
        let lobed = |turn: f32| draw(Figure { symmetry: 2, turn, ..RING }, BlendMode::SourceOver, 1.0);
        let (side, bottom) = ((80, 50), (50, 80));
        let alpha = |frame: &Renderer, (x, y)| pixel(frame, x, y)[3];
        let (still, turned) = (lobed(0.0), lobed(0.25));
        assert!(alpha(&still, side) > 4 * alpha(&still, bottom));
        assert!(alpha(&turned, bottom) > 4 * alpha(&turned, side));
    }

    #[test]
    fn the_viewport_scale_scales_the_ring() {
        let half = Figure { cx: 25.0, cy: 25.0, radius: 15.0, thickness: 5.0, ..RING };
        // The line stays a pixel wide at least, so compare where neither
        // is at that floor.
        let big = Figure { thickness: 20.0, ..RING };
        let small = Figure { thickness: 10.0, ..half };
        assert_eq!(draw(small, BlendMode::Lighter, 2.0).frame(), draw(big, BlendMode::Lighter, 1.0).frame());
    }

    /// Each row is clipped to the ring. A clip that is too tight would cut
    /// pixels a slow draw of the whole frame lights.
    #[test]
    fn clipping_rows_cuts_nothing_off() {
        for (cx, cy, radius, thickness) in
            [(50.0, 50.0, 30.0, 10.0), (3.3, 97.1, 40.7, 60.0), (50.5, 49.2, 1.0, 3.0), (-20.0, 50.0, 60.4, 9.0), (50.0, 50.0, 45.0, 0.0)]
        {
            let ring = Figure { cx, cy, radius, thickness, symmetry: 3, turn: 0.1, ..RING };
            let clipped = draw(ring, BlendMode::Lighter, 1.0);
            let mut whole = vec![[0u8; 4]; 100 * 100];
            for (y, row) in whole.chunks_mut(100).enumerate() {
                // `dx` is stepped from the row's first pixel, so a clipped
                // row starts elsewhere and can round differently.
                span::<blend::Lighter, _>(row, 0.5 - cx, y as f32 + 0.5 - cy, &Ring::new(&ring, 1.0), &ring);
            }
            let worst = clipped.frame().iter().zip(whole.as_flattened()).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(whole.iter().any(|px| px[3] > 0) && worst <= Some(1), "off by {worst:?} at {cx}, {cy}");
        }
    }

    #[test]
    fn a_ring_far_away_or_enormous_does_not_panic() {
        for (cx, cy, radius) in [(f32::MAX, 0.0, 1.0), (f32::MIN, f32::MAX, 9e5), (50.0, 50.0, 819_200.0), (1e9, 50.0, 1e9)] {
            draw(Figure { cx, cy, radius, thickness: radius, ..RING }, BlendMode::Screen, 4.0);
        }
    }

    #[test]
    fn color_never_exceeds_alpha() {
        for mode in [BlendMode::SourceOver, BlendMode::Lighter, BlendMode::Screen, BlendMode::ColorDodge] {
            let mut frame = draw(RING, mode, 1.0);
            frame.draw_figure(&Figure { cx: 60.0, alpha: 0.5, ..RING }, mode);
            assert!(frame.frame().chunks(4).all(|px| px[..3].iter().all(|c| *c <= px[3])), "{mode:?}");
        }
    }

    const FINE: [Figure; 3] = [
        Figure { shape: SurfaceShape::Seal, thickness: 2.0, symmetry: 7, ..RING },
        Figure { shape: SurfaceShape::Seal, thickness: 2.0, symmetry: 0, ..RING },
        Figure { shape: SurfaceShape::Petals, thickness: 2.0, symmetry: 5, ..RING },
    ];

    fn worst(a: &Renderer, b: &Renderer) -> u8 {
        a.frame().iter().zip(b.frame()).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
    }

    #[test]
    fn a_seal_and_petals_fill_their_circle_and_stay_near_it() {
        for figure in FINE {
            let frame = draw(figure, BlendMode::SourceOver, 1.0);
            let mut lit = 0;
            for (i, px) in frame.frame().chunks(4).enumerate() {
                let (dx, dy) = ((i % 100) as f32 - 49.5, (i / 100) as f32 - 49.5);
                let r = (dx * dx + dy * dy).sqrt();
                assert!(px[3] == 0 || r < 30.0 + 6.0 * 2.0 + 1.0, "{:?} draws at {r}", figure.shape);
                lit += usize::from(px[3] > 40 && r < 30.0);
            }
            assert!(lit > 700, "{:?} lights only {lit} pixels", figure.shape);
        }
    }

    #[test]
    fn a_seal_and_petals_never_let_color_exceed_alpha() {
        for figure in FINE {
            for (thickness, alpha) in [(2.0, 0.3), (2.0, 0.9), (6.0, 0.5)] {
                let figure = Figure { thickness, alpha, radius: 45.0, primary: [0.0; 3], secondary: [1.0; 3], ..figure };
                let frame = draw(figure, BlendMode::SourceOver, 1.0);
                let over = frame.frame().chunks(4).filter(|px| px[..3].iter().any(|c| *c > px[3])).count();
                assert_eq!(over, 0, "{:?} at {thickness}, {alpha}", figure.shape);
            }
        }
    }

    #[test]
    fn a_seal_and_petals_repeat_after_one_phase_and_move_within_it() {
        for figure in FINE {
            let at = |phase| draw(Figure { phase, ..figure }, BlendMode::Lighter, 1.0);
            assert!(worst(&at(0.0), &at(1.0)) <= 2, "{:?} jumps when it loops", figure.shape);
            assert!(worst(&at(0.0), &at(0.4)) > 40, "{:?} does not move", figure.shape);
        }
    }

    #[test]
    fn a_seal_and_petals_match_themselves_turned_by_one_point() {
        for figure in [FINE[0], FINE[2]] {
            let turned = Figure { turn: 1.0 / figure.symmetry as f32, ..figure };
            assert!(worst(&draw(figure, BlendMode::Lighter, 1.0), &draw(turned, BlendMode::Lighter, 1.0)) <= 2);
            let half = Figure { turn: 0.5 / figure.symmetry as f32, ..figure };
            assert!(worst(&draw(figure, BlendMode::Lighter, 1.0), &draw(half, BlendMode::Lighter, 1.0)) > 40);
        }
    }

    #[test]
    fn a_point_and_a_petal_start_straight_up() {
        // The star's tip is on its circle, directly above the center. Half a
        // step round, there is only the circle's glow just inside it.
        let seal = Figure { radius: 45.0, ..FINE[0] };
        let above = |figure, y| pixel(&draw(figure, BlendMode::Lighter, 1.0), 50, y)[3] as u32;
        let inside = (50.0 - 45.0 * Seal::STAR) as usize + 2;
        let half = Figure { turn: 0.5 / 7.0, ..seal };
        assert!(above(seal, inside) > above(half, inside) + 40);
        let petals = Figure { radius: 45.0, ..FINE[2] };
        let half = Figure { turn: 0.5 / 5.0, ..petals };
        assert!(above(petals, 12) > above(half, 12) + 100);
    }

    #[test]
    fn a_shape_of_no_size_or_a_vast_one_draws_without_a_nan() {
        for figure in FINE {
            for (radius, thickness) in [(0.0, 2.0), (1e-30, 0.0), (0.5, 4000.0), (40000.0, 0.0)] {
                let mut renderer = Renderer::new();
                renderer.set_viewport(100, 100, 1.0).unwrap();
                renderer.set_bloom(Some(crate::effect::Bloom { strength: 1.0, radius: 8.0 })).unwrap();
                renderer.clear();
                renderer.draw_figure(&Figure { radius, thickness, ..figure }, BlendMode::Lighter);
                renderer.finish();
                // A NaN would spread through the blur, and turn to 0.
                assert!(radius > 1.0 || pixel(&renderer, 50, 50)[3] > 0, "{:?} at {radius}", figure.shape);
                assert!(radius > 1.0 || pixel(&renderer, 95, 95) == [0; 4], "{:?} at {radius}", figure.shape);
            }
        }
    }

    #[test]
    fn clipping_a_seal_or_petals_cuts_nothing_off() {
        fn whole(shade: &impl Shade, figure: &Figure) -> Vec<[u8; 4]> {
            let mut frame = vec![[0u8; 4]; 100 * 100];
            for (y, row) in frame.chunks_mut(100).enumerate() {
                span::<blend::Lighter, _>(row, 0.5 - figure.cx, y as f32 + 0.5 - figure.cy, shade, figure);
            }
            frame
        }
        for figure in FINE {
            for (cx, cy, radius) in [(50.0, 50.0, 30.0), (3.3, 97.1, 40.7), (-20.0, 50.0, 60.4)] {
                let figure = Figure { cx, cy, radius, phase: 0.3, ..figure };
                let whole = match figure.shape {
                    SurfaceShape::Petals => whole(&Petals::new(&figure, 1.0), &figure),
                    _ => whole(&Seal::new(&figure, 1.0), &figure),
                };
                let clipped = draw(figure, BlendMode::Lighter, 1.0);
                let worst = clipped.frame().iter().zip(whole.as_flattened()).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(worst <= Some(1), "{:?} is off by {worst:?} at {cx}, {cy}", figure.shape);
            }
        }
    }
}
