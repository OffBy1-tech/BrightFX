# brightfx-remotion

A Remotion component that drives a BrightFX effect from Remotion's frame
clock. No behavior of its own — what the particles do is decided by the
effect config, the core, and the tracks crate — just the glue between
`useCurrentFrame()`/`useVideoConfig()` and the wrapper's `seek`/`render`.

## Install

Not on the npm registry yet, and `brightfx-remotion` depends on
`brightfx-js@^X.Y.Z` (its own version: releases are lockstep), which also
isn't on the registry — npm can't resolve that dependency from a lone
`brightfx-remotion` tarball, so download both tarballs **from the same GitHub
release** and install them **in the same `npm install` command**:

```bash
gh release download vX.Y.Z --repo OffBy1-tech/BrightFX --pattern 'brightfx-js-*.tgz' --pattern 'brightfx-remotion-*.tgz' --dir vendor
npm install ./vendor/brightfx-js-X.Y.Z.tgz ./vendor/brightfx-remotion-X.Y.Z.tgz
```

npm records both as `file:` dependencies on the vendored tarballs.

Then copy (never symlink) the wasm binary into your `public/` directory,
where `staticFile(DEFAULT_WASM_PATH)` expects it:

```bash
mkdir -p public/brightfx
cp node_modules/brightfx-js/wasm/brightfx_wasm_bg.wasm public/brightfx/brightfx_wasm_bg.wasm
```

## `remotion.config.ts`

Add this webpack override, verbatim:

```ts
import { Config } from "@remotion/cli/config";

// The wrapper's wasm glue references its binary with `new URL(..., import.meta.url)`
// for the default path we never take. Leave it as an asset rather than a
// WebAssembly module so webpack does not try to instantiate it at bundle time.
Config.overrideWebpackConfig((config) => ({
  ...config,
  experiments: { ...(config.experiments ?? {}), asyncWebAssembly: false, syncWebAssembly: false },
  module: {
    ...config.module,
    rules: [...(config.module?.rules ?? []), { test: /\.wasm$/, type: "asset/resource" }],
  },
}));
```

Without it, webpack tries to treat the `.wasm` import as a WebAssembly
module to instantiate at bundle time instead of an asset to fetch at
runtime, and the bundle fails.

## Usage

Frame mode blits the rasterized frame onto a canvas:

```tsx
<BrightFX effect={confettiEffect} seed={1} amount={1} />
```

Sprite mode calls `render` once per particle instead:

```tsx
<BrightFX
  effect={confettiEffect}
  mode="sprite"
  render={(particle, index) => (
    <div style={{ width: particle.size, height: particle.size, background: "gold", borderRadius: "50%" }} />
  )}
/>
```

## Props

| Prop | Type | Default | Notes |
|---|---|---|---|
| `effect` | `EffectConfig` | required | Must carry an `emitterTrack` — baked playback needs one. |
| `seed` | `number` | `1` | Passed to `BrightFX.create`. |
| `amount` | `number` | `1` | 0..1 opacity multiplier; at or below `0.02` the component renders nothing and skips the seek. |
| `window` | `[number, number]` | — | Seconds; outside it nothing renders and no seek happens. Often optional — see [Empty frames](#empty-frames). |
| `mode` | `"frame" \| "sprite"` | `"frame"` | `frame` blits the rasterized frame; `sprite` calls `render` per particle. May change from frame to frame; the switch reloads the simulation. |
| `render` | `(particle, index, layerId) => ReactNode` | — | Required in sprite mode. `layerId` is the `id` of the particle's layer, `undefined` for an effect without layers. Surface layers have no particles, so sprite mode skips them and warns once. It ignores an effect's `bloom` the same way. |
| `scale` | `number` | `1` | Composition px per px of the effect, 0.25 to 8. See [Size](#size). |
| `wasmSrc` | `string` | `staticFile(DEFAULT_WASM_PATH)` | Overrides where the wasm is fetched from. |
| `style` | `CSSProperties` | — | Merged onto the wrapping `AbsoluteFill`. |

## Size

An effect is authored in pixels, usually for 1920x1080. `scale` draws all of it
larger or smaller, positions included, measured from the top left. An effect
authored at 1920x1080 fills a 3840x2160 composition at `scale={2}`.

To change how large the particles and shapes are but keep the path where it is,
fit the path to the frame divided by `scale`:

```tsx
const scale = 1.5;
const { width, height } = useVideoConfig();
const fitted = useMemo(
  () => engine.fitTrack(effect, [1920, 1080], [width / scale, height / scale]),
  [engine, effect, width, height],
);

<BrightFX effect={fitted} scale={scale} />
```

In sprite mode the particles passed to `render` are already scaled.

## Culling bounds

If the effect sets `cullMargin`, the simulation needs the frame size to cull
against. Sprite mode gives it the full composition size automatically, and the
bounds stay the full composition size even when `<BrightFX>` is placed in a
sub-region container. The exported hook takes an optional last argument for
this: `useBrightFX(effect, seed, wasmSrc, viewport, bounds = null)`, where
`bounds` is `{ width, height }` in logical px. It is ignored when a `viewport`
is given, since a viewport sets the bounds itself.

`cullMargin` is measured from a particle's center to an axis-aligned
rectangle, so it must cover what is drawn around the center, or a particle
is removed while part of it is still on screen. In sprite mode that is your
glyph: half its width and height, or half its diagonal if it rotates. (In
frame mode the core draws the particle, and a large `size` or glow reaches
past the center the same way.) A preset's margin assumes a glyph size it
cannot see; `flight-arc`'s 120 covers rotating square glyphs up to about
170 px. For larger glyphs, raise it, never lower it, and leave a `null`
margin alone (that preset is not tuned for culling, and setting one turns it
on). In a layered effect each layer has its own `cullMargin`; the helper
below is for a flat one:

```tsx
// At module scope (or in useMemo): a new object each frame would make
// the component re-serialize the whole effect every frame.
const raiseCullMargin = (effect, needed) =>
  effect.cullMargin == null ? effect : { ...effect, cullMargin: Math.max(effect.cullMargin, needed) };
const throws = raiseCullMargin(flightArc, 160);

<BrightFX effect={throws} mode="sprite" render={drawGlyph} />
```

If you fit the effect to your composition with `fitTrack`, raise the margin
on the fitted config: fitting may already have raised it past your value
to cover the stretched emitter, and spreading a smaller one over it would
undo that. `cullMargin` is clamped to 0 through 10,000 logical px; NaN or
±Infinity serialize as `null` and turn culling off.

## Empty frames

A frame with nothing to draw costs a seek and nothing else: frame mode skips
rasterizing and drawing it, and neither mode renders any particle element
(the wrapper carrying `style` and `amount` stays). For an effect with
`spawnRateIdle` 0, quiet stretches between its cues are such frames, so it
can stay mounted and there is no need to gate it with `window` by the span
of its triggers. An effect with idle emission spawns between cues, so it
rarely skips a frame, and dropping `window` shows those idle particles.

Either way, don't end `window` at an effect's last trigger: its particles
outlive that trigger by up to `lifetimeMax / 60` seconds, and gating there
cuts them off. Past the emitter track's `duration` (at most 600 s) the
component renders nothing and skips the seek, since every later time would
replay the track's last state frozen.

`window` and `useCurrentFrame` are composition time. An effect whose track
carries a `preroll` (every shipped preset does) has already run that long
when the composition starts, so its first frame is the steady state; the
pre-roll itself is simulated by the core, never seeked to or drawn.

## Sprite mode's unstable key

In sprite mode, `render` is called with an **unstable index key** — particles
are not tracked by identity, so the same index can name a different particle
on the next frame. Glyphs rendered from `render` must not carry CSS
transitions or hold state across renders; treat each call as drawing a fresh,
stateless element for the current frame only.
