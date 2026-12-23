//! String-in, string-out entry points for the wasm boundary. Envelopes
//! follow the core's `set_config` convention so a host parses one shape.
//!
//! Success envelopes are written with `serde_json::to_string` over derived
//! `Serialize` structs, not `serde_json::json!`. `json!` builds a `Value`,
//! which widens every `f32` field to `f64` and prints 17 significant
//! digits; serde_json's default float parser is not correctly rounded on
//! such inputs, so any fixture that round-trips through `Value` can drift
//! by an ULP between platforms. The string serializer prints the shortest
//! f32 form instead, which every parser reads back exactly.

use crate::fit::{covering_margin, scale};
use crate::{fit_track, generate_cue_tracks, CueInput, EffectJob};
use brightfx_core::abi::{check_config_value, err_envelope, parse_config_value, parse_json};
use brightfx_core::{ParticleFxConfig, LAYERED_SCHEMA_VERSION, MAX_LAYER_OFFSET};
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize)]
struct ConfigEnvelope<'a, C> {
    ok: bool,
    config: &'a C,
}

#[derive(Serialize)]
struct JobsEnvelope<'a> {
    ok: bool,
    jobs: &'a [EffectJob],
}

/// `{"ok":true,"config":{...}}` with the fitted config, or an error envelope.
///
/// The config goes through the core's parse steps, so a config
/// `set_config` would refuse (wrong `schemaVersion`, bad body) is refused
/// here with the same message rather than fitted and handed back.
///
/// A number too large for an f32 (`1e39`, or `-Number.MAX_VALUE` from a JS
/// host) reads as an infinity, which JSON can only write back as `null`.
/// `set_config` accepts one anywhere, and outside the keyframes it means
/// what the nearest finite f32 means: a preroll or duration clamps to its
/// cap, a trigger fires at the start or never, any other field clamps to
/// its range. So there it is written back as that f32. A keyframe is
/// refused by name instead: its numbers are what the fit scales, and an
/// infinite one has no place on the path. A finite keyframe that the
/// scale itself pushes past f32 is refused as the fit's overflow.
///
/// A layered config (version 6) keeps every field it came with: the shared
/// path and each layer's own `track` are scaled, and each layer's
/// `cullMargin` is raised where its path, moved by its offset, now needs it.
pub fn fit_track_json(config_json: &str, from_w: f32, from_h: f32, to_w: f32, to_h: f32) -> String {
    let mut value = match parse_json(config_json) {
        Ok(value) => value,
        Err(message) => return err_envelope(&message),
    };
    if let Err(path) = saturate_overflows(&mut value, String::new()) {
        return err_envelope(&format!("{path} is out of range: it does not fit in an f32"));
    }
    if let Err(message) = check_config_value(&value) {
        return err_envelope(&message);
    }
    if value["schemaVersion"] == LAYERED_SCHEMA_VERSION {
        return match fit_layered(&mut value, (from_w, from_h), (to_w, to_h)) {
            Ok(()) => serde_json::to_string(&ConfigEnvelope { ok: true, config: &value }).expect("envelope serializes"),
            Err(message) => err_envelope(&message),
        };
    }
    let config = match parse_config_value(value) {
        Ok(config) => config,
        Err(message) => return err_envelope(&message),
    };
    let fitted = match fit_track(config, (from_w, from_h), (to_w, to_h)) {
        Ok(fitted) => fitted,
        Err(message) => return err_envelope(&message),
    };
    if let Some(path) = first_non_finite(&fitted) {
        return err_envelope(&overflow(&path, (from_w, from_h), (to_w, to_h)));
    }
    serde_json::to_string(&ConfigEnvelope { ok: true, config: &fitted }).expect("envelope serializes")
}

fn overflow(path: &str, from: (f32, f32), to: (f32, f32)) -> String {
    format!("{path} overflows an f32 when fitted from {}x{} to {}x{}", from.0, from.1, to.0, to.1)
}

/// `fit_track` for a layered config that `check_config_value` accepted.
/// Edits the document rather than a typed copy, since each layer is a
/// config of its own.
fn fit_layered(config: &mut Value, from: (f32, f32), to: (f32, f32)) -> Result<(), String> {
    let ratio = scale(from, to)?;
    let fit = |track: &mut Value, path: &str| {
        let Some(keyframes) = track.get_mut("keyframes") else { return Ok(()) };
        fit_keyframes(keyframes, ratio).map_err(|field| overflow(&format!("{path}.keyframes{field}"), from, to))
    };
    if config["emitterTrack"].is_null() {
        return Ok(());
    }
    fit(&mut config["emitterTrack"], "emitterTrack")?;
    let shared = points(&config["emitterTrack"]);

    for (i, layer) in config["layers"].as_array_mut().into_iter().flatten().enumerate() {
        let own = !layer["track"].is_null();
        if own {
            fit(&mut layer["track"], &format!("layers[{i}].track"))?;
        }
        let Some(margin) = number(&layer["cullMargin"]) else { continue };
        let path = if own { points(&layer["track"]) } else { shared.clone() };
        // The core clamps an offset, so the path moves by the clamped one.
        let offset = |key: &str| number(&layer[key]).unwrap_or(0.0).clamp(-MAX_LAYER_OFFSET, MAX_LAYER_OFFSET);
        let (dx, dy) = (offset("offsetX"), offset("offsetY"));
        let turbulence = number(&layer["turbulence"]).unwrap_or(0.0);
        let raised = covering_margin(margin, turbulence, path.into_iter().map(|(x, y)| (x + dx, y + dy)), to);
        if !raised.is_finite() {
            return Err(overflow(&format!("layers[{i}].cullMargin"), from, to));
        }
        if raised != margin {
            layer["cullMargin"] = shortest(raised);
        }
    }
    Ok(())
}

/// Scales positions and velocities in place. The error is the field that
/// overflowed, as `[3].x`.
fn fit_keyframes(keyframes: &mut Value, (sx, sy): (f32, f32)) -> Result<(), String> {
    for (i, keyframe) in keyframes.as_array_mut().into_iter().flatten().enumerate() {
        for (key, ratio) in [("x", sx), ("y", sy), ("vx", sx), ("vy", sy)] {
            let Some(value) = keyframe.get_mut(key) else { continue };
            let Some(old) = number(value) else { continue };
            let fitted = old * ratio;
            if !fitted.is_finite() {
                return Err(format!("[{i}].{key}"));
            }
            *value = shortest(fitted);
        }
    }
    Ok(())
}

/// Where a track takes the emitter. One without keyframes holds it at the
/// origin.
fn points(track: &Value) -> Vec<(f32, f32)> {
    let at = |keyframe: &Value, key: &str| number(&keyframe[key]).unwrap_or(0.0);
    match track["keyframes"].as_array() {
        Some(keyframes) if !keyframes.is_empty() => keyframes.iter().map(|k| (at(k, "x"), at(k, "y"))).collect(),
        _ => vec![(0.0, 0.0)],
    }
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|wide| wide as f32)
}

/// A finite f32 as the shortest decimal that reads back as it, for the
/// reason given at the top of this file.
fn shortest(value: f32) -> Value {
    value.to_string().parse::<f64>().expect("an f32's own digits").into()
}

/// Replaces each number past the f32 range with the f32 limit of its sign,
/// except in a track's keyframes, where it is an error naming the
/// field's dotted path.
fn saturate_overflows(value: &mut Value, path: String) -> Result<(), String> {
    match value {
        Value::Number(number) => {
            let Some(wide) = number.as_f64() else { return Ok(()) };
            if (wide as f32).is_finite() {
                return Ok(());
            }
            let in_layer = path.starts_with("layers[") && path.contains("].track.keyframes[");
            if in_layer || path.starts_with("emitterTrack.keyframes[") {
                return Err(path);
            }
            *value = (f32::MAX.copysign(wide as f32) as f64).into();
            Ok(())
        }
        Value::Object(map) => map.iter_mut().try_for_each(|(key, child)| {
            let path = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
            saturate_overflows(child, path)
        }),
        Value::Array(items) => {
            items.iter_mut().enumerate().try_for_each(|(i, child)| saturate_overflows(child, format!("{path}[{i}]")))
        }
        _ => Ok(()),
    }
}

/// The first number the fit scaled out of the f32 range, as a dotted path:
/// the keyframes it multiplies and the cull margin it may raise.
fn first_non_finite(config: &ParticleFxConfig) -> Option<String> {
    if config.cull_margin.is_some_and(|margin| !margin.is_finite()) {
        return Some("cullMargin".into());
    }
    let track = config.emitter_track.as_ref()?;
    track.keyframes.iter().enumerate().find_map(|(i, k)| {
        let fields = [("x", Some(k.x)), ("y", Some(k.y)), ("vx", k.vx), ("vy", k.vy)];
        let (name, _) = fields.into_iter().find(|(_, v)| v.is_some_and(|v| !v.is_finite()))?;
        Some(format!("emitterTrack.keyframes[{i}].{name}"))
    })
}

/// `{"ok":true,"jobs":[...]}` with the generated jobs, or an error envelope:
/// `invalid cue input: ...` when the document does not parse, `cue input
/// rejected: ...` when it parses but the generator refuses it (see
/// `generate_cue_tracks`), so a host can tell the two apart.
pub fn generate_cue_tracks_json(input_json: &str) -> String {
    let input: CueInput = match serde_json::from_str(input_json) {
        Ok(input) => input,
        Err(error) => return err_envelope(&format!("invalid cue input: {error}")),
    };
    match generate_cue_tracks(&input) {
        Ok(jobs) => serde_json::to_string(&JobsEnvelope { ok: true, jobs: &jobs }).expect("envelope serializes"),
        Err(message) => err_envelope(&format!("cue input rejected: {message}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_json_returns_an_error_envelope_not_a_panic() {
        let v: serde_json::Value = serde_json::from_str(&generate_cue_tracks_json("{ nope")).unwrap();
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().starts_with("invalid cue input"));
        let v: serde_json::Value = serde_json::from_str(&fit_track_json("[]", 1.0, 1.0, 1.0, 1.0)).unwrap();
        assert_eq!(v["ok"], false);
    }

    fn confetti() -> serde_json::Value {
        serde_json::from_str(include_str!("../../../presets/confetti.brightfx.json")).unwrap()
    }

    fn fit(config: &serde_json::Value) -> serde_json::Value {
        serde_json::from_str(&fit_track_json(&config.to_string(), 1920.0, 1080.0, 1080.0, 1920.0)).unwrap()
    }

    #[test]
    fn a_number_past_f32_outside_the_keyframes_is_fitted_as_the_core_reads_it() {
        // Each of these `set_config` accepts: the pre-roll clamps to 60 s
        // and the trigger fires at the reset. Written back as the f32 limit,
        // they mean the same.
        let mut config = confetti();
        config["emitterTrack"]["preroll"] = serde_json::from_str("1e39").unwrap();
        config["emitterTrack"]["triggers"][0]["time"] = (-f64::MAX).into();
        let v = fit(&config);
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["config"]["emitterTrack"]["preroll"].as_f64().unwrap() as f32, f32::MAX);
        assert_eq!(v["config"]["emitterTrack"]["triggers"][0]["time"].as_f64().unwrap() as f32, -f32::MAX);

        let fitted: ParticleFxConfig = serde_json::from_value(v["config"].clone()).unwrap();
        let mut sim = brightfx_core::Simulation::new(fitted, 1);
        sim.seek(0.0);
        assert!(sim.particle_count() > 0, "the trigger at -f32::MAX must still start emission");
    }

    #[test]
    fn a_keyframe_past_f32_is_refused_by_name() {
        let mut config = confetti();
        config["emitterTrack"]["keyframes"][3]["time"] = serde_json::from_str("-1e39").unwrap();
        let v = fit(&config);
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["error"], "emitterTrack.keyframes[3].time is out of range: it does not fit in an f32");
    }

    #[test]
    fn a_keyframe_the_fit_scales_past_f32_blames_the_fit() {
        // 3e38 fits in an f32; doubled, it does not.
        let mut config = confetti();
        config["emitterTrack"]["keyframes"][2]["x"] = 3e38.into();
        let v: serde_json::Value =
            serde_json::from_str(&fit_track_json(&config.to_string(), 1920.0, 1080.0, 3840.0, 1080.0)).unwrap();
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["error"], "emitterTrack.keyframes[2].x overflows an f32 when fitted from 1920x1080 to 3840x1080");
    }

    #[test]
    fn every_preset_fits_without_a_false_overflow() {
        for (name, config) in crate::presets::library() {
            let json = serde_json::to_string(&config).unwrap();
            let v: serde_json::Value = serde_json::from_str(&fit_track_json(&json, 1920.0, 1080.0, 1080.0, 1920.0)).unwrap();
            assert_eq!(v["ok"], true, "{name}: {v}");
        }
    }

    #[test]
    fn fit_round_trips_through_json() {
        let config = serde_json::to_string(&ParticleFxConfig::default()).unwrap();
        let v: serde_json::Value = serde_json::from_str(&fit_track_json(&config, 1920.0, 1080.0, 1080.0, 1920.0)).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["config"]["schemaVersion"], brightfx_core::SCHEMA_VERSION);
    }

    fn parse(json: &str) -> serde_json::Value {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn error_envelopes_are_the_core_envelope_byte_for_byte() {
        let ours = fit_track_json("{ nope", 1.0, 1.0, 1.0, 1.0);
        let core = brightfx_core::abi::err_envelope("invalid JSON: key must be a string at line 1 column 3");
        assert_eq!(ours, core);
    }

    #[test]
    fn fit_track_json_applies_the_core_schema_gate() {
        let mut config = serde_json::to_value(ParticleFxConfig::default()).unwrap();
        config["schemaVersion"] = serde_json::json!(7);
        config["somethingNew"] = serde_json::json!(true);
        let v = parse(&fit_track_json(&config.to_string(), 1920.0, 1080.0, 1080.0, 1920.0));
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("unsupported schemaVersion 7 (this build supports 1-6)"), "{v}");
    }

    /// The shared cross-target effect: "haze" on the shared path, "off"
    /// disabled, and "sparks" on its own path with an offset of (10, -10).
    fn layered() -> Value {
        parse(include_str!("../../fixtures/ffi-layers.config.json"))
    }

    fn fit_to(config: &Value, to: (f32, f32)) -> Value {
        parse(&fit_track_json(&config.to_string(), 160.0, 96.0, to.0, to.1))
    }

    #[test]
    fn a_layered_fit_scales_every_path_and_nothing_else() {
        let mut config = layered();
        config["layers"][2]["track"]["keyframes"][0]["vx"] = 1.5.into();
        config["layers"][2]["myNote"] = "kept".into();
        let v = fit_to(&config, (320.0, 288.0));
        assert_eq!(v["ok"], true, "{v}");

        let mut expected = config;
        for track in ["/emitterTrack/keyframes", "/layers/2/track/keyframes"] {
            for keyframe in expected.pointer_mut(track).unwrap().as_array_mut().unwrap() {
                for (key, ratio) in [("x", 2.0), ("y", 3.0), ("vx", 2.0)] {
                    if let Some(old) = keyframe[key].as_f64() {
                        keyframe[key] = (old * ratio).into();
                    }
                }
                keyframe.as_object_mut().unwrap().retain(|_, value| !value.is_null());
            }
        }
        assert_eq!(v["config"], expected);
        assert_eq!(check_config_value(&v["config"]), Ok(()));
    }

    #[test]
    fn a_layer_fits_like_the_same_flat_config() {
        // Ratios that do not come out even, so rounding would show.
        let flat = confetti();
        let mut layer = flat.clone();
        let fields = layer.as_object_mut().unwrap();
        for key in ["schemaVersion", "id", "name", "category", "description", "author", "icon", "emitterTrack"] {
            fields.remove(key);
        }
        fields.insert("kind".into(), "particles".into());
        fields.insert("id".into(), "only".into());
        let mut config = flat.clone();
        config["schemaVersion"] = 6.into();
        config["layers"] = vec![layer].into();
        let (flat, layered) = (fit(&flat), fit(&config));
        let keyframes = |v: &Value| v["config"]["emitterTrack"]["keyframes"].clone();
        let path = |v: &Value| -> Vec<[u32; 2]> {
            points(&serde_json::json!({ "keyframes": keyframes(v) })).iter().map(|p| [p.0.to_bits(), p.1.to_bits()]).collect()
        };
        assert!(path(&flat).len() > 1);
        assert_eq!(path(&layered), path(&flat));
    }

    #[test]
    fn each_layers_margin_covers_its_own_path_and_offset() {
        let mut config = layered();
        config["emitterTrack"]["keyframes"][0]["x"] = (-10.0).into();
        for (i, offset) in [(0, 0.0), (1, -30.0)] {
            config["layers"][i]["cullMargin"] = 5.0.into();
            config["layers"][i]["offsetX"] = offset.into();
            config["layers"][i]["turbulence"] = 0.0.into();
        }
        config["layers"][2]["cullMargin"] = 5.0.into();
        let v = fit_to(&config, (320.0, 192.0));
        let margin = |i: usize| v["config"]["layers"][i]["cullMargin"].as_f64().unwrap();
        // -10 becomes -20, and an offset does not scale.
        assert_eq!((margin(0), margin(1)), (22.0, 52.0));
        assert_eq!(margin(2), 5.0, "its own path stays inside the frame");

        config["layers"][0]["cullMargin"] = Value::Null;
        assert!(fit_to(&config, (320.0, 192.0))["config"]["layers"][0]["cullMargin"].is_null());
    }

    #[test]
    fn a_layered_fit_names_what_is_wrong() {
        let error = |config: &Value, to| fit_to(config, to)["error"].as_str().unwrap().to_string();
        let mut config = layered();
        config["layers"][2]["track"]["keyframes"][1]["y"] = 3e38.into();
        assert_eq!(
            error(&config, (160.0, 192.0)),
            "layers[2].track.keyframes[1].y overflows an f32 when fitted from 160x96 to 160x192"
        );
        config["layers"][2]["track"]["keyframes"][1]["y"] = 1e39.into();
        assert_eq!(
            error(&config, (160.0, 96.0)),
            "layers[2].track.keyframes[1].y is out of range: it does not fit in an f32"
        );
        config = layered();
        config["layers"][1]["id"] = "haze".into();
        assert!(error(&config, (160.0, 96.0)).contains("layers[1]: id"));
        assert!(error(&layered(), (0.0, 96.0)).contains("to.width"));
    }

    #[test]
    fn a_track_or_keyframe_written_as_an_array_is_refused_not_a_panic() {
        // serde reads a struct from an array of its fields in order too.
        for (at, array, expected) in [
            ("/emitterTrack", serde_json::json!([2.0, 0.0, [], []]), "emitterTrack is not an object"),
            ("/emitterTrack/keyframes/1", serde_json::json!([2.0, 150.0, 40.0, null, null]), "emitterTrack.keyframes[1] is not an object"),
            ("/layers/2/track", serde_json::json!([[], []]), "layers[2]: track is not an object"),
            ("/layers/2/track/keyframes/0", serde_json::json!([0.0, 1.0, 2.0, null, null]), "layers[2]: track.keyframes[0] is not an object"),
        ] {
            let mut config = layered();
            *config.pointer_mut(at).unwrap() = array;
            let v = fit_to(&config, (320.0, 192.0));
            assert_eq!(v["error"], format!("invalid config: {expected}"), "{at}");
        }
    }

    #[test]
    fn a_layered_effect_without_a_track_fits_unchanged() {
        let mut config = layered();
        config["emitterTrack"] = Value::Null;
        config["layers"][2]["track"] = Value::Null;
        assert_eq!(fit_to(&config, (320.0, 192.0))["config"], config);
    }

    #[test]
    fn fit_track_json_rejects_bad_dimensions_with_an_envelope() {
        let config = serde_json::to_string(&ParticleFxConfig::default()).unwrap();
        let v = parse(&fit_track_json(&config, 1920.0, 1080.0, f32::NAN, 1080.0));
        assert_eq!(v["ok"], false);
        assert!(v["error"].as_str().unwrap().contains("to.width"), "{v}");
    }

    #[test]
    fn out_of_range_float_literals_are_rejected_not_written_back_as_null() {
        let input = r#"{"cues":[{"t":[1e40,2],"who":"a"}],"layout":{"cards":{"a":{"x":1,"y":2}},"lineup":{"x":0,"y":0}},"duration":153}"#;
        let out = generate_cue_tracks_json(input);
        let v = parse(&out);
        assert_eq!(v["ok"], false, "{out}");
        assert!(!out.contains("null"), "{out}");
        assert!(v["error"].as_str().unwrap().starts_with("cue input rejected"), "{out}");
    }

    #[test]
    fn parse_errors_and_validation_errors_carry_different_prefixes() {
        // A host (and the Node harness) can tell a malformed document from
        // a well-formed one the generator refused.
        let malformed = parse(&generate_cue_tracks_json("{ nope"));
        assert!(malformed["error"].as_str().unwrap().starts_with("invalid cue input: "), "{malformed}");
        let input = r#"{"cues":[{"t":[40,35],"who":"a"}],"layout":{"cards":{"a":{"x":1,"y":2}},"lineup":{"x":0,"y":0}},"duration":153}"#;
        let rejected = parse(&generate_cue_tracks_json(input));
        assert!(rejected["error"].as_str().unwrap().starts_with("cue input rejected: cue 0"), "{rejected}");
    }

    #[test]
    fn fitting_moves_a_surface_and_keeps_its_size() {
        let config = parse(include_str!("../../fixtures/ffi-surface.config.json"));
        let fitted = &fit_to(&config, (320.0, 96.0))["config"];
        assert_eq!(fitted["emitterTrack"]["keyframes"][1]["x"], 260.0);
        assert_eq!(fitted["layers"][3]["track"]["keyframes"][0]["x"], 240.0);
        let mut same = fitted["layers"][3].clone();
        same["track"] = config["layers"][3]["track"].clone();
        assert_eq!(same, config["layers"][3]);
    }
}
