//! An effect as an ordered stack of layers, back to front.
//!
//! Each layer wraps a whole `Simulation`, so its particle pool, random
//! streams, emitter state, and seek position are its own: nothing one
//! layer does can disturb another.
//!
//! Every config today describes exactly one layer, and that layer is the
//! effect: same seed, same particles, same draw order as a bare
//! `Simulation`. `AbiSimulation` drives this type rather than a
//! `Simulation` so that a config with more layers has somewhere to go.

use crate::schema::ParticleFxConfig;
use crate::simulation::{ParticleInstance, Simulation};

pub(crate) struct Composition {
    /// Back to front. Exactly one until the schema can describe more.
    layers: Vec<Simulation>,
}

impl Composition {
    /// One layer playing `config`, seeded with the host's `seed` as is: a
    /// single-layer effect must match a bare `Simulation` bit for bit.
    pub fn new(config: ParticleFxConfig, seed: u64) -> Self {
        Self { layers: vec![Simulation::new(config, seed)] }
    }

    /// Replaces the only layer's config. Its live particles carry on.
    pub fn set_config(&mut self, config: ParticleFxConfig) {
        self.only_mut().set_config(config);
    }

    /// Gives every layer the same bounds. A size one layer rejects, all
    /// reject, because the check looks only at the size; so an error means
    /// the first layer refused and none changed.
    pub fn set_bounds(&mut self, width: f32, height: f32) -> Result<(), String> {
        self.layers.iter_mut().try_for_each(|layer| layer.set_bounds(width, height))
    }

    pub fn set_emitter(&mut self, x: f32, y: f32, vx: f32, vy: f32, active: bool) {
        for layer in &mut self.layers {
            layer.set_emitter(x, y, vx, vy, active);
        }
    }

    pub fn trigger_burst(&mut self) {
        for layer in &mut self.layers {
            layer.trigger_burst();
        }
    }

    pub fn advance(&mut self, dt: f32) {
        for layer in &mut self.layers {
            layer.advance(dt);
        }
    }

    pub fn seek(&mut self, time: f32) {
        for layer in &mut self.layers {
            layer.seek(time);
        }
    }

    /// Draws every layer into one cleared frame, back to front.
    #[cfg(feature = "render")]
    pub fn render(&self, renderer: &mut crate::render::Renderer) {
        renderer.clear();
        for layer in &self.layers {
            renderer.draw(layer.buffer(), layer.config());
        }
    }

    /// The only layer's particles. Its buffer never moves, which is what
    /// lets `AbiSimulation::buffer_ptr` promise a stable address.
    pub fn buffer(&self) -> &[ParticleInstance] {
        self.only().buffer()
    }

    pub fn particle_count(&self) -> usize {
        self.only().particle_count()
    }

    pub fn config_name(&self) -> &str {
        self.only().config_name()
    }

    #[cfg(test)]
    pub fn bounds(&self) -> Option<(f32, f32)> {
        self.only().bounds()
    }

    fn only(&self) -> &Simulation {
        debug_assert_eq!(self.layers.len(), 1);
        &self.layers[0]
    }

    fn only_mut(&mut self) -> &mut Simulation {
        debug_assert_eq!(self.layers.len(), 1);
        &mut self.layers[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{EmitterKeyframe, EmitterTrack, EmitterTrigger, TriggerKind};

    fn tracked() -> ParticleFxConfig {
        let mut config = ParticleFxConfig { cull_margin: Some(10.0), turbulence: 1.0, ..Default::default() };
        config.emitter_track = Some(EmitterTrack {
            duration: 4.0,
            preroll: 0.5,
            keyframes: vec![
                EmitterKeyframe { time: 0.0, x: 0.0, y: 50.0, vx: None, vy: None },
                EmitterKeyframe { time: 4.0, x: 200.0, y: 50.0, vx: None, vy: None },
            ],
            triggers: vec![EmitterTrigger { time: -0.5, kind: TriggerKind::StartContinuous }],
        });
        config
    }

    fn bits(particles: &[ParticleInstance]) -> Vec<[u32; 8]> {
        particles
            .iter()
            .map(|p| [p.x, p.y, p.size, p.rotation, p.color[0], p.color[1], p.color[2], p.color[3]].map(f32::to_bits))
            .collect()
    }

    /// Runs the same calls on a bare simulation and a composition, checking
    /// the particles after each one.
    #[test]
    fn one_layer_matches_a_bare_simulation_after_every_call() {
        let mut sim = Simulation::new(tracked(), 42);
        let mut comp = Composition::new(tracked(), 42);
        let mut seen = 0;
        let mut same = |sim: &Simulation, comp: &Composition, call: &str| {
            assert_eq!(bits(sim.buffer()), bits(comp.buffer()), "after {call}");
            assert_eq!(sim.particle_count(), comp.particle_count(), "after {call}");
            seen += comp.particle_count();
        };

        assert_eq!(sim.set_bounds(100.0, 100.0), comp.set_bounds(100.0, 100.0));
        same(&sim, &comp, "set_bounds");
        for time in [1.0, 2.5, 0.25] {
            sim.seek(time);
            comp.seek(time);
            same(&sim, &comp, "seek");
        }
        sim.set_emitter(30.0, 40.0, 5.0, 0.0, true);
        comp.set_emitter(30.0, 40.0, 5.0, 0.0, true);
        sim.trigger_burst();
        comp.trigger_burst();
        same(&sim, &comp, "trigger_burst");
        sim.advance(0.1);
        comp.advance(0.1);
        same(&sim, &comp, "advance");
        let edited = ParticleFxConfig { name: "Edited".into(), gravity_y: 2.0, ..tracked() };
        sim.set_config(edited.clone());
        comp.set_config(edited);
        assert_eq!(comp.config_name(), "Edited");
        same(&sim, &comp, "set_config");
        sim.advance(0.1);
        comp.advance(0.1);
        same(&sim, &comp, "advance after an edit");
        assert!(seen > 100, "vacuous: only {seen} particles compared");
    }

    #[test]
    fn a_rejected_size_leaves_the_bounds_as_they_were() {
        let mut comp = Composition::new(tracked(), 1);
        comp.set_bounds(100.0, 50.0).unwrap();
        assert!(comp.set_bounds(f32::NAN, 50.0).is_err());
        assert_eq!(comp.bounds(), Some((100.0, 50.0)));
    }

    #[cfg(feature = "render")]
    #[test]
    fn one_layer_draws_what_the_renderer_draws_alone() {
        let mut comp = Composition::new(tracked(), 42);
        comp.seek(1.0);
        let mut sim = Simulation::new(tracked(), 42);
        sim.seek(1.0);
        let frame = |draw: &dyn Fn(&mut crate::render::Renderer)| {
            let mut renderer = crate::render::Renderer::new();
            renderer.set_viewport(200, 100, 1.0).unwrap();
            // Twice: the second must start from a cleared frame.
            draw(&mut renderer);
            draw(&mut renderer);
            renderer.frame().to_vec()
        };
        let alone = frame(&|r| r.render(sim.buffer(), sim.config()));
        assert!(alone.iter().any(|&b| b != 0), "vacuous: nothing drawn");
        assert!(alone == frame(&|r| comp.render(r)), "frames differ");
    }
}
