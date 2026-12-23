// Node smoke test for the BrightFX WASM boundary.
// Replays the shared driving protocol from core/fixtures and compares against
// the Rust-generated expectation.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join, resolve } from "node:path";

import { readBuffer, readFrame, applyConfig, unwrap } from "./brightfx.mjs";
import { drive, assertBufferClose } from "./replay.mjs";

const here = dirname(fileURLToPath(import.meta.url));

// Which wasm package to replay against. By default the nodejs build that
// smoke-all.sh makes; the release workflow points this at each unpacked
// release tarball instead, so the bytes it verifies are the bytes it ships.
const pkgDir = process.env.BRIGHTFX_WASM_PKG
  ? resolve(process.env.BRIGHTFX_WASM_PKG)
  : join(here, "..", "..", "brightfx-wasm", "pkg-node");
// The package says which wasm-pack target built it: the web target is an
// ES module ("type": "module") whose default export is the init function;
// the nodejs target is CommonJS with neither, and instantiates itself on
// import. Both signals are read so a package whose manifest disagrees with
// its JS fails here, naming the package, not as a confusing error further in.
const pkgType = JSON.parse(readFileSync(join(pkgDir, "package.json"), "utf8")).type;
const target = pkgType === "module" ? "web" : "nodejs";
const manifestSays = `package.json ${pkgType === undefined ? "has no \"type\"" : `has "type": ${JSON.stringify(pkgType)}`}, so ${target}`;
let mod;
try {
  mod = await import(pathToFileURL(join(pkgDir, "brightfx_wasm.js")).href);
} catch (err) {
  throw new Error(`${pkgDir}: ${manifestSays}, but its JS does not load as that: ${err.message}`, { cause: err });
}
if ((target === "web") !== (typeof mod.default === "function")) {
  const js = typeof mod.default === "function" ? "has a default init export" : "has no default init export";
  throw new Error(`${pkgDir}: ${manifestSays}, but its JS ${js}`);
}
// The web target's init takes the wasm as a URL or bytes rather than
// reading it itself; under Node, bytes.
if (target === "web") {
  await mod.default({ module_or_path: readFileSync(join(pkgDir, "brightfx_wasm_bg.wasm")) });
}
console.log(`wasm package: ${pkgDir} (detected target: ${target})`);
const fixtures = join(here, "..", "..", "fixtures");
const configJson = readFileSync(join(fixtures, "ffi-smoke.config.json"), "utf8");
const expected = JSON.parse(readFileSync(join(fixtures, "ffi-smoke.expected.json"), "utf8"));

const frameConfigJson = readFileSync(join(fixtures, "ffi-frame.config.json"), "utf8");
const frameExpected = JSON.parse(readFileSync(join(fixtures, "ffi-frame.expected.json"), "utf8"));
const frameBytes = new Uint8Array(readFileSync(join(fixtures, frameExpected.rgbaFile)));

const seekConfigJson = readFileSync(join(fixtures, "ffi-seek.config.json"), "utf8");
const seekExpected = JSON.parse(readFileSync(join(fixtures, "ffi-seek.expected.json"), "utf8"));
const seekForwardExpected = JSON.parse(
  readFileSync(join(fixtures, "ffi-seek-forward.expected.json"), "utf8"),
);
const prerollConfigJson = readFileSync(join(fixtures, "ffi-preroll.config.json"), "utf8");
const prerollExpected = JSON.parse(readFileSync(join(fixtures, "ffi-preroll.expected.json"), "utf8"));

const cueInputJson = readFileSync(join(fixtures, "tracks-cues.input.json"), "utf8");
const cueExpectedText = readFileSync(join(fixtures, "tracks-cues.expected.json"), "utf8");

function test(name, fn) {
  fn();
  console.log(`  ok  ${name}`);
}

function assertBufferMatches(sim, expected) {
  assert.equal(sim.particleCount(), expected.particleCount, "particle count diverged");
  assertBufferClose(readBuffer(sim, mod), expected);
}

// Compares the live frame against a recorded one, within the tolerances
// recorded beside it.
function assertFrameMatches(sim, expected, bytes) {
  assert.equal(sim.frameWidth(), expected.width);
  assert.equal(sim.frameHeight(), expected.height);
  const actual = readFrame(sim, mod);
  assert.equal(actual.length, bytes.length, "frame length diverged");

  let differing = 0;
  for (let i = 0; i < actual.length; i += 4) {
    for (let c = 0; c < 4; c++) {
      if (Math.abs(actual[i + c] - bytes[i + c]) > expected.channelTolerance) {
        differing++;
        break;
      }
    }
  }
  assert.ok(
    differing <= expected.maxDifferingPixels,
    `${differing} pixels drifted beyond ${expected.channelTolerance} per channel`,
  );
}

test("stride matches the Rust constant", () => {
  assert.equal(mod.particleFloats(), expected.particleFloats);
});

test("fixture is not vacuous", () => {
  assert.ok(expected.particleCount > 0, "fixture is vacuous — no particles to compare");
  assert.equal(expected.emitterFrames.length, expected.frames, "emitter frames do not cover every frame");
});

test("the driving protocol reproduces the Rust buffer", () => {
  const sim = new mod.BrightFx(BigInt(expected.seed));
  const clamped = applyConfig(sim, configJson);
  assert.deepEqual(clamped, [], "fixture config should need no clamping");

  drive(sim, expected);
  assertBufferMatches(sim, expected);
  sim.free();
});

test("the seek fixture is not vacuous", () => {
  assert.ok(seekExpected.particleCount > 0, "seek fixture is vacuous — no particles to compare");
  assert.ok(seekExpected.seekTimes.length > 0, "seek fixture never seeks");
});

test("seek reproduces the Rust buffer from a baked track", () => {
  const sim = new mod.BrightFx(BigInt(seekExpected.seed));
  applyConfig(sim, seekConfigJson);
  for (const time of seekExpected.seekTimes) sim.seek(time);
  assertBufferMatches(sim, seekExpected);
  sim.free();
});

// `sim` has been seeked forward to `time`; a fresh handle seeked straight
// there must hold the same buffer. Same binary, same steps: bit-identical,
// no tolerance. `deepStrictEqual` compares with `Object.is`, so -0 and +0
// differ as they do bitwise; it also treats NaN as equal to NaN, so
// finiteness is asserted separately. An empty pool would compare vacuously.
function assertMatchesFreshSeek(sim, configJson, seed, time) {
  assert.ok(sim.particleCount() > 0, `pool is empty at ${time}: the comparison would be vacuous`);
  const fresh = new mod.BrightFx(BigInt(seed));
  applyConfig(fresh, configJson);
  fresh.seek(time);
  const forwardFloats = Array.from(readBuffer(sim, mod));
  const freshFloats = Array.from(readBuffer(fresh, mod));
  assert.ok(forwardFloats.every(Number.isFinite), "forward-seek buffer is not finite");
  assert.ok(freshFloats.every(Number.isFinite), "fresh-seek buffer is not finite");
  assert.deepStrictEqual(freshFloats, forwardFloats);
  fresh.free();
}

test("forward seeks reproduce the Rust buffer and match a fresh seek exactly", () => {
  assert.ok(seekForwardExpected.particleCount > 0, "forward-seek fixture is vacuous");
  const forward = new mod.BrightFx(BigInt(seekForwardExpected.seed));
  applyConfig(forward, seekConfigJson);
  for (const time of seekForwardExpected.seekTimes) forward.seek(time);
  assertBufferMatches(forward, seekForwardExpected);

  assertMatchesFreshSeek(forward, seekConfigJson, seekForwardExpected.seed, seekForwardExpected.seekTimes.at(-1));
  forward.free();
});

test("a pre-rolled track is already running at t=0 and steps on bit-identically", () => {
  assert.ok(prerollExpected.particleCount > 0, "pre-roll fixture is vacuous");
  assert.deepEqual(prerollExpected.seekTimes, [0], "the pre-roll fixture records seek(0)");
  assert.ok(prerollExpected.forwardTime > 0, "the pre-roll fixture records a forward time");
  const sim = new mod.BrightFx(BigInt(prerollExpected.seed));
  applyConfig(sim, prerollConfigJson);
  for (const time of prerollExpected.seekTimes) sim.seek(time);
  assertBufferMatches(sim, prerollExpected);

  // Leaving the pre-roll is a forward seek: bit-identical to a fresh one.
  sim.seek(prerollExpected.forwardTime);
  assertMatchesFreshSeek(sim, prerollConfigJson, prerollExpected.seed, prerollExpected.forwardTime);
  sim.free();
});

// Drives a simulation to a state with live particles, for the detachment
// tests below.
function simulateSomeParticles() {
  const sim = new mod.BrightFx(1n);
  applyConfig(sim, configJson);
  sim.setEmitter(0, 0, 1.5, 0, true);
  for (let i = 0; i < 40; i++) sim.advance(0.015625);
  return sim;
}

test("a view survives setConfig growing linear memory", () => {
  const sim = simulateSomeParticles();
  const before = readBuffer(sim, mod);
  assert.ok(before.length > 0, "test is vacuous with an empty buffer");
  const expected = Array.from(before);

  // A config whose JSON text alone is larger than linear memory currently
  // is, so applying it must grow memory: the string is copied into the
  // module before it is parsed. Repeatedly applying the fixture config does
  // NOT do this; after the first load its allocations are served from the
  // free list and memory stays put, which left this test passing while
  // checking nothing. Sizing the config against the live memory
  // keeps the growth guaranteed no matter what ran before this test.
  const memory = mod.wasmMemory();
  const keyframes = Math.ceil(memory.buffer.byteLength / 20) + 1;
  const bigConfig = JSON.stringify({
    ...JSON.parse(configJson),
    emitterTrack: {
      duration: 1,
      keyframes: Array.from({ length: keyframes }, (_, i) => ({ time: i / keyframes, x: i, y: 0 })),
      triggers: [{ time: 0, kind: "startContinuous" }],
    },
  });
  assert.ok(bigConfig.length > memory.buffer.byteLength, "config is not larger than linear memory");
  applyConfig(sim, bigConfig);

  // Precondition, not the property under test: the growth actually happened
  // and detached the earlier view. If this fires, the test has stopped
  // exercising detachment; readBuffer has not broken.
  assert.equal(before.length, 0, "setConfig did not grow linear memory, so this test no longer exercises detachment");

  const after = readBuffer(sim, mod);
  assert.equal(after.length, expected.length, "readBuffer returned a detached or stale view");
  assert.deepEqual(Array.from(after), expected, "the rebuilt view does not read the same particles");
  sim.free();
});

test("a view survives linear memory growing for any reason", () => {
  // The same property with the growth forced rather than incidental:
  // growing memory from here is exactly what any allocation inside the
  // module may do, and it detaches every existing view. This is the test
  // that catches a cached view no matter how set_config allocates.
  const sim = simulateSomeParticles();
  const before = readBuffer(sim, mod);
  assert.ok(before.length > 0, "test is vacuous with an empty buffer");
  const expected = Array.from(before);

  mod.wasmMemory().grow(1);
  assert.equal(before.length, 0, "growing memory did not detach the old view");

  const after = readBuffer(sim, mod);
  assert.equal(after.length, expected.length, "readBuffer returned a detached or stale view");
  assert.deepEqual(Array.from(after), expected, "the rebuilt view does not read the same particles");
  sim.free();
});

test("an invalid config is rejected with a message, not a crash", () => {
  const sim = new mod.BrightFx(1n);
  const envelope = JSON.parse(sim.setConfig("{ not json"));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /invalid JSON/);
  sim.free();
});

test("a newer schemaVersion is rejected clearly", () => {
  const sim = new mod.BrightFx(1n);
  const future = { ...JSON.parse(configJson), schemaVersion: 999 };
  const envelope = JSON.parse(sim.setConfig(JSON.stringify(future)));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /unsupported schemaVersion 999/);
  sim.free();
});

test("the frame fixture is not vacuous", () => {
  assert.ok(frameExpected.nonzeroPixels > 500, "frame fixture is vacuous");
  assert.equal(frameBytes.length, frameExpected.width * frameExpected.height * 4);
});

test("the render protocol reproduces the Rust frame", () => {
  const sim = new mod.BrightFx(BigInt(frameExpected.seed));
  applyConfig(sim, frameConfigJson);
  const viewport = JSON.parse(sim.setViewport(frameExpected.width, frameExpected.height, frameExpected.scale));
  assert.equal(viewport.ok, true, `viewport rejected: ${viewport.error}`);

  drive(sim, frameExpected);
  sim.render();

  assertFrameMatches(sim, frameExpected, frameBytes);
  sim.free();
});

// The first is made of particles; the others are surfaces alone, and their
// frames must match to the byte.
for (const [name, what] of [["ffi-layers", "a layered effect"], ["ffi-surface", "an effect of surfaces alone"], ["ffi-bloom", "an effect with bloom"], ["ffi-seal", "seals and petals"]]) test(`${what} reproduces the Rust buffer, layer ranges, and frame`, () => {
  const layersConfigJson = readFileSync(join(fixtures, `${name}.config.json`), "utf8");
  const layersExpected = JSON.parse(readFileSync(join(fixtures, `${name}.expected.json`), "utf8"));
  const layersBytes = new Uint8Array(readFileSync(join(fixtures, layersExpected.rgbaFile)));
  assert.ok(layersExpected.nonzeroPixels > 500, "layered fixture is vacuous");
  const sim = new mod.BrightFx(BigInt(layersExpected.seed));
  assert.equal(sim.layerCount(), 1, "the default config is one layer");
  assert.equal(sim.duration(), -1, "the default config has no track");
  assert.equal(sim.hasContent(), false);

  applyConfig(sim, layersConfigJson);
  unwrap(sim.setViewport(layersExpected.width, layersExpected.height, layersExpected.scale), "viewport");
  for (const time of layersExpected.seekTimes) sim.seek(time);
  assertBufferMatches(sim, layersExpected);
  const layers = Array.from({ length: sim.layerCount() }, (_, i) => ({
    start: sim.layerParticleStart(i),
    count: sim.layerParticleCount(i),
  }));
  assert.deepEqual(layers, layersExpected.layers);
  assert.equal(sim.layerParticleCount(layers.length), 0, "a layer that does not exist has particles");
  assert.equal(sim.duration(), layersExpected.duration);
  assert.equal(sim.hasContent(), true);

  sim.render();
  assertFrameMatches(sim, layersExpected, layersBytes);
  sim.free();
});

test("a frame view survives setViewport growing linear memory", () => {
  const sim = new mod.BrightFx(1n);
  applyConfig(sim, frameConfigJson);
  sim.setEmitter(50, 50, 1.5, 0, true);
  for (let i = 0; i < 40; i++) sim.advance(0.015625);
  sim.setViewport(64, 64, 1);
  sim.render();
  const before = readFrame(sim, mod);
  assert.ok(before.some((b) => b !== 0), "test is vacuous with an empty frame");

  for (let i = 0; i < 20; i++) sim.setViewport(256 + i, 256, 1);
  sim.render();
  const after = readFrame(sim, mod);
  assert.equal(after.length, 275 * 256 * 4, "readFrame returned a stale view");
  sim.free();
});

test("the cue generator reproduces the Rust output byte for byte through wasm", () => {
  const actual = mod.generateCueTracks(cueInputJson);
  assert.equal(actual + "\n", cueExpectedText, "wasm and native serialized the jobs differently");
  const envelope = JSON.parse(actual);
  assert.equal(envelope.ok, true, envelope.error);
  assert.equal(envelope.jobs.length, 4);
});

test("the cue generator rejects bad input with an envelope", () => {
  const envelope = JSON.parse(mod.generateCueTracks("{ nope"));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /invalid cue input/);
});

test("the cue generator rejects a bad cue table with an envelope, not ok:true", () => {
  // An inverted cue would bake a lineup window whose Stop precedes its
  // Start; the sorted replay in seek would then emit to the end of the song.
  const input = JSON.parse(cueInputJson);
  input.cues[3].t = [37.899, 35.185];
  const envelope = JSON.parse(mod.generateCueTracks(JSON.stringify(input)));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /cue input rejected: cue 3/);
});

test("fitTrack rescales a track and round-trips", () => {
  const there = unwrap(mod.fitTrack(seekConfigJson, 1920, 1080, 1080, 1920));
  const back = unwrap(mod.fitTrack(JSON.stringify(there.config), 1080, 1920, 1920, 1080));
  const original = JSON.parse(seekConfigJson).emitterTrack.keyframes;
  back.config.emitterTrack.keyframes.forEach((k, i) => {
    assert.ok(Math.abs(k.x - original[i].x) < 1e-3 && Math.abs(k.y - original[i].y) < 1e-3, `keyframe ${i} drifted`);
  });
  assert.equal(there.config.emitterTrack.keyframes[2].x, 120 * (1080 / 1920));
});

test("fitTrack refuses a missing dimension instead of writing null keyframes", () => {
  // wasm-bindgen passes `undefined` straight through as NaN.
  const envelope = JSON.parse(mod.fitTrack(seekConfigJson, 1920, 1080, undefined, 1080));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /to\.width/);
});

test("fitTrack applies the same schemaVersion gate as setConfig", () => {
  const config = { ...JSON.parse(seekConfigJson), schemaVersion: 999 };
  const envelope = JSON.parse(mod.fitTrack(JSON.stringify(config), 1920, 1080, 1080, 1920));
  assert.equal(envelope.ok, false);
  assert.match(envelope.error, /unsupported schemaVersion 999/);
});

console.log("node harness: all checks passed");
