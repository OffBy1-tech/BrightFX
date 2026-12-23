//! Generates and verifies the cross-target layered fixture: a version 6
//! effect with a faded layer, a disabled one, and a delayed one on its own
//! path.
//!
//! One replay covers both halves: the particle buffer with each layer's
//! range in it, and the frame those layers draw. The Node, Swift, and C#
//! harnesses repeat it at the tolerances recorded in
//! `ffi-layers.expected.json`. Run with `BRIGHTFX_REGENERATE=1` to rewrite
//! that and `ffi-layers.expected.rgba` after an intentional change, and
//! review the diff.

#![cfg(feature = "render")]

mod common;

use brightfx_core::abi::AbiSimulation;
use common::{assert_within_libm_drift, fixtures_dir, floats, load_or_regenerate, regenerating, LIBM_DRIFT_TOLERANCE};
use serde_json::{json, Value};

const SEED: u64 = 42;
/// Ahead, back to before the last layer's delay is over, and ahead again.
const SEEK_TIMES: [f32; 3] = [1.5, 0.2, 1.25];
const WIDTH: u32 = 160;
const HEIGHT: u32 = 96;
const SCALE: f32 = 1.0;
/// As in `frame_fixture.rs`: an ulp of libm drift moves an edge slightly.
const CHANNEL_TOLERANCE: u8 = 4;
/// 0.5% of the frame.
const MAX_DIFFERING_PIXELS: usize = 76;

fn run_protocol() -> AbiSimulation {
    let config = std::fs::read_to_string(fixtures_dir().join("ffi-layers.config.json")).unwrap();
    let mut sim = AbiSimulation::new(SEED);
    for envelope in [sim.set_config(&config), sim.set_viewport(WIDTH, HEIGHT, SCALE)] {
        assert_eq!(serde_json::from_str::<Value>(&envelope).unwrap(), json!({ "ok": true, "clamped": [], "warnings": [] }));
    }
    for time in SEEK_TIMES {
        sim.seek(time);
    }
    sim.render();
    sim
}

/// Each layer's start and count.
fn layers(sim: &AbiSimulation) -> Value {
    (0..sim.layer_count())
        .map(|i| json!({ "start": sim.layer_particle_start(i), "count": sim.layer_particle_count(i) }))
        .collect()
}

fn nonzero_pixels(frame: &[u8]) -> usize {
    frame.chunks(4).filter(|px| px[3] != 0).count()
}

fn record(sim: &AbiSimulation) -> Value {
    json!({
        "seed": SEED,
        "seekTimes": SEEK_TIMES,
        "particleFloats": AbiSimulation::PARTICLE_FLOATS,
        "tolerance": LIBM_DRIFT_TOLERANCE,
        "duration": sim.duration(),
        "layers": layers(sim),
        "particleCount": sim.particle_count(),
        "buffer": sim.buffer_slice(),
        "width": WIDTH,
        "height": HEIGHT,
        "scale": SCALE,
        "channelTolerance": CHANNEL_TOLERANCE,
        "maxDifferingPixels": MAX_DIFFERING_PIXELS,
        "nonzeroPixels": nonzero_pixels(sim.frame_slice()),
        "rgbaFile": "ffi-layers.expected.rgba",
    })
}

#[test]
fn the_layered_fixture_matches_the_recorded_expectation() {
    let sim = run_protocol();
    let rgba_path = fixtures_dir().join("ffi-layers.expected.rgba");
    if regenerating() {
        std::fs::write(&rgba_path, sim.frame_slice()).unwrap();
    }
    let Some(expected) = load_or_regenerate(&fixtures_dir().join("ffi-layers.expected.json"), || record(&sim)) else {
        return;
    };

    assert_within_libm_drift(sim.buffer_slice(), &floats(&expected["buffer"]));
    // Everything the drift allowance does not apply to must match exactly.
    let mut now = serde_json::from_str::<Value>(&record(&sim).to_string()).unwrap();
    for key in ["buffer", "nonzeroPixels"] {
        now[key] = expected[key].clone();
    }
    assert!(now == expected, "the protocol, the ranges, or the duration drifted from the recording");

    let frame = std::fs::read(&rgba_path).expect("expected rgba missing");
    assert_eq!(frame.len(), sim.frame_slice().len(), "frame length changed");
    let differing = sim
        .frame_slice()
        .chunks(4)
        .zip(frame.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > CHANNEL_TOLERANCE))
        .count();
    assert!(differing <= MAX_DIFFERING_PIXELS, "{differing} pixels drifted beyond {CHANNEL_TOLERANCE} per channel");
}

#[test]
fn the_layered_fixture_is_not_vacuous() {
    let sim = run_protocol();
    let count = |i| sim.layer_particle_count(i);
    assert_eq!(sim.layer_count(), 3);
    assert!(count(0) > 20 && count(1) == 0 && count(2) > 20, "{}", layers(&sim));
    assert!(nonzero_pixels(sim.frame_slice()) > 500, "too little drawn");
}
