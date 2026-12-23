// Layers and time in one strip: a row for each layer, front to back, with its
// delay and its triggers on the same ruler as the playhead.
import { useRef, useState } from "react";
import type { Layer } from "brightfx-js";
import * as model from "./doc.ts";
import type { Doc, ItemList, NewLayer, TriggerKind } from "./doc.ts";
import { EDITABLE_POINTS } from "./Stage.tsx";
import type { Change, Item } from "./App.tsx";

interface Props {
  doc: Doc;
  selected: string | null;
  setSelected: (id: string | null) => void;
  item: Item | null;
  setItem: (item: Item | null) => void;
  change: Change;
  time: number;
  setTime: (time: number) => void;
  playing: boolean;
  setPlaying: (playing: boolean) => void;
  live: boolean;
}

const MARK: Record<TriggerKind, string> = { burst: "Burst", startContinuous: "Start emitting", stopContinuous: "Stop emitting" };
const NEW: [NewLayer, string][] = [["particles", "Particles"], ["ring", "Ring"], ["seal", "Seal"], ["petals", "Petals"]];
const round = (time: number) => Math.round(time * 100) / 100;

/** A gap between ruler marks that leaves 5 to 12 of them. */
function tickGap(span: number): number {
  return [0.1, 0.25, 0.5, 1, 2, 5, 10, 30, 60].find((gap) => span / gap <= 12) ?? 120;
}

export function Timeline({ doc, selected, setSelected, item, setItem, change, time, setTime, playing, setPlaying, live }: Props) {
  const { duration, preroll = 0 } = doc.emitterTrack;
  // A 600 s preset is unreadable whole, so the ruler shows a stretch of it.
  const [zoom, setZoom] = useState<number | null>(null);
  const span = Math.min(zoom ?? (duration > 60 ? 10 : duration), duration) || 1;
  const from = Math.floor(Math.min(time, duration - 0.001) / span) * span;
  const lane = useRef<HTMLDivElement>(null);
  const timeAt = (clientX: number) => {
    const box = lane.current!.getBoundingClientRect();
    return from + ((clientX - box.left) / box.width) * span;
  };
  const left = (at: number) => `${((at - from) / span) * 100}%`;
  const shown = (at: number) => at >= from - 1e-6 && at <= from + span + 1e-6;
  const scrub = (clientX: number) => setTime(Math.min(Math.max(timeAt(clientX), from), Math.min(from + span, duration) - 0.001));

  const layer = doc.layers.find((candidate) => candidate.id === selected);
  const owner = layer?.track ? layer.id : null;
  const add = (list: ItemList, kind?: TriggerKind) => {
    const path = model.pathOf(doc, owner);
    const at = round(time);
    const added = kind ? { time: at, kind } : { time: at, x: Math.round(model.positionAt(path, at).x), y: Math.round(model.positionAt(path, at).y) };
    const [next, index] = model.placeItem(path, list, added);
    change((now) => model.setPath(now, owner, next));
    setItem({ owner, list, index });
  };

  const drag = useRef<{ item: Item; moved: boolean } | null>(null);
  const markers = (path: model.Path, itemOwner: string | null) => {
    const list = (name: ItemList) =>
      name === "keyframes" && path.keyframes.length > EDITABLE_POINTS
        ? []
        : path[name].map((entry, index) => {
            // Triggers in the pre-roll sit at the left edge of the ruler.
            const early = entry.time < 0 && from === 0;
            if (!early && !shown(entry.time)) return null;
            const held = item?.owner === itemOwner && item.list === name && item.index === index;
            const label = "kind" in entry ? MARK[entry.kind] : "Keyframe";
            const mine = { owner: itemOwner, list: name, index };
            return (
              <button
                key={`${name} ${index}`} className={`mark ${"kind" in entry ? entry.kind : "keyframe"}`} aria-pressed={held}
                style={{ left: early ? 0 : left(entry.time) }}
                title={`${label} at ${round(entry.time)} s`} aria-label={`${label} at ${round(entry.time)} seconds`}
                onClick={() => setItem(mine)}
                onPointerDown={(event) => {
                  event.stopPropagation();
                  event.currentTarget.parentElement!.setPointerCapture(event.pointerId);
                  drag.current = { item: mine, moved: false };
                  setItem(mine);
                  if (itemOwner) setSelected(itemOwner);
                }}
              />
            );
          });
    return (
      <div
        className="marks"
        onPointerMove={(event) => {
          const held = drag.current;
          if (!held || (!held.moved && Math.abs(event.movementX) < 1)) return;
          held.moved = true;
          const at = round(Math.min(Math.max(timeAt(event.clientX), 0), duration));
          const now = model.pathOf(doc, held.item.owner);
          const entry = now[held.item.list][held.item.index];
          if (!entry || entry.time === at) return;
          const [next, index] = model.placeItem(now, held.item.list, { ...entry, time: at }, held.item.index);
          change((present) => model.setPath(present, held.item.owner, next), `drag ${held.item.owner} ${held.item.list}`);
          held.item = { ...held.item, index };
          setItem(held.item);
        }}
        onPointerUp={() => { drag.current = null; }}
        onPointerCancel={() => { drag.current = null; }}
      >
        {list("keyframes")}
        {list("triggers")}
      </div>
    );
  };

  const row = (body: Layer, index: number) => {
    const delay = body.delay ?? 0;
    const hidden = body.enabled === false;
    const begin = Math.min(Math.max(delay, from), from + span);
    return (
      <div key={body.id} className="layer" data-selected={selected === body.id} data-hidden={hidden}>
        <div className="name">
          <input
            type="checkbox" checked={!hidden} aria-label={`Show ${body.name ?? body.id}`} title="Show this layer"
            onChange={(event) => { const on = event.target.checked; change((now) => model.editLayer(now, body.id, "enabled", on ? undefined : false)); }}
          />
          <button className="pick" aria-pressed={selected === body.id} onClick={() => { setSelected(body.id); setItem(null); }}>{body.name ?? body.id}</button>
          <button aria-label={`Bring ${body.name ?? body.id} forward`} title="Bring forward" disabled={index === doc.layers.length - 1} onClick={() => change((now) => model.moveLayer(now, body.id, 1))}>↑</button>
          <button aria-label={`Send ${body.name ?? body.id} back`} title="Send back" disabled={index === 0} onClick={() => change((now) => model.moveLayer(now, body.id, -1))}>↓</button>
        </div>
        <div className="lane">
          <div className={`span ${body.kind}`} style={{ left: left(begin), right: 0 }} />
          {body.track && markers(body.track, body.id)}
        </div>
      </div>
    );
  };

  const gap = tickGap(span);
  const ticks = Array.from({ length: Math.floor(span / gap + 1e-6) + 1 }, (_, i) => from + i * gap);
  const zooms = [2, 5, 10, 30, 60].filter((choice) => choice < duration);
  return (
    <section className="timeline" aria-label="Layers and timeline">
      <div className="tools">
        <button className="play" onClick={() => setPlaying(!playing)} disabled={live}>{playing ? "Pause" : "Play"}</button>
        <output className="clock">{time.toFixed(2)} s</output>
        <span className="group">
          <button onClick={() => add("keyframes")} disabled={live || model.pathOf(doc, owner).keyframes.length > EDITABLE_POINTS}>Add keyframe</button>
          <button onClick={() => add("triggers", "burst")} disabled={live}>Add burst</button>
          <button onClick={() => add("triggers", "startContinuous")} disabled={live}>Add start</button>
          <button onClick={() => add("triggers", "stopContinuous")} disabled={live}>Add stop</button>
        </span>
        {zooms.length > 0 && (
          <label className="push">
            Show{" "}
            <select value={String(Math.min(span, duration))} onChange={(event) => setZoom(Number(event.target.value))}>
              {zooms.map((choice) => <option key={choice} value={choice}>{choice} s</option>)}
              <option value={duration}>All {round(duration)} s</option>
            </select>
          </label>
        )}
        <select
          className={zooms.length ? undefined : "push"} aria-label="Add a layer" value="" disabled={doc.layers.length >= model.MAX_LAYERS}
          onChange={(event) => {
            const added = model.newLayer(event.target.value as NewLayer, model.layerIds(doc));
            change((now) => model.addLayer(now, added));
            setSelected(added.id);
            setItem(null);
          }}
        >
          <option value="" disabled>{doc.layers.length >= model.MAX_LAYERS ? "8 layers is the most" : "Add layer"}</option>
          {NEW.map(([kind, label]) => <option key={kind} value={kind}>{label}</option>)}
        </select>
      </div>
      <div className="rows">
        <div className="ruler">
          <span className="name">{from > 0 || preroll > 0 ? <small>{preroll > 0 ? `Runs ${round(preroll)} s before 0` : ""}</small> : null}</span>
          <div
            className="lane" ref={lane}
            onPointerDown={(event) => {
              event.currentTarget.setPointerCapture(event.pointerId);
              setPlaying(false);
              scrub(event.clientX);
            }}
            onPointerMove={(event) => { if (event.currentTarget.hasPointerCapture(event.pointerId)) scrub(event.clientX); }}
          >
            {ticks.map((at) => <span key={at} className="tick" style={{ left: left(at) }}>{round(at)}</span>)}
            <input
              type="range" className="sr" aria-label="Playhead, in seconds" min={0} max={duration} step={1 / 30} value={time}
              onChange={(event) => { setPlaying(false); setTime(Math.min(Number(event.target.value), duration - 0.001)); }}
            />
          </div>
        </div>
        <div className="layer effect" data-selected={selected === null}>
          <div className="name">
            <button className="pick" aria-pressed={selected === null} onClick={() => { setSelected(null); setItem(null); }}>Whole effect</button>
          </div>
          <div className="lane">{markers(doc.emitterTrack, null)}</div>
        </div>
        {/* Front layer first, as they look. */}
        {doc.layers.map(row).reverse()}
        {!doc.layers.length && <p className="empty">This effect has no layers yet. Add one to see something.</p>}
        {!live && <div className="cursor"><div style={{ left: left(time) }} /></div>}
      </div>
    </section>
  );
}
