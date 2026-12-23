# brightfx-core

The shared particle simulation and rendering engine for BrightFX. Pure Rust,
no platform code, no UI — every authoring tool (web, macOS, Windows) links
against this crate so particle behavior and drawing are each defined
exactly once.

## Public API

- `schema` module — `ParticleFxConfig` and its nested types
  (`EmitterConfig`, `EmitterTrack`, `ColorStop`, and the vocabulary enums
  `ParticleShape`/`BlendMode`/`EmissionPattern`/`ColorMode`/`SizeCurve`/
  `Category`). All `serde`-serializable as camelCase JSON (enums as
  kebab-case strings), and derive `schemars::JsonSchema`.
- `Simulation` — the runtime engine.
  - `Simulation::new(config, seed) -> Simulation`
  - `set_config(config)` — hot-swaps parameters; live particles keep
    simulating, new spawns use the new config. Also re-applies the cull
    rule to the live pool at once (see Culling), which is permanent.
  - `set_emitter(x, y, vx, vy, active)` — **live mode**: call once per host
    tick before `advance`, with `active` reflecting whether continuous
    emission should be running (e.g. mouse currently moving, or a game
    object currently firing).
  - `trigger_burst()` — fires `emitter.spawn_burst_size` particles from the
    current emitter position immediately.
  - `advance(dt)` — steps the simulation by `dt` seconds (live mode).
  - `seek(time)` — **baked mode**: if the config has an `emitter_track`,
    runs playback *through* the point on the 1/60 s grid at or after
    `time` (a `time` within tolerance of a grid point snaps to it). So
    when `time` is rendered, every trigger authored at or before it has
    fired — never one frame late, whatever rate the host renders at —
    and the simulation may sit up to one step (1/60 s) past `time`. A
    seek at or after the previous seek's step applies only the steps in
    between; any other call sequence (a backward seek, or any `advance`,
    `trigger_burst`, `set_emitter`, `set_config`, or a `set_bounds` that
    changes the size since) resets and replays from the start of the track,
    or from the saved end of its pre-roll (see Pre-roll). Both paths run
    the same whole steps, so the buffer is a pure function of `time`.
    No-op without a track.
    With `emitter_track.preroll` (schema version 5) the track's timeline
    starts that many seconds before t=0, and a replay starts there, so
    `seek(0)` returns the pool after that much playback. Keyframes and
    triggers may be authored at negative times down to `-preroll`; a
    trigger earlier than that fires at the start. `time` still clamps at
    0: the pre-roll is simulated, never rendered. Capped at 60 s
    (`MAX_PREROLL`).

    The snap tolerance grows with `time` (it tracks the f32 rounding of
    `time` itself), so a `time` just *after* a grid point can snap down
    to it and leave the particle state slightly *before* `time` -- by at
    most the tolerance, 80 µs at the 600 s track cap, about one f32 ULP
    of `time` there. Triggers are unaffected: one authored in that sliver
    snaps to the same grid point, so it has fired. In practice only NTSC
    rates, whose frames sit a few thousandths of a step off the grid, hit
    this: exact frame times (`n * 1001 / 60000` and so on) from 166.9 s at
    59.94, 258.6 s at 23.976, and 283.6 s at 29.97 fps, never more than
    70 µs early; hosts dividing by the decimals 59.94, 29.97, or 23.976
    from 83 s, 150 s, and 41.7 s. Integer rates (24, 25, 30, 50, 60 fps)
    land on the grid up to f32 rounding and never sit early of the frame
    they mean.
  - `buffer() -> &[ParticleInstance]` — current particle instances to draw
    (position, size, rotation, normalized RGBA color).
  - `particle_count() -> usize`.

Units: every physics/lifetime field in `ParticleFxConfig` is a 60fps
frame-equivalent quantity (see the crate's `simulation.rs` module docs) —
`advance` takes real seconds and converts internally.

- `abi` module — the FFI boundary logic: `AbiSimulation`, a thin layer over
  `Simulation` that adds JSON config ingest with schema-version checking and
  bounds clamping, result envelopes (`{"ok":true,...}` / `{"ok":false,...}`),
  and panic containment (`catch_unwind`, poisoning on a caught panic). This is
  the crate's primary consumer-facing surface: `brightfx-ffi` (the C ABI) and
  `brightfx-wasm` (the wasm-bindgen bindings) are thin type-translation
  wrappers that delegate every operation to `abi` rather than reimplementing
  any of it, so the two platforms cannot drift apart.
- `render` module (feature `render`, default on) — the rasterizer:
  `Renderer` owns a premultiplied RGBA8 frame; `shapes` holds the 13 display
  lists; `raster`, `path`, `paint`, `blend`, and `glow` are the pieces.
  Build with `--no-default-features` for a simulation-only crate.

## Known gaps

- The particle pool has a fixed capacity of 500 (`MAX_PARTICLES`) with FIFO
  eviction — when full, the oldest particle is dropped to make room for a
  new spawn. `set_config` reports a config that will overflow it (larger
  spawn rate x `lifetimeMax`, plus a burst) in the envelope's `warnings`
  array, without changing the config.
- `ParticleFxConfig.sound_on_spawn` is passthrough data the core never reads;
  sound is host behavior.
- `seed` (passed to `Simulation::new`) only takes effect through `reset()`
  (called internally by `seek()`) — in live mode (`advance()`), it seeds
  the initial RNG stream once at construction and is never re-applied;
  there is currently no public way to reseed a live-mode simulation
  without constructing a new `Simulation`.

## Performance

`cargo run --release --example render_bench -p brightfx-core` measures
frame time for 500 glowing particles at 1280×800, per shape, with glow off,
on, and with sizes changing every frame (a glow-sprite cache miss per
frame). On Apple M3, release, ms per frame:

| shape | no glow | glow | glow, resizing |
|---|---|---|---|
| sparkle-star (the reference scene) | 0.6 | 3.6 | 5.2 |
| circle | 0.7 | 2.5 | 3.6 |
| glow-disc | 1.8 | 3.8 | 5.6 |
| ring | 2.1 | 3.9 | 5.7 |
| lightning-bolt | 0.9 | 4.1 | 6.0 |
| rune | 1.5 | 5.1 | 7.1 |

It also times a layered scene, two rings of radius 250 around three layers
of 500 particles in all, against a budget of 8 ms. `node
core/harnesses/node/bench.mjs` draws the same scene through the wasm build.
On Apple M6, ms per frame:

| | native | wasm in Node |
|---|---|---|
| two rings | 1.9 | 3.2 |
| three particle layers | 1.9 | 4.3 |
| all five | 3.8 | 7.5 |
| all five with bloom, radius 24 | 6.0 | 11.0 |
| all five with bloom, radius 100 | 6.9 | 13.2 |

Bloom's cost follows the area drawn on plus its spread, not the frame, and is
budgeted at 4 ms natively. Building the wasm with `simd128` takes about 1 ms
off the bloom rows and nothing off the rest. It is not used, since a browser
without it could not load the package at all.

The spec's budget is under 4 ms for the reference scene; it started at
8.7 ms. Glow stamping is still the hot path. What keeps it at this cost:
each frame row is clipped to an octagon around the halo; a pixel whose
premultiplied alpha is under `0.49/255` is never stamped, since no blend
mode can change a byte with it (`glow::MIN_VISIBLE_ALPHA`); rotationally
symmetric halos (circle, glow-disc, ring, smoke-puff) are stamped
axis-aligned; each stamp loop is compiled per blend mode; and a stroke
join is a bevel wherever a round join could not differ from it by a
twentieth of a pixel, which is every join of a flattened curve.

Lightning-bolt and rune remain above the budget. Both are asymmetric, so
their halos take the rotated stamp path, whose remaining cost is the
bilinear sample and the byte round trip per pixel. The lever left for
them is an f32 working frame converted once per render, which trades
memory proportional to the viewport for the round trip; nearest sampling
was rejected because at small blur its error reaches tens of byte levels.
Two cheap ideas were measured and gave nothing: a lookup table for the
byte-to-unit division, and a row-major vertical blur pass.

Memory is bounded as well as time: a glow sprite's size is predicted
before it is built and the cache makes room first, so the 64 MiB budget
bounds allocation rather than retention; a sprite's half-side is capped at
2047 device pixels so one always fits; and a frame the allocator refuses
comes back as an error envelope rather than an abort.

`cargo run --release --example frame_dump -p brightfx-core -- <dir>` writes
105 reference frames (every shape, every blend mode, two scales, and the
benchmark scene) as raw RGBA. Run it before and after a rendering change
and diff the directories: a speedup that should not change pixels can be
held to bit-identical output, and one that legitimately does can be
measured rather than eyeballed.

For a refactor that must change nothing, `core/scripts/compare-baseline.sh
[base-ref]` checks the whole path, particles as well as pixels. It builds
the working tree and the base (default `origin/main`), runs the `baseline`
example in both on this machine, and fails on the first bit that differs.
The hashes are not committed, because `sin` and `cos` differ between
platforms. CI does not run it, since an intended change should fail it.

## Layers

**In progress: schema version 6 can still change until a release carries
it.** A version 6 file stacks up to 8 layers in one effect. A layer is made
of particles or is a [surface](#surfaces), a shape drawn around the emitter.
Versions 1-5 load and play as before, as one layer.

```json
{
  "schemaVersion": 6,
  "id": "...", "name": "...", "category": "magic", "description": "", "icon": "",
  "emitterTrack": { "duration": 6, "keyframes": [], "triggers": [] },
  "layers": [
    { "kind": "particles", "id": "dust", "delay": 0.25, "opacity": 0.8, "shape": "circle", "...": "..." },
    { "kind": "surface", "id": "wave", "surface": "ring", "playback": "burst", "...": "..." }
  ]
}
```

Layers draw in array order, the first at the back. A particle layer has the
fields of a flat config except the metadata and `emitterTrack`. Every layer
has:

| field | default | meaning |
|---|---|---|
| `kind` | required | `particles` or `surface` |
| `id` | required | unique; matches the layer across `set_config` calls |
| `enabled` | `true` | `false`: not simulated, not drawn |
| `opacity` | 1 | multiplies the layer's alpha, in the particle buffer too |
| `delay` | 0 | seconds, snapped up to the 1/60 s grid; `seek` only |
| `offsetX`, `offsetY` | 0 | logical px added to the emitter's position |
| `seedKey` | from `id` | picks the layer's random sequence; 0 is the host's own seed |
| `track` | none | its own `keyframes` and `triggers` |

- Every layer follows the effect's `emitterTrack`, or the host's
  `set_emitter`. The duration and pre-roll are always the effect's.
- A layer's particles depend on the host's seed and its own `seedKey`, never
  on its position or the other layers.
- Each particle layer has its own pool of 500 particles. The buffer holds the layers'
  particles back to back, in layer order; `layer_particle_start(i)` and
  `layer_particle_count(i)` say where layer `i`'s are.
- `set_config` matches layers by `id`. A match keeps its live particles
  or running surface unless its `seedKey`, `kind`, or `playback` changed. A
  disabled layer starts over when enabled.
- A duplicate or empty `id`, an unknown `kind`, a ninth layer, or an
  `emitterTrack` inside a layer rejects the whole file. `clamped` and
  `warnings` name the layer, as in `layers[1].glowRadius`.

`fit_track_json` (`fitTrack` in JavaScript) resizes a layered effect's shared
path and each layer's own `track`. Offsets and sizes stay as authored.

### Bloom

`"bloom": { "strength": 0.8, "radius": 24 }` beside `layers` spreads light
from bright areas across the whole frame, over every layer at once. It is
separate from a particle layer's own `glowBloom`.

| field | range | meaning |
|---|---|---|
| `strength` | 0-2 | how much of the blurred light is added back; 0 is off |
| `radius` | 1-100 | how far the light spreads, in logical px |

- It suits effects made of light. Every bright color counts as light, so
  dense solid-colored particles such as confetti turn pastel.
- It changes highlights as well as adding a halo: where `lighter` layers
  overlap, light adds up past white and then eases towards it, instead of
  clipping. A very low `strength` still does this.
- Where there is more light than the layers' own alpha accounts for, alpha is
  raised to the brightest channel, so a halo shows over whatever the host
  puts behind the frame.
- With bloom on, the renderer keeps working frames of 19 bytes a pixel, about
  39 MB at 1920x1080. They are allocated in `set_config` or `set_viewport`,
  either of which returns an error if they cannot be, and a resize briefly
  holds the old and new ones together. With bloom off there are no such frames
  and nothing extra is done.
- Like surfaces, it uses no platform math; `ffi-bloom` holds every harness to
  the same bytes.

### Surfaces

A surface is computed per pixel, with no particles. There are three:

- `ring`: a bright line with a glow trailing inward, for shockwaves, pulses,
  and halos.
- `seal`: a magic circle, with a rim of tick marks, a band of small circles,
  and a star that turns the other way.
- `petals`: a flower of three rings of petals that sways and breathes.

```json
{
  "kind": "surface", "id": "wave", "surface": "ring", "playback": "burst", "life": 0.9,
  "blendMode": "lighter", "radius": 170, "thickness": 54, "startScale": 0.05,
  "primaryColor": "#ff6a2a", "secondaryColor": "#fff3d0"
}
```

| field | default | meaning |
|---|---|---|
| `surface` | required | `ring`, `seal`, or `petals` |
| `playback` | required | `continuous` or `burst` |
| `blendMode` | required | as for particles |
| `radius` | required | logical px from the emitter to a ring's line, or to the edge |
| `thickness` | 24, or 2 | logical px a ring's glow trails inward (0 is a bare line), or how wide the lines of a seal or petals glow, up to a fifth of the radius |
| `startScale`, `endScale` | 1 | multiply `radius` and `thickness`, from start to end |
| `symmetry` | 0, 7, or 9 | up to 64: a ring's bright lobes, where 0 is even all the way round; the points of a seal's star, 3 or more, or 0 for none; or the petals in each ring, 3 or more |
| `rotation`, `spin` | 0 | degrees, and degrees per second; on a ring they turn the lobes |
| `period` | 6 | seconds a seal or petals take to move through one loop, 0.1 or more; a ring has none |
| `fadeIn` | 0 | seconds |
| `fadeOut` | see below | seconds, ending at the end |
| `life` | required for `burst` | seconds a burst lasts |
| `primaryColor`, `secondaryColor` | required | a ring's glow and its line, or a shape's fainter and brightest parts |

- `burst` starts over at each burst, the same ones that burst particles, and
  stays where it fired. The newest wins, so for rings that overlap use a
  layer for each. It grows fast and eases to rest, and fades over its whole
  `life` unless `fadeOut` says otherwise.
- `continuous` follows the emitter from the layer's `delay` to the end of
  the effect, growing at a steady rate, whatever the triggers say. It does
  not fade out unless `fadeOut` is set. Under `advance` there is no end, so
  it stays at `startScale`, and it first shows once `set_emitter` is called.
- `seek` shows a surface at the exact time, not at a 1/60 s step.
- A surface has no particles, so `particle_count` can be 0 with something to
  draw. Ask `has_content`. A host that draws its own sprites cannot show one.
- Surfaces use no platform math (see `fmath.rs`), so a frame of surfaces
  alone has the same bytes on every target. The `ffi-surface` and `ffi-seal`
  fixtures hold every harness to that.

## Spin direction

Each particle draws a signed rotation speed `v` uniformly from
`rotationSpeedMin..rotationSpeedMax`. `spinDirection` (schema version 3;
omitted means `"fixed"`) decides its sign. `"fixed"` turns at `v` as
drawn, so the range's sign sets the direction: a positive range turns
every particle clockwise, and a range spanning zero gives both. `"random"`
turns at `v` or `-v` by a coin flip at spawn, so speeds are symmetric
about zero: a positive range tumbles pieces both ways at magnitudes from
it, and a range spanning zero gives speeds up to the larger of `|min|`
and `|max|` either way. The flip is a motion draw: toggling the
field re-lays out the whole effect, as changing any motion field does,
while `"fixed"` configs keep exactly the random sequence they had before
the field existed.

## Culling

`cullMargin` (schema version 4; omitted or `null` means off; clamped into
`0..=MAX_CULL_MARGIN`, 10,000) removes a
particle once its center is more than that many logical px outside the
simulation's bounds, so an edge-spawned effect need not keep a lifetime long
enough to cross every aspect ratio. The bounds come from `set_viewport`
(`width / scale` by `height / scale`) or, for a host with no viewport such as
sprite mode, from `set_bounds` (`setBounds` in JS and WASM; Remotion's sprite
mode passes its composition size automatically). Without bounds nothing is
culled. Culling is permanent: a particle that leaves and would fall back in
is gone, so pick a margin that covers its excursion. A particle outside the
cull rectangle (the bounds plus the margin) is kept while it has not yet been
inside and is moving toward the rectangle, so an emitter outside the frame
works with any margin, including 0. One that is outside and moving away is
culled, entered or not, so particles that will never be seen do not fill the
pool. That also means a particle that gravity or turbulence would bring back
is culled early, if it had not entered yet. A particle that crosses the whole
rectangle in a single step lands on the far side moving outward, so it is
culled too. A particle whose position is not finite is always culled.

`set_bounds` takes logical px. A non-finite or non-positive size (a container
measured before layout, or an `undefined` that wasm-bindgen turned into NaN)
is rejected with a message (`Err` from `Simulation::set_bounds`, an error
envelope through the ABI) and leaves the bounds as they were, so it cannot
silently turn culling off; to stop culling, set `cullMargin` to `null`. A C host without a viewport calls
`bfx_set_bounds` and frees its envelope with `bfx_string_free`. Changing the
bounds, or `set_config` with any config, also culls the live pool at once, by
the same rule, and permanently: growing the bounds or restoring a larger
`cullMargin` does not bring particles back. If a host calls both
`set_viewport` and `set_bounds`, the last call wins.

## Pre-roll

A baked effect's pool is empty at t=0 unless its track says otherwise. A
rain takes a few seconds to fill a frame, so a composition that shows it
in its first seconds would get an empty lower frame filling up (#19).
`emitterTrack.preroll` (schema version 5) extends the timeline before t=0
by that many seconds. The grid stays anchored at t=0 and the pre-roll adds
`grid_step(preroll)` whole steps in front of it, so a pre-rolled track runs
the same whole steps as the same track with every time moved later by the
pre-roll: bit-identical with a parked emitter
(`a_prerolled_track_is_the_same_track_started_earlier`); a moving emitter
samples its path at times that differ only by f32 rounding
(`a_prerolled_track_follows_its_path_through_the_preroll`, held to 1e-3).
`preroll` is snapped up to the grid point at or after it, so the timeline
always starts on the grid: an off-grid 0.505 s runs as 31/60 s.
The state at the end of the pre-roll depends only on the config, the seed,
and the bounds, so `seek` keeps it, and a replay that starts over (a
backward scrub, a seek after a live call) resumes from it rather than
re-running the pre-roll. `set_config` and a change of bounds drop it.
`set_config` reserves its memory when the track has a pre-roll, so `seek`
itself never allocates and never grows wasm memory.
With no pre-roll, a trigger authored at t=0 fires at the reset and `seek(0)`
returns its burst unstepped; with any pre-roll it fires in the step that
ends at t=0 and has been stepped once by `seek(0)`, like every other grid
point. So adding `preroll` to a track with a `Burst` at 0 moves that
burst's first frame by one step. The
presets each pre-roll 5 s, one lifetime at the `lifetimeMax` ceiling, which
is a steady-state pool by construction: every particle alive at t=0 was
born within the last `lifetimeMax` steps. The ceiling rather than each
preset's own lifetime, because the pre-roll is baked into the track and a
host that raises `lifetimeMax` cannot lengthen it with one field.

## Color modes

`ColorMode::MultiPalette` samples `color_stops` across each particle's
lifetime: `offset` is lifetime progress in [0, 1], stops are sorted by
offset on config load, neighbors interpolate linearly, and progress before
the first stop or after the last holds that stop's color. Without stops
(`null` or empty) the mode falls back to the primary color, like `Single`.

`ColorMode::RandomPalette` (`"random-palette"`) deals each particle one
`color_stops` entry, and the particle keeps it for life. Every entry is
equally likely -- repeat one to weight it. Offsets do not weight the pick;
they set the order the stops are dealt from (stops are sorted by offset,
as for `MultiPalette`), and `clamp_to_bounds` still reports an offset
outside [0, 1]. Because the pick is per particle rather than per spawn
order, the colours are mixed wherever the particles land -- unlike
`RainbowCycle`, whose hue follows spawn order and so streaks along a
moving emitter's path. Without stops it falls back to the primary color.

Each particle's pick is a unit float from a colour RNG of its own, drawn
at every spawn in every mode and resolved against the current stops each
frame. So a colour-only config change never moves a particle -- motion
draws from a separate RNG -- and a live stop edit, or a live switch into
this mode, recolours the particles already on screen, keeping each one's
place in the stop order. Both RNGs follow the seed, so scrubbing is
deterministic: a seek replays the same picks.

The other modes ignore `color_stops`.

## Loading untrusted / hand-edited configs

`ParticleFxConfig` deserializes permissively (serde will happily accept an
out-of-range `gravityX: 999.0`). After parsing a config from a file a host
didn't just generate itself, call `config.clamp_to_bounds()` — it clamps
every field with a documented valid range in place and returns the field
names it changed, so the host UI can show something like "3 values were out
of range and have been clamped." Fields with no documented range (shape,
colors, `sound_on_spawn`) are left as-is.

Three details beyond per-field ranges:

- **Ordered pairs are repaired.** After range clamping, an inverted
  `lifetimeMin`/`lifetimeMax`, `initialSpeedMin`/`Max`, or
  `rotationSpeedMin`/`Max` has its max raised to min, and only the max
  field is reported.
- **`color_stops` offsets are clamped into [0, 1]** and reported once as
  `colorStops`, not per index.
- **A NaN is read as if the field were left out** and is reported: it
  takes `ParticleFxConfig::default()`'s value, `cullMargin` becomes `None`
  (no culling, what a JS host's NaN already becomes as `null`), and a
  track's `duration` and `preroll` and a colour stop's `offset` become 0,
  as the simulation reads them. JSON cannot carry NaN, so this matters
  only to Rust hosts that build a config in code.

`Simulation::new` and `set_config` run `clamp_to_bounds` themselves and drop
the report, so a config built in code plays exactly as the ABI would play
it, and `Simulation::config()` returns the clamped config. An out-of-range
value is not available to a Rust host either: a negative `drag`, for one,
would make every position NaN. Call `clamp_to_bounds` beforehand to see
what changed. `clamp_or_default` is the per-field rule, public for
generators.

## Testing

- `cargo test -p brightfx-core` runs unit tests (in each module) plus the
  golden regression suite (`tests/golden.rs`) and the FFI fixture test
  (`tests/ffi_fixture.rs`).
- If you intentionally change simulation behavior, regenerate the golden
  fixture: `BRIGHTFX_UPDATE_GOLDEN=1 cargo test -p brightfx-core --test golden`,
  then review the diff in `tests/fixtures/golden_fire.json` before
  committing — a diff here means every consuming platform's rendered output
  will change too.
- `tests/ffi_fixture.rs` drives an `AbiSimulation` through the same protocol
  the Node, Swift, and C# harnesses in `../harnesses/` replay, and records the
  result in `../fixtures/ffi-smoke.expected.json`. It guards boundary drift
  the way `golden.rs` guards simulation drift. Regenerate it the same way:
  `BRIGHTFX_REGENERATE=1 cargo test -p brightfx-core --test ffi_fixture`.
