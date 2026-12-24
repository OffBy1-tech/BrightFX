//! Sine and angle from add, multiply, divide, floor, and square root alone.
//!
//! IEEE 754 fixes the result of each of those to the last bit, and Rust
//! neither fuses nor reorders them, so these give the same bits on every
//! target. The standard library's `sin` and `atan2` do not: they come from
//! the platform. Angles are in turns, so wrapping one is exact.

use std::f32::consts::TAU;

/// cos(TAU * x), within 4e-6.
#[inline(always)]
pub(crate) fn cos_turns(x: f32) -> f32 {
    let f = x - (x + 0.5).floor();
    // cos(TAU f) = sin(TAU a), with a in -0.25..=0.25.
    let z = (0.25 - f.abs()) * TAU;
    let z2 = z * z;
    z * (1.0 + z2 * (-1.0 / 6.0 + z2 * (1.0 / 120.0 + z2 * (-1.0 / 5040.0 + z2 / 362_880.0))))
}

/// sin(TAU * x), as close.
#[inline(always)]
pub(crate) fn sin_turns(x: f32) -> f32 {
    cos_turns(x - 0.25)
}

/// The angle of (x, y) in turns, -0.5..=0.5, within 2e-5. 0 at the origin.
#[inline(always)]
pub(crate) fn turns(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let q = least(ax, ay) / most(most(ax, ay), 1e-9);
    let s = q * q;
    let a = q * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1)))) / TAU;
    let a = if ay > ax { 0.25 - a } else { a };
    let a = if x < 0.0 { 0.5 - a } else { a };
    if y < 0.0 { -a } else { a }
}

/// The smaller of two numbers. `f32::min` also promises which it returns if
/// one is NaN, which wasm has no instruction for: there it is three compares.
#[inline(always)]
pub(crate) fn least(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}

/// The larger of two numbers, neither of them NaN.
#[inline(always)]
pub(crate) fn most(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cos_turns_is_close_everywhere_and_repeats() {
        for i in -4000..4000 {
            let x = i as f32 / 1000.0;
            let error = cos_turns(x) as f64 - (x as f64 * std::f64::consts::TAU).cos();
            assert!(error.abs() < 4e-6, "cos_turns({x}) is off by {error}");
        }
        assert_eq!(cos_turns(0.375), cos_turns(-7.625));
    }

    #[test]
    fn turns_is_close_all_the_way_round() {
        for i in -499..500 {
            let angle = i as f64 / 1000.0;
            let (y, x) = (angle * std::f64::consts::TAU).sin_cos();
            for r in [0.01, 1.0, 5000.0] {
                let error = turns((y * r) as f32, (x * r) as f32) as f64 - angle;
                assert!(error.abs() < 2e-5, "{angle} turns at {r} is off by {error}");
            }
        }
        assert_eq!(turns(0.0, 0.0), 0.0);
    }

    /// The point of the module. These were recorded on arm64 macOS; a
    /// target that computes anything else would draw different frames.
    #[test]
    fn the_bits_are_the_same_on_every_target() {
        let hash = (0..20_000).fold(0u64, |hash, i| {
            let x = i as f32 * 0.00137 - 13.0;
            let bits = [cos_turns(x), turns(x, 3.7 - x * 0.31)].map(f32::to_bits);
            bits.iter().fold(hash, |hash, &bits| (hash ^ bits as u64).wrapping_mul(0x0000_0100_0000_01b3))
        });
        assert_eq!(hash, HASH, "{hash:#x}");
    }
    const HASH: u64 = 0x3933_a1be_da8c_a56e;
}
