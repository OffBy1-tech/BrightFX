import React from "react";
import { Composition, staticFile, useCurrentFrame } from "remotion";
import { BrightFX, useBrightFX } from "../../src/index";
import seekConfig from "../../../../core/fixtures/ffi-seek.config.json";
import layersConfig from "../../../../core/fixtures/ffi-layers.config.json";
import surfaceConfig from "../../../../core/fixtures/ffi-surface.config.json";
import shared from "../fixtures/probe-effects.json";
import { log, sizedWith } from "./probes";

const WASM = staticFile("brightfx_wasm_bg.wasm");
type Effect = React.ComponentProps<typeof BrightFX>["effect"];
const effect = seekConfig as unknown as Effect;
const layeredEffect = layersConfig as unknown as Effect;
const surfaceEffect = surfaceConfig as unknown as Effect;

const withTriggers = (triggers: unknown[]): Effect =>
  ({ ...effect, emitterTrack: { ...effect.emitterTrack!, triggers } }) as Effect;

// Emission moved past the still's t = 1.0 s, so that frame has no particles.
const lateEffect = withTriggers(shared.lateStartTriggers);
// One burst at 0.5 s and nothing after, so its particles all die mid-range.
const burstOnceEffect = withTriggers(shared.burstOnceTriggers);

// The markers test/src/probes.ts reveals.
const Probes: React.FC = () => (
  <>
    {Object.entries(shared.probes).map(([name, { right, color }]) => (
      <div
        key={name}
        id={`probe-${name}`}
        style={{
          display: "none",
          position: "absolute",
          right,
          bottom: 0,
          width: shared.probeSize,
          height: shared.probeSize,
          background: `rgb(${color.join(",")})`,
          zIndex: 1,
        }}
      />
    ))}
  </>
);

const FrameModeTest: React.FC = () => (
  <>
    <BrightFX effect={effect} seed={42} mode="frame" wasmSrc={WASM} />
    <Probes />
  </>
);

const SpriteModeTest: React.FC = () => (
  <BrightFX
    effect={effect}
    seed={42}
    mode="sprite"
    wasmSrc={WASM}
    render={() => <div style={{ width: 4, height: 4, background: "#ff0000" }} />}
  />
);

const SCALE = 1.5;
const ScaledFrameTest: React.FC = () => <BrightFX effect={effect} seed={42} scale={SCALE} wasmSrc={WASM} />;
const ScaledSpriteTest: React.FC = () => (
  <BrightFX
    effect={effect}
    seed={42}
    scale={SCALE}
    mode="sprite"
    wasmSrc={WASM}
    // Large, so that a pixel of layout rounding does not hide a wrong size.
    render={(p) => <div style={{ width: 4 * p.size, height: 4 * p.size, background: "#ff0000" }} />}
  />
);

const LayeredFrameTest: React.FC = () => <BrightFX effect={layeredEffect} seed={42} mode="frame" wasmSrc={WASM} />;

const LayeredSpriteTest: React.FC = () => (
  <BrightFX
    effect={layeredEffect}
    seed={42}
    mode="sprite"
    wasmSrc={WASM}
    render={(_, __, layerId) => (
      <div style={{ width: 4, height: 4, background: layerId ? (shared.layerColors as Record<string, string>)[layerId] : "#ffffff" }} />
    )}
  />
);

// Surfaces alone: something to draw on every frame, and never a particle.
const SurfaceFrameTest: React.FC = () => <BrightFX effect={surfaceEffect} seed={42} mode="frame" wasmSrc={WASM} />;
const SurfaceSpriteTest: React.FC = () => (
  <BrightFX effect={{ ...surfaceEffect, bloom: { strength: 1, radius: 10 } } as Effect} seed={42} mode="sprite" wasmSrc={WASM} render={() => <div />} />
);

const EmptyFrameTest: React.FC = () => (
  <>
    <BrightFX effect={lateEffect} seed={42} mode="frame" wasmSrc={WASM} />
    <Probes />
  </>
);

// The seek fixture's track is 2 s long; stills past it must draw nothing.
const PastTrackEndTest: React.FC = () => (
  <>
    <BrightFX effect={effect} seed={42} mode="frame" wasmSrc={WASM} />
    <Probes />
  </>
);

const BurstRangeTest: React.FC = () => <BrightFX effect={burstOnceEffect} seed={42} mode="frame" wasmSrc={WASM} />;

// Sprite mode until the switch frame, frame mode from it, with particles
// live across the switch: the first frame-mode render must not draw with
// the sprite-mode simulation, which has no viewport.
const ModeSwitchTest: React.FC = () => {
  const frame = useCurrentFrame();
  return (
    <BrightFX
      effect={effect}
      seed={42}
      mode={frame < shared.switchFrame ? "sprite" : "frame"}
      wasmSrc={WASM}
      render={() => <div style={{ width: 4, height: 4, background: "#ff0000" }} />}
    />
  );
};

// Calls the hook directly with the given viewport and bounds. Each render
// that gets a simulation logs, as a `shared.useLogTag` line, the frame and
// the size that simulation was built with, so a stale one shows.
const HookTest: React.FC<{
  viewport: { width: number; height: number } | null;
  bounds: { width: number; height: number } | null;
}> = ({ viewport, bounds }) => {
  const frame = useCurrentFrame();
  const sim = useBrightFX(effect, 42, WASM, viewport, bounds);
  if (sim) log(shared.useLogTag, { frame, args: sizedWith.get(sim) ?? null });
  return null;
};

// A container measured before layout: rejected, warned about, not fatal.
const ZeroBoundsTest: React.FC = () => <HookTest viewport={null} bounds={{ width: 0, height: 0 }} />;
// Without a viewport a NaN bounds reaches setBounds, is rejected, and the
// hook must still match the simulation built for it.
const NaNBoundsTest: React.FC = () => <HookTest viewport={null} bounds={{ width: NaN, height: NaN }} />;
// Bounds are ignored beside a viewport, so a NaN there must not matter.
const ViewportNaNBoundsTest: React.FC = () => (
  <HookTest viewport={{ width: 200, height: 120 }} bounds={{ width: NaN, height: NaN }} />
);

// A host whose measured size arrives late: 0 before the switch frame, then
// larger than the composition. The simulation built for 0 must be
// replaced, not kept.
const GrowingBoundsTest: React.FC = () => {
  const frame = useCurrentFrame();
  return (
    <HookTest
      viewport={null}
      bounds={frame < shared.switchFrame ? { width: 0, height: 0 } : { width: 640, height: 360 }}
    />
  );
};
// The same for a viewport, which is rebuilt by its own dependencies.
const GrowingViewportTest: React.FC = () => {
  const frame = useCurrentFrame();
  return (
    <HookTest
      viewport={frame < shared.switchFrame ? { width: 100, height: 60 } : { width: 640, height: 360 }}
      bounds={null}
    />
  );
};

const size = { fps: 30, width: 200, height: 120 };

export const Root: React.FC = () => (
  <>
    <Composition id="FrameModeTest" component={FrameModeTest} durationInFrames={60} {...size} />
    <Composition id="SpriteModeTest" component={SpriteModeTest} durationInFrames={60} {...size} />
    <Composition id="ScaledFrameTest" component={ScaledFrameTest} durationInFrames={60} {...size} />
    <Composition id="ScaledSpriteTest" component={ScaledSpriteTest} durationInFrames={60} {...size} />
    <Composition id="LayeredFrameTest" component={LayeredFrameTest} durationInFrames={60} {...size} />
    <Composition id="LayeredSpriteTest" component={LayeredSpriteTest} durationInFrames={60} {...size} />
    <Composition id="SurfaceFrameTest" component={SurfaceFrameTest} durationInFrames={60} {...size} />
    <Composition id="SurfaceSpriteTest" component={SurfaceSpriteTest} durationInFrames={60} {...size} />
    <Composition id="EmptyFrameTest" component={EmptyFrameTest} durationInFrames={60} {...size} />
    <Composition id="PastTrackEndTest" component={PastTrackEndTest} durationInFrames={90} {...size} />
    <Composition id="BurstRangeTest" component={BurstRangeTest} durationInFrames={60} {...size} />
    <Composition id="ModeSwitchTest" component={ModeSwitchTest} durationInFrames={60} {...size} />
    <Composition id="ZeroBoundsTest" component={ZeroBoundsTest} durationInFrames={60} {...size} />
    <Composition id="NaNBoundsTest" component={NaNBoundsTest} durationInFrames={60} {...size} />
    <Composition id="ViewportNaNBoundsTest" component={ViewportNaNBoundsTest} durationInFrames={60} {...size} />
    <Composition id="GrowingBoundsTest" component={GrowingBoundsTest} durationInFrames={60} {...size} />
    <Composition id="GrowingViewportTest" component={GrowingViewportTest} durationInFrames={60} {...size} />
  </>
);
