// brightfx-js: a typed layer over the wasm build. It carries no behavior
// of its own -- every method is a call into the core -- but it owns the
// two hazards every JavaScript host would otherwise get wrong:
//
//   1. The core's frame is premultiplied RGBA8 and the canvas API takes
//      straight alpha. `frame()` unpremultiplies.
//   2. WASM linear memory can grow on any allocating call, which detaches
//      every existing typed-array view. Nothing here caches a view; each
//      accessor rebuilds it from the current memory and pointer.

import init, { BrightFx, fitTrack, generateCueTracks, particleFloats, wasmMemory } from "../wasm/brightfx_wasm.js";

export type ConfigResult = { ok: true; clamped: string[]; warnings: string[] } | { ok: false; error: string };

export interface Particle {
  x: number;
  y: number;
  size: number;
  rotation: number;
  r: number;
  g: number;
  b: number;
  a: number;
  /** Index into the effect's `layers`; 0 for an effect without them. */
  layer: number;
}

/** Straight-alpha RGBA8, row-major, `width * 4` bytes per row: exactly what
 *  `new ImageData(data, width, height)` accepts. */
export interface FramePixels {
  width: number;
  height: number;
  data: Uint8ClampedArray;
}

export interface EmitterKeyframe {
  time: number;
  x: number;
  y: number;
  vx?: number | null;
  vy?: number | null;
}

export interface EmitterTrigger {
  time: number;
  kind: "burst" | "startContinuous" | "stopContinuous";
}

export interface EmitterTrack {
  duration: number;
  /** Schema version 5+. Seconds the timeline runs before t=0, so `seek(0)`
   *  returns the pool after that much playback instead of an empty one.
   *  Keyframes and triggers may be authored at negative times down to
   *  `-preroll`. Omitted means 0. The pre-roll is simulated, never
   *  rendered: `seek` still clamps its time at 0. */
  preroll?: number;
  keyframes: EmitterKeyframe[];
  triggers: EmitterTrigger[];
}

/**
 * Which way particles turn. Each particle draws a signed speed `v` from
 * `rotationSpeedMin..rotationSpeedMax`. `"fixed"` turns at `v` as drawn, so
 * the range's sign sets the direction (a range spanning zero gives both).
 * `"random"` turns at `v` or `-v` by a coin flip at spawn, so speeds are
 * symmetric about zero.
 */
export type SpinDirection = "fixed" | "random";

/** An effect without layers: schema versions 1 to 5. */
export type FlatEffectConfig = {
  schemaVersion: number;
  layers?: undefined;
  emitterTrack?: EmitterTrack | null;
  /** Schema version 3+. Omitted means `"fixed"`. */
  spinDirection?: SpinDirection;
  /** Schema version 4+. Logical px. Removes a particle once its center is
   *  more than this far outside the simulation's bounds (`setViewport` or
   *  `setBounds`), after it has been inside that area once. A particle
   *  outside the area that is moving away from it is removed too, so an
   *  emitter placed off-screen works with any margin. Omitted or `null`
   *  never culls. Clamped to 0 through 10,000 (the core's
   *  `MAX_CULL_MARGIN`), with `cullMargin` listed in `setConfig`'s
   *  `clamped`. NaN and ±Infinity are not clamped: `JSON.stringify` writes
   *  them as `null`, which turns culling off without a report.
   *
   *  The margin is measured from the particle's center, so it must cover
   *  what is drawn around the center: half a sprite's width and height, or
   *  half its diagonal if it rotates (glow and size, in frame mode).
   *  Otherwise a particle is removed while part of it is still on screen.
   *  A preset's margin assumes a sprite size it cannot see. To raise it,
   *  set `Math.max(config.cullMargin, needed)` on the config after any
   *  `fitTrack` (which may already have raised it further), and only when
   *  it has a margin: setting one where it is `null` turns culling on for
   *  a preset not tuned for it. See "Culling bounds" in the
   *  `brightfx-remotion` README. */
  cullMargin?: number | null;
} & Record<string, unknown>;

/** What every layer of a version 6 effect has. */
type LayerFields = {
  /** Unique in the effect. `setConfig` matches layers by it, so a layer
   *  keeps playing when others are added, removed, or moved. */
  id: string;
  name?: string;
  /** `false`: not simulated and not drawn. Omitted means `true`. */
  enabled?: boolean;
  /** 0..1, multiplied into the alpha of all the layer draws. Omitted means 1. */
  opacity?: number;
  /** Seconds before the layer starts, snapped up to 1/60 s. `seek` only. */
  delay?: number;
  /** Logical px added to the emitter's position. */
  offsetX?: number;
  offsetY?: number;
  /** Picks the layer's random sequence. Omitted, it comes from `id`; 0
   *  plays the seed given to `create` as it is. */
  seedKey?: number | null;
  /** The layer's own path and triggers. Duration and pre-roll are always
   *  the effect's. */
  track?: Pick<EmitterTrack, "keyframes" | "triggers"> | null;
};

/** A layer with the fields of a flat config, except its metadata and
 *  `emitterTrack`. */
export type ParticleLayer = LayerFields & {
  kind: "particles";
  spinDirection?: SpinDirection;
  /** As on a flat config, for this layer alone. */
  cullMargin?: number | null;
} & Record<string, unknown>;

/** A shape drawn around the emitter, with no particles. */
export type SurfaceLayer = LayerFields & {
  kind: "surface";
  /** `ring` is a glowing line, `seal` a magic circle, `petals` a flower. */
  surface: "ring" | "seal" | "petals";
  /** `continuous` follows the emitter for the whole effect. `burst` starts
   *  over at each burst, stays where it fired, and needs `life`. */
  playback: "continuous" | "burst";
  blendMode: "source-over" | "lighter" | "screen" | "color-dodge";
  /** Logical px from the emitter to a ring's line, or to the edge. */
  radius: number;
  /** Logical px a ring's glow trails inward, 24 if omitted, or how wide a
   *  seal's or petals' lines glow, 2 if omitted. */
  thickness?: number;
  /** Multiply `radius` and `thickness`, from the start of the burst or
   *  effect to its end. Omitted means 1. */
  startScale?: number;
  endScale?: number;
  /** Degrees, and degrees per second. A ring shows them only with
   *  `symmetry`. */
  rotation?: number;
  spin?: number;
  /** Seconds a seal or petals take to move through one loop. Omitted means
   *  6. */
  period?: number;
  /** A ring's bright lobes (0 if omitted, for none), a seal's points (7, or 0
   *  for no star), or petals in each ring (9). */
  symmetry?: number;
  /** Seconds. An omitted `fadeOut` is a burst's whole `life`, and no fade
   *  for a continuous surface. */
  fadeIn?: number;
  fadeOut?: number | null;
  /** Seconds a burst lasts. */
  life?: number | null;
  /** A ring's glow, or a shape's fainter parts. */
  primaryColor: string;
  /** A ring's line, or a shape's brightest parts. */
  secondaryColor: string;
} & Record<string, unknown>;

export type Layer = ParticleLayer | SurfaceLayer;

/** A schema version 6 effect: up to 8 layers, the first at the back. */
export type LayeredEffectConfig = {
  schemaVersion: number;
  emitterTrack?: EmitterTrack | null;
  layers: Layer[];
  /** Light spread across the whole frame, over every layer. `strength` is
   *  0..2, and 0 is off; `radius` is 1..100 logical px. */
  bloom?: { strength: number; radius: number } | null;
  /** These belong to each layer. */
  spinDirection?: undefined;
  cullMargin?: undefined;
} & Record<string, unknown>;

/** A `.brightfx.json` config. Typed loosely: the core validates it. Test
 *  `config.layers` to tell the two forms apart. */
export type EffectConfig = FlatEffectConfig | LayeredEffectConfig;

export interface Cue {
  t: [number, number];
  text?: string;
  who: string;
  mood?: string;
}

export interface Point {
  x: number;
  y: number;
}

export interface CueLayout {
  cards?: Record<string, Point>;
  lineup: Point;
  accent?: Record<string, string>;
  lineupTokens?: string[];
}

export interface CueInput {
  cues: Cue[];
  layout: CueLayout;
  duration: number;
  heroTimes?: number[];
}

export interface EffectJob {
  role: "entrance" | "lineup" | "hero";
  who?: string;
  color?: string;
  track: EmitterTrack;
}

const PARTICLE_FIELDS = 8;

/** Converts premultiplied RGBA8 to straight alpha. Fully transparent
 *  pixels come out as zeros. */
export function unpremultiply(src: Uint8Array): Uint8ClampedArray {
  const out = new Uint8ClampedArray(src.length);
  for (let i = 0; i < src.length; i += 4) {
    const a = src[i + 3];
    if (a === 0) continue;
    if (a === 255) {
      out[i] = src[i];
      out[i + 1] = src[i + 1];
      out[i + 2] = src[i + 2];
    } else {
      const k = 255 / a;
      out[i] = Math.round(src[i] * k);
      out[i + 1] = Math.round(src[i + 1] * k);
      out[i + 2] = Math.round(src[i + 2] * k);
    }
    out[i + 3] = a;
  }
  return out;
}

let ready: Promise<BrightFX> | null = null;
let readySource: string | URL | BufferSource | null = null;

/** `true` when `a` and `b` would make `BrightFX.init` load the same wasm.
 *  A string or URL is compared by its string form (so a `staticFile(...)`
 *  call and the URL it returns compare equal); a `BufferSource` is
 *  compared by identity (`===`), not by content, since hashing the bytes
 *  on every call would be wasteful and identity is enough to catch the
 *  mistake `BrightFX.init` is guarding against. */
function sameSource(a: string | URL | BufferSource, b: string | URL | BufferSource): boolean {
  const aIsText = typeof a === "string" || a instanceof URL;
  const bIsText = typeof b === "string" || b instanceof URL;
  if (aIsText || bIsText) return aIsText && bIsText && String(a) === String(b);
  return a === b;
}

export class BrightFX {
  private constructor() {}

  /** Loads the wasm once per module instance; later calls share the same
   *  promise. `source` is the `.wasm` URL (a browser, or Remotion's
   *  `staticFile(...)`) or its bytes (Node).
   *
   *  A failed load clears the cache, so a later call with a corrected
   *  source retries instead of replaying the same rejection forever.
   *  Once a load has started, every later call must name the *same*
   *  source -- see `sameSource` for how "same" is decided -- or the
   *  returned promise rejects with an `Error` explaining the mismatch,
   *  rather than silently reusing the first call's wasm. */
  static async init(source: string | URL | BufferSource): Promise<BrightFX> {
    if (ready) {
      if (!sameSource(readySource!, source)) {
        throw new Error(
          "BrightFX.init: called with a source that differs from the one already loading/loaded; " +
            "BrightFX loads once per module instance and cannot be re-initialized with a different source",
        );
      }
      return ready;
    }
    readySource = source;
    ready = init({ module_or_path: source as never }).then(() => new BrightFX());
    try {
      return await ready;
    } catch (error) {
      ready = null;
      readySource = null;
      throw error;
    }
  }

  create(seed: number | bigint): Simulation {
    return new Simulation(new BrightFx(BigInt(seed)));
  }

  fitTrack(config: EffectConfig, from: [number, number], to: [number, number]): EffectConfig {
    const envelope = JSON.parse(fitTrack(JSON.stringify(config), from[0], from[1], to[0], to[1]));
    if (!envelope.ok) throw new Error(envelope.error);
    return envelope.config as EffectConfig;
  }

  generateCueTracks(input: CueInput): EffectJob[] {
    const envelope = JSON.parse(generateCueTracks(JSON.stringify(input)));
    if (!envelope.ok) throw new Error(envelope.error);
    return envelope.jobs as EffectJob[];
  }
}

export class Simulation {
  private raw: BrightFx | null;

  /** @internal Consumers get a `Simulation` from `BrightFX.create`, never
   *  by constructing one directly. */
  constructor(raw: BrightFx) {
    this.raw = raw;
  }

  private get sim(): BrightFx {
    if (!this.raw) throw new Error("BrightFX simulation is disposed");
    return this.raw;
  }

  setConfig(config: EffectConfig | string): ConfigResult {
    const json = typeof config === "string" ? config : JSON.stringify(config);
    return JSON.parse(this.sim.setConfig(json)) as ConfigResult;
  }

  setViewport(width: number, height: number, scale = 1): ConfigResult {
    return JSON.parse(this.sim.setViewport(width, height, scale)) as ConfigResult;
  }

  /** The logical-pixel size `cullMargin` is measured from, for a host that
   *  draws its own sprites and never calls `setViewport` (which sets it
   *  itself, as `width / scale` by `height / scale`). Changing it makes the
   *  next `seek` replay from the start of the track (its `preroll` before
   *  t=0). A non-finite or non-positive size (including `undefined`, which
   *  release wasm-bindgen glue turns into NaN, as from a container measured
   *  before layout; a `--dev` build throws on it instead) returns `{ok:false, error}` and leaves the bounds as they were.
   *  To stop culling, set `cullMargin` to `null`. When a host calls both
   *  `setViewport` and `setBounds`, the last call wins. */
  setBounds(width: number, height: number): ConfigResult {
    return JSON.parse(this.sim.setBounds(width, height)) as ConfigResult;
  }

  setEmitter(x: number, y: number, vx: number, vy: number, active: boolean): void {
    this.sim.setEmitter(x, y, vx, vy, active);
  }

  triggerBurst(): void {
    this.sim.triggerBurst();
  }

  advance(dt: number): void {
    this.sim.advance(dt);
  }

  seek(time: number): void {
    this.sim.seek(time);
  }

  render(): void {
    this.sim.render();
  }

  particleCount(): number {
    return this.sim.particleCount();
  }

  /** Layers in the effect, disabled ones included, so an index here is an
   *  index into the config's `layers`. 1 for an effect without layers. */
  layerCount(): number {
    return this.sim.layerCount();
  }

  /** Index of the layer's first particle in `particles()` and
   *  `particleList()`. Layers are back to back in order. */
  layerParticleStart(layer: number): number {
    return this.sim.layerParticleStart(layer);
  }

  /** How many particles the layer has now. 0 for one that is disabled,
   *  still in its delay, or does not exist. */
  layerParticleCount(layer: number): number {
    return this.sim.layerParticleCount(layer);
  }

  /** The `emitterTrack`'s duration in seconds as `seek` applies it (at most
   *  600), or -1 when the effect has no track. */
  duration(): number {
    return this.sim.duration();
  }

  /** Whether `render` has anything to draw. Ask this before skipping a
   *  frame, not `particleCount() === 0`: a surface layer draws without
   *  particles. */
  hasContent(): boolean {
    return this.sim.hasContent();
  }

  /** A view over the live particle buffer, `particleFloats()` floats per
   *  particle. Valid until the next `seek`/`advance`/`triggerBurst`/
   *  `setConfig`/`setBounds`/`setViewport`; never cache it. */
  particles(): Float32Array {
    const sim = this.sim;
    // Count, floats, ptr, then memory: same rule as `frame()` -- any
    // allocating call can move linear memory, so the pointer is read as
    // late as possible and the buffer view is built last of all.
    const count = sim.particleCount();
    const floats = particleFloats();
    const ptr = sim.bufferPtr();
    return new Float32Array(wasmMemory().buffer, ptr, count * floats);
  }

  particleList(): Particle[] {
    const stride = particleFloats();
    if (stride !== PARTICLE_FIELDS) {
      throw new Error(`unsupported particle stride ${stride}; this wrapper knows ${PARTICLE_FIELDS}`);
    }
    const v = this.particles();
    const out: Particle[] = new Array(v.length / stride);
    let layer = 0;
    let layerEnd = this.layerParticleCount(0);
    for (let i = 0, o = 0; o < v.length; i++, o += stride) {
      while (i >= layerEnd) layerEnd += this.layerParticleCount(++layer);
      out[i] = { x: v[o], y: v[o + 1], size: v[o + 2], rotation: v[o + 3], r: v[o + 4], g: v[o + 5], b: v[o + 6], a: v[o + 7], layer };
    }
    return out;
  }

  /** The last rendered frame, straight alpha, as a fresh copy. */
  frame(): FramePixels {
    const sim = this.sim;
    const width = sim.frameWidth();
    const height = sim.frameHeight();
    // Scalars first, memory last: any allocating call can move linear
    // memory, and a buffer captured before it would be the old one.
    const ptr = sim.framePtr();
    const len = sim.frameLen();
    const src = new Uint8Array(wasmMemory().buffer, ptr, len);
    return { width, height, data: unpremultiply(src) };
  }

  isPoisoned(): boolean {
    return this.sim.isPoisoned();
  }

  dispose(): void {
    this.raw?.free();
    this.raw = null;
  }
}
