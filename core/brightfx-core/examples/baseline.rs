//! Prints one hash per scene of exactly what `AbiSimulation` produces: the
//! particle buffer's bits and the frame's bytes. Two builds of the same
//! behavior on the same machine print the same lines.
//!
//! The hashes are never committed. `sin` and `cos` come from the platform's
//! math library, so they differ between machines; the fixtures under
//! `core/fixtures` allow for that and this does not. Compare two versions
//! with `core/scripts/compare-baseline.sh`, which runs both here.
//!
//! Only `AbiSimulation`'s public methods are used, so a refactor behind
//! them needs no edit to this file.

use brightfx_core::abi::AbiSimulation;
use brightfx_core::{BlendMode, ParticleFxConfig, ParticleShape};
use std::path::{Path, PathBuf};

/// FNV-1a, 64-bit.
fn hash(bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

fn report(scene: &str, sim: &mut AbiSimulation) {
    sim.render();
    let buffer = hash(sim.buffer_slice().iter().flat_map(|v| v.to_bits().to_le_bytes()));
    let frame = hash(sim.frame_slice().iter().copied());
    println!("{scene} n={} buffer={buffer:016x} frame={frame:016x}", sim.particle_count());
}

fn load(json: &str, seed: u64, width: u32, height: u32, scale: f32) -> AbiSimulation {
    let mut sim = AbiSimulation::new(seed);
    for envelope in [sim.set_config(json), sim.set_viewport(width, height, scale)] {
        assert!(envelope.contains("\"ok\":true"), "{envelope}");
    }
    sim
}

/// Seeks forward, repeats, goes back, and runs past the end, so both the
/// stepping and the replaying path are covered.
fn seek_scenes(name: &str, json: &str, seed: u64) {
    // Without a track `seek` does nothing, so there is nothing to compare.
    let config: serde_json::Value = serde_json::from_str(json).unwrap();
    if !config["emitterTrack"].is_object() {
        return;
    }
    let mut sim = load(json, seed, 480, 270, 0.25);
    for time in [0.0, 0.5, 0.51, 3.0, 3.0, 9.0, 1.0, 1.0e9] {
        // A 600 s replay per preset would take minutes; the short fixture
        // tracks cover running past the end.
        if time > 100.0 && name.starts_with("preset") {
            continue;
        }
        sim.seek(time);
        report(&format!("{name} seed={seed} seek={time}"), &mut sim);
    }
}

fn live_scenes(name: &str, json: &str, dt: f32) {
    let mut sim = load(json, 42, 400, 300, 1.0);
    for frame in 0..180 {
        let i = frame as f32;
        sim.set_emitter(40.0 + i * 1.7, 200.0 - i * 0.6, 102.0, -36.0, frame < 120);
        if frame % 50 == 10 {
            sim.trigger_burst();
        }
        if frame == 90 {
            // A live edit keeps the particles; this must not reset them.
            sim.set_config(json);
        }
        sim.advance(dt);
        if frame % 60 == 59 {
            report(&format!("{name} dt={dt} frame={frame}"), &mut sim);
        }
    }
}

fn json_files(dir: &Path, suffix: &str) -> Vec<(String, String)> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with(suffix))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no *{suffix} in {}", dir.display());
    paths
        .into_iter()
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect()
}

fn main() {
    let core = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");

    for (name, json) in json_files(&core.join("../presets"), ".brightfx.json") {
        for seed in [0, 7, u64::MAX] {
            seek_scenes(&format!("preset/{name}"), &json, seed);
        }
        live_scenes(&format!("preset/{name}"), &json, 1.0 / 60.0);
    }
    for (name, json) in json_files(&core.join("fixtures"), ".config.json") {
        seek_scenes(&format!("fixture/{name}"), &json, 42);
        for dt in [1.0 / 144.0, 1.0 / 60.0, 1.0 / 24.0] {
            live_scenes(&format!("fixture/{name}"), &json, dt);
        }
    }
    for shape in ParticleShape::ALL {
        for blend_mode in [BlendMode::SourceOver, BlendMode::Lighter, BlendMode::Screen, BlendMode::ColorDodge] {
            // The largest glow, so the blur reaches its cap.
            let config = ParticleFxConfig { shape, blend_mode, glow_radius: 30.0, start_size: 8.0, peak_size: 14.0, ..Default::default() };
            let json = serde_json::to_string(&config).unwrap();
            live_scenes(&format!("shape/{shape:?}/{blend_mode:?}"), &json, 1.0 / 60.0);
        }
    }
}
