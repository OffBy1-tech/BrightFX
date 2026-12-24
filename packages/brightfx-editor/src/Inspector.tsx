// The side panel: the selected keyframe or trigger, then the selected layer
// or the effect as a whole.
import { useEffect, useId, useState } from "react";
import type { Layer } from "brightfx-js";
import * as model from "./doc.ts";
import type { Doc, Keyframe, Trigger } from "./doc.ts";
import { BLOOM, layerGroups, type Field, type NumberField } from "./fields.ts";
import { EDITABLE_POINTS, type Report } from "./Stage.tsx";
import type { Change, Item } from "./App.tsx";

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);
const tidy = (value: number) => String(Number(value.toFixed(3)));

/** A slider and the number itself. The number may go past the slider, up to
 *  the engine's own limits. */
function NumberControl({ field, value, onChange }: { field: NumberField; value: number | null | undefined; onChange: (value: number) => void }) {
  const id = useId();
  const shown = value ?? field.fallback;
  const [text, setText] = useState<string | null>(null);
  const [low, high] = field.slider ?? [field.min, field.max];
  const commit = () => {
    if (text !== null && text.trim() !== "" && Number.isFinite(Number(text))) onChange(clamp(Number(text), field.min, field.max));
    setText(null);
  };
  return (
    <div className="row number">
      <label htmlFor={id}>{field.label}</label>
      <input
        type="range" aria-label={`${field.label} slider`} min={low} max={high} step={field.step}
        value={clamp(shown ?? low, low, high)} onChange={(event) => onChange(Number(event.target.value))}
      />
      <span className="value">
        <input
          id={id} inputMode="decimal" value={text ?? (shown === undefined ? "" : tidy(shown))} placeholder="auto"
          onChange={(event) => setText(event.target.value)} onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
            if (event.key === "Escape") setText(null);
          }}
        />
        {field.unit && <span className="unit">{field.unit}</span>}
      </span>
    </div>
  );
}

const HEX = /^#[0-9a-f]{6}$/i;
function ColorControl({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  const id = useId();
  const [text, setText] = useState<string | null>(null);
  return (
    <div className="row">
      <label htmlFor={id}>{label}</label>
      <span className="color">
        <input type="color" aria-label={`${label} picker`} value={HEX.test(value) ? value.toLowerCase() : "#000000"} onChange={(event) => onChange(event.target.value)} />
        <input
          id={id} value={text ?? value} spellCheck={false} maxLength={7}
          onChange={(event) => {
            setText(event.target.value);
            if (HEX.test(event.target.value)) onChange(event.target.value);
          }}
          onBlur={() => setText(null)}
        />
      </span>
    </div>
  );
}

type Stop = { offset: number; color: string };
function StopsControl({ stops, onChange }: { stops: Stop[]; onChange: (stops: Stop[]) => void }) {
  // Offsets are spread evenly, which is what a hand-made palette wants.
  const spread = (colors: string[]) => onChange(colors.map((color, i) => ({ offset: i / Math.max(1, colors.length - 1), color })));
  const recolor = (index: number, color: string) => onChange(stops.map((stop, i) => (i === index ? { ...stop, color } : stop)));
  const colors = stops.map((stop) => stop.color);
  return (
    <div className="stops">
      {stops.map((stop, index) => (
        <span key={index}>
          <input type="color" aria-label={`Palette color ${index + 1}`} value={HEX.test(stop.color) ? stop.color.toLowerCase() : "#000000"} onChange={(event) => recolor(index, event.target.value)} />
          <button aria-label={`Remove palette color ${index + 1}`} disabled={stops.length <= 1} onClick={() => spread(colors.toSpliced(index, 1))}>×</button>
        </span>
      ))}
      <button onClick={() => spread([...colors, colors.at(-1) ?? "#ffffff"])}>Add color</button>
    </div>
  );
}

function Control({ field, body, set }: { field: Field; body: object; set: (path: string, value: unknown) => void }) {
  const id = useId();
  const value = model.getIn(body, field.path);
  if (field.type === "number") return <NumberControl field={field} value={value as number} onChange={(next) => set(field.path, next)} />;
  if (field.type === "color") return <ColorControl label={field.label} value={value as string} onChange={(next) => set(field.path, next)} />;
  if (field.type === "stops") return <StopsControl stops={(value as Stop[] | null) ?? []} onChange={(next) => set(field.path, next)} />;
  return (
    <div className="row">
      <label htmlFor={id}>{field.label}</label>
      {field.type === "toggle" ? (
        <input id={id} type="checkbox" checked={Boolean(value)} onChange={(event) => set(field.path, event.target.checked)} />
      ) : (
        <select id={id} value={(value as string) ?? field.fallback} onChange={(event) => set(field.path, event.target.value)}>
          {field.options.map(([option, label]) => <option key={option} value={option}>{label}</option>)}
        </select>
      )}
    </div>
  );
}

function TextControl({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  const id = useId();
  return (
    <div className="row">
      <label htmlFor={id}>{label}</label>
      <input id={id} className="text" value={value} onChange={(event) => onChange(event.target.value)} />
    </div>
  );
}

/** Sections stay open or shut as the selection moves between layers. */
const shut = new Set<string>();
function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return (
    <details open={!shut.has(title)} onToggle={(event) => (event.currentTarget.open ? shut.delete(title) : shut.add(title))}>
      <summary>{title}</summary>
      {children}
    </details>
  );
}

const TRIGGERS: [model.TriggerKind, string][] = [["burst", "Burst"], ["startContinuous", "Start emitting"], ["stopContinuous", "Stop emitting"]];

function ItemPanel({ doc, item, setItem, removeItem, change }: { doc: Doc; item: Item; setItem: (item: Item) => void; removeItem: (item: Item) => void; change: Change }) {
  const path = model.pathOf(doc, item.owner);
  const held = path[item.list][item.index] as Keyframe | Trigger | undefined;
  if (!held) return null;
  const set = (value: object, key: string) => {
    const [next, index] = model.placeItem(path, item.list, { ...held, ...value }, item.index);
    change((now) => model.setPath(now, item.owner, next), key);
    setItem({ ...item, index });
  };
  const at = (label: string, name: string, max: number, unit: string, min = 0): NumberField =>
    ({ type: "number", path: name, label, min: name === "time" ? min : -100000, max: name === "time" ? max : 100000, step: name === "time" ? 0.01 : 1, slider: [min, max], unit });
  const start = -(doc.emitterTrack.preroll ?? 0);
  return (
    <section className="item">
      <h2>{item.list === "keyframes" ? "Keyframe" : "Trigger"}</h2>
      <NumberControl field={at("Time", "time", doc.emitterTrack.duration, "s", start)} value={held.time} onChange={(time) => set({ time }, "item time")} />
      {"kind" in held ? (
        <Control field={{ type: "choice", path: "kind", label: "Does", options: TRIGGERS }} body={held} set={(_, kind) => set({ kind }, "")} />
      ) : (
        <>
          <NumberControl field={at("Across", "x", model.FRAME.width, "px")} value={held.x} onChange={(x) => set({ x }, "item x")} />
          <NumberControl field={at("Down", "y", model.FRAME.height, "px")} value={held.y} onChange={(y) => set({ y }, "item y")} />
        </>
      )}
      <button onClick={() => removeItem(item)} disabled={item.list === "keyframes" && path.keyframes.length === 1}>
        Remove {item.list === "keyframes" ? "keyframe" : "trigger"}
      </button>
    </section>
  );
}

function PathPanel({ doc, layer, change, setItem }: { doc: Doc; layer: Layer | null; change: Change; setItem: (item: null) => void }) {
  const owner = layer?.track ? layer.id : null;
  const points = model.pathOf(doc, owner).keyframes.length;
  if (!layer && points <= EDITABLE_POINTS) return null;
  return (
    <Section title="Path">
      {layer && (
        <div className="row">
          <label htmlFor="own-path">Its own path</label>
          <input
            id="own-path" type="checkbox" checked={Boolean(layer.track)}
            onChange={(event) => {
              const own = event.target.checked;
              setItem(null);
              change((now) => model.editLayer(now, layer.id, "track", own ? { keyframes: now.emitterTrack.keyframes, triggers: now.emitterTrack.triggers } : undefined));
            }}
          />
        </div>
      )}
      {points > EDITABLE_POINTS && (
        <p>
          This path has {points.toLocaleString("en")} generated points, too many to show as handles.{" "}
          <button
            onClick={() => {
              setItem(null);
              change((now) => model.setPath(now, owner, { ...model.pathOf(now, owner), keyframes: [{ time: 0, x: model.FRAME.width / 2, y: model.FRAME.height / 2 }] }));
            }}
          >
            Replace with one point
          </button>
        </p>
      )}
      {!layer?.track && layer && <p>It follows the effect's path. Dragging a point moves every layer that does.</p>}
    </Section>
  );
}

function EffectPanel({ doc, change }: { doc: Doc; change: Change }) {
  const set = (path: string, value: unknown) => change((now) => model.setIn(now, path, value), `effect ${path}`);
  const seconds = (path: string, label: string, max: number, slider: [number, number], fallback?: number): NumberField =>
    ({ type: "number", path, label, min: path.endsWith("duration") ? 0.1 : 0, max, step: 0.1, slider, unit: "s", fallback });
  return (
    <>
      <Section title="About">
        <TextControl
          label="Name" value={doc.name as string}
          onChange={(name) => change((now) => ({ ...now, name, id: model.slug(name) }), "effect name")}
        />
        <TextControl label="Description" value={(doc.description as string) ?? ""} onChange={(value) => set("description", value)} />
        <TextControl label="Author" value={(doc.author as string) ?? ""} onChange={(value) => set("author", value || undefined)} />
        <TextControl label="Icon" value={(doc.icon as string) ?? ""} onChange={(value) => set("icon", value)} />
        <Control
          field={{ type: "choice", path: "category", label: "Category", options: ["elemental", "cyber", "cosmic", "nature", "magic", "custom"].map((c) => [c, c[0].toUpperCase() + c.slice(1)]) }}
          body={doc} set={set}
        />
      </Section>
      <Section title="Time">
        <Control field={seconds("emitterTrack.duration", "Length", model.MAX_DURATION, [0.5, 30])} body={doc} set={set} />
        <Control field={seconds("emitterTrack.preroll", "Runs before start", 10, [0, 10], 0)} body={doc} set={set} />
        <p>An effect that has already run a while starts full instead of filling up. Move its first trigger back to match.</p>
      </Section>
      <Section title="Bloom">
        <div className="row">
          <label htmlFor="bloom">Spread bright light</label>
          <input id="bloom" type="checkbox" checked={Boolean(doc.bloom)} onChange={(event) => set("bloom", event.target.checked ? { strength: 0.8, radius: 24 } : undefined)} />
        </div>
        {doc.bloom && BLOOM.map((field) => <Control key={field.path} field={field} body={doc} set={set} />)}
        {doc.bloom && <p>It suits effects made of light. Dense solid colors turn pastel, and even a low strength softens highlights.</p>}
      </Section>
    </>
  );
}

/** `layers[1].glowRadius` as "Glow radius on Sparks". A flat file's names
 *  have no layer, and mean its only one. */
function describe(doc: Doc, name: string): string {
  const [, index = "0", path] = /^(?:layers\[(\d+)\]\.)?(.+)$/.exec(name)!;
  const layer = doc.layers[Number(index)];
  const field = layer && layerGroups(layer).flatMap((group) => group.fields).find((candidate) => candidate.path === path);
  return field ? `${field.label} on ${layer.name ?? layer.id}` : name;
}

interface Props {
  doc: Doc;
  layer: Layer | null;
  item: Item | null;
  setItem: (item: Item | null) => void;
  removeItem: (item: Item) => void;
  change: Change;
  report: Report;
  setSelected: (id: string | null) => void;
}

export function Inspector({ doc, layer, item, setItem, removeItem, change, report, setSelected }: Props) {
  // A file's own values can be out of range; the panel's cannot.
  const [seen, setSeen] = useState("");
  const names = report.clamped.join();
  useEffect(() => setSeen(""), [names]);
  const set = (path: string, value: unknown) => {
    change((now) => {
      let next = model.editLayer(now, layer!.id, path, value);
      const body = next.layers.find((candidate) => candidate.id === layer!.id)! as Record<string, unknown>;
      // Fields the new choice needs before the engine can play it.
      if (path === "playback" && value === "burst" && !body.life) next = model.editLayer(next, layer!.id, "life", 1);
      if (path === "surface") for (const field of ["thickness", "symmetry"]) next = model.editLayer(next, layer!.id, field, undefined);
      if (path === "colorMode" && String(value).endsWith("palette") && !(body.colorStops as Stop[] | null)?.length) {
        const colors = [body.primaryColor, body.secondaryColor, body.accentColor] as string[];
        next = model.editLayer(next, layer!.id, "colorStops", colors.map((color, i) => ({ offset: i / 2, color })));
      }
      // A range keeps its order whichever end is moved.
      const pair = /^(.*)(Min|Max)$/.exec(path);
      if (pair) {
        const other = `${pair[1]}${pair[2] === "Min" ? "Max" : "Min"}`;
        const wrong = pair[2] === "Min" ? (body[other] as number) < (value as number) : (body[other] as number) > (value as number);
        if (wrong) next = model.editLayer(next, layer!.id, other, value);
      }
      return next;
    }, `${layer!.id} ${path}`);
  };
  return (
    <aside className="inspector" aria-label="Settings">
      {report.error && <p className="notice bad" role="alert">The engine refused this change, so the preview shows the last one it accepted: {report.error}</p>}
      {names && seen !== names && (
        <p className="notice" role="status">
          {report.clamped.length === 1 ? "One value was" : `${report.clamped.length} values were`} out of range and played at the nearest limit:{" "}
          {report.clamped.map((name) => describe(doc, name)).join(", ")}. <button onClick={() => setSeen(names)}>Dismiss</button>
        </p>
      )}
      {report.warnings.map((warning) => <p key={warning} className="notice" role="status">{warning}</p>)}
      {item && <ItemPanel doc={doc} item={item} setItem={setItem} removeItem={removeItem} change={change} />}
      {layer ? (
        <div key={layer.id}>
          <div className="heading">
            <input
              aria-label="Layer name" value={layer.name ?? layer.id}
              onChange={(event) => change((now) => model.editLayer(now, layer.id, "name", event.target.value), `${layer.id} name`)}
            />
            <button
              disabled={doc.layers.length >= model.MAX_LAYERS}
              onClick={() => {
                const next = model.duplicateLayer(doc, layer.id);
                change(() => next);
                // The copy is what the next edit is for.
                setItem(null);
                setSelected(next.layers.find((candidate) => !doc.layers.includes(candidate))!.id);
              }}
            >
              Duplicate
            </button>
            <button
              onClick={() => {
                setItem(null);
                setSelected(null);
                change((now) => model.removeLayer(now, layer.id));
              }}
            >
              Remove
            </button>
          </div>
          {layerGroups(layer).map((group) => (
            <Section key={group.title} title={group.title}>
              {group.fields.map((field) => <Control key={field.path} field={field} body={layer} set={set} />)}
            </Section>
          ))}
          <PathPanel doc={doc} layer={layer} change={change} setItem={setItem} />
        </div>
      ) : (
        <>
          <EffectPanel doc={doc} change={change} />
          <PathPanel doc={doc} layer={null} change={change} setItem={setItem} />
        </>
      )}
    </aside>
  );
}
