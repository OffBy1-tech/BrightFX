// The component adds nothing: a Remotion still at frame 30 (t = 1.0 s) is
// compared against the wrapper's own frame at seek(1.0). Chrome stores
// canvas pixels premultiplied and unpremultiplies on PNG export, so the
// comparison is made in premultiplied space with a small tolerance.
import { after, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import util from "node:util";
import { bundle } from "@remotion/bundler";
import { getCompositions, openBrowser, renderFrames } from "@remotion/renderer";
import { PNG } from "pngjs";
import { BrightFX } from "brightfx-js";
import { webpackOverride } from "./webpack-override.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = join(here, "..");
const fixtures = join(pkg, "..", "..", "core", "fixtures");
const config = JSON.parse(readFileSync(join(fixtures, "ffi-seek.config.json"), "utf8"));
const layersConfig = JSON.parse(readFileSync(join(fixtures, "ffi-layers.config.json"), "utf8"));
const surfaceConfig = JSON.parse(readFileSync(join(fixtures, "ffi-surface.config.json"), "utf8"));
const shared = JSON.parse(readFileSync(join(here, "fixtures", "probe-effects.json"), "utf8"));
const withTriggers = (triggers) => ({ ...config, emitterTrack: { ...config.emitterTrack, triggers } });
const FRAME = 30;
const FPS = 30;
const W = 200;
const H = 120;
const SEED = 42;

// Remotion resolves its project root and its Chrome download cache from
// the cwd, so run from the package wherever the test was started from.
process.chdir(pkg);

// A browser that Remotion closes is reopened on the next request. On a tab
// crash Remotion closes the browser it was handed and renders on in one of
// its own; without this, every render after the crash would fail on the
// closed browser, not just the one that crashed. Nothing closes Remotion's
// own, which would keep this process running for good, so `npm test` passes
// --test-force-exit: on exit, Remotion closes every browser it started.
let browser = null;
async function liveBrowser() {
  if (!browser) {
    const opened = await openBrowser("chrome", { logLevel: "error" });
    const forget = () => {
      if (browser === opened) browser = null;
    };
    opened.once("closed", forget);
    opened.once("closed-silent", forget);
    browser = opened;
  }
  return browser;
}
after(() => browser?.close({ silent: true }));

// The compositions are bundled once, into the gitignored test/out, and
// rendered in one browser, each render in its own tab. Bundling in-process
// hands over the tab's console as it was logged, rather than as the CLI
// formats and routes it.
const [serveUrl] = await Promise.all([
  bundle({ entryPoint: join(here, "src", "index.ts"), rootDir: pkg, outDir: join(here, "out", "bundle"), webpackOverride }),
  liveBrowser(),
]);
const compositions = new Map(
  (await getCompositions(serveUrl, { puppeteerInstance: await liveBrowser(), logLevel: "error" })).map((c) => [c.id, c]),
);

// Frames `from..to` rendered in one tab, one after another, so the
// component stays mounted across them the way it does in a real render.
// `scale` is Remotion's scale, which sets the page's devicePixelRatio.
// With `pixels: false` no frame is captured, for a test that reads only
// the logs.
//
// Returns, in order, every setBounds/setViewport call made while rendering
// (`calls`), HookTest's record of the size of each simulation it got
// (`uses`), and the tab's whole console output (`output`). Reading `calls`
// checks that there are some, at the page's devicePixelRatio; `frames`
// decodes the PNGs when first read, and only at scale 1: the probe helpers
// assume W x H.
//
// Remotion itself prints each console line it can trace to the bundle
// through its source map, at that line's own level whatever the logLevel,
// so a passing run shows the tag lines and the tab's warnings too. The
// public renderFrames has no option to turn that off.
async function render(id, from, to, { scale = 1, pixels = true } = {}) {
  assert.ok(Number.isInteger(from) && Number.isInteger(to) && to >= from, `bad frame range ${from}..${to}`);
  const composition = compositions.get(id);
  assert.ok(composition, `no composition ${id}`);
  const lines = [];
  const buffers = [];
  await renderFrames({
    serveUrl,
    composition,
    puppeteerInstance: await liveBrowser(),
    inputProps: {},
    frameRange: [from, to],
    concurrency: 1,
    scale,
    imageFormat: pixels ? "png" : "none",
    outputDir: null,
    logLevel: "error",
    onStart: () => {},
    onFrameUpdate: () => {},
    onFrameBuffer: pixels ? (buffer, frame) => buffers.push({ frame, buffer }) : undefined,
    onBrowserLog: ({ text }) => lines.push(text),
  });

  // A tab Remotion replaces after a crash remounts the composition and
  // sizes a new simulation, which the exact-count checks would blame on
  // the hook.
  const pages = loggedJson(lines, shared.pageLogTag);
  assert.equal(pages.length, 1, `${id}: rendered in ${pages.length} page loads, so the logs are not one mount's`);
  if (pixels) {
    assert.equal(buffers.length, to - from + 1, `expected ${to - from + 1} frames, got ${buffers.length}`);
    buffers.sort((x, y) => x.frame - y.frame);
  }
  let frames;
  return {
    get calls() {
      const calls = loggedJson(lines, shared.callLogTag);
      // Every composition sizes a simulation; none logged means the probe
      // patch is not wired, and every call check would be vacuous.
      assert.ok(calls.length > 0, `${id}: no setBounds/setViewport call was logged`);
      assert.ok(
        calls.every((c) => c.dpr === scale),
        `${id}: devicePixelRatio was ${calls.map((c) => c.dpr)}, not the scale of ${scale}`,
      );
      return calls;
    },
    uses: loggedJson(lines, shared.useLogTag),
    output: lines.join("\n"),
    get frames() {
      assert.ok(pixels, `${id}: rendered with pixels: false`);
      assert.equal(scale, 1, `${id}: frames are decoded at scale 1 only`);
      return (frames ??= buffers.map(({ buffer }) => PNG.sync.read(buffer)));
    },
  };
}

const still = async (id, frame = FRAME) => (await render(id, frame, frame)).frames[0];

// The JSON after `tag` on each console line that starts with it.
function loggedJson(lines, tag) {
  const marker = `${tag} `;
  return lines
    .filter((line) => line.startsWith(marker))
    .map((line) => {
      try {
        return JSON.parse(line.slice(marker.length));
      } catch (error) {
        throw new Error(`unparsable ${tag} line: ${line}`, { cause: error });
      }
    });
}

// A sizing call's arguments as compared. A setViewport that leaves out its
// scale reads as passing the default of 1; any scale that was passed,
// including a NaN (logged as `js("NaN")`), is compared as it is. Null args
// (a simulation never sized) stay null.
// A value JSON cannot carry, as test/src/probes.ts logs it.
const js = (spelling) => ({ $js: spelling });
const sizeArgs = (method, args) => (method === "setViewport" && args?.length === 2 ? [...args, 1] : args);
// The calls' method and sizes, without the devicePixelRatio.
const sizing = (calls) => calls.map(({ method, args }) => ({ method, args: sizeArgs(method, args) }));

const painted = (png) => {
  let n = 0;
  for (let i = 3; i < png.data.length; i += 4) if (png.data[i] > 0) n++;
  return n;
};

// Probe markers (see test/src/Root.tsx): squares pinned to the bottom-right
// corner, revealed when the component calls the probed Simulation method.
const PROBE_BOX_W = Math.max(...Object.values(shared.probes).map((p) => p.right)) + shared.probeSize;
const inProbeBox = (x, y) => x >= W - PROBE_BOX_W && y >= H - shared.probeSize;
function probePixel(png, name) {
  const { right } = shared.probes[name];
  const i = ((H - shared.probeSize / 2) * W + (W - right - shared.probeSize / 2)) * 4;
  return png.data.subarray(i, i + 4);
}
function probeShown(png, name) {
  const px = probePixel(png, name);
  return px[3] > 200 && shared.probes[name].color.every((c, k) => Math.abs(px[k] - c) < 40);
}

const engine = await BrightFX.init(readFileSync(join(pkg, "..", "brightfx-js", "wasm", "brightfx_wasm_bg.wasm")));

function referenceSim(effect = config, frame = FRAME, scale = 1) {
  const sim = engine.create(SEED);
  assert.equal(sim.setConfig(effect).ok, true);
  assert.equal(sim.setViewport(W, H, scale).ok, true);
  sim.seek(frame / FPS);
  return sim;
}

// How many pixels of `png` differ from the wrapper's own frame at `frame`,
// compared in premultiplied space, outside the probe box.
function differingFromReference(png, frame = FRAME, effect = config, scale = 1) {
  const sim = referenceSim(effect, frame, scale);
  sim.render();
  const expected = sim.frame().data;
  sim.dispose();
  let differing = 0;
  let painted = 0;
  for (let i = 0; i < expected.length; i += 4) {
    if (inProbeBox((i / 4) % W, Math.floor(i / 4 / W))) continue;
    const ea = expected[i + 3];
    const aa = png.data[i + 3];
    if (ea > 0) painted++;
    let off = Math.abs(ea - aa) > 2;
    for (let c = 0; c < 3 && !off; c++) {
      off = Math.abs(Math.round((expected[i + c] * ea) / 255) - Math.round((png.data[i + c] * aa) / 255)) > 6;
    }
    if (off) differing++;
  }
  assert.ok(painted > 200, `reference frame is vacuous: ${painted} painted pixels`);
  return differing;
}

const DIFF_BUDGET = Math.ceil(W * H * 0.01);

test("frame mode still equals the wrapper's frame", async () => {
  const png = await still("FrameModeTest");
  assert.equal(png.width, W);
  assert.equal(png.height, H);
  assert.ok(probeShown(png, "raster"), "render()/frame() never ran: the probe is not wired, so the empty-frame test proves nothing");
  const differing = differingFromReference(png);
  assert.ok(differing <= DIFF_BUDGET, `${differing} pixels differ beyond tolerance`);
});

test("sprite mode still has a glyph at every visible particle, and nowhere else", async () => {
  const png = await still("SpriteModeTest");
  const sim = referenceSim();
  const particles = sim
    .particleList()
    .filter((p) => p.a > 0.5 && p.x >= 2 && p.x < W - 2 && p.y >= 2 && p.y < H - 2);
  assert.ok(particles.length > 5, `test is vacuous: ${particles.length} particles in frame`);
  for (const p of particles) {
    const x = Math.round(p.x);
    const y = Math.round(p.y);
    const i = (y * W + x) * 4;
    assert.ok(
      png.data[i] > 200 && png.data[i + 1] < 60 && png.data[i + 3] > 100,
      `no red glyph at (${x}, ${y}): rgba(${png.data[i]}, ${png.data[i + 1]}, ${png.data[i + 2]}, ${png.data[i + 3]})`,
    );
  }
  // A glyph is 4 px square and may be turned, so its corners reach under 3 px.
  const all = sim.particleList();
  for (let i = 0; i < png.data.length; i += 4) {
    if (png.data[i + 3] === 0) continue;
    const [x, y] = [((i / 4) % W) + 0.5, Math.floor(i / 4 / W) + 0.5];
    assert.ok(all.some((p) => Math.hypot(p.x - x, p.y - y) < 4), `something is drawn at (${x}, ${y}), away from every particle`);
  }
  sim.dispose();
});

test("frame mode at a scale equals the wrapper's frame at it", async () => {
  const png = await still("ScaledFrameTest");
  const differing = differingFromReference(png, FRAME, config, 1.5);
  assert.ok(differing <= DIFF_BUDGET, `${differing} pixels differ beyond tolerance`);
  assert.ok(differingFromReference(png) > DIFF_BUDGET, "vacuous: the scale changes nothing");
});

test("sprite mode at a scale scales the bounds, and each particle's place and size", async () => {
  const { calls, frames: [png] } = await render("ScaledSpriteTest", FRAME, FRAME);
  assert.deepEqual(sizing(calls), [{ method: "setBounds", args: [W / 1.5, H / 1.5] }]);
  const sim = referenceSim(config, FRAME, 1.5);
  const particles = sim.particleList().map((p) => ({ x: p.x * 1.5, y: p.y * 1.5, size: p.size * 1.5, a: p.a }));
  sim.dispose();
  const red = (x, y) => {
    const i = (Math.floor(y) * W + Math.floor(x)) * 4;
    return png.data[i] > 200 && png.data[i + 3] > 80;
  };
  const inside = particles.filter((p) => p.a > 0.5 && p.size > 5 && p.x > 24 && p.x < W - 24 && p.y > 0 && p.y < H);
  assert.ok(inside.length > 3, `vacuous: ${inside.length} particles in frame`);
  for (const p of inside) {
    const near = 2 * p.size - 2;
    assert.ok(red(p.x, p.y) && red(p.x - near, p.y) && red(p.x + near, p.y), `no glyph ${4 * p.size} px wide at (${p.x}, ${p.y})`);
  }
});

test("a layered effect draws the wrapper's frame", async () => {
  const differing = differingFromReference(await still("LayeredFrameTest"), FRAME, layersConfig);
  assert.ok(differing <= DIFF_BUDGET, `${differing} pixels differ beyond tolerance`);
});

test("an effect of surfaces alone draws the wrapper's frame", async () => {
  const sim = referenceSim(surfaceConfig);
  assert.equal(sim.particleCount(), 0);
  sim.dispose();
  const png = await still("SurfaceFrameTest");
  assert.ok(painted(png) > 500, "nothing was drawn for a frame with no particles");
  const differing = differingFromReference(png, FRAME, surfaceConfig);
  assert.ok(differing <= DIFF_BUDGET, `${differing} pixels differ beyond tolerance`);
});

test("sprite mode says once which surfaces it skips, and that it ignores bloom", async () => {
  const { output } = await render("SurfaceSpriteTest", FRAME, FRAME + 2, { pixels: false });
  assert.deepEqual(output.match(/sprite mode cannot draw .*/g), [
    "sprite mode cannot draw surface layers, so these are skipped: halo, wave, echo",
  ]);
  assert.equal(output.match(/the effect's bloom is ignored/g)?.length, 1);
});

test("sprite mode tells render which layer a particle is in", async () => {
  const png = await still("LayeredSpriteTest");
  const sim = referenceSim(layersConfig);
  const particles = sim.particleList().filter((p) => p.a > 0.3 && p.x >= 2 && p.x < W - 2 && p.y >= 2 && p.y < H - 2);
  sim.dispose();
  // Later particles are drawn over earlier ones, so check only those that
  // no particle of another layer comes near.
  const alone = particles.filter((p) =>
    particles.every((q) => q.layer === p.layer || Math.max(Math.abs(p.x - q.x), Math.abs(p.y - q.y)) > 6),
  );
  const { layers } = layersConfig;
  for (const [index, channel] of [[0, 2], [2, 0]]) {
    assert.equal(shared.layerColors[layers[index].id], channel === 2 ? "#0000ff" : "#ff0000");
    const mine = alone.filter((p) => p.layer === index);
    assert.ok(mine.length > 3, `vacuous: ${mine.length} particles of layer ${index} stand alone`);
    for (const p of mine) {
      const i = (Math.round(p.y) * W + Math.round(p.x)) * 4;
      const rgba = png.data.subarray(i, i + 4);
      assert.ok(rgba[3] > 50 && rgba[channel] > 200 && rgba[2 - channel] < 60, `layer ${index} at (${p.x}, ${p.y}) is rgba(${rgba})`);
    }
  }
});

test("frame mode skips rasterizing a frame with no particles and draws nothing", async () => {
  const sim = referenceSim(withTriggers(shared.lateStartTriggers));
  assert.equal(sim.particleCount(), 0, "test is vacuous: the late effect has particles at the still's time");
  sim.dispose();

  const png = await still("EmptyFrameTest");
  assert.ok(probeShown(png, "seek"), "seek never ran, so no sim-backed render happened and this proves nothing");
  assert.ok(!probeShown(png, "raster"), "render() or frame() ran for a frame with no particles");
  const drawn = [...Array(W * H).keys()].filter((p) => !inProbeBox(p % W, Math.floor(p / W)) && png.data[p * 4 + 3] > 0);
  assert.equal(drawn.length, 0, `${drawn.length} pixels drawn for a frame with no particles`);
});

test("past the track's duration nothing is seeked, rasterized, or drawn", async () => {
  const frame = 75; // 2.5 s; the seek fixture's track is 2 s long
  assert.ok(frame / FPS > config.emitterTrack.duration);
  const sim = referenceSim(config, frame);
  assert.ok(sim.particleCount() > 0, "test is vacuous: seek past the end would not have frozen any particles");
  sim.dispose();

  const png = await still("PastTrackEndTest", frame);
  assert.ok(!probeShown(png, "seek"), "seek ran past the track's end");
  assert.ok(!probeShown(png, "raster"), "render() or frame() ran past the track's end");
  assert.equal(painted(png), 0, "a frozen frame was drawn past the track's end");
});

test("a canvas left from an earlier frame does not survive into an empty one", async () => {
  // One burst at 0.5 s; render across the frame where its particles have
  // all died, in one tab, so the canvas that drew them is still mounted.
  const effect = withTriggers(shared.burstOnceTriggers);
  const from = 16;
  const to = 59;
  const counts = [];
  for (let f = from; f <= to; f++) {
    const sim = referenceSim(effect, f);
    counts.push(sim.particleCount());
    sim.dispose();
  }
  const firstEmpty = counts.findIndex((c, i) => c === 0 && counts.slice(i).every((n) => n === 0));
  assert.ok(firstEmpty > 0 && counts[0] > 0, `test is vacuous: particle counts ${counts.join(",")}`);

  const { frames } = await render("BurstRangeTest", from, to);
  assert.ok(frames.slice(0, firstEmpty).some((png) => painted(png) > 0), "no frame before the burst died drew anything");
  frames.slice(firstEmpty).forEach((png, i) => {
    assert.equal(painted(png), 0, `frame ${from + firstEmpty + i} has no particles but shows ${painted(png)} pixels`);
  });
});

test("switching from sprite to frame mode mid-render draws the frame-mode frame", async () => {
  // Sprite mode before the switch frame, frame mode from it, in one tab,
  // so the switch frame starts out holding the sprite-mode simulation.
  const from = shared.switchFrame - 5;
  const to = shared.switchFrame + 5;
  const { frames, calls } = await render("ModeSwitchTest", from, to);
  frames.forEach((png, i) => assert.ok(painted(png) > 0, `frame ${from + i} drew nothing`));
  assert.deepEqual(sizing(calls), [
    { method: "setBounds", args: [W, H] },
    { method: "setViewport", args: [W, H, 1] },
  ]);
  for (let f = shared.switchFrame; f <= to; f++) {
    const differing = differingFromReference(frames[f - from], f);
    assert.ok(differing <= DIFF_BUDGET, `frame ${f}: ${differing} pixels differ beyond tolerance`);
  }
});

test("the mode switch sizes the same way at devicePixelRatio 2", async () => {
  // The pixel comparison above needs scale 1; this checks only the calls,
  // so a rebuilt viewport scaled to device pixels shows here.
  const { calls } = await render("ModeSwitchTest", shared.switchFrame - 1, shared.switchFrame + 1, { scale: 2, pixels: false });
  assert.deepEqual(sizing(calls), [
    { method: "setBounds", args: [W, H] },
    { method: "setViewport", args: [W, H, 1] },
  ]);
});

// The initial-size checks run at scale 2, where the page's
// devicePixelRatio is 2 (reading `calls` checks that it was): the simulation works
// in the composition's own units either way, so these also catch a size
// scaled to device pixels. The size-change test does the same for the
// rebuild path.
test("sprite mode gives the simulation the composition's bounds, once", async () => {
  // With W and H distinct, a swapped size shows up here.
  assert.ok(W !== H, `test is vacuous: ${W}x${H} cannot show a swap`);
  const { calls } = await render("SpriteModeTest", FRAME, FRAME + 1, { scale: 2, pixels: false });
  assert.deepEqual(sizing(calls), [{ method: "setBounds", args: [W, H] }]);
});

test("frame mode leaves the bounds to setViewport", async () => {
  // That this composition rasterizes is the first test's check.
  const { calls } = await render("FrameModeTest", FRAME, FRAME + 1, { scale: 2, pixels: false });
  assert.deepEqual(sizing(calls), [{ method: "setViewport", args: [W, H, 1] }]);
});

test("a rejected bounds size is passed on, warned about, and does not cancel the render", async () => {
  // A host measuring a container before layout passes 0. It must reach
  // setBounds (not be mistaken for "no bounds") and must not abort the
  // render: the next layout pass brings the real size.
  const { calls, uses, output } = await render("ZeroBoundsTest", FRAME, FRAME + 1, { pixels: false });
  assert.deepEqual(sizing(calls), [{ method: "setBounds", args: [0, 0] }]);
  assert.match(output, /BrightFX bounds rejected/, "the rejected size was not warned about");
  assert.ok(uses.length > 0, "the hook never returned a simulation");
});

test("NaN bounds without a viewport reach setBounds as NaN and do not keep the hook from loading", async () => {
  const { calls, uses, output } = await render("NaNBoundsTest", FRAME, FRAME + 1, { pixels: false });
  assert.deepEqual(sizing(calls), [{ method: "setBounds", args: [js("NaN"), js("NaN")] }]);
  assert.match(output, /BrightFX bounds rejected/, "the rejected size was not warned about");
  assert.ok(uses.length > 0, "a NaN bounds left the hook returning null");
  assert.ok(
    uses.every((u) => util.isDeepStrictEqual(u.args, [js("NaN"), js("NaN")])),
    `the hook returned a simulation sized ${JSON.stringify(uses.map((u) => u.args))}`,
  );
});

test("bounds ignored beside a viewport cannot keep the hook from loading", async () => {
  const { calls, uses } = await render("ViewportNaNBoundsTest", FRAME, FRAME + 1, { pixels: false });
  assert.ok(uses.length > 0, "a NaN bounds next to a viewport left the hook returning null");
  assert.deepEqual(sizing(calls), [{ method: "setViewport", args: [W, H, 1] }]);
});

test("a size that changes mid-render rebuilds the simulation for the new one", async (t) => {
  // Bounds 0x0 before the switch frame, 640x360 from it; a viewport 100x60,
  // then 640x360. The simulation built for the first size must be
  // replaced, once, and from the switch frame on the hook must return only
  // the new one. At scale 2, so the rebuild is also checked against
  // device pixels.
  const { switchFrame } = shared;
  for (const [id, method, first, second] of [
    ["GrowingBoundsTest", "setBounds", [0, 0], [640, 360]],
    ["GrowingViewportTest", "setViewport", [100, 60, 1], [640, 360, 1]],
  ]) {
    await t.test(id, async () => {
      const { calls, uses } = await render(id, switchFrame - 2, switchFrame + 2, { scale: 2, pixels: false });
      assert.deepEqual(sizing(calls), [{ method, args: first }, { method, args: second }]);
      for (let f = switchFrame - 2; f <= switchFrame + 2; f++) {
        const got = uses.filter((u) => u.frame === f).map((u) => sizeArgs(method, u.args));
        assert.ok(got.length > 0, `frame ${f} has no simulation`);
        assert.deepEqual(got, got.map(() => (f < switchFrame ? first : second)), `frame ${f} used a simulation of the wrong size`);
      }
    });
  }
});
