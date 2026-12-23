// What the side panel shows for each kind of layer. `min` and `max` are the
// engine's own limits, which `test/fields.test.ts` checks against it.
// `slider` is the range worth dragging through, where that is narrower.
export interface NumberField {
  type: "number";
  path: string;
  label: string;
  min: number;
  max: number;
  step: number;
  slider?: [number, number];
  unit?: string;
  /** Shown while the file leaves the field out. */
  fallback?: number;
}
export interface ChoiceField {
  type: "choice";
  path: string;
  label: string;
  options: [value: string, label: string][];
  fallback?: string;
}
export interface ColorField { type: "color"; path: string; label: string }
export interface ToggleField { type: "toggle"; path: string; label: string }
export interface StopsField { type: "stops"; path: string; label: string }
export type Field = NumberField | ChoiceField | ColorField | ToggleField | StopsField;
export interface Group { title: string; fields: Field[] }
type Body = Record<string, unknown>;

const number = (path: string, label: string, min: number, max: number, step: number, more: Partial<NumberField> = {}): NumberField => ({
  type: "number", path, label, min, max, step, ...more,
});
const color = (path: string, label: string): ColorField => ({ type: "color", path, label });

const BLEND: ChoiceField = {
  type: "choice", path: "blendMode", label: "Blend",
  options: [["lighter", "Add light"], ["source-over", "Normal"], ["screen", "Screen"], ["color-dodge", "Color dodge"]],
};

const PLACEMENT: Group = {
  title: "Placement",
  fields: [
    number("opacity", "Opacity", 0, 1, 0.01, { fallback: 1 }),
    number("delay", "Delay", 0, 600, 0.05, { slider: [0, 5], unit: "s", fallback: 0 }),
    number("offsetX", "Offset across", -100000, 100000, 1, { slider: [-960, 960], unit: "px", fallback: 0 }),
    number("offsetY", "Offset down", -100000, 100000, 1, { slider: [-540, 540], unit: "px", fallback: 0 }),
  ],
};

function particleGroups(layer: Body): Group[] {
  const mode = layer.colorMode;
  const palette = mode === "multi-palette" || mode === "random-palette";
  const colors: Field[] = palette
    ? [{ type: "stops", path: "colorStops", label: "Palette" }]
    : mode === "rainbow-cycle"
      ? [number("rainbowSpeed", "Hue speed", 0, 10, 0.1)]
      : mode === "single"
        ? [color("primaryColor", "Color")]
        : [color("primaryColor", "First"), color("secondaryColor", "Second"), color("accentColor", "Third")];
  return [
    {
      title: "Look",
      fields: [
        {
          type: "choice", path: "shape", label: "Shape",
          options: [
            ["circle", "Circle"], ["glow-disc", "Glow disc"], ["sparkle-star", "Sparkle"], ["ring", "Ring"], ["bubble", "Bubble"],
            ["heart", "Heart"], ["diamond", "Diamond"], ["capsule", "Capsule"], ["shard-crystal", "Shard"], ["plasma-orb", "Plasma orb"],
            ["smoke-puff", "Smoke puff"], ["lightning-bolt", "Lightning"], ["sakura-petal", "Sakura petal"], ["rune", "Rune"],
          ],
        },
        BLEND,
        { type: "toggle", path: "glowBloom", label: "Glow" },
        ...(layer.glowBloom ? [number("glowRadius", "Glow radius", 0, 30, 0.5, { unit: "px" })] : []),
      ],
    },
    {
      title: "Color",
      fields: [
        {
          type: "choice", path: "colorMode", label: "Coloring",
          options: [
            ["single", "One color"], ["gradient-lifetime", "Fades through three"], ["speed-responsive", "By speed"],
            ["random-palette", "One of a palette each"], ["multi-palette", "Fades through a palette"], ["rainbow-cycle", "Rainbow"],
          ],
        },
        ...colors,
        number("startAlpha", "Alpha at birth", 0, 1, 0.01),
        number("peakAlpha", "Alpha at peak", 0, 1, 0.01),
        number("endAlpha", "Alpha at death", 0, 1, 0.01),
      ],
    },
    {
      title: "Emitter",
      fields: [
        number("emitter.spawnRateWhileActive", "Rate while on", 0, 20, 0.05, { slider: [0, 8], unit: "per step" }),
        number("emitter.spawnBurstSize", "Burst size", 0, 60, 1),
        number("emitter.spawnRateIdle", "Rate while off", 0, 5, 0.05, { unit: "per step" }),
        {
          type: "choice", path: "emitter.emissionPattern", label: "Pattern",
          options: [
            ["radial-burst", "Outward"], ["directional-cone", "Cone"], ["fountain", "Fountain"], ["trail", "Trail"],
            ["vortex-spiral", "Spiral"], ["orbit", "Orbit"],
          ],
        },
        number("emitter.emissionAngle", "Angle", 0, 360, 1, { unit: "°" }),
        number("emitter.emissionSpread", "Spread", 0, 360, 1, { unit: "°" }),
        number("emitter.velocityInheritance", "Follow emitter", 0, 1, 0.01),
      ],
    },
    {
      title: "Motion",
      fields: [
        number("initialSpeedMin", "Slowest", 0, 15, 0.1),
        number("initialSpeedMax", "Fastest", 0, 15, 0.1),
        number("gravityX", "Gravity across", -3, 3, 0.05),
        number("gravityY", "Gravity down", -3, 3, 0.05),
        number("drag", "Speed kept", 0.85, 1, 0.001),
        number("turbulence", "Turbulence", 0, 5, 0.05),
        number("vortexAttraction", "Swirl", -3, 3, 0.05),
        number("rotationSpeedMin", "Slowest turn", -10, 10, 0.01),
        number("rotationSpeedMax", "Fastest turn", -10, 10, 0.01),
        {
          type: "choice", path: "spinDirection", label: "Turn direction", fallback: "fixed",
          options: [["fixed", "As the speeds say"], ["random", "Either way"]],
        },
      ],
    },
    {
      title: "Life and size",
      fields: [
        number("lifetimeMin", "Shortest life", 10, 300, 1, { unit: "steps" }),
        number("lifetimeMax", "Longest life", 10, 300, 1, { unit: "steps" }),
        number("startSize", "Size at birth", 1, 40, 0.5, { unit: "px" }),
        number("peakSize", "Size at peak", 1, 40, 0.5, { unit: "px" }),
        number("endSize", "Size at death", 0, 40, 0.5, { unit: "px" }),
        {
          type: "choice", path: "sizeCurve", label: "Size over life",
          options: [["grow-shrink", "Grow, then shrink"], ["linear-shrink", "Shrink"], ["constant", "Constant"], ["pop-fade", "Pop, then fade"]],
        },
      ],
    },
  ];
}

function surfaceGroups(layer: Body): Group[] {
  const { surface } = layer;
  const ring = surface === "ring";
  const symmetry = { ring: ["Lobes", 0, 0], seal: ["Points", 0, 7], petals: ["Petals", 3, 9] }[surface as string] as [string, number, number];
  return [
    {
      title: "Shape",
      fields: [
        { type: "choice", path: "surface", label: "Shape", options: [["ring", "Ring"], ["seal", "Seal"], ["petals", "Petals"]] },
        BLEND,
        number("radius", "Radius", 0, 8192, 1, { slider: [0, 540], unit: "px" }),
        number("thickness", ring ? "Glow width" : "Line glow", 0, 8192, 0.1, { slider: [0, ring ? 200 : 12], unit: "px", fallback: ring ? 24 : 2 }),
        number("symmetry", symmetry[0], symmetry[1], 64, 1, { slider: [symmetry[1], 24], fallback: symmetry[2] }),
      ],
    },
    { title: "Color", fields: [color("primaryColor", "Glow"), color("secondaryColor", "Line")] },
    {
      title: "Motion",
      fields: [
        {
          type: "choice", path: "playback", label: "Plays",
          options: [["continuous", "All the time"], ["burst", "On each burst"]],
        },
        ...(layer.playback === "burst" ? [number("life", "Lasts", 0, 600, 0.05, { slider: [0.1, 4], unit: "s" })] : []),
        number("startScale", "Scale at start", 0, 100, 0.01, { slider: [0, 3], fallback: 1 }),
        number("endScale", "Scale at end", 0, 100, 0.01, { slider: [0, 3], fallback: 1 }),
        number("rotation", "Rotation", -100000, 100000, 1, { slider: [-180, 180], unit: "°", fallback: 0 }),
        number("spin", "Spin", -100000, 100000, 1, { slider: [-180, 180], unit: "°/s", fallback: 0 }),
        ...(ring ? [] : [number("period", "Loop", 0.1, 600, 0.1, { slider: [0.5, 30], unit: "s", fallback: 6 })]),
        number("fadeIn", "Fade in", 0, 600, 0.05, { slider: [0, 3], unit: "s", fallback: 0 }),
        number("fadeOut", "Fade out", 0, 600, 0.05, { slider: [0, 3], unit: "s" }),
      ],
    },
  ];
}

export function layerGroups(layer: Body): Group[] {
  return [...(layer.kind === "surface" ? surfaceGroups(layer) : particleGroups(layer)), PLACEMENT];
}

export const BLOOM: NumberField[] = [
  number("bloom.strength", "Strength", 0, 2, 0.05),
  number("bloom.radius", "Radius", 1, 100, 1, { unit: "px" }),
];
