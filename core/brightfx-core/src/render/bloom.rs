//! Bloom: light from bright areas spread across the whole frame.
//!
//! With bloom on, layers draw into a floating-point frame instead of the
//! RGBA8 one, so light that adds up past white is kept. `BloomFrame::finish`
//! blurs a quarter-size copy, adds it back, eases bright values towards
//! white, and writes the RGBA8 frame. Plain arithmetic only, like
//! `render::surface`, so it gives the same bytes on every target.

use crate::fmath::{least, most};
use super::blend::{Blender, Pixel};
use super::Viewport;
use crate::effect::Bloom;

/// Frame pixels per side of one pixel of the blurred copy.
const SHRINK: usize = 4;
/// Box blurs in a row, which together are close to a Gaussian.
const PASSES: usize = 3;
/// The blur is two widths added: this fraction of the radius, for a tight
/// glow around the source, and the whole of it.
const TIGHT: f32 = 0.2;
/// Where the easing starts. Below it values pass through unchanged.
const KNEE: f32 = 0.85;

type Light = [f32; 4];

/// A rectangle of pixels, `x0..x1` by `y0..y1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    const EMPTY: Self = Self { x0: usize::MAX, y0: usize::MAX, x1: 0, y1: 0 };

    fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// Grown by `by` on every side, within `width` by `height`.
    fn grown(&self, by: usize, width: usize, height: usize) -> Self {
        Self {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: (self.x1 + by).min(width),
            y1: (self.y1 + by).min(height),
        }
    }
}

impl Pixel for Light {
    #[inline(always)]
    fn composite<B: Blender>(src: [f32; 4], dst: &mut Self) {
        *dst = B::blend_light(src, *dst);
    }
}

pub(super) struct BloomFrame {
    pub bloom: Bloom,
    width: usize,
    height: usize,
    /// Premultiplied, `width * height`, not capped at 1.
    pub light: Vec<Light>,
    /// What has been drawn on since the last clear. Only this part is
    /// cleared and blurred, so a small effect in a large frame stays cheap.
    drawn: Area,
    /// Quarter-size buffers: the blur's source and target, and the sum of
    /// the two widths.
    a: Vec<Light>,
    b: Vec<Light>,
    glow: Vec<Light>,
    /// The vertical blur's running sums, one per column.
    sums: Vec<Light>,
}

impl BloomFrame {
    /// `None` when the allocator will not give the memory.
    pub fn new(bloom: Bloom, vp: Viewport) -> Option<Self> {
        let (width, height) = (vp.width as usize, vp.height as usize);
        let (w, h) = (width.div_ceil(SHRINK), height.div_ceil(SHRINK));
        let zeros = |len: usize| {
            let mut buffer = Vec::new();
            buffer.try_reserve_exact(len).ok()?;
            buffer.resize(len, [0.0; 4]);
            Some(buffer)
        };
        Some(Self {
            bloom,
            width,
            height,
            light: zeros(width * height)?,
            drawn: Area::EMPTY,
            a: zeros(w * h)?,
            b: zeros(w * h)?,
            glow: zeros(w * h)?,
            sums: zeros(w)?,
        })
    }

    pub fn clear(&mut self) {
        if !self.drawn.is_empty() {
            for y in self.drawn.y0..self.drawn.y1 {
                self.light[y * self.width..][self.drawn.x0..self.drawn.x1].fill([0.0; 4]);
            }
        }
        self.drawn = Area::EMPTY;
    }

    /// Notes that `area` is about to be drawn on.
    pub fn touch(&mut self, area: Area) {
        let d = &mut self.drawn;
        *d = Area { x0: d.x0.min(area.x0), y0: d.y0.min(area.y0), x1: d.x1.max(area.x1), y1: d.y1.max(area.y1) };
    }

    /// Writes the finished frame. `frame` is RGBA8 and already cleared.
    pub fn finish(&mut self, frame: &mut [[u8; 4]], scale: f32) {
        if self.drawn.is_empty() {
            return;
        }
        let (w, h) = (self.width.div_ceil(SHRINK), self.height.div_ceil(SHRINK));
        // A box's half-width is about the standard deviation of three in a
        // row, and light is hard to see past two of those.
        let wide = self.bloom.radius * scale / (2 * SHRINK) as f32;
        let tight = wide * TIGHT;
        let reach = PASSES * ((wide.ceil() as usize + 1) + (tight.ceil() as usize + 1));
        let source = Area {
            x0: self.drawn.x0 / SHRINK,
            y0: self.drawn.y0 / SHRINK,
            x1: self.drawn.x1.div_ceil(SHRINK),
            y1: self.drawn.y1.div_ceil(SHRINK),
        };
        let area = source.grown(reach, w, h);

        for y in area.y0..area.y1 {
            let row = &mut self.a[y * w..][area.x0..area.x1];
            row.fill([0.0; 4]);
            if (source.y0..source.y1).contains(&y) {
                let row = &mut row[source.x0 - area.x0..][..source.x1 - source.x0];
                for yy in y * SHRINK..((y + 1) * SHRINK).min(self.height) {
                    shrink_row(row, &self.light[yy * self.width..][source.x0 * SHRINK..(source.x1 * SHRINK).min(self.width)]);
                }
            }
        }

        // The wide blur runs on the tight one's result, which only widens
        // it a little.
        for (radius, first) in [(tight, true), (wide, false)] {
            for _ in 0..PASSES {
                for y in area.y0..area.y1 {
                    let at = y * w + area.x0..y * w + area.x1;
                    blur_row(&self.a[at.clone()], &mut self.b[at], radius);
                }
                blur_columns(&self.b, &mut self.a, &mut self.sums, w, &area, radius);
            }
            for y in area.y0..area.y1 {
                let at = y * w + area.x0..y * w + area.x1;
                add_row(&mut self.glow[at.clone()], &self.a[at], 0.5 * self.bloom.strength, first);
            }
        }

        let out = Area { x0: area.x0 * SHRINK, y0: area.y0 * SHRINK, x1: area.x1 * SHRINK, y1: area.y1 * SHRINK }
            .grown(0, self.width, self.height);
        for y in out.y0..out.y1 {
            let (y0, y1, fy) = between(y, area.y0, area.y1);
            finish_row(
                &mut frame[y * self.width..][out.x0..out.x1],
                &self.light[y * self.width..][out.x0..out.x1],
                &self.glow[y0 * w..][area.x0..area.x1],
                &self.glow[y1 * w..][area.x0..area.x1],
                fy,
            );
        }
    }
}

/// The two quarter-size pixels frame pixel `v` lies between, kept in
/// `lo..hi`, and how far it is from the first to the second.
#[inline(always)]
fn between(v: usize, lo: usize, hi: usize) -> (usize, usize, f32) {
    // Pixel centers: v is at (v + 0.5) / 4 - 0.5, shifted by one so it
    // cannot be negative.
    let at = v * 2 + 1 + SHRINK;
    let first = at / (2 * SHRINK);
    let f = (at % (2 * SHRINK)) as f32 / (2 * SHRINK) as f32;
    (first.saturating_sub(1).max(lo), first.min(hi - 1), f)
}

// The per-row loops are functions of their own so each is optimized alone.

/// Adds a sixteenth of each block of four to its pixel.
#[inline(never)]
fn shrink_row(out: &mut [Light], light: &[Light]) {
    for (o, block) in out.iter_mut().zip(light.chunks(SHRINK)) {
        for px in block {
            for i in 0..4 {
                o[i] += px[i] * (1.0 / (SHRINK * SHRINK) as f32);
            }
        }
    }
}

/// Averages each pixel with those within `radius`, the outermost ones
/// weighted by the fraction of them inside. Outside the row is dark.
#[inline(never)]
fn blur_row(src: &[Light], dst: &mut [Light], radius: f32) {
    let n = radius as usize;
    let edge = radius - n as f32;
    let scale = 1.0 / (2.0 * radius + 1.0);
    let at = |i: usize| src.get(i).copied().unwrap_or([0.0; 4]);
    let mut sum = [0.0f32; 4];
    for i in 0..n {
        let px = at(i);
        for c in 0..4 {
            sum[c] += px[c];
        }
    }
    for (x, o) in dst.iter_mut().enumerate() {
        // `sum` covers x-n-1 ..= x+n-1; move it to x-n ..= x+n.
        let (enter, leave) = (at(x + n), at(x.wrapping_sub(n + 1)));
        let after = at(x + n + 1);
        for c in 0..4 {
            sum[c] += enter[c] - leave[c];
            o[c] = most((sum[c] + (leave[c] + after[c]) * edge) * scale, 0.0);
        }
    }
}

/// `blur_row` down every column of `area` at once, a row at a time, so
/// memory is read in order.
fn blur_columns(src: &[Light], dst: &mut [Light], sums: &mut [Light], w: usize, area: &Area, radius: f32) {
    let n = radius as usize;
    let edge = radius - n as f32;
    let scale = 1.0 / (2.0 * radius + 1.0);
    let sums = &mut sums[area.x0..area.x1];
    let row = |y: Option<usize>| y.filter(|&y| y >= area.y0 && y < area.y1).map(|y| &src[y * w..][area.x0..area.x1]);
    sums.fill([0.0; 4]);
    for y in area.y0..area.y0 + n {
        if let Some(row) = row(Some(y)) {
            add_row(sums, row, 1.0, false);
        }
    }
    for y in area.y0..area.y1 {
        let (enter, leave, after) = (row(Some(y + n)), row(y.checked_sub(n + 1)), row(Some(y + n + 1)));
        if let Some(enter) = enter {
            add_row(sums, enter, 1.0, false);
        }
        if let Some(leave) = leave {
            add_row(sums, leave, -1.0, false);
        }
        let out = &mut dst[y * w..][area.x0..area.x1];
        add_row(out, sums, scale, true);
        for row in [leave, after].into_iter().flatten() {
            add_row(out, row, edge * scale, false);
        }
    }
}

/// Adds `gain * src` to `out`, or replaces it.
#[inline(never)]
fn add_row(out: &mut [Light], src: &[Light], gain: f32, replace: bool) {
    if replace {
        for (o, s) in out.iter_mut().zip(src) {
            *o = s.map(|v| v * gain);
        }
    } else {
        for (o, s) in out.iter_mut().zip(src) {
            for c in 0..4 {
                o[c] += s[c] * gain;
            }
        }
    }
}

/// Unchanged up to `KNEE`, then easing towards 1 and never reaching it.
#[inline(always)]
fn ease(x: f32) -> f32 {
    if x <= KNEE {
        return x;
    }
    let over = (x - KNEE) * (1.0 / (1.0 - KNEE));
    KNEE + (1.0 - KNEE) * over / (1.0 + over)
}

#[inline(never)]
fn finish_row(out: &mut [[u8; 4]], light: &[Light], top: &[Light], bottom: &[Light], fy: f32) {
    // `out` starts on a block's first pixel, so the columns are found as if
    // the row started at 0.
    for (x, (o, l)) in out.iter_mut().zip(light).enumerate() {
        let (x0, x1, fx) = between(x, 0, top.len());
        let (t0, t1, b0, b1) = (top[x0], top[x1], bottom[x0], bottom[x1]);
        let mut c = [0.0f32; 4];
        for i in 0..4 {
            let t = t0[i] + (t1[i] - t0[i]) * fx;
            let b = b0[i] + (b1[i] - b0[i]) * fx;
            c[i] = ease(l[i] + t + (b - t) * fy);
        }
        // Light has no opacity of its own. Where there is more of it than
        // the layers' alpha accounts for, the brightest channel is it.
        let alpha = most(most(most(least(l[3], 1.0), c[0]), c[1]), c[2]);
        *o = [c[0], c[1], c[2], alpha].map(|v| (v * 255.0 + 0.5) as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::super::blend::{Lighter, SourceOver};
    use super::super::Renderer;
    use super::*;
    use crate::schema::BlendMode;
    use crate::surface::{Figure, SurfaceShape};

    const BLOOM: Bloom = Bloom { strength: 1.0, radius: 16.0 };
    const RING: Figure = Figure {
        shape: SurfaceShape::Ring,
        cx: 80.0,
        cy: 60.0,
        radius: 20.0,
        thickness: 8.0,
        alpha: 1.0,
        turn: 0.1,
        symmetry: 3,
        phase: 0.0,
        primary: [1.0, 0.2, 0.1],
        secondary: [1.0, 0.9, 0.8],
    };

    /// 161 by 121, so neither side is a whole number of blocks.
    fn renderer(bloom: Option<Bloom>) -> Renderer {
        let mut renderer = Renderer::new();
        renderer.set_viewport(161, 121, 1.0).unwrap();
        renderer.set_bloom(bloom).unwrap();
        renderer
    }

    fn draw(renderer: &mut Renderer, rings: &[(Figure, BlendMode)]) -> Vec<u8> {
        renderer.clear();
        for (ring, mode) in rings {
            renderer.draw_figure(ring, *mode);
        }
        renderer.finish();
        renderer.frame().to_vec()
    }

    fn lit(frame: &[u8]) -> usize {
        frame.chunks(4).filter(|px| px[3] > 0).count()
    }

    #[test]
    fn bloom_spreads_light_as_far_as_its_radius_says() {
        let area = |bloom| lit(&draw(&mut renderer(bloom), &[(RING, BlendMode::Lighter)]));
        let radius = |radius| area(Some(Bloom { radius, ..BLOOM }));
        assert!(area(None) < radius(4.0) && radius(4.0) < radius(16.0) && radius(16.0) < radius(40.0));
    }

    #[test]
    fn a_reused_frame_matches_a_fresh_one() {
        // Everything the first frame left behind must be cleared, wherever
        // the second one draws.
        let mut used = renderer(Some(BLOOM));
        for (cx, cy) in [(20.0, 20.0), (150.0, 110.0), (80.0, 60.0), (-500.0, 0.0), (0.0, 121.0)] {
            let rings = [(Figure { cx, cy, ..RING }, BlendMode::Lighter)];
            assert_eq!(draw(&mut used, &rings), draw(&mut renderer(Some(BLOOM)), &rings), "at {cx}, {cy}");
        }
        assert_eq!(lit(&draw(&mut used, &[])), 0);
    }

    #[test]
    fn processing_only_the_drawn_area_cuts_nothing_off() {
        // Two specks in the corners make the whole frame the drawn area.
        // They are too faint to change a pixel.
        let speck = |cx, cy| (Figure { cx, cy, radius: 1.0, thickness: 1.0, alpha: 0.003, ..RING }, BlendMode::Lighter);
        for radius in [1.0, 16.0, 30.0] {
            let bloom = Some(Bloom { radius, ..BLOOM });
            let small = draw(&mut renderer(bloom), &[(RING, BlendMode::Lighter)]);
            let whole = draw(&mut renderer(bloom), &[speck(1.0, 1.0), (RING, BlendMode::Lighter), speck(160.0, 120.0)]);
            let worst = small.iter().zip(&whole).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(1), "radius {radius}: off by {worst:?}");
        }
    }

    #[test]
    fn color_never_exceeds_alpha_in_any_mix_of_modes() {
        let modes = [BlendMode::SourceOver, BlendMode::Lighter, BlendMode::Screen, BlendMode::ColorDodge];
        for below in modes {
            for above in modes {
                let rings = [(RING, below), (RING, BlendMode::Lighter), (Figure { cx: 90.0, alpha: 0.7, ..RING }, above)];
                let frame = draw(&mut renderer(Some(Bloom { strength: 2.0, ..BLOOM })), &rings);
                assert!(frame.chunks(4).all(|px| px[..3].iter().all(|c| *c <= px[3])), "{above:?} over {below:?}");
            }
        }
    }

    #[test]
    fn a_blur_keeps_the_light_it_is_given() {
        let mut row = vec![[0.0f32; 4]; 41];
        row[20] = [1.0, 2.0, 0.0, 0.5];
        for radius in [0.0, 0.3, 1.0, 4.6, 15.0] {
            let mut out = vec![[9.0; 4]; 41];
            blur_row(&row, &mut out, radius);
            let total = out.iter().fold([0.0; 4], |sum: [f32; 4], px| std::array::from_fn(|i| sum[i] + px[i]));
            assert!(total.iter().zip(row[20]).all(|(got, want)| (got - want).abs() < 1e-4), "radius {radius}: {total:?}");
            assert!((0..=20).all(|i| (out[20 - i][0] - out[20 + i][0]).abs() < 1e-5), "radius {radius} is lopsided");
        }
    }

    #[test]
    fn columns_blur_like_rows() {
        let (w, h) = (7, 23);
        let src: Vec<Light> = (0..w * h).map(|i| [((i * 37) % 11) as f32 / 10.0, 0.0, 1.0, 0.5]).collect();
        let area = Area { x0: 1, y0: 2, x1: 6, y1: 21 };
        for radius in [0.4, 2.5, 30.0] {
            let mut got = vec![[0.0; 4]; w * h];
            blur_columns(&src, &mut got, &mut vec![[0.0; 4]; w], w, &area, radius);
            for x in area.x0..area.x1 {
                let column: Vec<Light> = (area.y0..area.y1).map(|y| src[y * w + x]).collect();
                let mut want = vec![[0.0; 4]; column.len()];
                blur_row(&column, &mut want, radius);
                for (y, want) in (area.y0..).zip(want) {
                    let got = got[y * w + x];
                    assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "({x}, {y}) radius {radius}");
                }
            }
        }
    }

    #[test]
    fn easing_leaves_midtones_alone_and_never_reaches_white() {
        assert_eq!([0.0, 0.3, KNEE].map(ease), [0.0, 0.3, KNEE]);
        let values: Vec<f32> = (0..400).map(|i| ease(i as f32 / 100.0)).collect();
        assert!(values.windows(2).all(|pair| pair[0] < pair[1]) && values[399] < 1.0);
    }

    #[test]
    fn light_adds_past_white_until_something_covers_it() {
        let mut px = [0.0; 4];
        for _ in 0..3 {
            Light::composite::<Lighter>([0.8, 0.4, 0.0, 0.8], &mut px);
        }
        assert!((px[0] - 2.4).abs() < 1e-6 && px[3] == 1.0, "{px:?}");
        // A faint source barely changes it; an opaque one hides it.
        let mut faint = px;
        Light::composite::<SourceOver>([0.0, 0.0, 0.0, 0.01], &mut faint);
        assert!((faint[0] - 2.4 * 0.99).abs() < 1e-6, "{faint:?}");
        Light::composite::<SourceOver>([0.0, 0.0, 1.0, 1.0], &mut px);
        assert_eq!(px, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn bloom_can_be_set_before_the_viewport_and_changed_after() {
        let rings = [(RING, BlendMode::Lighter)];
        let mut early = Renderer::new();
        early.set_bloom(Some(Bloom { radius: 40.0, ..BLOOM })).unwrap();
        early.set_viewport(161, 121, 1.0).unwrap();
        early.set_bloom(Some(BLOOM)).unwrap();
        assert_eq!(draw(&mut early, &rings), draw(&mut renderer(Some(BLOOM)), &rings));
        early.set_bloom(None).unwrap();
        assert_eq!(draw(&mut early, &rings), draw(&mut renderer(None), &rings));
    }

    #[test]
    fn a_tiny_viewport_and_the_largest_blur_do_not_panic() {
        for (width, height) in [(1, 1), (3, 200), (5, 4)] {
            let mut renderer = Renderer::new();
            renderer.set_viewport(width, height, 8.0).unwrap();
            renderer.set_bloom(Some(Bloom { strength: 2.0, radius: 100.0 })).unwrap();
            draw(&mut renderer, &[(Figure { cx: 0.0, cy: 0.0, ..RING }, BlendMode::Screen)]);
        }
    }
}
