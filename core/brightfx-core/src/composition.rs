//! An effect being played: its layers, back to front, and the one particle
//! buffer hosts read.
//!
//! Each particle layer wraps a whole `Simulation`, so its particle pool, random
//! streams, emitter state, and seek position are its own: nothing one
//! layer does can disturb another.

use crate::effect::{layer_seed, Effect, LayerBody, LayerSpec, MAX_LAYERS};
use crate::particle::MAX_PARTICLES;
use crate::simulation::{check_bounds, grid_step, ParticleInstance, Simulation};
use crate::surface::Surface;
use std::ops::Range;

/// What `set_emitter` was last given.
#[derive(Clone, Copy)]
struct Emitter {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    active: bool,
}

enum Player {
    /// A disabled layer: it costs nothing and, when enabled again, starts
    /// over.
    Off,
    Particles(Box<Simulation>),
    Surface(Box<Surface>),
}

struct Layer {
    spec: LayerSpec,
    player: Player,
    /// Where this layer's particles are in the joined buffer.
    range: Range<usize>,
}

impl Layer {
    fn place_emitter(&mut self, emitter: Emitter) {
        let (dx, dy) = self.spec.offset;
        let (x, y) = (emitter.x + dx, emitter.y + dy);
        match &mut self.player {
            Player::Off => {}
            Player::Particles(sim) => sim.set_emitter(x, y, emitter.vx, emitter.vy, emitter.active),
            Player::Surface(surface) => surface.set_emitter(x, y),
        }
    }
}

pub(crate) struct Composition {
    name: String,
    /// The host's seed, which each layer's own is derived from.
    seed: u64,
    duration: Option<f32>,
    layers: Vec<Layer>,
    /// Every layer's particles, in layer order, with `opacity` applied.
    /// Allocated for the largest effect, so its address never changes.
    buffer: Vec<ParticleInstance>,
    /// The bounds and emitter the host last set, for layers added later.
    bounds: Option<(f32, f32)>,
    emitter: Option<Emitter>,
}

impl Composition {
    pub fn new(effect: Effect, seed: u64) -> Self {
        let mut composition = Self {
            name: String::new(),
            seed,
            duration: None,
            layers: Vec::new(),
            buffer: Vec::with_capacity(MAX_LAYERS * MAX_PARTICLES),
            bounds: None,
            emitter: None,
        };
        composition.set_effect(effect);
        composition
    }

    /// Replaces the effect. A layer whose id is in both keeps its live
    /// particles, wherever it moved in the order, unless its `seedKey`
    /// changed, and a surface its running instance, unless its playback
    /// did. One that did not change at all also keeps its seek
    /// position, so editing one layer replays only that layer.
    pub fn set_effect(&mut self, effect: Effect) {
        let mut old = std::mem::take(&mut self.layers);
        for spec in effect.layers {
            let known = old.iter().position(|layer| layer.spec.id == spec.id).map(|index| old.swap_remove(index));
            let layer = self.next_layer(spec, known);
            self.layers.push(layer);
        }
        self.name = effect.name;
        self.duration = effect.duration;
        self.join();
    }

    /// The layer `spec` describes, carrying on from `known` where it can.
    fn next_layer(&self, spec: LayerSpec, known: Option<Layer>) -> Layer {
        if !spec.enabled {
            return Layer { spec, player: Player::Off, range: 0..0 };
        }
        if let Some(Layer { spec: was, mut player, .. }) = known.filter(|layer| layer.spec.seed_key == spec.seed_key) {
            let carried = match (&mut player, &spec.body) {
                (Player::Particles(sim), LayerBody::Particles(config)) => {
                    if was.body != spec.body {
                        sim.set_config((**config).clone());
                    }
                    true
                }
                (Player::Surface(surface), LayerBody::Surface(config))
                    if surface.config().playback == config.playback =>
                {
                    if was.body != spec.body {
                        surface.set_config(config.clone());
                    }
                    true
                }
                _ => false,
            };
            if carried {
                let moved = was.offset != spec.offset;
                let mut layer = Layer { spec, player, range: 0..0 };
                if let (true, Some(emitter)) = (moved, self.emitter) {
                    layer.place_emitter(emitter);
                }
                return layer;
            }
        }
        let player = match &spec.body {
            LayerBody::Particles(config) => {
                let mut sim = Simulation::new((**config).clone(), layer_seed(self.seed, spec.seed_key));
                if let Some((width, height)) = self.bounds {
                    sim.set_bounds(width, height).expect("already accepted by check_bounds");
                }
                Player::Particles(Box::new(sim))
            }
            LayerBody::Surface(config) => Player::Surface(Box::new(Surface::new(config.clone()))),
        };
        let mut layer = Layer { spec, player, range: 0..0 };
        if let Some(emitter) = self.emitter {
            layer.place_emitter(emitter);
        }
        layer
    }

    /// Checked here rather than left to the layers, because an effect may
    /// have none.
    pub fn set_bounds(&mut self, width: f32, height: f32) -> Result<(), String> {
        check_bounds(width, height)?;
        self.bounds = Some((width, height));
        for sim in self.sims() {
            sim.set_bounds(width, height)?;
        }
        self.join();
        Ok(())
    }

    pub fn set_emitter(&mut self, x: f32, y: f32, vx: f32, vy: f32, active: bool) {
        let emitter = Emitter { x, y, vx, vy, active };
        self.emitter = Some(emitter);
        for layer in &mut self.layers {
            layer.place_emitter(emitter);
        }
    }

    pub fn trigger_burst(&mut self) {
        let (x, y) = self.emitter.map_or((0.0, 0.0), |emitter| (emitter.x, emitter.y));
        for Layer { spec, player, .. } in &mut self.layers {
            match player {
                Player::Off => {}
                Player::Particles(sim) => sim.trigger_burst(),
                Player::Surface(surface) => surface.trigger_burst(x + spec.offset.0, y + spec.offset.1),
            }
        }
        self.join();
    }

    pub fn advance(&mut self, dt: f32) {
        for layer in &mut self.layers {
            match &mut layer.player {
                Player::Off => {}
                Player::Particles(sim) => sim.advance(dt),
                Player::Surface(surface) => surface.advance(dt),
            }
        }
        self.join();
    }

    /// Plays every layer to `time`. The time becomes a grid step once, and
    /// each delay is taken off as whole steps: subtracting seconds could
    /// round a layer onto a neighboring step. A surface has no steps and is
    /// shown at the exact time. A layer still waiting for its delay is
    /// empty. A no-op when the effect has no track.
    pub fn seek(&mut self, time: f32) {
        let Some(duration) = self.duration else { return };
        let time = time.max(0.0).min(duration);
        let step = grid_step(time);
        for Layer { spec, player, .. } in &mut self.layers {
            match player {
                Player::Off => {}
                Player::Particles(sim) => match step.checked_sub(spec.delay_steps) {
                    Some(local) => sim.seek_step(local),
                    None => sim.clear(),
                },
                Player::Surface(surface) => surface.seek(time, spec.delay_steps),
            }
        }
        self.join();
    }

    /// Draws every layer into one cleared frame, back to front.
    #[cfg(feature = "render")]
    pub fn render(&self, renderer: &mut crate::render::Renderer) {
        renderer.clear();
        for layer in &self.layers {
            match (&layer.player, &layer.spec.body) {
                (Player::Surface(surface), _) => {
                    if let Some(figure) = surface.figure(layer.spec.opacity) {
                        renderer.draw_figure(&figure, surface.config().blend_mode);
                    }
                }
                (Player::Particles(_), LayerBody::Particles(config)) => {
                    renderer.draw(&self.buffer[layer.range.clone()], config);
                }
                _ => {}
            }
        }
        renderer.finish();
    }

    pub fn buffer(&self) -> &[ParticleInstance] {
        &self.buffer
    }

    pub fn particle_count(&self) -> usize {
        self.buffer.len()
    }

    /// Layers in the effect, disabled ones included.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Where layer `index`'s particles are in the buffer. Empty for a
    /// layer that does not exist.
    pub fn layer_range(&self, index: usize) -> Range<usize> {
        self.layers.get(index).map_or(0..0, |layer| layer.range.clone())
    }

    /// The effect's track duration in seconds, capped as `seek` caps it.
    pub fn duration(&self) -> Option<f32> {
        self.duration
    }

    /// Whether any layer has something to draw right now.
    pub fn has_content(&self) -> bool {
        !self.buffer.is_empty()
            || self.layers.iter().any(|layer| match &layer.player {
                Player::Surface(surface) => surface.figure(layer.spec.opacity).is_some(),
                _ => false,
            })
    }

    pub fn config_name(&self) -> &str {
        &self.name
    }

    #[cfg(test)]
    pub fn bounds(&self) -> Option<(f32, f32)> {
        self.bounds
    }

    fn sims(&mut self) -> impl Iterator<Item = &mut Simulation> {
        self.layers.iter_mut().filter_map(|layer| match &mut layer.player {
            Player::Particles(sim) => Some(&mut **sim),
            _ => None,
        })
    }

    /// Copies every layer's particles into the joined buffer. Called after
    /// anything that can change them; never allocates.
    fn join(&mut self) {
        self.buffer.clear();
        for layer in &mut self.layers {
            let start = self.buffer.len();
            if let Player::Particles(sim) = &layer.player {
                let opacity = layer.spec.opacity;
                self.buffer.extend(sim.buffer().iter().map(|particle| {
                    let mut particle = *particle;
                    particle.color[3] *= opacity;
                    particle
                }));
            }
            layer.range = start..self.buffer.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::parse_effect;
    use crate::effect::testing::{flat, layer, layered, ring};
    use serde_json::{json, Value};

    fn play(value: Value) -> Composition {
        Composition::new(parse_effect(value).unwrap().effect, 42)
    }

    fn edit(comp: &mut Composition, value: Value) {
        comp.set_effect(parse_effect(value).unwrap().effect);
    }

    fn bits(particles: &[ParticleInstance]) -> Vec<[u32; 8]> {
        particles
            .iter()
            .map(|p| [p.x, p.y, p.size, p.rotation, p.color[0], p.color[1], p.color[2], p.color[3]].map(f32::to_bits))
            .collect()
    }

    /// The particles of the layer called `id`.
    fn of(comp: &Composition, id: &str) -> Vec<[u32; 8]> {
        let layer = comp.layers.iter().find(|layer| layer.spec.id == id).unwrap();
        bits(&comp.buffer[layer.range.clone()])
    }

    /// Runs the same calls on both, checking the particles after each one.
    fn assert_same_after_every_call(sim: &mut Simulation, comp: &mut Composition, edited: impl Fn(&mut Simulation, &mut Composition)) {
        let mut seen = 0;
        let mut same = |sim: &Simulation, comp: &Composition, call: &str| {
            assert_eq!(bits(sim.buffer()), bits(comp.buffer()), "after {call}");
            assert_eq!(sim.particle_count(), comp.particle_count(), "after {call}");
            seen += comp.particle_count();
        };
        assert_eq!(sim.set_bounds(100.0, 100.0), comp.set_bounds(100.0, 100.0));
        for time in [1.0, 2.5, 0.25, 1.0e9, -1.0, f32::NAN] {
            sim.seek(time);
            comp.seek(time);
            same(sim, comp, "seek");
        }
        sim.set_emitter(30.0, 40.0, 5.0, 0.0, true);
        comp.set_emitter(30.0, 40.0, 5.0, 0.0, true);
        sim.trigger_burst();
        comp.trigger_burst();
        same(sim, comp, "trigger_burst");
        sim.advance(0.1);
        comp.advance(0.1);
        same(sim, comp, "advance");
        edited(sim, comp);
        same(sim, comp, "an edit");
        sim.advance(0.1);
        comp.advance(0.1);
        same(sim, comp, "advance after an edit");
        assert!(seen > 100, "vacuous: only {seen} particles compared");
    }

    fn bare(value: Value) -> Simulation {
        Simulation::new(crate::abi::parse_config_value(value).unwrap(), 42)
    }

    fn heavier(mut value: Value) -> Value {
        value["gravityY"] = json!(2.0);
        value["cullMargin"] = json!(10.0);
        value
    }

    #[test]
    fn a_flat_config_matches_a_bare_simulation_after_every_call() {
        assert_same_after_every_call(&mut bare(flat()), &mut play(flat()), |sim, comp| {
            sim.set_config(crate::abi::parse_config_value(heavier(flat())).unwrap());
            edit(comp, heavier(flat()));
        });
    }

    #[test]
    fn a_single_layer_with_key_zero_matches_the_same_flat_config() {
        let one = |body: Value| layered(vec![layer("a", json!({ "seedKey": 0, "gravityY": body["gravityY"], "cullMargin": body["cullMargin"] }))]);
        assert_same_after_every_call(&mut bare(flat()), &mut play(one(flat())), |sim, comp| {
            sim.set_config(crate::abi::parse_config_value(heavier(flat())).unwrap());
            edit(comp, one(heavier(flat())));
        });
    }

    #[test]
    fn a_layer_does_not_depend_on_the_layers_around_it() {
        let (a, b, c) = (layer("a", json!({})), layer("b", json!({})), layer("c", json!({})));
        let mut off = b.clone();
        off["enabled"] = json!(false);
        let mut all = play(layered(vec![a.clone(), b.clone(), c.clone()]));
        all.seek(1.5);
        assert!(!of(&all, "a").is_empty());
        assert_ne!(of(&all, "a"), of(&all, "b"), "two ids share a seed");
        for others in [vec![a.clone(), c.clone()], vec![c.clone(), b, a.clone()], vec![a, off, c]] {
            let mut comp = play(layered(others));
            comp.seek(1.5);
            assert_eq!(of(&comp, "a"), of(&all, "a"));
            assert_eq!(of(&comp, "c"), of(&all, "c"));
        }
    }

    #[test]
    fn a_delayed_layer_plays_the_same_thing_later() {
        let key = |extra: Value| {
            let mut extra = extra;
            extra["seedKey"] = json!(5);
            extra
        };
        let mut comp = play(layered(vec![layer("now", key(json!({}))), layer("late", key(json!({ "delay": 0.7 })))]));
        // Backward, forward, off the grid, and exactly on the delay.
        for step in [120u32, 60, 41, 42, 43, 200, 0] {
            let time = step as f32 / 60.0;
            comp.seek(time);
            let late = of(&comp, "late");
            if step < 42 {
                assert!(late.is_empty(), "visible at step {step}, before its delay");
                continue;
            }
            assert!(!late.is_empty(), "missing at step {step}");
            let mut alone = play(layered(vec![layer("now", key(json!({})))]));
            alone.seek((step - 42) as f32 / 60.0);
            assert_eq!(late, of(&alone, "now"), "step {step}");
        }
    }

    #[test]
    fn seeking_is_pure_with_delays_and_disabled_layers() {
        let effect = || layered(vec![
            layer("a", json!({ "cullMargin": 0.0 })),
            layer("b", json!({ "delay": 0.5 })),
            layer("c", json!({ "enabled": false })),
        ]);
        let mut scrubbed = play(effect());
        scrubbed.set_bounds(100.0, 100.0).unwrap();
        for time in [0.0, 0.3, 0.51, 0.52, 2.0, 0.4, 3.9, 0.6] {
            scrubbed.seek(time);
            let mut fresh = play(effect());
            fresh.set_bounds(100.0, 100.0).unwrap();
            fresh.seek(time);
            assert_eq!(bits(scrubbed.buffer()), bits(fresh.buffer()), "t={time}");
        }
    }

    #[test]
    fn an_offset_moves_a_layer_and_nothing_else() {
        // No turbulence here: rounding differs once positions do.
        let still = |x: f32| layer("a", json!({ "turbulence": 0.0, "offsetX": x }));
        let xs = |comp: &Composition| comp.buffer().iter().map(|p| p.x).collect::<Vec<_>>();
        for live in [false, true] {
            let run = |x: f32| {
                let mut comp = play(layered(vec![still(x)]));
                if live {
                    comp.set_emitter(10.0, 10.0, 0.0, 0.0, true);
                    comp.advance(0.1);
                } else {
                    comp.seek(1.5);
                }
                xs(&comp)
            };
            let (here, there) = (run(0.0), run(64.0));
            assert!(here.len() > 5 && here.len() == there.len());
            for (a, b) in here.iter().zip(&there) {
                assert!((b - a - 64.0).abs() < 1e-2, "live={live}: {a} -> {b}");
            }
        }
    }

    #[test]
    fn opacity_scales_alpha_in_the_buffer() {
        let run = |opacity: f32| {
            let mut comp = play(layered(vec![layer("a", json!({ "opacity": opacity }))]));
            comp.seek(1.5);
            comp.buffer().iter().map(|p| p.color[3]).collect::<Vec<_>>()
        };
        let full = run(1.0);
        assert!(full.iter().any(|&a| a > 0.1));
        assert_eq!(run(0.5), full.iter().map(|a| a * 0.5).collect::<Vec<_>>());
    }

    #[test]
    fn a_live_edit_keeps_each_layers_particles_by_id() {
        let (a, b) = (layer("a", json!({})), layer("b", json!({})));
        let mut comp = play(layered(vec![a.clone(), b.clone()]));
        comp.set_emitter(50.0, 50.0, 0.0, 0.0, true);
        comp.advance(0.1);
        let (was_a, was_b) = (of(&comp, "a"), of(&comp, "b"));
        assert!(!was_a.is_empty());

        // Reordered, with one edited and one added.
        let mut edited = b.clone();
        edited["gravityY"] = json!(3.0);
        edit(&mut comp, layered(vec![edited, layer("c", json!({})), a.clone()]));
        assert_eq!((of(&comp, "a"), of(&comp, "b")), (was_a.clone(), was_b));
        assert!(of(&comp, "c").is_empty(), "a new layer starts empty");

        // The new one emits from where the emitter already is.
        comp.advance(0.1);
        assert!(!of(&comp, "c").is_empty(), "the new layer never learned of the emitter");

        // Disabled, removed, and re-seeded layers do not carry over.
        let mut off = a.clone();
        off["enabled"] = json!(false);
        edit(&mut comp, layered(vec![off]));
        assert_eq!(comp.particle_count(), 0);
        edit(&mut comp, layered(vec![a.clone()]));
        assert_eq!(comp.particle_count(), 0);
        comp.advance(0.1);
        assert!(comp.particle_count() > 0);
        let mut reseeded = a;
        reseeded["seedKey"] = json!(77);
        edit(&mut comp, layered(vec![reseeded]));
        assert_eq!(comp.particle_count(), 0);
    }

    #[test]
    fn editing_one_layer_leaves_the_others_seek_position() {
        let (a, b) = (layer("a", json!({})), layer("b", json!({})));
        let mut comp = play(layered(vec![a.clone(), b.clone()]));
        comp.seek(1.5);
        let mut edited = b;
        edited["gravityY"] = json!(3.0);
        let effect = layered(vec![a, edited]);
        edit(&mut comp, effect.clone());
        let baked = |comp: &Composition| {
            comp.layers.iter().map(|layer| matches!(&layer.player, Player::Particles(sim) if sim.is_baked())).collect::<Vec<_>>()
        };
        assert_eq!(baked(&comp), [true, false]);

        comp.seek(1.6);
        let mut fresh = play(effect);
        fresh.seek(1.6);
        assert_eq!(bits(comp.buffer()), bits(fresh.buffer()));
    }

    #[test]
    fn moving_a_layer_moves_its_live_emitter() {
        let mut comp = play(layered(vec![layer("a", json!({}))]));
        comp.set_emitter(0.0, 0.0, 0.0, 0.0, true);
        edit(&mut comp, layered(vec![layer("a", json!({ "offsetX": 500.0 }))]));
        comp.advance(0.05);
        assert!(comp.particle_count() > 0);
        assert!(comp.buffer().iter().all(|p| p.x > 400.0));
    }

    #[test]
    fn a_blank_effect_plays_as_nothing_and_still_checks_its_input() {
        let mut comp = play(layered(vec![]));
        assert!(comp.set_bounds(f32::NAN, 50.0).is_err());
        assert_eq!(comp.bounds(), None);
        comp.set_bounds(100.0, 50.0).unwrap();
        assert!(comp.set_bounds(0.0, 50.0).is_err());
        assert_eq!(comp.bounds(), Some((100.0, 50.0)));
        comp.seek(1.0);
        comp.trigger_burst();
        comp.advance(0.1);
        assert_eq!((comp.particle_count(), comp.config_name()), (0, "Layered"));

        // Bounds set while it was blank reach a layer added later.
        let culled = layered(vec![layer("a", json!({ "cullMargin": 0.0 }))]);
        edit(&mut comp, culled.clone());
        comp.seek(1.5);
        let mut open = play(culled.clone());
        open.seek(1.5);
        assert!(comp.particle_count() < open.particle_count(), "nothing was culled");
        let mut bounded = play(culled);
        bounded.set_bounds(100.0, 50.0).unwrap();
        bounded.seek(1.5);
        assert_eq!(bits(comp.buffer()), bits(bounded.buffer()));
    }

    #[test]
    fn the_joined_buffer_never_moves() {
        let full = |id: usize| {
            let mut body = layer(&id.to_string(), json!({ "lifetimeMin": 300.0, "lifetimeMax": 300.0 }));
            body["emitter"]["spawnRateWhileActive"] = json!(20.0);
            body
        };
        let mut comp = play(flat());
        let address = comp.buffer().as_ptr();
        edit(&mut comp, layered((0..MAX_LAYERS).map(full).collect()));
        comp.seek(3.0);
        assert_eq!(comp.particle_count(), MAX_LAYERS * MAX_PARTICLES);
        assert_eq!(comp.buffer().as_ptr(), address);
    }

    #[cfg(feature = "render")]
    #[test]
    fn layers_draw_back_to_front_with_their_own_shape_and_blend() {
        use crate::render::Renderer;
        let dot = |id: &str, color: &str| {
            layer(id, json!({ "seedKey": 1, "blendMode": "source-over", "glowBloom": false, "colorMode": "single",
                "primaryColor": color, "startAlpha": 1.0, "endAlpha": 1.0, "startSize": 20.0, "sizeCurve": "constant" }))
        };
        let frame = |comp: &Composition| {
            let mut renderer = Renderer::new();
            renderer.set_viewport(200, 100, 1.0).unwrap();
            // Twice: the second must start from a cleared frame.
            comp.render(&mut renderer);
            comp.render(&mut renderer);
            renderer.frame().to_vec()
        };
        let strongest = |frame: &[u8]| {
            let sum = |channel: usize| frame.chunks(4).map(|px| px[channel] as u64).sum::<u64>();
            (sum(0), sum(2))
        };
        let (red, blue) = (dot("red", "#ff0000"), dot("blue", "#0000ff"));
        for (layers, blue_on_top) in [(vec![red.clone(), blue.clone()], true), (vec![blue, red], false)] {
            let mut comp = play(layered(layers));
            comp.seek(1.5);
            let (r, b) = strongest(&frame(&comp));
            assert!(r + b > 0, "vacuous: nothing drawn");
            assert_eq!(b > r, blue_on_top, "red {r}, blue {b}");
        }

        // And one flat layer is exactly what the renderer draws alone.
        let mut comp = play(flat());
        comp.seek(1.0);
        let mut sim = bare(flat());
        sim.seek(1.0);
        let mut alone = Renderer::new();
        alone.set_viewport(200, 100, 1.0).unwrap();
        alone.render(sim.buffer(), sim.config());
        assert!(alone.frame() == frame(&comp), "frames differ");
    }

    fn drawn(comp: &Composition) -> Vec<Option<crate::surface::Figure>> {
        let ring = |layer: &Layer| match &layer.player {
            Player::Surface(surface) => surface.figure(layer.spec.opacity),
            _ => None,
        };
        comp.layers.iter().map(ring).collect()
    }

    #[test]
    fn a_surface_has_content_but_no_particles_and_leaves_its_neighbors_alone() {
        let mut alone = play(layered(vec![layer("a", json!({}))]));
        let mut comp = play(layered(vec![ring("r", json!({})), layer("a", json!({})), ring("off", json!({ "enabled": false }))]));
        alone.seek(1.5);
        comp.seek(1.5);
        assert_eq!(of(&comp, "a"), of(&alone, "a"));
        assert_eq!((comp.layer_range(0), comp.layer_range(2).len()), (0..0, 0));
        assert_eq!(drawn(&comp).iter().filter(|ring| ring.is_some()).count(), 1);

        let mut only = play(layered(vec![ring("r", json!({ "delay": 1.0 }))]));
        only.seek(0.5);
        assert!(!only.has_content(), "still in its delay");
        only.seek(1.5);
        assert!(only.has_content() && only.particle_count() == 0);
        edit(&mut only, layered(vec![ring("r", json!({ "opacity": 0.0 }))]));
        only.seek(1.5);
        assert!(!only.has_content(), "transparent");
    }

    #[test]
    fn one_trigger_fires_particles_and_every_burst_surface() {
        let wave = |extra: Value| {
            let mut body = json!({ "playback": "burst", "life": 1.0 });
            body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            body
        };
        let mut comp = play(layered(vec![layer("a", json!({})), ring("w", wave(json!({ "offsetX": 5.0 }))), ring("halo", json!({}))]));
        comp.set_emitter(10.0, 20.0, 0.0, 0.0, false);
        assert!(comp.particle_count() == 0 && drawn(&comp)[1].is_none());
        comp.trigger_burst();
        assert!(comp.particle_count() > 0);
        assert_eq!(drawn(&comp)[1].map(|ring| (ring.cx, ring.cy)), Some((15.0, 20.0)));
        // The continuous one follows; the burst does not.
        comp.set_emitter(90.0, 20.0, 0.0, 0.0, false);
        assert_eq!([1, 2].map(|i| drawn(&comp)[i].unwrap().cx), [15.0, 90.0]);
    }

    #[test]
    fn an_edit_keeps_a_running_surface_unless_it_becomes_something_else() {
        let wave = |id: &str, extra: Value| {
            let mut wave = ring(id, json!({ "playback": "burst", "life": 1.0 }));
            wave.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            wave
        };
        let run = |after: Value| {
            let mut comp = play(layered(vec![wave("w", json!({}))]));
            comp.set_emitter(10.0, 20.0, 0.0, 0.0, false);
            comp.trigger_burst();
            comp.advance(0.1);
            edit(&mut comp, after);
            (comp.has_content(), comp.particle_count(), drawn(&comp)[0].map(|ring| ring.radius))
        };
        assert_eq!(run(layered(vec![wave("w", json!({ "radius": 80.0 }))])), (true, 0, Some(80.0)));
        assert!(!run(layered(vec![wave("w", json!({ "seedKey": 9 }))])).0, "a new key restarts it");
        assert!(!run(layered(vec![wave("x", json!({}))])).0, "another layer");
        assert!(!run(layered(vec![layer("w", json!({}))])).0, "now made of particles");
        // Now continuous: running from the edit, where the emitter is.
        assert_eq!(run(layered(vec![ring("w", json!({ "fadeOut": 0.5 }))])), (true, 0, Some(40.0)));
    }
}
