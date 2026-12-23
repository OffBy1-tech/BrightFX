// The document model against the real engine: what the editor holds in memory
// must draw what the file it came from draws, and the file it saves must too.
import { before, test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { BrightFX, type EffectConfig } from "brightfx-js";
import * as model from "../src/doc.ts";
import { edit, redo, start, undo } from "../src/history.ts";

const presets = fileURLToPath(new URL("../../../presets/", import.meta.url));
const files = readdirSync(presets).map((name) => [name, JSON.parse(readFileSync(presets + name, "utf8"))] as const);
let engine: BrightFX;
before(async () => {
  engine = await BrightFX.init(readFileSync(fileURLToPath(import.meta.resolve("brightfx-js/brightfx_wasm_bg.wasm"))));
});

function frame(config: EffectConfig, time = 3): Buffer {
  const sim = engine.create(7);
  assert.deepEqual(sim.setConfig(config), { ok: true, clamped: [], warnings: [] });
  sim.setViewport(480, 270, 0.25);
  sim.seek(time);
  sim.render();
  const { data } = sim.frame();
  sim.dispose();
  assert.ok(data.some((value) => value > 0), "the frame is empty");
  return Buffer.from(data);
}

test("every preset opens to the same frame, and saves as the file it was", () => {
  assert.ok(files.length >= 8);
  for (const [name, file] of files) {
    const doc = model.fromFile(file);
    assert.ok(frame(file).equals(frame(doc)), `${name} draws differently once opened`);
    assert.deepEqual(model.toFile(doc), file, `${name} changed by opening and saving`);
  }
});

test("a new effect, and one of every layer, plays without a complaint", () => {
  let doc = model.newDoc();
  frame(doc, 1);
  frame(model.toFile(doc), 1);
  for (const kind of ["particles", "ring", "seal", "petals"] as const) {
    doc = model.addLayer(doc, model.newLayer(kind, model.layerIds(doc)));
    frame(doc, 1);
  }
  assert.equal(new Set(model.layerIds(doc)).size, 5);
});

test("a file stays flat until something needs layers", () => {
  const doc = model.newDoc();
  const [{ id }] = doc.layers;
  assert.equal(model.toFile(doc).schemaVersion, 5);
  assert.ok(model.isFlat(model.editLayer(doc, id, "glowRadius", 3)));
  for (const [path, value] of [["opacity", 0.5], ["delay", 1], ["offsetX", 5], ["enabled", false], ["seedKey", 9]] as const) {
    const edited = model.editLayer(doc, id, path, value);
    assert.equal(model.toFile(edited), edited, `${path} would be lost`);
  }
  const bloom = { ...doc, bloom: { strength: 1, radius: 10 } };
  assert.equal(model.toFile(bloom), bloom);
});

test("what is not an effect is refused with a reason", () => {
  for (const file of [null, 5, "x", [], {}]) assert.throws(() => model.fromFile(file), /isn't a BrightFX effect/);
  assert.throws(() => model.fromFile({ schemaVersion: 7 }), /version 7/);
  assert.throws(() => model.fromFile({ schemaVersion: 6 }), /no layers/);
});

test("layers are added, copied, moved and removed by id", () => {
  let doc = model.newDoc();
  doc = model.addLayer(doc, model.newLayer("seal", model.layerIds(doc)));
  doc = model.duplicateLayer(doc, "particles-1");
  assert.deepEqual(model.layerIds(doc), ["particles-1", "particles-1-2", "seal-1"]);
  assert.equal(doc.layers[1].seedKey, undefined, "a copy with the same seed would hide the original");
  doc = model.moveLayer(doc, "particles-1", 1);
  assert.deepEqual(model.layerIds(doc), ["particles-1-2", "particles-1", "seal-1"]);
  assert.equal(model.moveLayer(doc, "seal-1", 1), doc);
  assert.deepEqual(model.layerIds(model.removeLayer(doc, "particles-1")), ["particles-1-2", "seal-1"]);
  while (doc.layers.length < model.MAX_LAYERS) doc = model.duplicateLayer(doc, "seal-1");
  assert.equal(model.duplicateLayer(doc, "seal-1"), doc);
  assert.equal(new Set(model.layerIds(doc)).size, 8);
});

test("items stay in time order, and a drag follows the one it holds", () => {
  const key = (time: number, x = 0) => ({ time, x, y: 0 });
  const path = { keyframes: [key(0), key(1, 1), key(2)], triggers: [] };
  const [moved, index] = model.placeItem(path, "keyframes", key(3, 1), 1);
  assert.deepEqual([moved.keyframes.map((k) => k.time), index], [[0, 2, 3], 2]);
  const [same, at] = model.placeItem(path, "keyframes", key(0, 1), 1);
  assert.deepEqual([same.keyframes.map((k) => k.x), at], [[0, 1, 0], 1]);
  const [added, where] = model.placeItem(path, "keyframes", key(0.5));
  assert.deepEqual([added.keyframes.length, where], [4, 1]);
  assert.equal(model.removeItem(path, "keyframes", 1).keyframes.length, 2);
});

test("the path is where the engine puts the emitter", () => {
  const path = { keyframes: [{ time: 1, x: 100, y: 40 }, { time: 3, x: 300, y: 80 }], triggers: [] };
  const doc = model.setPath(model.newDoc(), null, path);
  for (const time of [0, 1, 1.5, 2.5, 3, 3.5]) {
    const sim = engine.create(1);
    const ring = { ...model.newLayer("ring", []), radius: 10, thickness: 4 } as never;
    sim.setConfig({ ...doc, layers: [ring] });
    sim.setViewport(400, 120, 1);
    sim.seek(time);
    sim.render();
    const { data, width } = sim.frame();
    let [sx, sy, sum] = [0, 0, 0];
    for (let i = 3; i < data.length; i += 4) {
      sx += data[i] * ((((i - 3) / 4) % width) + 0.5);
      sy += data[i] * (Math.floor((i - 3) / 4 / width) + 0.5);
      sum += data[i];
    }
    const { x, y } = model.positionAt(path, time);
    assert.ok(Math.hypot(sx / sum - x, sy / sum - y) < 0.2, `at ${time}: ${sx / sum}, ${sy / sum}, not ${x}, ${y}`);
    sim.dispose();
  }
});

test("a layer's own path is edited apart from the effect's", () => {
  const doc = model.newDoc();
  const [{ id }] = doc.layers;
  const path = { keyframes: [{ time: 0, x: 1, y: 2 }], triggers: [] };
  assert.equal(model.setPath(doc, id, path).layers[0].track, undefined, "a layer without a path edits the effect's");
  const own = model.setPath(model.editLayer(doc, id, "track", model.pathOf(doc, id)), id, path);
  assert.deepEqual([own.layers[0].track, own.emitterTrack], [path, doc.emitterTrack]);
});

test("a drag undoes as one edit, and separate edits as their own", () => {
  let history = start(0);
  history = edit(history, 1, "a", 0);
  history = edit(history, 2, "a", 100);
  history = edit(history, 3, "b", 200);
  history = edit(history, 4, "b", 2000);
  assert.deepEqual(history.past, [0, 2, 3]);
  const back = undo(undo(undo(history)));
  assert.equal(back.present, 0);
  assert.equal(undo(back), back);
  assert.equal(redo(redo(redo(back))).present, 4);
  assert.deepEqual(edit(back, 9, "a", 2100).future, []);
});

test("a name makes a file name", () => {
  assert.deepEqual(["Moon Seal!", " Été ", "***"].map(model.slug), ["moon-seal", "e-te", "untitled"]);
});
