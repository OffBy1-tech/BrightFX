// Times the layered benchmark scene through the wasm build. The native
// figure is `cargo run --release --example render_bench -p brightfx-core`,
// which draws the same scene.
//
// Run: wasm-pack build core/brightfx-wasm --target nodejs --out-dir pkg-node
//      node core/harnesses/node/bench.mjs [package dir]
//
// The first frames are reported apart from the rest: until the engine has
// optimized the wasm they can be much slower, and a short effect may be
// over by then.
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const pkg = resolve(process.argv[2] ?? join(here, "..", "..", "brightfx-wasm", "pkg-node"));
const { BrightFx } = await import(pathToFileURL(join(pkg, "brightfx_wasm.js")).href);
const scene = JSON.parse(readFileSync(join(here, "..", "..", "brightfx-core", "examples", "layered_bench.json"), "utf8"));

const median = (times) => [...times].sort((a, b) => a - b)[times.length >> 1].toFixed(2).padStart(7);
console.log("layers at 1280x800 in wasm, ms per frame (median)");
console.log("".padEnd(24), "first 10", "first 1 s", "after 2 s", "  worst");
const both = ["surface", "particles"];
for (const [name, kinds, radius] of [
  ["two rings", ["surface"]],
  ["three particle layers", ["particles"]],
  ["all five", both],
  ["with bloom, radius 24", both, 24],
  ["with bloom, radius 100", both, 100],
]) {
  const sim = new BrightFx(7n);
  const bloom = radius && { strength: 0.8, radius };
  const config = JSON.stringify({ ...scene, bloom, layers: scene.layers.filter((layer) => kinds.includes(layer.kind)) });
  for (const result of [sim.setConfig(config), sim.setViewport(1280, 800, 1)]) {
    if (!JSON.parse(result).ok) throw new Error(result);
  }
  sim.seek(1.5);
  const start = performance.now();
  const [early, late, all] = [[], [], []];
  for (let now = start; now - start < 4000; ) {
    sim.render();
    const done = performance.now();
    all.push(done - now);
    if (done - start < 1000) early.push(done - now);
    if (done - start > 2000) late.push(done - now);
    now = done;
  }
  console.log(name.padEnd(24), median(all.slice(0, 10)), median(early).padStart(9), median(late).padStart(9), Math.max(...all).toFixed(2).padStart(7));
  sim.free();
}
