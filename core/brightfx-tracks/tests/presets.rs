//! Guards the preset library four ways: the committed JSON matches the
//! generator (staleness), every preset loads unclamped and produces
//! particles (validity), every preset survives the fit to the 9:16
//! delivery frame, and each has a golden frame (look).
//!
//! A golden frame is the authored 1920×1080 frame drawn at the renderer's
//! minimum scale (0.25) and box-filtered down to 240×135, so it is a
//! thumbnail of the real effect rather than a differently-shaped one:
//! `fit_track` rescales an emitter track's positions but deliberately
//! leaves sizes and speeds in pixels, so a preset rendered into a small
//! fitted frame is not that preset's look. `flight-arc` makes the point --
//! its particles cross 2000 px whatever the frame is, so a fitted 320×180
//! golden is an empty frame. The fit is covered by its own test instead.
//!
//! Run with `BRIGHTFX_REGENERATE=1` to rewrite `core/fixtures/presets/*.rgba`
//! after an intentional change, then look at the frames before committing
//! (`magick -size 240x135 -depth 8 rgba:file.rgba out.png`).

use brightfx_core::abi::AbiSimulation;
use brightfx_core::render::glow_blur_logical;
use brightfx_core::{ParticleFxConfig, Simulation, MAX_EMITTER_TRACK_DURATION, PLAYBACK_STEP};
use brightfx_tracks::json::fit_track_json;
use brightfx_tracks::fit_track;
use brightfx_test_support::{fixtures_dir, regenerating};
use brightfx_tracks::presets::{documents, layered_library, library, FRAME_H, FRAME_W, PRESET_PREROLL};
use std::path::PathBuf;

/// The renderer's `MIN_SCALE`. Anything smaller is clamped back up to it.
const RENDER_SCALE: f32 = 0.25;
/// Box-filter factor from the rendered frame down to the stored golden.
const DOWNSAMPLE: usize = 2;
const RENDER_W: u32 = (FRAME_W * RENDER_SCALE) as u32;
const RENDER_H: u32 = (FRAME_H * RENDER_SCALE) as u32;
const GOLDEN_W: usize = RENDER_W as usize / DOWNSAMPLE;
const GOLDEN_H: usize = RENDER_H as usize / DOWNSAMPLE;
const GOLDEN_TIME: f32 = 3.0;
const CHANNEL_TOLERANCE: u8 = 4;
/// Under this a golden frame shows too little to catch a change. The
/// sparsest, bubbles, paints 329.
const MIN_PAINTED: usize = 200;
/// 0.5% of the frame.
const MAX_DIFFERING_PIXELS: usize = GOLDEN_W * GOLDEN_H / 200;

/// Where the steady-state checks start. Every preset pre-rolls
/// `PRESET_PREROLL`, so it is already steady at t=0; starting well into
/// the track keeps the census independent of that claim, which
/// `at_time_zero_every_preset_is_already_at_steady_state` tests against it.
const STEADY_TIME: f32 = 9.0;
/// How long the steady-state checks watch, in steps (3 s).
const STEADY_STEPS: usize = 180;
/// A particle that dies above this alpha is a visible pop-out.
const VISIBLE_ALPHA: f32 = 0.1;
/// The core's pool capacity (`particle::MAX_PARTICLES`, crate-private).
/// A preset that fills it has its oldest particles evicted mid-flight.
const MAX_PARTICLES: usize = 500;
/// A preset keeps at least this share of the pool free, so a composition
/// can raise `amount` or run a burst without evicting.
const POOL_HEADROOM: f32 = 0.2;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn presets_dir() -> PathBuf {
    repo_root().join("presets")
}

fn golden_dir() -> PathBuf {
    fixtures_dir().join("presets")
}

#[test]
fn committed_json_matches_the_generator() {
    for (name, json) in documents() {
        let path = presets_dir().join(format!("{name}.brightfx.json"));
        let on_disk = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            panic!(
                "{} missing -- run: cargo run -p brightfx-tracks --example gen_presets -- ../presets",
                path.display()
            )
        });
        assert_eq!(on_disk, json, "{name} is stale -- rerun gen_presets");
    }
}

/// The staleness check above only proves every `library()` name is on disk
/// and current -- it says nothing about a stale file left behind for a
/// preset the library no longer names. Catch that direction too.
#[test]
fn presets_dir_has_no_files_the_library_no_longer_names() {
    let names: std::collections::BTreeSet<&str> = documents().into_iter().map(|(name, _)| name).collect();
    let on_disk: std::collections::BTreeSet<String> = std::fs::read_dir(presets_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|file_name| file_name.strip_suffix(".brightfx.json").map(str::to_string))
        .collect();
    let stale: Vec<&String> = on_disk.iter().filter(|stem| !names.contains(stem.as_str())).collect();
    assert!(
        stale.is_empty(),
        "presets/ has files the library no longer names: {stale:?} -- rerun gen_presets, which removes them"
    );
}

/// Same check for the golden frames: a preset removed from `library()`
/// should take its `.rgba` fixture with it, not leave it to rot.
#[test]
fn golden_dir_has_no_files_the_library_no_longer_names() {
    let names: std::collections::BTreeSet<&str> = documents().into_iter().map(|(name, _)| name).collect();
    let on_disk: std::collections::BTreeSet<String> = std::fs::read_dir(golden_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter_map(|file_name| file_name.strip_suffix(".rgba").map(str::to_string))
        .collect();
    let stale: Vec<&String> = on_disk.iter().filter(|stem| !names.contains(stem.as_str())).collect();
    assert!(
        stale.is_empty(),
        "core/fixtures/presets/ has golden frames the library no longer names: {stale:?}"
    );
}

#[test]
fn every_preset_loads_unclamped_and_emits() {
    for (name, _) in documents() {
        let json = std::fs::read_to_string(presets_dir().join(format!("{name}.brightfx.json"))).unwrap();
        let mut sim = AbiSimulation::new(7);
        let envelope: serde_json::Value = serde_json::from_str(&sim.set_config(&json)).unwrap();
        assert_eq!(envelope["ok"], true, "{name}: {envelope}");
        assert_eq!(envelope["clamped"].as_array().unwrap().len(), 0, "{name} needs clamping: {envelope}");
        assert_eq!(envelope["warnings"].as_array().unwrap().len(), 0, "{name} warns: {envelope}");
        sim.seek(GOLDEN_TIME);
        assert!(sim.particle_count() > 0, "{name} produces no particles at t={GOLDEN_TIME}");
        let config: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            config["emitterTrack"]["duration"], MAX_EMITTER_TRACK_DURATION,
            "{name}: track must run the full cap"
        );
        // One trigger, at the start of the pre-roll, and nothing after it:
        // a second trigger (a stop, a burst) would let the track decide
        // when the preset shows, which is the composition's job.
        let preroll = config["emitterTrack"]["preroll"]
            .as_f64()
            .unwrap_or_else(|| panic!("{name}: emitterTrack.preroll is missing from the shipped JSON"))
            as f32;
        assert_eq!(preroll, PRESET_PREROLL, "{name}: pre-roll is one lifetime at the ceiling");
        let triggers = config["emitterTrack"]["triggers"].as_array().unwrap();
        assert_eq!(triggers.len(), 1, "{name}: expected exactly one trigger, got {triggers:?}");
        assert_eq!(triggers[0]["kind"], "startContinuous", "{name}: must start continuous");
        assert_eq!(triggers[0]["time"].as_f64().unwrap() as f32, -preroll, "{name}: must start at -preroll");
    }
}

#[test]
fn every_preset_survives_the_fit_to_the_delivery_frame() {
    // What the composition does for a 9:16 render. The fit must not push
    // any preset out of bounds, and the fitted track must still emit.
    for (name, config) in library() {
        let fitted = fit_track(config, (FRAME_W, FRAME_H), (FRAME_H, FRAME_W))
            .unwrap_or_else(|e| panic!("{name}: fit_track rejected the delivery frame: {e}"));
        let mut sim = AbiSimulation::new(7);
        let envelope: serde_json::Value =
            serde_json::from_str(&sim.set_config(&serde_json::to_string(&fitted).unwrap())).unwrap();
        assert_eq!(envelope["ok"], true, "{name}: {envelope}");
        assert_eq!(envelope["clamped"].as_array().unwrap().len(), 0, "{name} fitted needs clamping: {envelope}");
        sim.seek(GOLDEN_TIME);
        assert!(sim.particle_count() > 0, "{name} fitted produces no particles at t={GOLDEN_TIME}");
    }
}

/// The layered presets' share of what the flat ones are held to: room in
/// each layer's pool, the same at t=0 as later, and nothing cut off by
/// either delivery frame.
#[test]
fn every_layered_preset_is_steady_and_fits_both_frames() {
    for (name, effect) in layered_library() {
        let fitted = fit_track_json(&effect.to_string(), FRAME_W, FRAME_H, FRAME_H, FRAME_W);
        let fitted: serde_json::Value = serde_json::from_str(&fitted).unwrap();
        assert_eq!(fitted["ok"], true, "{name}: {}", fitted["error"]);
        for (config, w, h) in [(&effect, FRAME_W, FRAME_H), (&fitted["config"], FRAME_H, FRAME_W)] {
            let mut sim = AbiSimulation::new(7);
            sim.set_config(&config.to_string());
            sim.set_viewport((w * RENDER_SCALE) as u32, (h * RENDER_SCALE) as u32, RENDER_SCALE);
            let mut early = Vec::new();
            for time in [0.0, STEADY_TIME, 300.0] {
                sim.seek(time);
                let layers = config["layers"].as_array().unwrap();
                for (i, layer) in layers.iter().enumerate().filter(|(_, layer)| layer["kind"] == "particles") {
                    let count = sim.layer_particle_count(i as u32) as f32;
                    assert!(count > 0.0 && count <= MAX_PARTICLES as f32 * (1.0 - POOL_HEADROOM), "{name}: {count} in {}", layer["id"]);
                    if time == 0.0 {
                        early.push((i, count));
                    }
                    let (_, first) = early.iter().find(|(at, _)| *at == i).unwrap();
                    assert!((count - first).abs() <= first * 0.3, "{name}: {} goes from {first} to {count}", layer["id"]);
                }
            }
            for layer in config["layers"].as_array().unwrap().iter().filter(|layer| layer["kind"] == "surface") {
                let radius = layer["radius"].as_f64().unwrap() as f32;
                assert!(radius * 1.1 < w.min(h) / 2.0, "{name}: {} is cut off at {w}x{h}", layer["id"]);
            }
        }
    }
}

/// The authored frame at `RENDER_SCALE`, box-filtered down to the golden
/// size. Averaging keeps a sub-pixel wobble in one particle from tripping
/// the per-pixel tolerance while a real change still moves whole blocks.
fn render_golden(config: &str) -> Vec<u8> {
    let mut sim = AbiSimulation::new(7);
    let envelope: serde_json::Value =
        serde_json::from_str(&sim.set_config(config)).unwrap();
    assert_eq!(envelope["ok"], true);
    let envelope: serde_json::Value = serde_json::from_str(&sim.set_viewport(RENDER_W, RENDER_H, RENDER_SCALE)).unwrap();
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["clamped"].as_array().unwrap().len(), 0, "the golden viewport must not be clamped");
    sim.seek(GOLDEN_TIME);
    sim.render();
    let frame = sim.frame_slice();

    let mut out = Vec::with_capacity(GOLDEN_W * GOLDEN_H * 4);
    let stride = RENDER_W as usize * 4;
    for y in 0..GOLDEN_H {
        for x in 0..GOLDEN_W {
            for channel in 0..4 {
                let mut sum = 0u32;
                for dy in 0..DOWNSAMPLE {
                    for dx in 0..DOWNSAMPLE {
                        sum += frame[(y * DOWNSAMPLE + dy) * stride + (x * DOWNSAMPLE + dx) * 4 + channel] as u32;
                    }
                }
                out.push((sum / (DOWNSAMPLE * DOWNSAMPLE) as u32) as u8);
            }
        }
    }
    out
}

#[test]
fn golden_frames_match() {
    std::fs::create_dir_all(golden_dir()).unwrap();
    let regenerate = regenerating();
    for (name, json) in documents() {
        let frame = render_golden(&json);
        let path = golden_dir().join(format!("{name}.rgba"));
        let painted = frame.chunks(4).filter(|px| px[3] != 0).count();
        assert!(painted > MIN_PAINTED, "{name}: golden frame is vacuous ({painted} painted pixels)");
        if regenerate {
            std::fs::write(&path, &frame).unwrap();
            eprintln!("regenerated {}", path.display());
            continue;
        }
        let expected = std::fs::read(&path)
            .unwrap_or_else(|_| panic!("{} missing -- run with BRIGHTFX_REGENERATE=1", path.display()));
        assert_eq!(expected.len(), frame.len(), "{name}: frame size changed");
        let differing = frame
            .chunks(4)
            .zip(expected.chunks(4))
            .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > CHANNEL_TOLERANCE))
            .count();
        assert!(differing <= MAX_DIFFERING_PIXELS, "{name}: {differing} pixels drifted");
    }
}

/// What happened to one preset over `STEADY_STEPS` from `STEADY_TIME`.
struct Census {
    /// `(x, y, alpha)` of every particle that died inside the frame while
    /// still visible.
    visible_deaths: Vec<(f32, f32, f32)>,
    deaths: usize,
    pool_peak: usize,
    pool_min: usize,
}

/// Steps a preset one `PLAYBACK_STEP` at a time and finds its deaths.
///
/// The buffer carries no ids, but the pool keeps survivors in order and
/// appends spawns, so one step's buffer is the last one's survivors, in
/// order, then the new spawns. A survivor lands where its last step's
/// velocity predicts, to within turbulence and gravity; the first
/// particle that does not is the one that died. The first step has no
/// velocity yet and matches on a looser radius.
///
/// `bounded` gives the simulation the frame's size, as a host that calls
/// `set_viewport` or `set_bounds` does, so a preset's `cullMargin` applies.
/// Without it nothing is culled, which is what a host that never sets
/// bounds sees.
fn census(config: ParticleFxConfig, w: f32, h: f32, bounded: bool) -> Census {
    let mut sim = Simulation::new(config, 7);
    if bounded {
        sim.set_bounds(w, h).unwrap();
    }
    let start = (STEADY_TIME / PLAYBACK_STEP).round() as usize;
    sim.seek(start as f32 * PLAYBACK_STEP);
    let snapshot = |sim: &Simulation| -> Vec<[f32; 4]> {
        sim.buffer().iter().map(|p| [p.x, p.y, p.size, p.color[3]]).collect()
    };
    let mut prev = snapshot(&sim);
    let mut velocity: Vec<Option<[f32; 2]>> = vec![None; prev.len()];
    let mut census = Census { visible_deaths: Vec::new(), deaths: 0, pool_peak: prev.len(), pool_min: prev.len() };
    for step in 1..=STEADY_STEPS {
        sim.seek((start + step) as f32 * PLAYBACK_STEP);
        let next = snapshot(&sim);
        census.pool_peak = census.pool_peak.max(next.len());
        census.pool_min = census.pool_min.min(next.len());
        let mut next_velocity = Vec::with_capacity(next.len());
        let mut j = 0;
        for (i, p) in prev.iter().enumerate() {
            let (predicted, radius) = match velocity[i] {
                Some(v) => ([p[0] + v[0], p[1] + v[1]], 3.0),
                None => ([p[0], p[1]], 25.0),
            };
            let survived = j < next.len()
                && (next[j][0] - predicted[0]).hypot(next[j][1] - predicted[1]) < radius;
            if survived {
                next_velocity.push(Some([next[j][0] - p[0], next[j][1] - p[1]]));
                j += 1;
                continue;
            }
            census.deaths += 1;
            // Inside the frame counts any part of it: `size` is about a
            // shape's radius or half-length.
            let reach = p[2];
            let inside = p[0] >= -reach && p[0] <= w + reach && p[1] >= -reach && p[1] <= h + reach;
            if inside && p[3] > VISIBLE_ALPHA {
                census.visible_deaths.push((p[0], p[1], p[3]));
            }
        }
        next_velocity.resize(next.len(), None);
        prev = next;
        velocity = next_velocity;
    }
    census
}

#[test]
fn at_steady_state_no_preset_drops_a_visible_particle_inside_the_frame() {
    // Both frames a composition renders: the authored 16:9 and the fitted
    // 9:16, where a rain has 1920 px to fall instead of 1080.
    // With and without bounds: a host that sets them culls at `cullMargin`,
    // one that does not relies on the lifetime alone.
    for (name, config) in library() {
        for (w, h) in [(FRAME_W, FRAME_H), (FRAME_H, FRAME_W)] {
            for bounded in [false, true] {
                let fitted = fit_track(config.clone(), (FRAME_W, FRAME_H), (w, h)).unwrap();
                let census = census(fitted, w, h, bounded);
                assert!(census.deaths > 0, "{name} {w}x{h} bounded={bounded}: nothing died in {STEADY_STEPS} steps -- the census is vacuous");
                let shown: Vec<_> = census.visible_deaths.iter().take(5).collect();
                assert!(
                    census.visible_deaths.is_empty(),
                    "{name} {w}x{h} bounded={bounded}: {} of {} deaths were inside the frame above alpha {VISIBLE_ALPHA}, e.g. (x, y, alpha) {shown:?}",
                    census.visible_deaths.len(),
                    census.deaths
                );
            }
        }
    }
}

#[test]
fn at_steady_state_every_preset_leaves_pool_headroom() {
    let limit = (MAX_PARTICLES as f32 * (1.0 - POOL_HEADROOM)) as usize;
    for (name, config) in library() {
        for (w, h) in [(FRAME_W, FRAME_H), (FRAME_H, FRAME_W)] {
            for bounded in [false, true] {
                let fitted = fit_track(config.clone(), (FRAME_W, FRAME_H), (w, h)).unwrap();
                let peak = census(fitted, w, h, bounded).pool_peak;
                assert!(peak <= limit, "{name} {w}x{h} bounded={bounded}: pool peaked at {peak}, over {limit} ({MAX_PARTICLES} less {POOL_HEADROOM} headroom)");
            }
        }
    }
}

/// #19: a composition that shows a preset in its first seconds must not
/// get an empty frame filling up. With a pre-roll of at least one lifetime
/// the pool at t=0 is a sample of the steady state, so its size sits inside
/// the range the census sees from `STEADY_TIME` on. That holds for the
/// preset as shipped and for one a host spread with `lifetimeMax` raised
/// to the ceiling, which a pre-roll of the preset's own lifetime missed.
/// The band is widened by a tenth at each end: the count fluctuates with
/// the emitter's path, and 180 steps is a short look at it. A miss by more than that means the pre-roll is
/// wrong, not the band.
#[test]
fn at_time_zero_every_preset_is_already_at_steady_state() {
    let edited = library().into_iter().map(|(name, mut config)| {
        config.lifetime_max = 300.0;
        (format!("{name} (lifetimeMax 300)"), config)
    });
    let shipped = library().into_iter().map(|(name, config)| (name.to_string(), config));
    for (name, config) in shipped.chain(edited) {
        for (w, h) in [(FRAME_W, FRAME_H), (FRAME_H, FRAME_W)] {
            for bounded in [false, true] {
                let fitted = fit_track(config.clone(), (FRAME_W, FRAME_H), (w, h)).unwrap();
                let steady = census(fitted.clone(), w, h, bounded);
                let mut sim = Simulation::new(fitted, 7);
                if bounded {
                    sim.set_bounds(w, h).unwrap();
                }
                sim.seek(0.0);
                let at_zero = sim.particle_count() as usize;
                let low = steady.pool_min * 9 / 10;
                let high = steady.pool_peak * 11 / 10;
                assert!(
                    (low..=high).contains(&at_zero),
                    "{name} {w}x{h} bounded={bounded}: {at_zero} particles at t=0, steady state holds {}..={}",
                    steady.pool_min, steady.pool_peak
                );
            }
        }
    }
}

/// The least a `cullMargin` can be before a particle can pop out while still
/// partly visible: twice the particle's reach at its largest (`size` is about
/// a shape's radius or half-length, and any of the three sizes can be the
/// largest), plus the glow's blur when bloom draws one. The cull is by
/// center, so the margin is what keeps the rest of the particle off screen.
/// Twice the reach leaves slack for rotation and anti-aliasing; it has no
/// term for how far the particle moves between checks, which is what the
/// census and `culling_never_removes_a_particle_that_would_have_been_on_the_frame`
/// are for.
fn needed_margin(config: &ParticleFxConfig) -> f32 {
    let size = config.start_size.max(config.peak_size).max(config.end_size);
    let glow = if config.glow_bloom { glow_blur_logical(config.glow_radius, size) } else { 0.0 };
    2.0 * size + glow
}

#[test]
fn every_cull_margin_covers_the_particles_visible_extent() {
    for (name, config) in library() {
        if let Some(margin) = config.cull_margin {
            let needed = needed_margin(&config);
            assert!(margin >= needed, "{name}: cullMargin {margin} is under the {needed} its particles reach");
        }
    }
}

#[test]
fn every_cull_margin_already_holds_its_emitters_path() {
    // Fitting to the authored frame leaves the track as it is, so a margin
    // that `fit_track` would raise here is one that did not hold the
    // emitter's own path, and a drop swung out past it would be culled for
    // heading away although the sway would bring it back.
    for (name, config) in library() {
        if config.cull_margin.is_some() {
            let fitted = fit_track(config.clone(), (FRAME_W, FRAME_H), (FRAME_W, FRAME_H)).unwrap();
            assert_eq!(
                fitted.cull_margin, config.cull_margin,
                "{name}: cullMargin is under what its emitter's path and turbulence need"
            );
        }
    }
}

/// The presets whose particles leave the frame during their life, and so
/// fill the pool with ones nobody sees unless they are culled. The others
/// fade out inside the frame and gain almost nothing (measured within 4%).
const LEAVES_THE_FRAME: [&str; 3] = ["frosting-rain", "sprinkle-rain", "flight-arc"];

/// `flight-arc` is sprite-mode: the composition draws the glyphs, not the
/// core (whose size cap is 40). The throws spin, so the margin covers half a
/// rotating glyph's diagonal: 120 is enough for squares up to ~170 px. See
/// the `flight_arc` doc.
const SPRITE_GLYPH_MARGIN: f32 = 120.0;

#[test]
fn the_presets_that_leave_the_frame_set_a_cull_margin() {
    for (name, config) in library() {
        if LEAVES_THE_FRAME.contains(&name) {
            let margin = config.cull_margin.unwrap_or_else(|| panic!("{name} sets no cullMargin"));
            assert!(margin >= needed_margin(&config), "{name}: cullMargin {margin} is too small");
            if name == "flight-arc" {
                assert!(margin >= SPRITE_GLYPH_MARGIN, "{name}: cullMargin {margin} is under half a sprite glyph");
            }
        } else {
            assert!(config.cull_margin.is_none(), "{name} gains almost nothing from a cullMargin; leave it unset");
        }
    }
}

/// Culling must only ever remove a particle nobody would have seen. The
/// census cannot show that: it looks at where a particle was last, so a drop
/// culled off screen before it would have drifted back on is never flagged.
/// This compares the two runs directly. Culling consumes no randomness and
/// particles do not interact, so a survivor sits at exactly the same place
/// in both, and every particle that is on the frame (by its reach, as the
/// census counts it) in the uncut run must still be there in the culled one.
///
/// It runs several seeds, because a loss is a matter of where turbulence
/// happens to send a drop, and delivery sizes beyond the two authored ones,
/// because `fit_track` stretches an emitter's path with the frame while a
/// preset's own margin is a fixed number of pixels.
#[test]
fn culling_never_removes_a_particle_that_would_have_been_on_the_frame() {
    // 20 s: well past the 5 s life ceiling, and long enough for the scatter
    // paths to visit both edges of the frame many times.
    const STEPS: usize = 1200;
    const SEEDS: [u64; 3] = [7, 11, 23];
    const FRAMES: [(f32, f32); 5] =
        [(FRAME_W, FRAME_H), (FRAME_H, FRAME_W), (2560.0, 1440.0), (3840.0, 2160.0), (1920.0, 1920.0)];
    for (name, config) in library().into_iter().filter(|(_, c)| c.cull_margin.is_some()) {
        for (w, h) in FRAMES {
            let fitted = fit_track(config.clone(), (FRAME_W, FRAME_H), (w, h)).unwrap();
            for seed in SEEDS {
                let mut uncut = Simulation::new(fitted.clone(), seed);
                let mut culled = Simulation::new(fitted.clone(), seed);
                culled.set_bounds(w, h).unwrap();
                let mut on_frame = 0usize;
                for step in 1..=STEPS {
                    let time = step as f32 * PLAYBACK_STEP;
                    uncut.seek(time);
                    culled.seek(time);
                    // Culling only removes particles and the pool keeps its
                    // order, so the culled buffer is an ordered subsequence
                    // of the uncut one: walk both, no lookup needed.
                    let kept = culled.buffer();
                    let mut next = 0;
                    for p in uncut.buffer() {
                        let reach = p.size;
                        let visible = p.x >= -reach && p.x <= w + reach && p.y >= -reach && p.y <= h + reach;
                        on_frame += usize::from(visible);
                        let survived = next < kept.len()
                            && kept[next].x.to_bits() == p.x.to_bits()
                            && kept[next].y.to_bits() == p.y.to_bits();
                        if survived {
                            next += 1;
                        } else {
                            assert!(
                                !visible,
                                "{name} {w}x{h} seed {seed}: a particle on the frame at ({}, {}) was culled in step {step}",
                                p.x,
                                p.y
                            );
                        }
                    }
                    assert_eq!(
                        next,
                        kept.len(),
                        "{name} {w}x{h} seed {seed} step {step}: the culled run holds a particle the uncut run lacks"
                    );
                }
                assert!(on_frame > 0, "{name} {w}x{h} seed {seed}: test is vacuous, nothing was ever on the frame");
            }
        }
    }
}

#[test]
fn culling_shrinks_the_rains_pools_in_the_authored_frame() {
    // The point of the margin: a rain sized to fall 1920 px no longer keeps
    // the drops that have already left a 1080 px frame. Relative, so a
    // later tuning of speed or life does not stale it.
    for name in ["frosting-rain", "sprinkle-rain"] {
        let config = library().into_iter().find(|(n, _)| *n == name).unwrap().1;
        let open = census(config.clone(), FRAME_W, FRAME_H, false).pool_peak;
        let culled = census(config, FRAME_W, FRAME_H, true).pool_peak;
        assert!(open >= 200, "{name}: test is vacuous, the uncut pool is only {open}");
        assert!(
            culled as f32 <= open as f32 * 0.75,
            "{name}: culling left {culled} of {open} -- less than a quarter saved"
        );
    }
}
