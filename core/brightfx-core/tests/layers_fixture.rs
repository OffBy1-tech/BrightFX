//! Generates and verifies the cross-target layered fixtures. `ffi-layers`
//! is a version 6 effect with a faded particle layer, a disabled one, and a
//! delayed one on its own path. `ffi-surface` is rings alone, and its frame
//! must match to the byte: surfaces use no platform math.
//!
//! One replay covers both halves: the particle buffer with each layer's
//! range in it, and the frame those layers draw. The Node, Swift, and C#
//! harnesses repeat it at the tolerances recorded in the fixture's
//! `.expected.json`. Run with `BRIGHTFX_REGENERATE=1` to rewrite that and
//! the `.expected.rgba` after an intentional change, and review the diff.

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

struct Fixture {
    name: &'static str,
    channel_tolerance: u8,
    max_differing_pixels: usize,
}

const LAYERS: Fixture = Fixture {
    name: "ffi-layers",
    // As in `frame_fixture.rs`: an ulp of libm drift moves an edge slightly.
    channel_tolerance: 4,
    // 0.5% of the frame.
    max_differing_pixels: 76,
};
const SURFACE: Fixture = Fixture { name: "ffi-surface", channel_tolerance: 0, max_differing_pixels: 0 };

fn run_protocol(fixture: &Fixture) -> AbiSimulation {
    let config = std::fs::read_to_string(fixtures_dir().join(format!("{}.config.json", fixture.name))).unwrap();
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

fn record(fixture: &Fixture, sim: &AbiSimulation) -> Value {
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
        "channelTolerance": fixture.channel_tolerance,
        "maxDifferingPixels": fixture.max_differing_pixels,
        "nonzeroPixels": nonzero_pixels(sim.frame_slice()),
        "rgbaFile": format!("{}.expected.rgba", fixture.name),
    })
}

#[test]
fn the_layered_fixture_matches_the_recorded_expectation() {
    assert_matches_the_recording(&LAYERS);
}

#[test]
fn the_surface_fixture_matches_the_recorded_expectation() {
    assert_matches_the_recording(&SURFACE);
}

fn assert_matches_the_recording(fixture: &Fixture) {
    let sim = run_protocol(fixture);
    let rgba_path = fixtures_dir().join(format!("{}.expected.rgba", fixture.name));
    if regenerating() {
        std::fs::write(&rgba_path, sim.frame_slice()).unwrap();
    }
    let Some(expected) = load_or_regenerate(&fixtures_dir().join(format!("{}.expected.json", fixture.name)), || record(fixture, &sim)) else {
        return;
    };

    assert_within_libm_drift(sim.buffer_slice(), &floats(&expected["buffer"]));
    // Everything the drift allowance does not apply to must match exactly.
    let mut now = serde_json::from_str::<Value>(&record(fixture, &sim).to_string()).unwrap();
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
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > fixture.channel_tolerance))
        .count();
    assert!(
        differing <= fixture.max_differing_pixels,
        "{differing} pixels drifted beyond {} per channel",
        fixture.channel_tolerance
    );
}

#[test]
fn the_layered_fixture_is_not_vacuous() {
    let sim = run_protocol(&LAYERS);
    let count = |i| sim.layer_particle_count(i);
    assert_eq!(sim.layer_count(), 3);
    assert!(count(0) > 20 && count(1) == 0 && count(2) > 20, "{}", layers(&sim));
    assert!(nonzero_pixels(sim.frame_slice()) > 500, "too little drawn");
}

#[test]
fn the_surface_fixture_is_not_vacuous() {
    let config = std::fs::read_to_string(fixtures_dir().join("ffi-surface.config.json")).unwrap();
    let all = run_protocol(&SURFACE);
    assert_eq!((all.layer_count(), all.particle_count(), all.has_content()), (4, 0, true));
    // Every layer but the disabled one changes the frame.
    for index in [0, 1, 3] {
        let mut effect: Value = serde_json::from_str(&config).unwrap();
        effect["layers"][index]["enabled"] = json!(false);
        let mut sim = AbiSimulation::new(SEED);
        sim.set_config(&effect.to_string());
        sim.set_viewport(WIDTH, HEIGHT, SCALE);
        sim.seek(SEEK_TIMES[2]);
        sim.render();
        let changed = sim.frame_slice().chunks(4).zip(all.frame_slice().chunks(4)).filter(|(a, b)| a != b).count();
        assert!(changed > 200, "layer {index} changes only {changed} pixels");
    }
}
