//! Surfaces: shapes computed per pixel around a center, with no memory.
//! Everything here is `fmath` and plain arithmetic, so a frame of surfaces
//! alone has the same bytes on every target.

use super::blend::{self, Blender, Pixel};
use super::{on_target, tile_bounds, Renderer, Viewport};
use crate::fmath::{cos_turns, turns};
use crate::schema::BlendMode;
use crate::surface::Ring;

/// The line's least half-width, in device pixels.
const LINE_FLOOR: f32 = 1.25;
/// How far light spills outside the line, as a fraction of `thickness`.
const HALO: f32 = 0.45;

/// 1 at 0, easing to exactly 0 at 1, so a ring has an edge to clip to.
#[inline(always)]
fn bump(q: f32) -> f32 {
    let k = (1.0 - q * q).max(0.0);
    k * k
}

impl Renderer {
    /// Draws `ring` over what the frame already holds. A no-op until a
    /// viewport is set.
    pub(crate) fn draw_ring(&mut self, ring: &Ring, mode: BlendMode) {
        let Some(vp) = self.viewport else { return };
        let reach = ring.radius + ring.thickness.max(LINE_FLOOR);
        let Some(area) = tile_bounds(&vp, ring.cx * vp.scale, ring.cy * vp.scale, reach * vp.scale + 2.0) else { return };
        on_target!(self, area, pixels => blend::dispatch_blend!(mode, B => ring_rows::<B, _>(pixels, vp, ring)));
    }
}

fn ring_rows<B: Blender, P: Pixel>(pixels: &mut [P], vp: Viewport, ring: &Ring) {
    let s = vp.scale;
    let (cx, cy, radius, tail) = (ring.cx * s, ring.cy * s, ring.radius * s, ring.thickness * s);
    // The line is a fraction of the glow, but never thinner than a pixel.
    let line = (tail * 0.16).max(LINE_FLOOR);
    let halo = (tail * HALO).max(line);
    let tail = tail.max(line);
    let (inner, outer) = ((radius - tail).max(0.0), radius + halo);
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
            ring_span::<B, P>(&mut row[left..hole_left], left as f32 + 0.5 - cx, dy, [radius, tail, line, halo], ring);
            ring_span::<B, P>(&mut row[hole_right..right], hole_right as f32 + 0.5 - cx, dy, [radius, tail, line, halo], ring);
        } else if left < right {
            ring_span::<B, P>(&mut row[left..right], left as f32 + 0.5 - cx, dy, [radius, tail, line, halo], ring);
        }
    }
}

/// Its own function so one long loop nest is not compiled as a whole.
#[inline(never)]
fn ring_span<B: Blender, P: Pixel>(row: &mut [P], dx0: f32, dy: f32, [radius, tail, line, halo]: [f32; 4], ring: &Ring) {
    let lobes = ring.symmetry as f32;
    for (i, pixel) in row.iter_mut().enumerate() {
        let dx = dx0 + i as f32;
        let d = (dx * dx + dy * dy).sqrt() - radius;
        let hot = bump((d / line).abs().min(1.0));
        // Quadratic toward the line, so the glow hugs it, and a shorter one
        // outside. The two meet at the line, where both are 1.
        let k = (1.0 - if d < 0.0 { -d / tail } else { d / halo }).max(0.0);
        let glow = k * k;
        let sweep = if ring.symmetry == 0 { 1.0 } else { 0.55 + 0.45 * cos_turns((turns(dy, dx) - ring.turn) * lobes) };
        let k = (0.72 * glow + 0.28 * hot) * sweep * ring.alpha;
        // Under half a level, which rounds to no change.
        if k < 1.0 / 512.0 {
            continue;
        }
        let mix = |c: usize| (ring.primary[c] + (ring.secondary[c] - ring.primary[c]) * hot) * k;
        P::composite::<B>([mix(0), mix(1), mix(2), k], pixel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: Ring = Ring {
        cx: 50.0,
        cy: 50.0,
        radius: 30.0,
        thickness: 10.0,
        alpha: 1.0,
        turn: 0.0,
        symmetry: 0,
        primary: [1.0, 0.0, 0.0],
        secondary: [1.0, 1.0, 1.0],
    };

    fn draw(ring: Ring, mode: BlendMode, scale: f32) -> Renderer {
        let mut renderer = Renderer::new();
        renderer.set_viewport(100, 100, scale).unwrap();
        renderer.draw_ring(&ring, mode);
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
        let lobed = |turn: f32| draw(Ring { symmetry: 2, turn, ..RING }, BlendMode::SourceOver, 1.0);
        let (side, bottom) = ((80, 50), (50, 80));
        let alpha = |frame: &Renderer, (x, y)| pixel(frame, x, y)[3];
        let (still, turned) = (lobed(0.0), lobed(0.25));
        assert!(alpha(&still, side) > 4 * alpha(&still, bottom));
        assert!(alpha(&turned, bottom) > 4 * alpha(&turned, side));
    }

    #[test]
    fn the_viewport_scale_scales_the_ring() {
        let half = Ring { cx: 25.0, cy: 25.0, radius: 15.0, thickness: 5.0, ..RING };
        // The line stays a pixel wide at least, so compare where neither
        // is at that floor.
        let big = Ring { thickness: 20.0, ..RING };
        let small = Ring { thickness: 10.0, ..half };
        assert_eq!(draw(small, BlendMode::Lighter, 2.0).frame(), draw(big, BlendMode::Lighter, 1.0).frame());
    }

    /// Each row is clipped to the ring. A clip that is too tight would cut
    /// pixels a slow draw of the whole frame lights.
    #[test]
    fn clipping_rows_cuts_nothing_off() {
        for (cx, cy, radius, thickness) in
            [(50.0, 50.0, 30.0, 10.0), (3.3, 97.1, 40.7, 60.0), (50.5, 49.2, 1.0, 3.0), (-20.0, 50.0, 60.4, 9.0), (50.0, 50.0, 45.0, 0.0)]
        {
            let ring = Ring { cx, cy, radius, thickness, symmetry: 3, turn: 0.1, ..RING };
            let clipped = draw(ring, BlendMode::Lighter, 1.0);
            let mut whole = vec![[0u8; 4]; 100 * 100];
            let line = (thickness * 0.16f32).max(1.25);
            let halo = (thickness * HALO).max(line);
            for (y, row) in whole.chunks_mut(100).enumerate() {
                let shape = [radius, thickness.max(line), line, halo];
                // `dx` is stepped from the row's first pixel, so a clipped
                // row starts elsewhere and can round differently.
                ring_span::<blend::Lighter, _>(row, 0.5 - cx, y as f32 + 0.5 - cy, shape, &ring);
            }
            let worst = clipped.frame().iter().zip(whole.as_flattened()).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(whole.iter().any(|px| px[3] > 0) && worst <= Some(1), "off by {worst:?} at {cx}, {cy}");
        }
    }

    #[test]
    fn a_ring_far_away_or_enormous_does_not_panic() {
        for (cx, cy, radius) in [(f32::MAX, 0.0, 1.0), (f32::MIN, f32::MAX, 9e5), (50.0, 50.0, 819_200.0), (1e9, 50.0, 1e9)] {
            draw(Ring { cx, cy, radius, thickness: radius, ..RING }, BlendMode::Screen, 4.0);
        }
    }

    #[test]
    fn color_never_exceeds_alpha() {
        for mode in [BlendMode::SourceOver, BlendMode::Lighter, BlendMode::Screen, BlendMode::ColorDodge] {
            let mut frame = draw(RING, mode, 1.0);
            frame.draw_ring(&Ring { cx: 60.0, alpha: 0.5, ..RING }, mode);
            assert!(frame.frame().chunks(4).all(|px| px[..3].iter().all(|c| *c <= px[3])), "{mode:?}");
        }
    }
}
