use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::particle::MAX_PARTICLES;

/// The config schema version this build writes. Version 2 added the
/// `random-palette` colour mode; version 3 the `capsule` shape and
/// `spinDirection`; version 4 `cullMargin`; version 5 `emitterTrack.preroll`
/// and negative keyframe and trigger times. Nothing was renamed or removed,
/// so an older config is a valid current body once relabelled
/// (`spinDirection`, `cullMargin`, and `preroll` default).
pub const SCHEMA_VERSION: u32 = 5;

/// The version whose files hold a `layers` array instead of one flat body.
/// Read by `AbiSimulation::set_config` alone: `ParticleFxConfig` and
/// everything typed as one stay at `SCHEMA_VERSION`. Not final until a
/// release carries it.
pub const LAYERED_SCHEMA_VERSION: u32 = 6;

/// The oldest config schema version this build still reads. `AbiSimulation`
/// accepts `MIN_SCHEMA_VERSION..=SCHEMA_VERSION`, migrates an older config
/// forward on load, and rejects anything else -- so a build that predates
/// a version reports "unsupported schemaVersion" rather than misreading it.
pub const MIN_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ParticleShape {
    Circle,
    SparkleStar,
    GlowDisc,
    Ring,
    ShardCrystal,
    PlasmaOrb,
    SmokePuff,
    LightningBolt,
    Bubble,
    Heart,
    SakuraPetal,
    Diamond,
    Rune,
    /// A rounded rectangle 2.3 times as long as it is wide; `size` is its
    /// half-length.
    Capsule,
}

impl ParticleShape {
    /// Every shape, in declaration order. For hosts and tools that list or
    /// render them all; `every_shape_is_in_all_once` keeps it complete.
    pub const ALL: [ParticleShape; 14] = [
        ParticleShape::Circle,
        ParticleShape::SparkleStar,
        ParticleShape::GlowDisc,
        ParticleShape::Ring,
        ParticleShape::ShardCrystal,
        ParticleShape::PlasmaOrb,
        ParticleShape::SmokePuff,
        ParticleShape::LightningBolt,
        ParticleShape::Bubble,
        ParticleShape::Heart,
        ParticleShape::SakuraPetal,
        ParticleShape::Diamond,
        ParticleShape::Rune,
        ParticleShape::Capsule,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BlendMode {
    SourceOver,
    Lighter,
    Screen,
    ColorDodge,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EmissionPattern {
    Trail,
    RadialBurst,
    VortexSpiral,
    Fountain,
    Orbit,
    DirectionalCone,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ColorMode {
    Single,
    GradientLifetime,
    RainbowCycle,
    SpeedResponsive,
    MultiPalette,
    /// Each particle is dealt one `color_stops` entry, uniformly, and keeps
    /// it for life. Offsets do not weight the pick; they set the order the
    /// stops are dealt from, which is what a live stop edit follows.
    RandomPalette,
}

/// Which way particles turn. Each particle draws a signed rotation speed
/// `v` uniformly from `rotationSpeedMin..rotationSpeedMax`; this decides
/// what happens to its sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SpinDirection {
    /// The particle turns at `v` as drawn: the range's sign sets the
    /// direction (a positive range turns clockwise, a range spanning zero
    /// gives both), as before this field existed.
    #[default]
    Fixed,
    /// The particle turns at `v` or `-v`, a coin flip at spawn, so speeds
    /// are symmetric about zero: a positive range gives magnitudes from it
    /// in both directions, and a range spanning zero gives speeds up to
    /// the larger of `|min|` and `|max|` either way. The flip draws from
    /// the motion RNG, so switching a config between the two re-lays out
    /// the whole effect, as changing any motion field does.
    Random,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SizeCurve {
    LinearShrink,
    GrowShrink,
    Constant,
    PopFade,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Elemental,
    Cyber,
    Cosmic,
    Nature,
    Magic,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ColorStop {
    pub offset: f32,
    pub color: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum TriggerKind {
    Burst,
    StartContinuous,
    StopContinuous,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmitterKeyframe {
    pub time: f32,
    pub x: f32,
    pub y: f32,
    pub vx: Option<f32>,
    pub vy: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmitterTrigger {
    pub time: f32,
    pub kind: TriggerKind,
}

/// Upper bound for `EmitterTrack.duration`, enforced by `clamp_to_bounds`
/// and used as a hard ceiling by `Simulation::seek` even for configs that
/// skip clamping -- keeps a corrupt or malicious `duration` from driving an
/// unbounded number of step iterations.
///
/// Public so track generators (`brightfx-tracks`) can refuse to bake
/// triggers the simulation will never reach instead of discovering the
/// ceiling only when `seek` silently stops short of them.
pub const MAX_EMITTER_TRACK_DURATION: f32 = 600.0;

/// Upper bound for `EmitterTrack.preroll`, in seconds. A pre-roll only needs
/// to cover one particle lifetime (5 s at the `lifetimeMax` ceiling); 60 s
/// is a sanity limit that caps the extra replay at 3600 steps. Public so
/// generators (`brightfx-tracks`) clamp the same way the core does.
pub const MAX_PREROLL: f32 = 60.0;

/// `value` clamped into `min..=max`, with a NaN (which `f32::clamp` passes
/// through) read as `default`: as if the field had been left out. The
/// infinities are the range's ends. The rule `clamp_to_bounds` applies to
/// every ranged field, public so generators (`brightfx-tracks`) sanitize
/// the same way rather than restating it. As with `f32::clamp`, `min` must
/// be at most `max` and neither may be NaN, or it panics; a NaN `default`
/// is returned as NaN.
pub fn clamp_or_default(value: f32, min: f32, max: f32, default: f32) -> f32 {
    if value.is_nan() { default.clamp(min, max) } else { value.clamp(min, max) }
}

/// `preroll` as the core reads it: clamped into `0..=MAX_PREROLL`, so +inf
/// (what serde reads from a JSON number past f32) is the longest pre-roll,
/// as it is the longest `duration`, and NaN is 0. Then snapped up to the
/// 1/60 s grid point at or after it (the rule `seek` applies to every
/// time), so the pre-roll is a whole number of steps and the timeline's
/// first step starts on the grid. The snapped value is `steps / 60`, the
/// nearest f32 to the grid point, which snaps to the same step again, so
/// sanitizing twice changes nothing. Seconds on the grid, such as 0.5 and
/// 5, come through unchanged.
pub fn sanitize_preroll(preroll: f32) -> f32 {
    snap_up_to_grid(preroll, MAX_PREROLL).0
}

/// `seconds` clamped into `0..=max` (NaN is 0) and snapped up to the
/// 1/60 s grid, as seconds and as whole steps.
pub(crate) fn snap_up_to_grid(seconds: f32, max: f32) -> (f32, u32) {
    let steps = crate::simulation::grid_step(clamp_or_default(seconds, 0.0, max, 0.0));
    ((steps as f64 / crate::simulation::GRID_RATE) as f32, steps)
}

/// Upper bound on `cullMargin`, in logical px. A sanity limit, well past any
/// real frame (`MAX_VIEWPORT_SIDE` is 8192 device px), not a numeric one.
/// `clamp_to_bounds` caps a larger margin here and raises a negative one to
/// 0, reporting `cullMargin`. Public, like `MAX_PREROLL`, so wrappers and
/// their docs cite one value.
pub const MAX_CULL_MARGIN: f32 = 10_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmitterTrack {
    pub duration: f32,
    /// Schema version 5. Seconds the timeline runs before t=0, so that
    /// `seek(0)` returns the pool after that much playback instead of an
    /// empty one. Keyframes and triggers may be authored at negative times
    /// down to `-preroll`; a trigger earlier than that fires at the start.
    /// Snapped up to the 1/60 s grid (see `sanitize_preroll`). Omitted (and
    /// written as nothing) when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub preroll: f32,
    pub keyframes: Vec<EmitterKeyframe>,
    pub triggers: Vec<EmitterTrigger>,
}

impl EmitterTrack {
    /// The track's part of `ParticleFxConfig::clamp_to_bounds`, by itself
    /// for a layered effect, whose track is not in any one layer.
    pub(crate) fn clamp_to_bounds(&mut self) -> Vec<&'static str> {
        let mut changed = Vec::new();
        let duration = clamp_or_default(self.duration, 0.0, MAX_EMITTER_TRACK_DURATION, 0.0);
        if duration.to_bits() != self.duration.to_bits() {
            self.duration = duration;
            changed.push("emitterTrack.duration");
        }
        let preroll = sanitize_preroll(self.preroll);
        if preroll.to_bits() != self.preroll.to_bits() {
            self.preroll = preroll;
            changed.push("emitterTrack.preroll");
        }
        changed
    }
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// Replaces Mouseflare's cursor-specific spawn fields (`spawnRateOnMove`,
/// `spawnBurstOnClick`, `spawnRateIdle`) with the same shape, driven by
/// whatever position/velocity the host feeds `Simulation::set_emitter`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmitterConfig {
    pub spawn_rate_while_active: f32,
    pub spawn_burst_size: u32,
    pub spawn_rate_idle: f32,
    pub emission_pattern: EmissionPattern,
    pub emission_angle: f32,
    pub emission_spread: f32,
    pub velocity_inheritance: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParticleFxConfig {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub category: Category,
    pub description: String,
    pub author: Option<String>,
    pub icon: String,

    pub emitter: EmitterConfig,
    /// Optional keyframed authoring data. When present, `Simulation::seek`
    /// can drive the whole effect standalone for preview/export.
    pub emitter_track: Option<EmitterTrack>,

    pub shape: ParticleShape,
    pub blend_mode: BlendMode,
    pub glow_bloom: bool,
    pub glow_radius: f32,

    pub initial_speed_min: f32,
    pub initial_speed_max: f32,
    pub gravity_x: f32,
    pub gravity_y: f32,
    pub drag: f32,
    pub turbulence: f32,
    pub vortex_attraction: f32,
    pub rotation_speed_min: f32,
    pub rotation_speed_max: f32,
    /// Optional; configs written before schema version 3 omit it and get
    /// `fixed`.
    #[serde(default)]
    pub spin_direction: SpinDirection,

    pub lifetime_min: f32,
    pub lifetime_max: f32,
    /// Optional; schema version 3 and earlier omit it. Logical px. When set
    /// and the host has given the simulation bounds, a particle is removed
    /// once its center is more than this far outside them, after it has been
    /// inside that area once. A particle outside the area that is moving away
    /// from it is removed too, so an emitter placed off-screen works with any
    /// margin. `None` never culls.
    #[serde(default)]
    pub cull_margin: Option<f32>,
    pub start_size: f32,
    pub peak_size: f32,
    pub end_size: f32,
    pub size_curve: SizeCurve,

    pub color_mode: ColorMode,
    pub primary_color: String,
    pub secondary_color: String,
    pub accent_color: String,
    pub color_stops: Option<Vec<ColorStop>>,
    pub rainbow_speed: f32,
    pub start_alpha: f32,
    pub peak_alpha: f32,
    pub end_alpha: f32,

    pub sound_on_spawn: Option<bool>,
}

impl ParticleFxConfig {
    /// Advisory warnings for a config that will overflow the particle
    /// pool. The pool holds `MAX_PARTICLES` and evicts the oldest particle
    /// when full, so a config whose worst-case population (the larger
    /// effective spawn rate x the longest lifetime, plus one burst)
    /// exceeds it can lose particles mid-life, silently. An upper bound
    /// for a single burst: `cullMargin` removing particles early and
    /// repeated bursts from a track or host are not modelled. Call after
    /// `clamp_to_bounds`; the config is not changed.
    pub fn pool_warnings(&self) -> Vec<String> {
        // Idle emission is `rate * 0.3` particles per frame-equivalent,
        // at most one (see `Simulation::step`), at any host refresh rate
        // (a step of 1 to 1.1 frames draws once, so up to 10% short).
        let idle = (self.emitter.spawn_rate_idle * 0.3).min(1.0);
        let rate = self.emitter.spawn_rate_while_active.max(idle);
        let peak = rate * self.lifetime_max + self.emitter.spawn_burst_size as f32;
        if peak > MAX_PARTICLES as f32 {
            vec![format!(
                "particle pool: up to ~{} live particles (spawn rate {rate} x lifetimeMax {} + burst {}) \
                 exceeds the pool of {MAX_PARTICLES}; the oldest are evicted mid-life",
                peak.round(),
                self.lifetime_max,
                self.emitter.spawn_burst_size,
            )]
        } else {
            Vec::new()
        }
    }

    /// Clamps every numeric field with a documented valid range (per
    /// Mouseflare's original `fxEditor.ts` comments) into that range,
    /// tolerating out-of-range values from hand-edited JSON instead of
    /// rejecting the whole config. A NaN is read as the field's default, as
    /// if it had been left out: `ParticleFxConfig::default()`'s value, no
    /// `cullMargin` (no culling, which is also what a JS host's NaN becomes,
    /// as `JSON.stringify` writes it as `null`), and 0 for a track's
    /// `duration` and a colour stop's `offset`, as the simulation reads them.
    /// Returns the field names that were changed, so a host UI can surface
    /// a warning. `Simulation::new` and `set_config` apply it too, so a
    /// config built in code plays as the ABI would play it; call it
    /// yourself for the report.
    pub fn clamp_to_bounds(&mut self) -> Vec<&'static str> {
        let mut changed = Vec::new();
        // Before the closure below, which holds `changed` until its last use.
        if self.cull_margin.is_some_and(f32::is_nan) {
            self.cull_margin = None;
            changed.push("cullMargin");
        }
        let d = Self::default();
        let mut clamp = |value: &mut f32, min: f32, max: f32, default: f32, name: &'static str| {
            let clamped = clamp_or_default(*value, min, max, default);
            if clamped.to_bits() != value.to_bits() {
                *value = clamped;
                changed.push(name);
            }
        };

        clamp(&mut self.emitter.spawn_rate_while_active, 0.0, 20.0, d.emitter.spawn_rate_while_active, "emitter.spawnRateWhileActive");
        clamp(&mut self.emitter.spawn_rate_idle, 0.0, 5.0, d.emitter.spawn_rate_idle, "emitter.spawnRateIdle");
        clamp(&mut self.emitter.emission_angle, 0.0, 360.0, d.emitter.emission_angle, "emitter.emissionAngle");
        clamp(&mut self.emitter.emission_spread, 0.0, 360.0, d.emitter.emission_spread, "emitter.emissionSpread");
        clamp(&mut self.emitter.velocity_inheritance, 0.0, 1.0, d.emitter.velocity_inheritance, "emitter.velocityInheritance");
        clamp(&mut self.glow_radius, 0.0, 30.0, d.glow_radius, "glowRadius");
        clamp(&mut self.initial_speed_min, 0.0, 15.0, d.initial_speed_min, "initialSpeedMin");
        clamp(&mut self.initial_speed_max, 0.0, 15.0, d.initial_speed_max, "initialSpeedMax");
        clamp(&mut self.gravity_x, -3.0, 3.0, d.gravity_x, "gravityX");
        clamp(&mut self.gravity_y, -3.0, 3.0, d.gravity_y, "gravityY");
        clamp(&mut self.drag, 0.85, 1.0, d.drag, "drag");
        clamp(&mut self.turbulence, 0.0, 5.0, d.turbulence, "turbulence");
        clamp(&mut self.vortex_attraction, -3.0, 3.0, d.vortex_attraction, "vortexAttraction");
        clamp(&mut self.rotation_speed_min, -10.0, 10.0, d.rotation_speed_min, "rotationSpeedMin");
        clamp(&mut self.rotation_speed_max, -10.0, 10.0, d.rotation_speed_max, "rotationSpeedMax");
        clamp(&mut self.lifetime_min, 10.0, 300.0, d.lifetime_min, "lifetimeMin");
        clamp(&mut self.lifetime_max, 10.0, 300.0, d.lifetime_max, "lifetimeMax");
        clamp(&mut self.start_size, 1.0, 40.0, d.start_size, "startSize");
        clamp(&mut self.peak_size, 1.0, 40.0, d.peak_size, "peakSize");
        clamp(&mut self.end_size, 0.0, 40.0, d.end_size, "endSize");
        clamp(&mut self.rainbow_speed, 0.0, 10.0, d.rainbow_speed, "rainbowSpeed");
        clamp(&mut self.start_alpha, 0.0, 1.0, d.start_alpha, "startAlpha");
        clamp(&mut self.peak_alpha, 0.0, 1.0, d.peak_alpha, "peakAlpha");
        clamp(&mut self.end_alpha, 0.0, 1.0, d.end_alpha, "endAlpha");

        if let Some(margin) = self.cull_margin.as_mut() {
            // A NaN margin was already made `None` above.
            clamp(margin, 0.0, MAX_CULL_MARGIN, 0.0, "cullMargin");
        }

        // After the last `clamp` call: the closure holds `changed` until then.
        if let Some(track) = self.emitter_track.as_mut() {
            changed.extend(track.clamp_to_bounds());
        }

        // Reported once for the whole list: field names are static strings,
        // so per-index names would have to be leaked.
        let mut stops_changed = false;
        for stop in self.color_stops.iter_mut().flatten() {
            let offset = clamp_or_default(stop.offset, 0.0, 1.0, 0.0);
            if offset.to_bits() != stop.offset.to_bits() {
                stop.offset = offset;
                stops_changed = true;
            }
        }
        if stops_changed {
            changed.push("colorStops");
        }

        let burst = self.emitter.spawn_burst_size.min(60);
        if burst != self.emitter.spawn_burst_size {
            self.emitter.spawn_burst_size = burst;
            changed.push("emitter.spawnBurstSize");
        }

        // Ordered pairs, after each side is in range: an inverted pair is
        // repaired by raising max to min, the way Mouseflare's macOS
        // renderer reads `max(min, max)` at spawn time. Only max is
        // reported -- min was the value the author left within range -- and
        // only once, if the range clamp above already reported it.
        let mut order = |min: f32, max: &mut f32, max_name: &'static str| {
            if *max < min {
                *max = min;
                if !changed.contains(&max_name) {
                    changed.push(max_name);
                }
            }
        };
        order(self.initial_speed_min, &mut self.initial_speed_max, "initialSpeedMax");
        order(self.rotation_speed_min, &mut self.rotation_speed_max, "rotationSpeedMax");
        order(self.lifetime_min, &mut self.lifetime_max, "lifetimeMax");

        changed
    }
}

impl Default for ParticleFxConfig {
    /// A neutral, in-bounds starting effect — what an authoring tool opens
    /// on "new effect", and what a simulation runs before any config is
    /// loaded across the FFI boundary.
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: "untitled".into(),
            name: "Untitled".into(),
            category: Category::Custom,
            description: String::new(),
            author: None,
            icon: String::new(),
            emitter: EmitterConfig {
                spawn_rate_while_active: 8.0,
                spawn_burst_size: 12,
                spawn_rate_idle: 0.0,
                emission_pattern: EmissionPattern::Trail,
                emission_angle: 0.0,
                emission_spread: 30.0,
                velocity_inheritance: 0.5,
            },
            emitter_track: None,
            shape: ParticleShape::Circle,
            blend_mode: BlendMode::Lighter,
            glow_bloom: true,
            glow_radius: 8.0,
            initial_speed_min: 1.0,
            initial_speed_max: 3.0,
            gravity_x: 0.0,
            gravity_y: 0.5,
            drag: 0.98,
            turbulence: 0.0,
            vortex_attraction: 0.0,
            rotation_speed_min: 0.0,
            rotation_speed_max: 1.0,
            spin_direction: SpinDirection::Fixed,
            lifetime_min: 30.0,
            lifetime_max: 60.0,
            cull_margin: None,
            start_size: 4.0,
            peak_size: 6.0,
            end_size: 0.0,
            size_curve: SizeCurve::GrowShrink,
            color_mode: ColorMode::GradientLifetime,
            primary_color: "#ffffff".into(),
            secondary_color: "#8899ff".into(),
            accent_color: "#ffffff".into(),
            color_stops: None,
            rainbow_speed: 0.0,
            start_alpha: 1.0,
            peak_alpha: 1.0,
            end_alpha: 0.0,
            sound_on_spawn: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cull_margin_defaults_to_off_when_absent() {
        let mut value = serde_json::to_value(ParticleFxConfig::default()).unwrap();
        value.as_object_mut().unwrap().remove("cullMargin");
        let config: ParticleFxConfig = serde_json::from_value(value).unwrap();
        assert_eq!(config.cull_margin, None);
    }

    #[test]
    fn cull_margin_round_trips_as_camel_case() {
        let config = ParticleFxConfig { cull_margin: Some(40.0), ..Default::default() };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["cullMargin"], 40.0);
        let back: ParticleFxConfig = serde_json::from_value(json).unwrap();
        assert_eq!(back.cull_margin, Some(40.0));
    }

    #[test]
    fn pool_warnings_flag_rate_times_lifetime_plus_burst_over_the_pool() {
        let mut config = ParticleFxConfig::default();
        config.emitter.spawn_rate_while_active = 1.0;
        config.emitter.spawn_burst_size = 0;
        config.lifetime_max = 300.0;
        assert!(config.pool_warnings().is_empty(), "300 is under 500");

        config.emitter.spawn_rate_while_active = 1.7;
        assert_eq!(config.pool_warnings().len(), 1, "510 is over 500");

        // A burst alone can tip it over, and an idle rate counts too.
        config.emitter.spawn_rate_while_active = 1.6; // 480
        config.emitter.spawn_burst_size = 21;
        assert_eq!(config.pool_warnings().len(), 1, "480 + 21 is over 500");
        config.emitter.spawn_burst_size = 0;
        config.emitter.spawn_rate_while_active = 0.0;
        config.emitter.spawn_rate_idle = 5.0; // 1 per step at most: 300
        assert!(config.pool_warnings().is_empty(), "idle spawns at most one per step");
        config.lifetime_max = 600.0; // past the clamp, but the estimate is plain arithmetic
        assert_eq!(config.pool_warnings().len(), 1, "1 per step x 600 is over 500");
    }

    #[test]
    fn a_negative_cull_margin_is_raised_to_zero_and_reported() {
        let mut config = ParticleFxConfig { cull_margin: Some(-5.0), ..Default::default() };
        let changed = config.clamp_to_bounds();
        assert_eq!(config.cull_margin, Some(0.0));
        assert!(changed.contains(&"cullMargin"));
    }

    #[test]
    fn a_nan_in_any_clamped_field_is_read_as_its_default_and_reported() {
        // Every f32 the config clamps, with where a NaN should land: the
        // default's value, as if the field had been left out.
        let d = ParticleFxConfig::default();
        let fields = [
            ("emitter.spawnRateWhileActive", d.emitter.spawn_rate_while_active),
            ("emitter.spawnRateIdle", d.emitter.spawn_rate_idle),
            ("emitter.emissionAngle", d.emitter.emission_angle),
            ("emitter.emissionSpread", d.emitter.emission_spread),
            ("emitter.velocityInheritance", d.emitter.velocity_inheritance),
            ("glowRadius", d.glow_radius),
            ("initialSpeedMin", d.initial_speed_min),
            ("initialSpeedMax", d.initial_speed_max),
            ("gravityX", d.gravity_x),
            ("gravityY", d.gravity_y),
            ("drag", d.drag),
            ("turbulence", d.turbulence),
            ("vortexAttraction", d.vortex_attraction),
            ("rotationSpeedMin", d.rotation_speed_min),
            ("rotationSpeedMax", d.rotation_speed_max),
            ("lifetimeMin", d.lifetime_min),
            ("lifetimeMax", d.lifetime_max),
            ("startSize", d.start_size),
            ("peakSize", d.peak_size),
            ("endSize", d.end_size),
            ("rainbowSpeed", d.rainbow_speed),
            ("startAlpha", d.start_alpha),
            ("peakAlpha", d.peak_alpha),
            ("endAlpha", d.end_alpha),
            ("emitterTrack.duration", 0.0),
        ];
        let mut config = every_field(f32::NAN);
        let changed = config.clamp_to_bounds();
        let json = serde_json::to_value(&config).unwrap();
        for (name, expected) in fields {
            assert!(changed.contains(&name), "{name} not reported");
            let value = name.split('.').fold(&json, |v, key| &v[key]);
            assert_eq!(value.as_f64().map(|v| v as f32), Some(expected), "{name}");
        }
        assert!(changed.contains(&"cullMargin"));
        assert_eq!(config.cull_margin, None, "a NaN margin is read as none: no culling");
        assert!(changed.contains(&"colorStops"));
        assert_eq!(config.color_stops.as_ref().unwrap()[0].offset, 0.0);

        // serde_json writes a surviving NaN as null, so any field this test
        // forgot to list (or a new one) that kept its NaN shows up here.
        let found = surviving_nans(&json);
        assert!(found.is_empty(), "still NaN after clamping: {found:?}");
    }

    /// A tracked config with `value` in every ranged f32, `cullMargin` and
    /// the one colour stop's offset. `preroll` has its own tests (and is
    /// not written when 0).
    fn every_field(v: f32) -> ParticleFxConfig {
        let mut config = tracked(0.0);
        config.emitter_track.as_mut().unwrap().duration = v;
        let e = &mut config.emitter;
        (e.spawn_rate_while_active, e.spawn_rate_idle, e.emission_angle, e.emission_spread, e.velocity_inheritance) =
            (v, v, v, v, v);
        let c = &mut config;
        (c.glow_radius, c.initial_speed_min, c.initial_speed_max, c.gravity_x, c.gravity_y, c.drag) = (v, v, v, v, v, v);
        (c.turbulence, c.vortex_attraction, c.rotation_speed_min, c.rotation_speed_max) = (v, v, v, v);
        (c.lifetime_min, c.lifetime_max, c.start_size, c.peak_size, c.end_size) = (v, v, v, v, v);
        (c.rainbow_speed, c.start_alpha, c.peak_alpha, c.end_alpha) = (v, v, v, v);
        c.cull_margin = Some(v);
        c.color_stops = Some(vec![ColorStop { offset: v, color: "#ffffff".into() }]);
        config
    }

    /// The paths serde_json writes as null (a NaN or an infinity), less the
    /// optional fields a config may leave out (`None` is null too).
    fn surviving_nans(json: &serde_json::Value) -> Vec<String> {
        fn nulls(v: &serde_json::Value, path: String, out: &mut Vec<String>) {
            match v {
                serde_json::Value::Null => out.push(path),
                serde_json::Value::Object(m) => m.iter().for_each(|(k, v)| nulls(v, format!("{path}.{k}"), out)),
                serde_json::Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| nulls(v, format!("{path}[{i}]"), out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        nulls(json, String::new(), &mut found);
        let optional = [".author", ".colorStops", ".cullMargin", ".emitterTrack", ".soundOnSpawn"];
        found.retain(|p| !optional.contains(&p.as_str()));
        found
    }

    #[test]
    fn a_simulation_plays_a_config_as_clamp_to_bounds_reads_it() {
        // A config built in code that skipped `clamp_to_bounds`: NaNs, the
        // infinities, finite values out of range (a negative drag made every
        // position NaN), and inverted pairs left by a non-finite min.
        let mut inverted = ParticleFxConfig::default();
        (inverted.initial_speed_min, inverted.initial_speed_max) = (f32::INFINITY, 3.0);
        (inverted.lifetime_min, inverted.lifetime_max) = (f32::NAN, 20.0);
        let mut preroll = tracked(f32::NAN);
        preroll.color_stops = Some(vec![ColorStop { offset: f32::NAN, color: "#ffffff".into() }]);
        let configs = [
            every_field(f32::NAN),
            every_field(f32::INFINITY),
            every_field(f32::NEG_INFINITY),
            every_field(-1e6),
            every_field(1e6),
            inverted,
            preroll,
        ];
        for config in configs {
            let mut clamped = config.clone();
            clamped.clamp_to_bounds();
            let mut sim = crate::Simulation::new(config.clone(), 1);
            assert_eq!(sim.config(), &clamped, "new");
            sim.set_config(config);
            assert_eq!(sim.config(), &clamped, "set_config");
            // What it holds round-trips through JSON, as a saved file must.
            let json = serde_json::to_value(sim.config()).unwrap();
            assert!(surviving_nans(&json).is_empty(), "{:?}", surviving_nans(&json));
        }
    }

    #[test]
    fn a_nan_max_raised_to_its_min_is_reported_once() {
        let mut config = ParticleFxConfig { initial_speed_min: 9.0, initial_speed_max: f32::NAN, ..Default::default() };
        let changed = config.clamp_to_bounds();
        assert_eq!(config.initial_speed_max, 9.0);
        assert_eq!(changed.iter().filter(|n| **n == "initialSpeedMax").count(), 1, "{changed:?}");
    }

    #[test]
    fn an_absurd_cull_margin_is_capped_and_an_absent_one_is_left_alone() {
        let mut config = ParticleFxConfig { cull_margin: Some(1.0e9), ..Default::default() };
        assert!(config.clamp_to_bounds().contains(&"cullMargin"));
        assert_eq!(config.cull_margin, Some(MAX_CULL_MARGIN));
        // The docs quote the value; changing it means changing them too.
        assert_eq!(MAX_CULL_MARGIN, 10_000.0);

        let mut config = ParticleFxConfig::default();
        assert!(!config.clamp_to_bounds().contains(&"cullMargin"));
        assert_eq!(config.cull_margin, None);
    }

    #[test]
    fn every_shape_is_in_all_once() {
        // The match is exhaustive, so a new variant fails to compile here
        // until it is given an index, and the assert then fails until it
        // is in ALL at that index.
        for (i, shape) in ParticleShape::ALL.iter().enumerate() {
            let index = match shape {
                ParticleShape::Circle => 0,
                ParticleShape::SparkleStar => 1,
                ParticleShape::GlowDisc => 2,
                ParticleShape::Ring => 3,
                ParticleShape::ShardCrystal => 4,
                ParticleShape::PlasmaOrb => 5,
                ParticleShape::SmokePuff => 6,
                ParticleShape::LightningBolt => 7,
                ParticleShape::Bubble => 8,
                ParticleShape::Heart => 9,
                ParticleShape::SakuraPetal => 10,
                ParticleShape::Diamond => 11,
                ParticleShape::Rune => 12,
                ParticleShape::Capsule => 13,
            };
            assert_eq!(index, i, "{shape:?} is out of place in ParticleShape::ALL");
        }
    }

    #[test]
    fn particle_shape_serializes_kebab_case() {
        assert_eq!(
            serde_json::to_string(&ParticleShape::SparkleStar).unwrap(),
            "\"sparkle-star\""
        );
        let back: ParticleShape = serde_json::from_str("\"glow-disc\"").unwrap();
        assert_eq!(back, ParticleShape::GlowDisc);
    }

    #[test]
    fn color_stop_round_trips() {
        let stop = ColorStop {
            offset: 0.5,
            color: "#ff0000".to_string(),
        };
        let json = serde_json::to_string(&stop).unwrap();
        let back: ColorStop = serde_json::from_str(&json).unwrap();
        assert_eq!(stop, back);
    }

    #[test]
    fn trigger_kind_serializes_camel_case() {
        assert_eq!(
            serde_json::to_string(&TriggerKind::StartContinuous).unwrap(),
            "\"startContinuous\""
        );
    }

    fn example_config() -> ParticleFxConfig {
        ParticleFxConfig {
            schema_version: SCHEMA_VERSION,
            id: "test-fx".into(),
            name: "Test FX".into(),
            category: Category::Elemental,
            description: "A test effect".into(),
            author: Some("Off By 1".into()),
            icon: "fire".into(),
            emitter: EmitterConfig {
                spawn_rate_while_active: 10.0,
                spawn_burst_size: 20,
                spawn_rate_idle: 0.0,
                emission_pattern: EmissionPattern::Trail,
                emission_angle: 0.0,
                emission_spread: 30.0,
                velocity_inheritance: 0.5,
            },
            emitter_track: None,
            shape: ParticleShape::Circle,
            blend_mode: BlendMode::Lighter,
            glow_bloom: true,
            glow_radius: 10.0,
            initial_speed_min: 1.0,
            initial_speed_max: 3.0,
            gravity_x: 0.0,
            gravity_y: 1.0,
            drag: 0.98,
            turbulence: 0.5,
            vortex_attraction: 0.0,
            rotation_speed_min: 0.0,
            rotation_speed_max: 2.0,
            spin_direction: SpinDirection::Fixed,
            lifetime_min: 30.0,
            lifetime_max: 60.0,
            cull_margin: None,
            start_size: 4.0,
            peak_size: 6.0,
            end_size: 0.0,
            size_curve: SizeCurve::GrowShrink,
            color_mode: ColorMode::GradientLifetime,
            primary_color: "#ff6600".into(),
            secondary_color: "#ffcc00".into(),
            accent_color: "#ffffff".into(),
            color_stops: None,
            rainbow_speed: 0.0,
            start_alpha: 1.0,
            peak_alpha: 1.0,
            end_alpha: 0.0,
            sound_on_spawn: None,
        }
    }

    #[test]
    fn particle_fx_config_round_trips_through_json() {
        let config = example_config();
        let json = serde_json::to_string(&config).unwrap();
        let back: ParticleFxConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, back);
    }

    #[test]
    fn particle_fx_config_uses_camel_case_field_names() {
        let config = example_config();
        let json = serde_json::to_value(&config).unwrap();
        assert!(json.get("schemaVersion").is_some());
        assert!(json.get("primaryColor").is_some());
        assert!(json.get("emitter").is_some());
    }

    #[test]
    fn json_schema_generation_includes_expected_properties() {
        let schema = schemars::schema_for!(ParticleFxConfig);
        let value = serde_json::to_value(&schema).unwrap();
        let properties = value.get("properties").unwrap();
        assert!(properties.get("primaryColor").is_some());
        assert!(properties.get("emitter").is_some());
        assert!(properties.get("schemaVersion").is_some());
    }

    #[test]
    fn out_of_range_values_get_clamped_and_reported() {
        let mut config = example_config();
        config.gravity_x = 999.0;
        config.drag = 5.0;
        config.emitter.spawn_burst_size = 9999;

        let changed = config.clamp_to_bounds();

        assert_eq!(config.gravity_x, 3.0);
        assert_eq!(config.drag, 1.0);
        assert_eq!(config.emitter.spawn_burst_size, 60);
        assert!(changed.contains(&"gravityX"));
        assert!(changed.contains(&"drag"));
        assert!(changed.contains(&"emitter.spawnBurstSize"));
    }

    #[test]
    fn rotation_speed_and_size_fields_get_clamped_and_reported() {
        let mut config = example_config();
        config.rotation_speed_min = -999.0;
        config.rotation_speed_max = 999.0;
        config.peak_size = 99999.0;
        config.end_size = -5.0;

        let changed = config.clamp_to_bounds();

        assert_eq!(config.rotation_speed_min, -10.0);
        assert_eq!(config.rotation_speed_max, 10.0);
        assert_eq!(config.peak_size, 40.0);
        assert_eq!(config.end_size, 0.0);
        assert!(changed.contains(&"rotationSpeedMin"));
        assert!(changed.contains(&"rotationSpeedMax"));
        assert!(changed.contains(&"peakSize"));
        assert!(changed.contains(&"endSize"));
    }

    #[test]
    fn an_inverted_lifetime_pair_raises_max_to_min_and_reports_max() {
        let mut config = example_config();
        config.lifetime_min = 100.0;
        config.lifetime_max = 10.0;

        let changed = config.clamp_to_bounds();

        assert_eq!(config.lifetime_min, 100.0);
        assert_eq!(config.lifetime_max, 100.0);
        assert_eq!(changed, vec!["lifetimeMax"]);
    }

    #[test]
    fn inverted_speed_and_rotation_pairs_are_repaired_too() {
        let mut config = example_config();
        config.initial_speed_min = 9.0;
        config.initial_speed_max = 2.0;
        config.rotation_speed_min = 5.0;
        config.rotation_speed_max = -5.0;

        let changed = config.clamp_to_bounds();

        assert_eq!(config.initial_speed_max, 9.0);
        assert_eq!(config.rotation_speed_max, 5.0);
        assert!(changed.contains(&"initialSpeedMax"));
        assert!(changed.contains(&"rotationSpeedMax"));
        assert!(!changed.contains(&"initialSpeedMin"));
        assert!(!changed.contains(&"rotationSpeedMin"));
    }

    #[test]
    fn a_five_second_lifetime_is_in_bounds_for_baked_playback() {
        // A baked preset's particle is the on-screen object and has to
        // cross the frame, which takes up to 4.5 s; 300 steps is 5 s.
        let mut config = example_config();
        config.lifetime_min = 300.0;
        config.lifetime_max = 300.0;

        let changed = config.clamp_to_bounds();

        assert!(changed.is_empty(), "{changed:?}");
        assert_eq!(config.lifetime_max, 300.0);
    }

    #[test]
    fn a_pair_that_only_inverts_after_range_clamping_is_still_repaired() {
        // min clamps down to 300 which is above an in-range max of 60
        let mut config = example_config();
        config.lifetime_min = 500.0;
        config.lifetime_max = 60.0;

        let changed = config.clamp_to_bounds();

        assert_eq!(config.lifetime_min, 300.0);
        assert_eq!(config.lifetime_max, 300.0);
        assert!(changed.contains(&"lifetimeMin"));
        assert!(changed.contains(&"lifetimeMax"));
    }

    #[test]
    fn color_stop_offsets_outside_the_unit_range_get_clamped_and_reported() {
        let mut config = example_config();
        config.color_stops = Some(vec![
            ColorStop { offset: -0.5, color: "#ff0000".into() },
            ColorStop { offset: 0.5, color: "#00ff00".into() },
            ColorStop { offset: 7.0, color: "#0000ff".into() },
        ]);

        let changed = config.clamp_to_bounds();

        let offsets: Vec<f32> = config.color_stops.unwrap().iter().map(|s| s.offset).collect();
        assert_eq!(offsets, vec![0.0, 0.5, 1.0]);
        assert_eq!(changed, vec!["colorStops"]);
    }

    #[test]
    fn in_range_color_stops_are_not_reported() {
        let mut config = example_config();
        config.color_stops = Some(vec![
            ColorStop { offset: 0.0, color: "#ff0000".into() },
            ColorStop { offset: 1.0, color: "#0000ff".into() },
        ]);
        let changed = config.clamp_to_bounds();
        assert!(changed.is_empty());
    }

    #[test]
    fn in_range_values_are_left_alone_and_not_reported() {
        let mut config = example_config();
        config.gravity_y = 1.0; // already in range from example_config()
        let changed = config.clamp_to_bounds();
        assert_eq!(config.gravity_y, 1.0);
        assert!(changed.is_empty());
    }

    #[test]
    fn an_oversized_emitter_track_duration_gets_clamped_and_reported() {
        let mut config = example_config();
        config.emitter_track = Some(EmitterTrack {
            duration: 1_000_000.0,
            preroll: 0.0,
            keyframes: vec![],
            triggers: vec![],
        });

        let changed = config.clamp_to_bounds();

        assert_eq!(config.emitter_track.unwrap().duration, MAX_EMITTER_TRACK_DURATION);
        assert!(changed.contains(&"emitterTrack.duration"));
    }

    #[test]
    fn a_config_with_no_emitter_track_is_unaffected_by_the_duration_clamp() {
        let mut config = example_config();
        assert!(config.emitter_track.is_none());
        let changed = config.clamp_to_bounds();
        assert!(changed.is_empty());
    }

    fn tracked(preroll: f32) -> ParticleFxConfig {
        let mut config = example_config();
        config.emitter_track = Some(EmitterTrack {
            duration: 10.0,
            preroll,
            keyframes: vec![],
            triggers: vec![],
        });
        config
    }

    #[test]
    fn an_oversized_preroll_is_clamped_and_reported() {
        let mut config = tracked(1_000.0);
        let changed = config.clamp_to_bounds();
        assert_eq!(config.emitter_track.unwrap().preroll, MAX_PREROLL);
        assert!(changed.contains(&"emitterTrack.preroll"));
    }

    #[test]
    fn an_infinite_preroll_is_the_longest_and_is_reported() {
        let mut config = tracked(f32::INFINITY);
        let changed = config.clamp_to_bounds();
        assert_eq!(config.emitter_track.unwrap().preroll, MAX_PREROLL);
        assert!(changed.contains(&"emitterTrack.preroll"));
    }

    #[test]
    fn a_negative_or_nan_preroll_becomes_zero_and_is_reported() {
        for bad in [-1.0, f32::NAN, f32::NEG_INFINITY] {
            let mut config = tracked(bad);
            let changed = config.clamp_to_bounds();
            assert_eq!(config.emitter_track.unwrap().preroll, 0.0, "preroll {bad}");
            assert!(changed.contains(&"emitterTrack.preroll"), "preroll {bad} not reported");
        }
    }

    #[test]
    fn an_off_grid_preroll_snaps_up_to_the_grid_and_is_reported() {
        // 0.505 s is 30.3 steps: the pre-roll becomes 31 whole steps.
        let mut config = tracked(0.505);
        let changed = config.clamp_to_bounds();
        assert_eq!(config.emitter_track.unwrap().preroll, (31.0f64 / 60.0) as f32);
        assert!(changed.contains(&"emitterTrack.preroll"));
    }

    #[test]
    fn every_grid_preroll_is_a_fixed_point() {
        // Sanitizing a sanitized pre-roll must not move it, or
        // `clamp_to_bounds` would report a value the generators wrote.
        for steps in 0..=3600u32 {
            let preroll = (steps as f64 / 60.0) as f32;
            assert_eq!(sanitize_preroll(preroll).to_bits(), preroll.to_bits(), "{steps} steps");
        }
    }

    #[test]
    fn an_in_range_preroll_is_left_alone_and_not_reported() {
        let mut config = tracked(4.5);
        let changed = config.clamp_to_bounds();
        assert_eq!(config.emitter_track.unwrap().preroll, 4.5);
        assert!(changed.is_empty());
    }

    #[test]
    fn a_zero_preroll_is_omitted_from_json_and_read_back_as_zero() {
        let json = serde_json::to_value(tracked(0.0)).unwrap();
        assert!(json["emitterTrack"].get("preroll").is_none(), "{json}");
        let back: ParticleFxConfig = serde_json::from_value(json).unwrap();
        assert_eq!(back.emitter_track.unwrap().preroll, 0.0);

        let json = serde_json::to_value(tracked(2.0)).unwrap();
        assert_eq!(json["emitterTrack"]["preroll"], 2.0);
    }

    #[test]
    fn a_track_written_before_version_5_parses_with_no_preroll() {
        let json = r#"{"duration": 1.0, "keyframes": [], "triggers": []}"#;
        let track: EmitterTrack = serde_json::from_str(json).unwrap();
        assert_eq!(track.preroll, 0.0);
    }

    #[test]
    fn keyframes_and_triggers_may_carry_negative_times() {
        let json = r#"{"duration": 1.0, "preroll": 1.0,
            "keyframes": [{"time": -1.0, "x": 0.0, "y": 0.0, "vx": null, "vy": null}],
            "triggers": [{"time": -1.0, "kind": "startContinuous"}]}"#;
        let track: EmitterTrack = serde_json::from_str(json).unwrap();
        assert_eq!(track.keyframes[0].time, -1.0);
        assert_eq!(track.triggers[0].time, -1.0);
    }

    #[test]
    fn the_default_config_declares_the_current_schema_version() {
        assert_eq!(ParticleFxConfig::default().schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn the_default_config_is_already_within_bounds() {
        let mut config = ParticleFxConfig::default();
        let changed = config.clamp_to_bounds();
        assert!(changed.is_empty(), "default config needed clamping: {changed:?}");
    }

    #[test]
    fn the_default_config_round_trips_through_json() {
        let config = ParticleFxConfig::default();
        let json = serde_json::to_string(&config).unwrap();
        let back: ParticleFxConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, back);
    }
}
