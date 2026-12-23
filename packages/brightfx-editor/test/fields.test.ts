// The panel's limits are the engine's: every number accepts its ends, and the
// engine reports one just past them.
import { before, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { BrightFX } from "brightfx-js";
import { getIn, newDoc, newLayer, setIn, type Doc } from "../src/doc.ts";
import { BLOOM, layerGroups, type Field, type NumberField } from "../src/fields.ts";

let engine: BrightFX;
before(async () => {
  engine = await BrightFX.init(readFileSync(fileURLToPath(import.meta.resolve("brightfx-js/brightfx_wasm_bg.wasm"))));
});

function clamped(doc: Doc): string[] {
  const sim = engine.create(1);
  const result = sim.setConfig(doc);
  sim.dispose();
  assert.ok(result.ok, JSON.stringify(result));
  return result.clamped;
}

type Body = Record<string, unknown>;
const bodies: Body[] = [
  ...["single", "gradient-lifetime", "speed-responsive", "random-palette", "multi-palette", "rainbow-cycle"].map((colorMode) => ({
    ...newLayer("particles", []), colorMode, initialSpeedMin: 0, rotationSpeedMin: -10, lifetimeMin: 10, initialSpeedMax: 15, rotationSpeedMax: 10, lifetimeMax: 300,
  })),
  ...(["ring", "seal", "petals"] as const).flatMap((kind) => ["continuous", "burst"].map((playback) => ({ ...newLayer(kind, []), playback, life: 1 }))),
];
const fieldsOf = (body: Body) => layerGroups(body).flatMap((group) => group.fields);

test("every number's limits are the engine's", () => {
  const checkEnds = (field: NumberField, at: (value: number) => Doc) => {
    const past = Math.max(1, field.step);
    for (const [end, beyond] of [[field.min, field.min - past], [field.max, field.max + past]]) {
      assert.deepEqual(clamped(at(end)), [], `${field.path} at ${end}`);
      // A count cannot be negative in a file at all, so the engine refuses it.
      const count = ["emitter.spawnBurstSize", "symmetry"].includes(field.path);
      if (count && beyond < 0) continue;
      assert.ok(clamped(at(beyond)).some((name) => name.endsWith(field.path)), `${field.path} accepts ${beyond}`);
    }
  };
  for (const body of bodies) {
    for (const field of fieldsOf(body)) {
      if (field.type === "number") checkEnds(field, (value) => ({ ...newDoc(), layers: [setIn(body, field.path, value) as never] }));
    }
  }
  const bloomed = { ...newDoc(), bloom: { strength: 1, radius: 10 } };
  for (const field of BLOOM) checkEnds(field, (value) => setIn(bloomed, field.path, value));
});

test("every choice is one the engine knows", () => {
  for (const body of bodies) {
    for (const field of fieldsOf(body)) {
      if (field.type !== "choice") continue;
      for (const [value] of field.options) {
        // A burst needs a life, and petals three of them.
        const layer: Body = setIn({ life: 1, ...body, symmetry: 5 }, field.path, value);
        assert.deepEqual(clamped({ ...newDoc(), layers: [layer as never] }), [], `${field.path} ${value}`);
      }
    }
  }
});

test("a new layer has every field the panel shows, or a stated default", () => {
  for (const kind of ["particles", "ring", "seal", "petals"] as const) {
    const body = newLayer(kind, []) as Body;
    const missing = fieldsOf(body).filter((field: Field) => getIn(body, field.path) === undefined && (field as NumberField).fallback === undefined);
    assert.deepEqual(missing.map((field) => field.path), kind === "particles" ? [] : ["fadeOut"]);
  }
});
