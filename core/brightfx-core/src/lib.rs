pub mod abi;
#[cfg(feature = "render")]
pub mod render;
pub mod schema;
pub use schema::{
    ParticleFxConfig, EmitterConfig, EmitterTrack, ColorStop, ParticleShape, BlendMode,
    EmissionPattern, ColorMode, SizeCurve, SpinDirection, Category, LAYERED_SCHEMA_VERSION, MIN_SCHEMA_VERSION, SCHEMA_VERSION,
};
pub mod rng;
pub use rng::Rng;
mod particle;
mod color;
mod simulation;
mod composition;
#[cfg(feature = "render")]
mod fmath;
mod effect;
mod surface;
pub use surface::{
    MAX_SURFACE_ANGLE, MAX_SURFACE_RADIUS, MAX_SURFACE_SCALE, MAX_SURFACE_SYMMETRY, MIN_SURFACE_PERIOD,
};
pub use effect::{MAX_BLOOM_RADIUS, MAX_BLOOM_STRENGTH, MAX_LAYERS, MAX_LAYER_OFFSET, MIN_BLOOM_RADIUS};
pub use schema::MAX_EMITTER_TRACK_DURATION;
pub use schema::{clamp_or_default, sanitize_preroll, MAX_CULL_MARGIN, MAX_PREROLL};
pub use simulation::{ParticleInstance, Simulation};
pub use simulation::PLAYBACK_STEP;
