import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { BrightFX, EffectConfig } from "brightfx-js";
import * as model from "./doc.ts";
import type { Doc, ItemList } from "./doc.ts";
import { edit, redo, start, undo } from "./history.ts";
import { Gallery } from "./Gallery.tsx";
import { Inspector } from "./Inspector.tsx";
import { Stage, type Report } from "./Stage.tsx";
import { Timeline } from "./Timeline.tsx";

/** A keyframe or trigger. `owner` is the layer whose path it is on, or
 *  `null` for the effect's. */
export interface Item { owner: string | null; list: ItemList; index: number }
export type Change = (change: (doc: Doc) => Doc, key?: string) => void;
export type Aspect = "wide" | "tall";

const within = (target: EventTarget | null, selector: string) => target instanceof HTMLElement && target.closest(selector) !== null;
/** Where Cmd+Z belongs to the text being typed. */
const TEXT = "input:not([type=checkbox], [type=range], [type=color]), textarea, dialog";
/** Where Space and Delete already mean something. */
const CONTROL = "input, select, textarea, dialog";

export function App({ engine }: { engine: BrightFX }) {
  const [history, setHistory] = useState(() => start(model.newDoc()));
  const doc = history.present;
  const [saved, setSaved] = useState(doc);
  // The selected layer, or `null` for the effect as a whole.
  const [selected, setSelected] = useState<string | null>(doc.layers[0].id);
  const [item, setItem] = useState<Item | null>(null);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(() => !matchMedia("(prefers-reduced-motion: reduce)").matches);
  const [live, setLive] = useState(false);
  const [aspect, setAspect] = useState<Aspect>("wide");
  const [backdrop, setBackdrop] = useState("#10142a");
  const [report, setReport] = useState<Report>({ clamped: [], warnings: [] });
  const [problem, setProblem] = useState<string | null>(null);
  const [gallery, setGallery] = useState(false);
  const picker = useRef<HTMLInputElement>(null);

  const layer = doc.layers.find((candidate) => candidate.id === selected) ?? null;
  // The path being edited: the layer's own if it has one.
  const owner = layer?.track ? layer.id : null;
  const path = model.pathOf(doc, owner);

  const change = useCallback<Change>((apply, key = "") => {
    setHistory((now) => edit(now, apply(now.present), key, performance.now()));
  }, []);
  const step = useCallback((by: typeof undo) => {
    setHistory((now) => by(now));
    setItem(null);
  }, []);

  const open = useCallback((file: unknown) => {
    try {
      const next = model.fromFile(file);
      // The engine has the last word on whether it is an effect.
      const sim = engine.create(1);
      const result = sim.setConfig(next);
      sim.dispose();
      if (!result.ok) throw new Error(`The engine can't play this file: ${result.error}`);
      setHistory((now) => edit(now, next, "", performance.now()));
      setSaved(next);
      setSelected(next.layers[0]?.id ?? null);
      setItem(null);
      setTime(0);
      setProblem(null);
    } catch (error) {
      setProblem(error instanceof Error ? error.message : String(error));
    }
  }, [engine]);

  const openText = useCallback(async (file: Blob) => {
    let parsed: unknown;
    try {
      parsed = JSON.parse(await file.text());
    } catch {
      setProblem("This file isn't JSON, so it can't be a BrightFX effect.");
      return;
    }
    open(parsed);
  }, [open]);

  const save = useCallback(() => {
    const url = URL.createObjectURL(new Blob([`${JSON.stringify(model.toFile(doc))}\n`], { type: "application/json" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = `${doc.id}.brightfx.json`;
    link.click();
    URL.revokeObjectURL(url);
    setSaved(doc);
  }, [doc]);

  const removeItem = useCallback((gone: Item) => {
    change((now) => model.setPath(now, gone.owner, model.removeItem(model.pathOf(now, gone.owner), gone.list, gone.index)));
    setItem(null);
  }, [change]);

  const unsaved = doc !== saved;
  useEffect(() => {
    if (!unsaved) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [unsaved]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      const command = event.metaKey || event.ctrlKey;
      if (within(event.target, command ? TEXT : CONTROL)) return;
      if (command && event.key.toLowerCase() === "z") step(event.shiftKey ? redo : undo);
      else if (command && event.key.toLowerCase() === "s") save();
      else if (command || event.altKey) return;
      else if (event.key === " " && !(event.target instanceof HTMLButtonElement)) setPlaying((now) => !now);
      else if ((event.key === "Delete" || event.key === "Backspace") && item) removeItem(item);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [step, save, item, removeItem]);

  // What the preview plays: the file as it will be saved.
  const file = useMemo<EffectConfig>(() => model.toFile(doc), [doc]);

  return (
    <div
      className="app"
      onDragOver={(event) => event.preventDefault()}
      onDrop={(event) => {
        event.preventDefault();
        const [dropped] = event.dataTransfer.files;
        if (dropped) void openText(dropped);
      }}
    >
      <header className="bar">
        <h1>{doc.name || "Untitled"}{unsaved && <span className="unsaved"> (not saved)</span>}</h1>
        <div className="group">
          <button onClick={() => open(model.toFile(model.newDoc()))}>New</button>
          <button onClick={() => setGallery(true)}>Presets</button>
          <button onClick={() => picker.current!.click()}>Open</button>
          <button className="primary" onClick={save}>Save file</button>
          <input
            ref={picker} type="file" accept=".json,application/json" hidden aria-label="Open an effect file"
            onChange={(event) => {
              const [chosen] = event.target.files ?? [];
              if (chosen) void openText(chosen);
              event.target.value = "";
            }}
          />
        </div>
        <div className="group">
          <button onClick={() => step(undo)} disabled={!history.past.length}>Undo</button>
          <button onClick={() => step(redo)} disabled={!history.future.length}>Redo</button>
        </div>
        <div className="group push">
          <div className="switch" role="group" aria-label="Preview">
            <button aria-pressed={!live} onClick={() => setLive(false)}>Timeline</button>
            <button aria-pressed={live} onClick={() => setLive(true)}>Follow pointer</button>
          </div>
          <div className="switch" role="group" aria-label="Frame">
            <button aria-pressed={aspect === "wide"} onClick={() => setAspect("wide")}>16:9</button>
            <button aria-pressed={aspect === "tall"} onClick={() => setAspect("tall")}>9:16</button>
          </div>
          <label className="backdrop">
            Backdrop <input type="color" value={backdrop} onChange={(event) => setBackdrop(event.target.value)} />
          </label>
          <a href="https://github.com/OffBy1-tech/BrightFX" target="_blank" rel="noreferrer">About BrightFX</a>
        </div>
      </header>

      {problem && (
        <p className="problem" role="alert">
          {problem} <button onClick={() => setProblem(null)}>Dismiss</button>
        </p>
      )}

      <Stage
        engine={engine} file={file} path={path} owner={owner} item={item} setItem={setItem} change={change}
        time={time} setTime={setTime} playing={playing && !gallery} live={live} aspect={aspect} backdrop={backdrop} onReport={setReport}
      />
      <Inspector doc={doc} layer={layer} item={item} setItem={setItem} removeItem={removeItem} change={change} report={report} setSelected={setSelected} />
      <Timeline
        doc={doc} selected={selected} setSelected={setSelected} item={item} setItem={setItem} change={change}
        time={time} setTime={setTime} playing={playing} setPlaying={setPlaying} live={live}
      />
      {gallery && (
        <Gallery
          engine={engine}
          onClose={() => setGallery(false)}
          onPick={(picked) => {
            setGallery(false);
            open(picked);
          }}
        />
      )}
    </div>
  );
}
