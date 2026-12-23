//! What a config file describes, once parsed: an ordered stack of layers.
//!
//! Versions 1-5 are one flat body, which becomes one layer. Version 6 has a
//! `layers` array. Both end up as the same `Effect`, so nothing past this
//! module knows which kind of file it came from.
//!
//! A version 6 particle layer is the flat body without its metadata and
//! `emitterTrack`. It is parsed by the same `ParticleFxConfig`, with those
//! fields filled in from the effect, so the two forms cannot drift. A surface
//! layer has a body of its own, `SurfaceConfig`.

use crate::abi::{parse_config_value, unsupported_version_message};
use crate::rng::mix64;
use crate::schema::{
    clamp_or_default, snap_up_to_grid, EmitterKeyframe, EmitterTrack, EmitterTrigger, ParticleFxConfig,
    LAYERED_SCHEMA_VERSION, MAX_EMITTER_TRACK_DURATION, SCHEMA_VERSION,
};
use crate::surface::SurfaceConfig;
use serde::Deserialize;
use serde_json::{json, Value};

/// The most layers one effect may have. Each has its own pool, and the
/// joined particle buffer is allocated for all of them up front.
pub const MAX_LAYERS: usize = 8;

/// Bound on `offsetX` and `offsetY`, in logical px. A sanity limit.
pub const MAX_LAYER_OFFSET: f32 = 100_000.0;

/// Upper bound on `bloom.strength`.
pub const MAX_BLOOM_STRENGTH: f32 = 2.0;
/// Bounds on `bloom.radius`, in logical px.
pub const MIN_BLOOM_RADIUS: f32 = 1.0;
pub const MAX_BLOOM_RADIUS: f32 = 100.0;

/// Light spread across the whole frame, over every layer at once.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(crate) struct Bloom {
    /// How much of the blurred light is added back.
    pub strength: f32,
    /// How far the light spreads, in logical px.
    pub radius: f32,
}

/// The metadata a flat body requires, which a layer takes from its effect.
const METADATA: [&str; 6] = ["id", "name", "category", "description", "author", "icon"];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Effect {
    pub name: String,
    /// The capped track duration. `None` when nothing can be sought.
    pub duration: Option<f32>,
    /// `None` when off, which is also what a `strength` of 0 means.
    pub bloom: Option<Bloom>,
    /// Back to front.
    pub layers: Vec<LayerSpec>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LayerSpec {
    /// Matches a layer across live edits. Empty for a flat config's only
    /// layer, which no version 6 layer can be, since those need an id.
    pub id: String,
    pub enabled: bool,
    pub opacity: f32,
    /// `delay` in whole 1/60 s steps.
    pub delay_steps: u32,
    pub offset: (f32, f32),
    pub seed_key: u32,
    pub body: LayerBody,
}

/// What a layer is made of, ready to play: its track is the one the layer
/// follows, already moved by `offset`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LayerBody {
    Particles(Box<ParticleFxConfig>),
    Surface(SurfaceConfig),
}

/// An `Effect` and what to tell the host about it.
#[derive(Debug)]
pub(crate) struct Parsed {
    pub effect: Effect,
    pub clamped: Vec<String>,
    pub warnings: Vec<String>,
}

impl Effect {
    /// A flat config as a one-layer effect. Its key is 0, so it plays on
    /// the host's own seed.
    pub fn flat(config: ParticleFxConfig) -> Self {
        Self {
            name: config.name.clone(),
            duration: config.emitter_track.as_ref().map(|track| track.duration),
            bloom: None,
            layers: vec![LayerSpec {
                id: String::new(),
                enabled: true,
                opacity: 1.0,
                delay_steps: 0,
                offset: (0.0, 0.0),
                seed_key: 0,
                body: LayerBody::Particles(Box::new(config)),
            }],
        }
    }
}

/// The seed a layer plays on. Depends on the host's seed and the layer's
/// own key and nothing else, so a layer looks the same whatever is around
/// it. Mixed rather than added: the generator's state is a counter, so
/// seeds a multiple of its increment apart give the same sequence shifted.
pub(crate) fn layer_seed(host: u64, key: u32) -> u64 {
    if key == 0 { host } else { mix64(host ^ mix64(key as u64)) }
}

/// FNV-1a, 32-bit. Never 0, which means "the host's own seed".
fn key_from_id(id: &str) -> u32 {
    let hash = id.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    hash.max(1)
}

/// The effect-level fields of version 6. The metadata is checked when the
/// layers are typed, and here for an effect that has none.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EffectBody {
    name: String,
    #[serde(default)]
    emitter_track: Option<EmitterTrack>,
    #[serde(default)]
    bloom: Option<Bloom>,
    layers: Vec<Value>,
}

/// The fields a layer has beside its particle body.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LayerHeader {
    enabled: bool,
    opacity: f32,
    delay: f32,
    offset_x: f32,
    offset_y: f32,
    seed_key: Option<u32>,
    track: Option<LayerTrack>,
}

impl Default for LayerHeader {
    fn default() -> Self {
        Self { enabled: true, opacity: 1.0, delay: 0.0, offset_x: 0.0, offset_y: 0.0, seed_key: None, track: None }
    }
}

/// A layer's own path and triggers. Duration and pre-roll stay the
/// effect's: a layer that ended early would hang frozen on its last state.
#[derive(Deserialize)]
struct LayerTrack {
    keyframes: Vec<EmitterKeyframe>,
    triggers: Vec<EmitterTrigger>,
}

/// Parses and clamps a config of any supported version.
pub(crate) fn parse_effect(value: Value) -> Result<Parsed, String> {
    match value.get("schemaVersion").and_then(Value::as_u64) {
        Some(version) if version == LAYERED_SCHEMA_VERSION as u64 => return parse_layered(value),
        // Refused here so the message names the versions this call reads.
        Some(version) if version > LAYERED_SCHEMA_VERSION as u64 => {
            return Err(unsupported_version_message(version, LAYERED_SCHEMA_VERSION));
        }
        _ => {}
    }
    let mut config = parse_config_value(value)?;
    let clamped = config.clamp_to_bounds().into_iter().map(String::from).collect();
    let warnings = config.pool_warnings();
    Ok(Parsed { effect: Effect::flat(config), clamped, warnings })
}

fn parse_layered(value: Value) -> Result<Parsed, String> {
    let invalid = |error: serde_json::Error| format!("invalid config: {error}");
    let mut body: EffectBody = serde_json::from_value(value.clone()).map_err(invalid)?;
    check_track_shape(&value["emitterTrack"], "emitterTrack").map_err(|message| format!("invalid config: {message}"))?;
    if body.layers.len() > MAX_LAYERS {
        return Err(format!("invalid config: {} layers, and an effect may have {MAX_LAYERS}", body.layers.len()));
    }

    let (mut clamped, mut warnings) = (Vec::new(), Vec::new());
    if let Some(track) = body.emitter_track.as_mut() {
        clamped.extend(track.clamp_to_bounds().into_iter().map(String::from));
    }

    if let Some(bloom) = body.bloom.as_mut() {
        let strength = clamp_or_default(bloom.strength, 0.0, MAX_BLOOM_STRENGTH, 0.0);
        let radius = clamp_or_default(bloom.radius, MIN_BLOOM_RADIUS, MAX_BLOOM_RADIUS, MIN_BLOOM_RADIUS);
        for (value, fixed, name) in [(&mut bloom.strength, strength, "bloom.strength"), (&mut bloom.radius, radius, "bloom.radius")] {
            if fixed.to_bits() != value.to_bits() {
                *value = fixed;
                clamped.push(name.into());
            }
        }
    }

    let mut layers: Vec<LayerSpec> = Vec::with_capacity(body.layers.len());
    for (index, layer) in body.layers.into_iter().enumerate() {
        let at = format!("layers[{index}]");
        let spec = parse_layer(layer, &value, body.emitter_track.as_ref(), &at, &mut clamped, &mut warnings)
            .map_err(|message| format!("invalid config: {at}: {message}"))?;
        if let Some(first) = layers.iter().position(|other| other.id == spec.id) {
            return Err(format!("invalid config: {at}: id {:?} is already used by layers[{first}]", spec.id));
        }
        layers.push(spec);
    }

    let effect = Effect {
        name: body.name,
        duration: body.emitter_track.map(|track| track.duration),
        bloom: body.bloom.filter(|bloom| bloom.strength > 0.0),
        layers,
    };
    Ok(Parsed { effect, clamped, warnings })
}

/// Refuses a track or keyframe written as an array of its fields in order.
/// serde reads that as the struct, but code that edits the document, like
/// `fit_track_json`, looks fields up by name.
fn check_track_shape(track: &Value, name: &str) -> Result<(), String> {
    if track.is_null() {
        return Ok(());
    }
    let fields = track.as_object().ok_or_else(|| format!("{name} is not an object"))?;
    let keyframes = fields.get("keyframes").and_then(Value::as_array);
    match keyframes.into_iter().flatten().position(|keyframe| !keyframe.is_object()) {
        Some(index) => Err(format!("{name}.keyframes[{index}] is not an object")),
        None => Ok(()),
    }
}

/// One layer. `effect` is the whole document, for its metadata. An error
/// leaves `clamped` and `warnings` half-filled; the caller drops them.
fn parse_layer(
    mut layer: Value,
    effect: &Value,
    shared: Option<&EmitterTrack>,
    at: &str,
    clamped: &mut Vec<String>,
    warnings: &mut Vec<String>,
) -> Result<LayerSpec, String> {
    let fields = layer.as_object_mut().ok_or("not an object")?;
    let is_surface = match fields.get("kind").and_then(Value::as_str) {
        Some("particles") => false,
        Some("surface") => true,
        Some(other) => return Err(format!("unknown kind {other:?}")),
        None => return Err("missing kind".into()),
    };
    let id = match fields.get("id").and_then(Value::as_str) {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => return Err("missing or empty id".into()),
    };
    // Every flat body has one here, so a pasted layer easily does too.
    // Ignoring it would lose the author's path without a word.
    if fields.get("emitterTrack").is_some_and(|track| !track.is_null()) {
        return Err("emitterTrack belongs to the effect; a layer's own path goes in track".into());
    }

    if let Some(track) = fields.get("track") {
        check_track_shape(track, "track")?;
    }

    let mut header: LayerHeader = serde_json::from_value(Value::Object(fields.clone())).map_err(|e| e.to_string())?;
    let mut body = if is_surface {
        LayerBody::Surface(serde_json::from_value(layer).map_err(|e| e.to_string())?)
    } else {
        for key in METADATA {
            fields.insert(key.into(), effect.get(key).cloned().unwrap_or(Value::Null));
        }
        fields.insert("schemaVersion".into(), json!(SCHEMA_VERSION));
        LayerBody::Particles(serde_json::from_value(layer).map_err(|e| e.to_string())?)
    };

    let mut report = |name: &str| clamped.push(format!("{at}.{name}"));
    let mut clamp = |value: &mut f32, fixed: f32, name: &str| {
        if fixed.to_bits() != value.to_bits() {
            *value = fixed;
            report(name);
        }
    };
    let bounded = clamp_or_default(header.opacity, 0.0, 1.0, 1.0);
    clamp(&mut header.opacity, bounded, "opacity");
    let (delay, delay_steps) = snap_up_to_grid(header.delay, MAX_EMITTER_TRACK_DURATION);
    clamp(&mut header.delay, delay, "delay");
    let bounded = clamp_or_default(header.offset_x, -MAX_LAYER_OFFSET, MAX_LAYER_OFFSET, 0.0);
    clamp(&mut header.offset_x, bounded, "offsetX");
    let bounded = clamp_or_default(header.offset_y, -MAX_LAYER_OFFSET, MAX_LAYER_OFFSET, 0.0);
    clamp(&mut header.offset_y, bounded, "offsetY");
    match &mut body {
        LayerBody::Particles(config) => {
            config.clamp_to_bounds().into_iter().for_each(&mut report);
            warnings.extend(config.pool_warnings().into_iter().map(|warning| format!("{at}: {warning}")));
        }
        LayerBody::Surface(config) => config.clamp_to_bounds()?.into_iter().for_each(&mut report),
    }
    if delay_steps > 0 && shared.is_none() {
        warnings.push(format!("{at}: delay does nothing without an emitterTrack"));
    }

    let offset = (header.offset_x, header.offset_y);
    let track = match (shared, header.track) {
        (None, None) => None,
        (None, Some(_)) => return Err("track needs the effect to have an emitterTrack, which sets the duration".into()),
        (Some(shared), None) => Some(moved(shared.clone(), offset)),
        (Some(shared), Some(LayerTrack { keyframes, triggers })) => {
            Some(moved(EmitterTrack { keyframes, triggers, ..shared.clone() }, offset))
        }
    };
    match &mut body {
        LayerBody::Particles(config) => config.emitter_track = track,
        LayerBody::Surface(config) => {
            config.track = track;
            warnings.extend(config.track_warning().map(|warning| format!("{at}: {warning}")));
        }
    }

    Ok(LayerSpec {
        seed_key: header.seed_key.unwrap_or_else(|| key_from_id(&id)),
        id,
        enabled: header.enabled,
        opacity: header.opacity,
        delay_steps,
        offset,
        body,
    })
}

/// `track` with its whole path moved by `offset`.
fn moved(mut track: EmitterTrack, (dx, dy): (f32, f32)) -> EmitterTrack {
    if (dx, dy) == (0.0, 0.0) {
        return track;
    }
    // A track with no keyframes sits at the origin; give it a point to move.
    if track.keyframes.is_empty() {
        track.keyframes.push(EmitterKeyframe { time: 0.0, x: 0.0, y: 0.0, vx: None, vy: None });
    }
    for keyframe in &mut track.keyframes {
        keyframe.x += dx;
        keyframe.y += dy;
    }
    track
}

/// Builders the tests of this module and of `composition` share.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A flat body: 2 particles a frame along a 4 s path, half a second of
    /// pre-roll, and turbulence so that motion depends on the seed.
    pub fn flat() -> Value {
        let mut value = serde_json::to_value(ParticleFxConfig::default()).unwrap();
        value["emitter"]["spawnRateWhileActive"] = json!(2.0);
        value["turbulence"] = json!(1.0);
        value["emitterTrack"] = json!({
            "duration": 4.0,
            "preroll": 0.5,
            "keyframes": [{ "time": 0.0, "x": 20.0, "y": 50.0 }, { "time": 4.0, "x": 180.0, "y": 50.0 }],
            "triggers": [{ "time": -0.5, "kind": "startContinuous" }, { "time": 1.0, "kind": "burst" }],
        });
        value
    }

    /// `flat()` as a layer, with `extra` fields set on it.
    pub fn layer(id: &str, extra: Value) -> Value {
        let mut layer = flat();
        let fields = layer.as_object_mut().unwrap();
        for key in METADATA.iter().chain(&["schemaVersion", "emitterTrack"]) {
            fields.remove(*key);
        }
        fields.insert("kind".into(), json!("particles"));
        fields.insert("id".into(), json!(id));
        fields.extend(extra.as_object().unwrap().clone());
        layer
    }

    /// A white ring of radius 40 as a layer, with `extra` fields set on it.
    pub fn ring(id: &str, extra: Value) -> Value {
        let mut layer = json!({
            "kind": "surface", "id": id, "surface": "ring", "playback": "continuous", "blendMode": "lighter",
            "radius": 40.0, "primaryColor": "#ffffff", "secondaryColor": "#ffffff",
        });
        layer.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        layer
    }

    /// A version 6 effect on `flat()`'s track.
    pub fn layered(layers: Vec<Value>) -> Value {
        json!({
            "schemaVersion": 6, "id": "test", "name": "Layered", "category": "magic",
            "description": "", "icon": "", "emitterTrack": flat()["emitterTrack"], "layers": layers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn parse(value: Value) -> Parsed {
        parse_effect(value).unwrap()
    }

    fn particles(layer: &LayerSpec) -> &ParticleFxConfig {
        match &layer.body {
            LayerBody::Particles(config) => config,
            LayerBody::Surface(_) => panic!("{:?} is a surface", layer.id),
        }
    }

    fn surface(layer: &LayerSpec) -> &SurfaceConfig {
        match &layer.body {
            LayerBody::Surface(config) => config,
            LayerBody::Particles(_) => panic!("{:?} is made of particles", layer.id),
        }
    }

    #[test]
    fn a_surface_layer_parses_beside_a_particle_layer() {
        let parsed = parse(layered(vec![layer("dust", json!({})), ring("halo", json!({ "offsetX": 5.0, "thickness": 7.0 }))]));
        assert_eq!((parsed.clamped, parsed.warnings), (vec![], vec![]));
        let halo = surface(&parsed.effect.layers[1]);
        assert_eq!((halo.radius, halo.thickness, halo.start_scale, halo.end_scale), (40.0, Some(7.0), 1.0, 1.0));
        // The effect's track, moved by the offset, like a particle layer's.
        assert_eq!(halo.track.as_ref().unwrap().keyframes[0].x, 25.0);
    }

    #[test]
    fn surface_fields_clamp_with_the_layers_path() {
        let wild = json!({
            "playback": "burst", "life": 1e9, "radius": -1.0, "thickness": 1e9, "startScale": -1.0, "endScale": 1e9,
            "rotation": 1e9, "spin": -1e9, "symmetry": 1000, "period": 0.0, "fadeIn": -1.0, "fadeOut": 1e9,
        });
        let parsed = parse(layered(vec![ring("a", wild)]));
        let fields = ["radius", "thickness", "startScale", "endScale", "rotation", "spin", "period", "fadeIn", "fadeOut", "life", "symmetry"];
        assert_eq!(parsed.clamped, fields.map(|field| format!("layers[0].{field}")));
        assert_eq!(surface(&parsed.effect.layers[0]).radius, 0.0);
    }

    #[test]
    fn bloom_is_optional_and_clamped_and_off_at_zero() {
        let bloom = |value: Value| {
            let mut effect = layered(vec![]);
            effect["bloom"] = value;
            let parsed = parse(effect);
            (parsed.effect.bloom, parsed.clamped)
        };
        assert_eq!(bloom(Value::Null), (None, vec![]));
        assert_eq!(bloom(json!({ "strength": 0.0, "radius": 10.0 })), (None, vec![]));
        assert_eq!(bloom(json!({ "strength": 0.5, "radius": 10.0 })), (Some(Bloom { strength: 0.5, radius: 10.0 }), vec![]));
        assert_eq!(
            bloom(json!({ "strength": 9.0, "radius": 0.0 })),
            (Some(Bloom { strength: 2.0, radius: 1.0 }), vec!["bloom.strength".into(), "bloom.radius".into()])
        );
        let mut effect = layered(vec![]);
        effect["bloom"] = json!({ "strength": 1.0 });
        assert!(parse_effect(effect).unwrap_err().contains("missing field `radius`"));
    }

    #[test]
    fn symmetry_is_held_to_what_each_shape_can_draw() {
        let symmetry = |shape: &str, value: Value| {
            let mut surface = ring("a", json!({ "symmetry": value }));
            surface["surface"] = shape.into();
            let parsed = parse(layered(vec![surface]));
            let LayerBody::Surface(config) = &parsed.effect.layers[0].body else { panic!("not a surface") };
            (config.symmetry, parsed.clamped.len())
        };
        assert_eq!([0, 1, 64, 65].map(|n| symmetry("ring", json!(n))), [(Some(0), 0), (Some(1), 0), (Some(64), 0), (Some(64), 1)]);
        assert_eq!([0, 1, 3, 65].map(|n| symmetry("seal", json!(n))), [(Some(0), 0), (Some(3), 1), (Some(3), 0), (Some(64), 1)]);
        assert_eq!([0, 1, 3, 65].map(|n| symmetry("petals", json!(n))), [(Some(3), 1), (Some(3), 1), (Some(3), 0), (Some(64), 1)]);
        assert_eq!(symmetry("seal", Value::Null), (None, 0));
    }

    #[test]
    fn a_surface_that_cannot_play_is_rejected() {
        let mut no_radius = ring("a", json!({}));
        no_radius.as_object_mut().unwrap().remove("radius");
        for (bad, why) in [
            (ring("a", json!({ "surface": "blob" })), "unknown variant `blob`"),
            (ring("a", json!({ "playback": "burst" })), "burst playback needs life"),
            (no_radius, "missing field `radius`"),
        ] {
            let error = parse_effect(layered(vec![bad])).unwrap_err();
            assert!(error.starts_with("invalid config: layers[0]: ") && error.contains(why), "{error}");
        }
    }

    #[test]
    fn a_surface_warns_when_it_has_no_end_to_work_towards() {
        let warnings = |extra: Value| {
            let mut effect = layered(vec![ring("a", extra)]);
            effect["emitterTrack"] = Value::Null;
            parse(effect).warnings.len()
        };
        assert_eq!(warnings(json!({})), 0);
        assert_eq!(warnings(json!({ "endScale": 2.0 })), 1);
        assert_eq!(warnings(json!({ "fadeOut": 1.0 })), 1);
        assert_eq!(warnings(json!({ "playback": "burst", "life": 1.0, "endScale": 2.0 })), 0);
    }

    fn rejection(value: Value) -> String {
        parse_effect(value).unwrap_err()
    }

    #[test]
    fn a_flat_config_is_one_layer_on_the_hosts_seed() {
        let parsed = parse(flat());
        assert_eq!(parsed.effect.layers.len(), 1);
        let only = &parsed.effect.layers[0];
        assert_eq!((only.id.as_str(), only.seed_key, only.delay_steps, only.opacity), ("", 0, 0, 1.0));
        assert_eq!(*particles(only), parse_config_value(flat()).unwrap());
        assert_eq!(layer_seed(42, 0), 42);
    }

    #[test]
    fn a_layer_has_the_flat_bodys_fields_and_the_effects_track() {
        let parsed = parse(layered(vec![layer("a", json!({ "gravityY": 1.5, "name": "Layer name" }))]));
        assert!(parsed.clamped.is_empty() && parsed.warnings.is_empty(), "{parsed:?}");
        let mut expected = parse_config_value(flat()).unwrap();
        expected.gravity_y = 1.5;
        (expected.id, expected.name, expected.category) = ("test".into(), "Layered".into(), crate::Category::Magic);
        assert_eq!(*particles(&parsed.effect.layers[0]), expected);
        assert_eq!(parsed.effect.name, "Layered");
        assert_eq!(parsed.effect.duration, Some(4.0));
    }

    #[test]
    fn a_broken_layer_rejects_the_file_and_names_itself() {
        let ok = || layer("a", json!({}));
        let with = |bad: Value| rejection(layered(vec![ok(), bad]));
        for (error, expected) in [
            (with(layer("a", json!({}))), r#"layers[1]: id "a" is already used by layers[0]"#),
            (with(layer("", json!({}))), "layers[1]: missing or empty id"),
            (with(layer("b", json!({ "kind": "smoke" }))), r#"layers[1]: unknown kind "smoke""#),
            (with(layer("b", json!({ "kind": null }))), "layers[1]: missing kind"),
            (with(layer("b", json!({ "shape": "blob" }))), "layers[1]: unknown variant `blob`"),
            (with(layer("b", json!({ "seedKey": -1 }))), "layers[1]: invalid value"),
            (with(layer("b", json!({ "emitterTrack": flat()["emitterTrack"] }))), "layers[1]: emitterTrack belongs"),
            (with(json!(7)), "layers[1]: not an object"),
            (rejection(layered((0..9).map(|i| layer(&i.to_string(), json!({}))).collect())), "9 layers"),
        ] {
            assert!(error.starts_with("invalid config: ") && error.contains(expected), "got: {error}");
        }

        let mut newer = layered(vec![]);
        newer["schemaVersion"] = json!(7);
        assert_eq!(rejection(newer), "unsupported schemaVersion 7 (this build supports 1-6)");

        let mut no_layers = layered(vec![]);
        no_layers.as_object_mut().unwrap().remove("layers");
        assert!(rejection(no_layers).contains("missing field `layers`"));
    }

    #[test]
    fn no_layers_is_a_valid_blank_effect_and_eight_is_the_most() {
        assert!(parse(layered(vec![])).effect.layers.is_empty());
        let eight = (0..MAX_LAYERS).map(|i| layer(&i.to_string(), json!({}))).collect();
        assert_eq!(parse(layered(eight)).effect.layers.len(), 8);
    }

    #[test]
    fn clamped_fields_and_warnings_name_their_layer() {
        let bad = json!({ "glowRadius": 99.0, "opacity": 2.0, "delay": -1.0, "offsetX": 1e9, "offsetY": -1e9,
            "emitter": { "spawnRateWhileActive": 20.0, "spawnBurstSize": 0, "spawnRateIdle": 0.0, "emissionPattern": "trail",
                "emissionAngle": 0.0, "emissionSpread": 0.0, "velocityInheritance": 0.0 } });
        let mut value = layered(vec![layer("a", json!({})), layer("b", bad)]);
        value["emitterTrack"]["duration"] = json!(1e9);
        let parsed = parse(value);
        assert_eq!(parsed.clamped, [
            "emitterTrack.duration", "layers[1].opacity", "layers[1].delay", "layers[1].offsetX",
            "layers[1].offsetY", "layers[1].glowRadius",
        ]);
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].starts_with("layers[1]: particle pool"), "{:?}", parsed.warnings);
        let b = &parsed.effect.layers[1];
        assert_eq!((b.opacity, b.delay_steps, b.offset), (1.0, 0, (MAX_LAYER_OFFSET, -MAX_LAYER_OFFSET)));
    }

    #[test]
    fn a_delay_snaps_up_to_the_grid() {
        for (delay, steps, reported) in [(0.25, 15, false), (0.1, 6, false), (0.24, 15, true), (1e9, 36_000, true)] {
            let parsed = parse(layered(vec![layer("a", json!({ "delay": delay }))]));
            assert_eq!(parsed.effect.layers[0].delay_steps, steps, "{delay}");
            assert_eq!(!parsed.clamped.is_empty(), reported, "{delay}: {:?}", parsed.clamped);
        }
    }

    #[test]
    fn a_layers_own_track_replaces_the_path_but_not_the_duration() {
        let track = json!({ "keyframes": [], "triggers": [{ "time": 0.0, "kind": "burst" }] });
        let parsed = parse(layered(vec![layer("a", json!({ "track": track, "offsetX": 5.0 }))]));
        let got = particles(&parsed.effect.layers[0]).emitter_track.clone().unwrap();
        assert_eq!((got.duration, got.preroll, got.triggers.len()), (4.0, 0.5, 1));
        assert_eq!(got.keyframes.iter().map(|k| (k.x, k.y)).collect::<Vec<_>>(), [(5.0, 0.0)]);

        let mut trackless = layered(vec![layer("a", json!({ "track": track }))]);
        trackless["emitterTrack"] = Value::Null;
        assert!(rejection(trackless).contains("track needs the effect"));
    }

    #[test]
    fn a_delay_that_cannot_apply_is_a_warning() {
        let mut value = layered(vec![layer("a", json!({ "delay": 1.0 }))]);
        value["emitterTrack"] = Value::Null;
        let parsed = parse(value);
        assert_eq!(parsed.warnings, ["layers[0]: delay does nothing without an emitterTrack"]);
        assert_eq!(parsed.effect.duration, None);
    }

    #[test]
    fn seeds_come_from_the_id_or_the_key_and_are_pinned() {
        // Changing any of these re-rolls every layered effect ever saved.
        assert_eq!(key_from_id("dust"), 0xca0b_3ba5);
        assert_eq!(key_from_id(""), 0x811c_9dc5);
        let keys = parse(layered(vec![layer("dust", json!({})), layer("b", json!({ "seedKey": 9 }))]));
        assert_eq!(keys.effect.layers.iter().map(|l| l.seed_key).collect::<Vec<_>>(), [0xca0b_3ba5, 9]);
        assert_eq!(layer_seed(42, 9), 0x465c_8997_5184_9f87);
        let seeds: std::collections::BTreeSet<u64> = (0..1000).map(|key| layer_seed(42, key)).collect();
        assert_eq!(seeds.len(), 1000);
    }
}
