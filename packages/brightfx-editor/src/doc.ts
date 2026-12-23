// The document being edited, and every change to it. Always layered (schema
// version 6) in memory. A flat file opens as one layer, and is saved flat
// again for as long as one plain layer is all there is.
import type { EffectConfig, EmitterTrack, Layer, LayeredEffectConfig } from "brightfx-js";

export type Track = EmitterTrack;
export type Path = Pick<EmitterTrack, "keyframes" | "triggers">;
export type Keyframe = EmitterTrack["keyframes"][number];
export type Trigger = EmitterTrack["triggers"][number];
export type TriggerKind = Trigger["kind"];
export type Doc = LayeredEffectConfig & { id: string; name: string; emitterTrack: Track };

/** The frame every effect is authored in, in logical px. */
export const FRAME = { width: 1920, height: 1080 };
/** The smallest scale the engine draws at. Smaller previews are shrunk. */
export const MIN_SCALE = 0.25;
export const MAX_LAYERS = 8;
export const MAX_DURATION = 600;
const FLAT_VERSION = 5;
const LAYERED_VERSION = 6;

/** Fields of a flat file that belong to the effect. The rest are its layer's. */
const EFFECT_FIELDS = ["schemaVersion", "id", "name", "category", "description", "author", "icon", "emitterTrack"];
/** Fields a layer has and a flat file does not. */
const LAYER_FIELDS = ["kind", "id", "name", "enabled", "opacity", "delay", "offsetX", "offsetY", "seedKey", "track"];

const center = { x: FRAME.width / 2, y: FRAME.height / 2 };

function defaultTrack(): Track {
  return {
    duration: 4,
    keyframes: [{ time: 0, ...center }],
    triggers: [{ time: 0, kind: "startContinuous" }],
  };
}

/** The document for a parsed file. Throws on what is not an effect at all;
 *  the engine judges the rest. */
export function fromFile(file: unknown): Doc {
  if (typeof file !== "object" || file === null || !("schemaVersion" in file)) {
    throw new Error("This file isn't a BrightFX effect: it has no schemaVersion.");
  }
  const config = structuredClone(file) as Record<string, unknown>;
  if (typeof config.schemaVersion !== "number" || config.schemaVersion > LAYERED_VERSION) {
    throw new Error(`This file is schema version ${config.schemaVersion}. This editor reads versions 1 to ${LAYERED_VERSION}.`);
  }
  const track = { ...defaultTrack(), ...(config.emitterTrack as Track | null) };
  if (config.schemaVersion === LAYERED_VERSION) {
    if (!Array.isArray(config.layers)) throw new Error("This file has no layers.");
    return { ...config, emitterTrack: track } as Doc;
  }
  const effect: Record<string, unknown> = {};
  // Seed key 0 plays the host's own seed, as a flat file does.
  const layer: Record<string, unknown> = { kind: "particles", id: "particles", name: "Particles", seedKey: 0 };
  for (const [key, value] of Object.entries(config)) {
    (EFFECT_FIELDS.includes(key) ? effect : layer)[key] = value;
  }
  return { ...effect, schemaVersion: LAYERED_VERSION, emitterTrack: track, layers: [layer] } as unknown as Doc;
}

/** Whether a flat file can say all of this document. */
export function isFlat(doc: Doc): boolean {
  if (doc.layers.length !== 1 || doc.bloom?.strength) return false;
  const [layer] = doc.layers;
  return (
    layer.kind === "particles" &&
    layer.seedKey === 0 &&
    layer.enabled !== false &&
    (layer.opacity ?? 1) === 1 &&
    !layer.delay &&
    !layer.offsetX &&
    !layer.offsetY &&
    !layer.track
  );
}

export function toFile(doc: Doc): EffectConfig {
  if (!isFlat(doc)) return doc;
  const { layers, bloom: _, ...effect } = doc;
  const body = Object.fromEntries(Object.entries(layers[0]).filter(([key]) => !LAYER_FIELDS.includes(key)));
  return { ...effect, ...body, schemaVersion: FLAT_VERSION } as EffectConfig;
}

const PARTICLES = {
  emitter: {
    spawnRateWhileActive: 0.8,
    spawnBurstSize: 24,
    spawnRateIdle: 0,
    emissionPattern: "radial-burst",
    emissionAngle: 0,
    emissionSpread: 360,
    velocityInheritance: 0,
  },
  shape: "glow-disc",
  blendMode: "lighter",
  glowBloom: true,
  glowRadius: 8,
  initialSpeedMin: 1,
  initialSpeedMax: 5,
  gravityX: 0,
  gravityY: 0,
  drag: 0.98,
  turbulence: 0.1,
  vortexAttraction: 0,
  rotationSpeedMin: 0,
  rotationSpeedMax: 0,
  lifetimeMin: 50,
  lifetimeMax: 110,
  startSize: 6,
  peakSize: 10,
  endSize: 1,
  sizeCurve: "grow-shrink",
  colorMode: "gradient-lifetime",
  primaryColor: "#ffffff",
  secondaryColor: "#9fb0ff",
  accentColor: "#6a4dff",
  rainbowSpeed: 1,
  startAlpha: 1,
  peakAlpha: 1,
  endAlpha: 0,
};

export type NewLayer = "particles" | "ring" | "seal" | "petals";
const SURFACES = {
  ring: { name: "Ring", radius: 220, thickness: 60, primaryColor: "#7a3cff", secondaryColor: "#f3dcff" },
  seal: { name: "Seal", radius: 320, thickness: 2.4, symmetry: 7, period: 12, primaryColor: "#6a3cff", secondaryColor: "#e9ddff" },
  petals: { name: "Petals", radius: 220, thickness: 2.2, symmetry: 8, period: 8, primaryColor: "#ff4f9a", secondaryColor: "#ffe2b0" },
};

export function newLayer(kind: NewLayer, taken: string[]): Layer {
  let n = 1;
  while (taken.includes(`${kind}-${n}`)) n++;
  const id = `${kind}-${n}`;
  if (kind === "particles") return { kind, id, name: `Particles ${n}`, ...structuredClone(PARTICLES) };
  const { name, ...body } = SURFACES[kind];
  return { kind: "surface", id, name: `${name} ${n}`, surface: kind, playback: "continuous", blendMode: "lighter", ...body };
}

export function newDoc(): Doc {
  const layer = { ...newLayer("particles", []), name: "Particles", seedKey: 0 } as Layer;
  return {
    schemaVersion: LAYERED_VERSION,
    id: "untitled",
    name: "Untitled",
    category: "custom",
    description: "",
    icon: "spark",
    emitterTrack: defaultTrack(),
    layers: [layer],
  };
}

export const layerIds = (doc: Doc) => doc.layers.map((layer) => layer.id);

/** `target` with the field at `path` set, or removed when `value` is
 *  `undefined`. Copies only what changes. */
export function setIn<T extends object>(target: T, path: string, value: unknown): T {
  const [key, ...rest] = path.split(".");
  const copy = { ...target } as Record<string, unknown>;
  if (rest.length) copy[key] = setIn((copy[key] ?? {}) as object, rest.join("."), value);
  else if (value === undefined) delete copy[key];
  else copy[key] = value;
  return copy as T;
}

export function getIn(target: object, path: string): unknown {
  return path.split(".").reduce<unknown>((at, key) => (at as Record<string, unknown> | undefined)?.[key], target);
}

export function editLayer(doc: Doc, id: string, path: string, value: unknown): Doc {
  return { ...doc, layers: doc.layers.map((layer) => (layer.id === id ? setIn(layer, path, value) : layer)) };
}

export function addLayer(doc: Doc, layer: Layer): Doc {
  return doc.layers.length < MAX_LAYERS ? { ...doc, layers: [...doc.layers, layer] } : doc;
}

/** A copy just in front of the layer, with a new id and so its own seed. */
export function duplicateLayer(doc: Doc, id: string): Doc {
  const index = layerIds(doc).indexOf(id);
  if (index < 0 || doc.layers.length >= MAX_LAYERS) return doc;
  const source = doc.layers[index];
  let n = 2;
  while (layerIds(doc).includes(`${id}-${n}`)) n++;
  const copy = { ...structuredClone(source), id: `${id}-${n}`, name: `${source.name ?? id} copy` };
  delete copy.seedKey;
  return { ...doc, layers: doc.layers.toSpliced(index + 1, 0, copy) };
}

export function removeLayer(doc: Doc, id: string): Doc {
  return { ...doc, layers: doc.layers.filter((layer) => layer.id !== id) };
}

/** Moves a layer toward the front (1) or the back (-1). */
export function moveLayer(doc: Doc, id: string, by: 1 | -1): Doc {
  const from = layerIds(doc).indexOf(id);
  const to = from + by;
  if (from < 0 || to < 0 || to >= doc.layers.length) return doc;
  return { ...doc, layers: doc.layers.toSpliced(from, 1).toSpliced(to, 0, doc.layers[from]) };
}

/** The path a layer follows: its own, or the effect's. `null` is the
 *  effect's. */
export function pathOf(doc: Doc, owner: string | null): Path {
  return doc.layers.find((layer) => layer.id === owner)?.track ?? doc.emitterTrack;
}

export function setPath(doc: Doc, owner: string | null, path: Path): Doc {
  if (doc.layers.some((layer) => layer.id === owner && layer.track)) return editLayer(doc, owner!, "track", path);
  return { ...doc, emitterTrack: { ...doc.emitterTrack, ...path } };
}

export type ItemList = "keyframes" | "triggers";

/** Puts `item` in time order, in place of the one at `replace` if given.
 *  Returns the path and where the item ended up. */
export function placeItem(path: Path, list: ItemList, item: Keyframe | Trigger, replace?: number): [Path, number] {
  const others = (path[list] as (Keyframe | Trigger)[]).filter((_, i) => i !== replace);
  let index = others.findIndex((other) => other.time > item.time);
  if (index < 0) index = others.length;
  // Among equals an item keeps its place, so a drag does not swap them.
  while (replace !== undefined && index > replace && others[index - 1]?.time === item.time) index--;
  return [{ ...path, [list]: others.toSpliced(index, 0, item) }, index];
}

export function removeItem(path: Path, list: ItemList, index: number): Path {
  return { ...path, [list]: (path[list] as unknown[]).filter((_, i) => i !== index) } as Path;
}

/** Where the emitter is at `time`: straight lines between keyframes. */
export function positionAt(path: Path, time: number): { x: number; y: number } {
  const { keyframes } = path;
  if (!keyframes.length) return { x: 0, y: 0 };
  const next = keyframes.findIndex((keyframe) => keyframe.time > time);
  if (next === 0) return { x: keyframes[0].x, y: keyframes[0].y };
  const a = keyframes[next < 0 ? keyframes.length - 1 : next - 1];
  if (next < 0) return { x: a.x, y: a.y };
  const b = keyframes[next];
  const k = (time - a.time) / (b.time - a.time);
  return { x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k };
}

/** A name as the file's id and name: "Moon Seal!" to "moon-seal". */
export function slug(name: string): string {
  return name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "untitled";
}
