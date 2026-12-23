//! A surface layer: one shape computed per pixel around the emitter, with
//! no particles.
//!
//! What it shows depends only on its config and how long ago it started, so
//! there is nothing to simulate: `seek` works out where it is and `render`
//! draws it. Only arithmetic that IEEE 754 fixes to the last bit is used
//! here and in `render::surface`, so a frame of surfaces alone has the same
//! bytes on every target.

use crate::color::hex_to_rgb;
use crate::schema::{clamp_or_default, BlendMode, EmitterTrack, TriggerKind, MAX_EMITTER_TRACK_DURATION};
use crate::simulation::{bake_track, clamp_delta, sample_track, BakedTrack, GRID_RATE};
use serde::Deserialize;

/// Upper bound on a surface's `radius` and `thickness`, in logical px.
pub const MAX_SURFACE_RADIUS: f32 = 8192.0;
/// Upper bound on a surface's `startScale` and `endScale`.
pub const MAX_SURFACE_SCALE: f32 = 100.0;
/// Upper bound on a surface's `symmetry`.
pub const MAX_SURFACE_SYMMETRY: u32 = 64;
/// Lower bound on a surface's `period`, in seconds.
pub const MIN_SURFACE_PERIOD: f32 = 0.1;
/// Bound on `rotation`, in degrees, and `spin`, in degrees per second.
pub const MAX_SURFACE_ANGLE: f32 = 100_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SurfaceShape {
    /// A bright line with a glow trailing inward.
    Ring,
    /// A magic circle around a star.
    Seal,
    /// A flower of three rings of petals.
    Petals,
}

impl SurfaceShape {
    /// The `thickness` and `symmetry` of a config that leaves them out.
    fn defaults(self) -> (f32, u32) {
        match self {
            Self::Ring => (24.0, 0),
            Self::Seal => (2.0, 7),
            Self::Petals => (2.0, 9),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum SurfacePlayback {
    /// One instance that follows the emitter for the whole effect.
    Continuous,
    /// Starts over at each burst and stays where it fired.
    Burst,
}

/// The body of a surface layer, beside the fields every layer has.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SurfaceConfig {
    pub surface: SurfaceShape,
    pub playback: SurfacePlayback,
    pub blend_mode: BlendMode,
    pub radius: f32,
    /// `None` is the shape's own default, as is `symmetry`'s.
    #[serde(default)]
    pub thickness: Option<f32>,
    #[serde(default = "one")]
    pub start_scale: f32,
    #[serde(default = "one")]
    pub end_scale: f32,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub spin: f32,
    /// Seconds a seal or petals take to move through one loop.
    #[serde(default = "default_period")]
    pub period: f32,
    #[serde(default)]
    pub symmetry: Option<u32>,
    #[serde(default)]
    pub fade_in: f32,
    /// `None` is all of a burst's life, and no fade for a continuous one.
    #[serde(default)]
    pub fade_out: Option<f32>,
    /// Seconds a burst lasts. Required for one, unused otherwise.
    #[serde(default)]
    pub life: Option<f32>,
    pub primary_color: String,
    pub secondary_color: String,
    /// The track this layer follows, already moved by its offset. Filled in
    /// by the parser, never read from the body.
    #[serde(skip)]
    pub track: Option<EmitterTrack>,
}

fn default_period() -> f32 {
    6.0
}

fn one() -> f32 {
    1.0
}

impl SurfaceConfig {
    /// Clamps every field into range and returns the names of those that
    /// changed. An error is a config no clamping can repair.
    pub fn clamp_to_bounds(&mut self) -> Result<Vec<&'static str>, String> {
        if self.playback == SurfacePlayback::Burst && self.life.is_none() {
            return Err("burst playback needs life, in seconds".into());
        }
        let mut changed = Vec::new();
        let seconds = MAX_EMITTER_TRACK_DURATION;
        let mut clamp = |value: &mut f32, min: f32, max: f32, default: f32, name: &'static str| {
            let fixed = clamp_or_default(*value, min, max, default);
            if fixed.to_bits() != value.to_bits() {
                *value = fixed;
                changed.push(name);
            }
        };
        clamp(&mut self.radius, 0.0, MAX_SURFACE_RADIUS, 0.0, "radius");
        if let Some(thickness) = &mut self.thickness {
            clamp(thickness, 0.0, MAX_SURFACE_RADIUS, 0.0, "thickness");
        }
        clamp(&mut self.start_scale, 0.0, MAX_SURFACE_SCALE, 1.0, "startScale");
        clamp(&mut self.end_scale, 0.0, MAX_SURFACE_SCALE, 1.0, "endScale");
        clamp(&mut self.rotation, -MAX_SURFACE_ANGLE, MAX_SURFACE_ANGLE, 0.0, "rotation");
        clamp(&mut self.spin, -MAX_SURFACE_ANGLE, MAX_SURFACE_ANGLE, 0.0, "spin");
        clamp(&mut self.period, MIN_SURFACE_PERIOD, seconds, default_period(), "period");
        clamp(&mut self.fade_in, 0.0, seconds, 0.0, "fadeIn");
        if let Some(fade_out) = &mut self.fade_out {
            clamp(fade_out, 0.0, seconds, 0.0, "fadeOut");
        }
        if let Some(life) = &mut self.life {
            clamp(life, 0.0, seconds, 0.0, "life");
        }
        // Two points make a line, not a star, and one petal is no flower.
        let least = if self.surface == SurfaceShape::Ring || self.symmetry == Some(0) { 0 } else { 3 };
        let least = if self.surface == SurfaceShape::Petals { 3 } else { least };
        if let Some(symmetry) = &mut self.symmetry {
            let fixed = (*symmetry).clamp(least, MAX_SURFACE_SYMMETRY);
            if fixed != *symmetry {
                *symmetry = fixed;
                changed.push("symmetry");
            }
        }
        Ok(changed)
    }

    /// Settings that need an end to work towards, which a continuous
    /// surface has only when the effect has a track.
    pub fn track_warning(&self) -> Option<&'static str> {
        let unused = self.playback == SurfacePlayback::Continuous
            && self.track.is_none()
            && (self.start_scale != self.end_scale || self.fade_out.is_some_and(|seconds| seconds > 0.0));
        unused.then_some("endScale and fadeOut do nothing on a continuous surface without an emitterTrack")
    }
}

/// A surface to draw, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(feature = "render"), allow(dead_code))]
pub(crate) struct Figure {
    pub shape: SurfaceShape,
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    /// How far a ring's glow trails inward, or how wide a finer line glows.
    pub thickness: f32,
    pub alpha: f32,
    /// How far it is turned, in turns, 0..1.
    pub turn: f32,
    /// Lobes of a ring (0 is even all the way round), points of a seal's
    /// star (0 is no star), or petals.
    pub symmetry: u32,
    /// Where a seal or petals are in their loop, 0..1.
    pub phase: f32,
    pub primary: [f32; 3],
    pub secondary: [f32; 3],
}

/// The one instance a surface can have on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Instance {
    x: f32,
    y: f32,
    /// Seconds since it started. f64, because live playback adds to it for
    /// as long as the host runs.
    age: f64,
    /// Seconds from start to end. `None` for a continuous surface driven
    /// live, which has no end.
    span: Option<f64>,
}

/// A surface layer being played.
pub(crate) struct Surface {
    config: SurfaceConfig,
    primary: [f32; 3],
    secondary: [f32; 3],
    track: Option<BakedTrack>,
    now: Option<Instance>,
}

impl Surface {
    pub fn new(config: SurfaceConfig) -> Self {
        Self {
            primary: hex_to_rgb(&config.primary_color),
            secondary: hex_to_rgb(&config.secondary_color),
            track: config.track.as_ref().map(bake_track),
            config,
            now: None,
        }
    }

    pub fn config(&self) -> &SurfaceConfig {
        &self.config
    }

    /// Changes the look and keeps the running instance, which means
    /// something else in the other playback, so the two must share one.
    pub fn set_config(&mut self, config: SurfaceConfig) {
        *self = Self { now: self.now, ..Self::new(config) };
        if self.config.playback == SurfacePlayback::Burst {
            if let Some(now) = &mut self.now {
                now.span = self.config.life.map(f64::from);
            }
        }
    }

    /// Moves a continuous surface, starting it if it is not running. A
    /// burst stays where it fired.
    pub fn set_emitter(&mut self, x: f32, y: f32) {
        if self.config.playback == SurfacePlayback::Continuous {
            let age = self.now.map_or(0.0, |now| now.age);
            self.now = Some(Instance { x: finite(x), y: finite(y), age, span: None });
        }
    }

    pub fn trigger_burst(&mut self, x: f32, y: f32) {
        if self.config.playback == SurfacePlayback::Burst {
            let span = self.config.life.map(f64::from);
            self.now = Some(Instance { x: finite(x), y: finite(y), age: 0.0, span });
        }
    }

    pub fn advance(&mut self, dt: f32) {
        if let Some(now) = &mut self.now {
            now.age += clamp_delta(dt) as f64;
            if self.config.playback == SurfacePlayback::Continuous {
                now.span = None;
            }
        }
    }

    /// Shows the surface as it is at `time` seconds into the effect, which
    /// the caller has clamped to the track, for a layer that starts
    /// `delay_steps` in. Unlike a particle layer it is not snapped to the
    /// 1/60 s grid. A no-op without a track.
    pub fn seek(&mut self, time: f32, delay_steps: u32) {
        let Some(track) = &self.track else { return };
        let delay = delay_steps as f64 / GRID_RATE;
        // The delay and the trigger were each rounded to f32 or to the grid,
        // so "at" can come out an instant early. An f32's own spacing is
        // the most that can be.
        let slack = 1e-6 + time as f64 * f32::EPSILON as f64;
        let local = time as f64 - delay;
        self.now = if local < -slack {
            None
        } else {
            match self.config.playback {
                SurfacePlayback::Continuous => {
                    let (x, y, _, _) = sample_track(&track.keyframes, local.max(0.0) as f32);
                    let span = (track.duration_cap as f64 - delay).max(0.0);
                    Some(Instance { x, y, age: local.max(0.0), span: Some(span) })
                }
                SurfacePlayback::Burst => {
                    let started = |at: f32| at as f64 <= local + slack;
                    let bursts = track.triggers.iter().filter(|trigger| trigger.kind == TriggerKind::Burst);
                    // Before the pre-roll means at its start, as it does
                    // for particles.
                    let last = bursts.map(|trigger| trigger.time.max(-track.preroll)).rfind(|&at| started(at));
                    last.map(|at| {
                        let (x, y, _, _) = sample_track(&track.keyframes, at);
                        Instance { x, y, age: (local - at as f64).max(0.0), span: self.config.life.map(f64::from) }
                    })
                }
            }
        };
    }

    /// What to draw now, or `None` when nothing would show.
    pub fn figure(&self, opacity: f32) -> Option<Figure> {
        let c = &self.config;
        let now = self.now?;
        let burst = c.playback == SurfacePlayback::Burst;
        if burst && now.span.is_none_or(|life| now.age >= life) {
            return None;
        }

        let progress = match now.span {
            Some(span) if span > 0.0 => (now.age / span).min(1.0) as f32,
            _ => 0.0,
        };
        // A burst starts fast and eases to rest, like a shockwave.
        let rest = 1.0 - progress;
        let progress = if burst { 1.0 - rest * rest * rest } else { progress };
        let scale = c.start_scale + (c.end_scale - c.start_scale) * progress;

        let mut alpha = opacity * ramp(now.age, c.fade_in);
        if let Some(span) = now.span {
            let fade_out = c.fade_out.or(c.life.filter(|_| burst)).unwrap_or(0.0);
            alpha *= ramp(span - now.age, fade_out);
        }

        let wrapped = |turns: f64| (turns - turns.floor()) as f32;
        let (thickness, symmetry) = c.surface.defaults();
        let radius = c.radius * scale;
        (alpha > 0.0 && radius > 0.0).then_some(Figure {
            shape: c.surface,
            cx: now.x,
            cy: now.y,
            radius,
            thickness: c.thickness.unwrap_or(thickness) * scale,
            alpha,
            turn: wrapped((c.rotation as f64 + c.spin as f64 * now.age) / 360.0),
            symmetry: c.symmetry.unwrap_or(symmetry),
            phase: wrapped(now.age / c.period as f64),
            primary: self.primary,
            secondary: self.secondary,
        })
    }
}

/// 0 to 1 over the first `length` seconds, easing at both ends. 1
/// throughout when there is no length.
fn ramp(at: f64, length: f32) -> f32 {
    if length <= 0.0 {
        return 1.0;
    }
    let k = (at / length as f64).clamp(0.0, 1.0) as f32;
    k * k * (3.0 - 2.0 * k)
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::testing::{layered, ring as layer};
    use crate::effect::{parse_effect, LayerBody};
    use serde_json::{json, Value};

    /// A ring on `flat()`'s track: x runs from 20 to 180 over 4 s, with a
    /// burst at 1 s. `track` replaces fields of the track.
    fn surface(extra: Value, track: Value) -> Surface {
        let mut effect = layered(vec![layer("a", extra)]);
        effect["emitterTrack"].as_object_mut().unwrap().extend(track.as_object().unwrap().clone());
        match parse_effect(effect).unwrap().effect.layers.remove(0).body {
            LayerBody::Surface(config) => Surface::new(config),
            LayerBody::Particles(_) => unreachable!(),
        }
    }

    fn at(surface: &mut Surface, time: f32) -> Option<Figure> {
        surface.seek(time, 0);
        surface.figure(1.0)
    }

    const BURST: fn(Value) -> Value = |extra| {
        let mut body = json!({ "playback": "burst", "life": 1.0 });
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body
    };

    fn bursts(times: &[f32]) -> Value {
        json!({ "triggers": times.iter().map(|time| json!({ "time": time, "kind": "burst" })).collect::<Vec<_>>() })
    }

    #[test]
    fn a_continuous_ring_follows_the_path_and_scales_over_the_effect() {
        let mut ring = surface(json!({ "startScale": 0.5, "endScale": 1.5, "fadeOut": 1.0 }), json!({}));
        let (start, middle) = (at(&mut ring, 0.0).unwrap(), at(&mut ring, 2.0).unwrap());
        assert_eq!((start.cx, start.radius, start.thickness, start.alpha), (20.0, 20.0, 12.0, 1.0));
        assert_eq!((middle.cx, middle.radius, middle.thickness), (100.0, 40.0, 24.0));
        assert_eq!(at(&mut ring, 3.5).unwrap().alpha, 0.5);
        assert_eq!(at(&mut ring, 4.0), None, "the fade ends with the effect");
    }

    #[test]
    fn each_shape_has_its_own_defaults_and_loops_once_a_period() {
        let figure = |extra: Value, time| at(&mut surface(extra, json!({})), time).unwrap();
        for (shape, thickness, symmetry) in [("ring", 24.0, 0), ("seal", 2.0, 7), ("petals", 2.0, 9)] {
            let plain = figure(json!({ "surface": shape, "thickness": null }), 1.5);
            assert_eq!((plain.thickness, plain.symmetry, plain.phase), (thickness, symmetry, 0.25), "{shape}");
        }
        let phase = |time| figure(json!({ "surface": "seal", "period": 1.0 }), time).phase;
        assert_eq!([0.0, 0.25, 1.0, 3.75].map(phase), [0.0, 0.25, 0.0, 0.75]);
    }

    #[test]
    fn a_delayed_ring_starts_late_and_still_ends_with_the_effect() {
        let mut ring = surface(json!({ "endScale": 3.0 }), json!({}));
        let mut at = |time: f32| {
            ring.seek(time, 60);
            ring.figure(1.0)
        };
        assert_eq!(at(0.99), None);
        assert_eq!(at(1.0).map(|ring| (ring.cx, ring.radius)), Some((20.0, 40.0)));
        assert_eq!(at(4.0).map(|ring| ring.radius), Some(120.0));
    }

    #[test]
    fn a_burst_stays_where_it_fired_and_eases_out() {
        let mut ring = surface(BURST(json!({ "startScale": 0.0 })), json!({}));
        assert_eq!(at(&mut ring, 0.999), None);
        let (early, late) = (at(&mut ring, 1.25).unwrap(), at(&mut ring, 1.5).unwrap());
        assert_eq!((early.cx, late.cx), (60.0, 60.0));
        // 1 - (1 - t)^3, and a fade over the whole life.
        assert_eq!((early.radius, late.radius), (40.0 * 0.578125, 40.0 * 0.875));
        assert_eq!((early.alpha, late.alpha), (0.84375, 0.5));
        assert_eq!(at(&mut ring, 2.0), None, "over at the end of its life");
    }

    #[test]
    fn the_newest_burst_wins() {
        let mut ring = surface(BURST(json!({})), bursts(&[1.5, 1.0]));
        assert_eq!(at(&mut ring, 1.25).unwrap().cx, 60.0);
        assert_eq!(at(&mut ring, 1.75).unwrap().cx, 80.0);
    }

    #[test]
    fn a_burst_before_the_preroll_fires_at_its_start() {
        let mut ring = surface(BURST(json!({ "fadeOut": 0.0 })), bursts(&[-9.0]));
        // The pre-roll is half a second, so half its life is left at 0.
        assert!(at(&mut ring, 0.0).is_some() && at(&mut ring, 0.49).is_some());
        assert_eq!(at(&mut ring, 0.5), None);
    }

    #[test]
    fn a_burst_shows_at_the_very_time_it_was_authored_for() {
        // Neither the times nor the delays are exact in binary, so a plain
        // comparison misses some of these by one rounding.
        for tenth in 1..3000u32 {
            let trigger = tenth as f32 / 10.0;
            let mut ring = surface_with_delay(trigger);
            ring.seek((tenth + 7) as f32 / 10.0, 42);
            assert!(ring.figure(1.0).is_some(), "burst at {trigger} s, 0.7 s late");
        }
    }

    fn surface_with_delay(trigger: f32) -> Surface {
        let mut track = bursts(&[trigger]);
        track["duration"] = json!(600.0);
        surface(BURST(json!({})), track)
    }

    #[test]
    fn a_ring_turns_by_its_spin() {
        let mut ring = surface(json!({ "rotation": 90.0, "spin": -180.0, "symmetry": 3 }), json!({}));
        assert_eq!(at(&mut ring, 0.0).unwrap().turn, 0.25);
        assert_eq!(at(&mut ring, 1.0).unwrap().turn, 0.75);
    }

    #[test]
    fn a_continuous_ring_driven_live_waits_for_an_emitter_and_never_ends() {
        let mut ring = surface(json!({ "endScale": 3.0, "fadeOut": 1.0, "fadeIn": 0.1 }), json!({}));
        ring.advance(0.1);
        assert_eq!(ring.figure(1.0), None);
        ring.set_emitter(10.0, 20.0);
        for _ in 0..100 {
            ring.advance(0.1);
        }
        ring.set_emitter(30.0, f32::NAN);
        let now = ring.figure(0.5).unwrap();
        assert_eq!((now.cx, now.cy, now.radius, now.alpha), (30.0, 0.0, 40.0, 0.5));
    }

    #[test]
    fn a_live_burst_matches_the_same_age_in_a_seek() {
        let (mut live, mut baked) = (surface(BURST(json!({})), json!({})), surface(BURST(json!({})), json!({})));
        live.advance(0.1);
        live.trigger_burst(60.0, 50.0);
        live.set_emitter(0.0, 0.0);
        for _ in 0..4 {
            live.advance(0.0625);
        }
        assert_eq!(live.figure(1.0), at(&mut baked, 1.25));
        // One stall counts as 0.1 s, as it does for particles.
        live.advance(9.0);
        assert!(live.figure(1.0).is_some());
        for _ in 0..7 {
            live.advance(0.1);
        }
        assert_eq!(live.figure(1.0), None);
    }

    #[test]
    fn seeking_does_not_depend_on_earlier_seeks() {
        let make = || surface(BURST(json!({ "spin": 50.0, "symmetry": 2 })), bursts(&[0.5, 1.0, 3.0]));
        let mut scrubbed = make();
        for time in [3.2, 0.6, 1.0, 0.1, 3.9, 1.4] {
            assert_eq!(at(&mut scrubbed, time), at(&mut make(), time), "t={time}");
        }
    }
}
