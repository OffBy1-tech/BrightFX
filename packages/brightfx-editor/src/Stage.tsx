// The preview: the engine's own frame on a canvas, with the emitter's path
// drawn over it as handles to drag.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { BrightFX, EffectConfig, Simulation } from "brightfx-js";
import { FRAME, MIN_SCALE, placeItem, pathOf, setPath, type Keyframe, type Path } from "./doc.ts";
import type { Aspect, Change, Item } from "./App.tsx";

export interface Report { clamped: string[]; warnings: string[]; error?: string }

/** More handles than this and the path is generated, not drawn by hand. */
export const EDITABLE_POINTS = 200;
const SEED = 7;

interface Props {
  engine: BrightFX;
  file: EffectConfig;
  path: Path;
  owner: string | null;
  item: Item | null;
  setItem: (item: Item | null) => void;
  change: Change;
  time: number;
  setTime: (time: number) => void;
  playing: boolean;
  live: boolean;
  aspect: Aspect;
  backdrop: string;
  onReport: (report: Report) => void;
}

export function Stage({ engine, file, path, owner, item, setItem, change, time, setTime, playing, live, aspect, backdrop, onReport }: Props) {
  const holder = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [room, setRoom] = useState({ width: 0, height: 0 });
  const frame = aspect === "wide" ? FRAME : { width: FRAME.height, height: FRAME.width };
  const scale = Math.min(room.width / frame.width, room.height / frame.height);
  const width = Math.max(1, Math.round(frame.width * scale));
  const height = Math.max(1, Math.round(frame.height * scale));
  const drawn = Math.max(scale, MIN_SCALE);
  const pixelWidth = Math.max(1, Math.round(frame.width * drawn));
  const pixelHeight = Math.max(1, Math.round(frame.height * drawn));

  useLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => {
      const { width, height } = entry.contentRect;
      setRoom({ width, height });
    });
    observer.observe(holder.current!);
    return () => observer.disconnect();
  }, []);

  // The tall frame plays what `fitTrack` makes of the file, as a host would.
  const fitted = useMemo(() => {
    if (aspect === "wide") return file;
    try {
      return engine.fitTrack(file, [FRAME.width, FRAME.height], [FRAME.height, FRAME.width]);
    } catch {
      return file;
    }
  }, [engine, file, aspect]);

  // One simulation per mode: a live one has particles that `seek` would drop.
  const sim = useRef<Simulation | null>(null);
  const pointer = useRef({ x: frame.width / 2, y: frame.height / 2, active: false });
  useEffect(() => {
    sim.current = engine.create(SEED);
    return () => {
      sim.current?.dispose();
      sim.current = null;
    };
  }, [engine, live]);

  useEffect(() => {
    if (!sim.current || room.width === 0) return;
    sim.current.setViewport(pixelWidth, pixelHeight, pixelWidth / frame.width);
  }, [engine, live, pixelWidth, pixelHeight, frame.width, room.width]);

  useEffect(() => {
    const result = sim.current!.setConfig(fitted);
    onReport(result.ok ? { clamped: result.clamped, warnings: result.warnings } : { clamped: [], warnings: [], error: result.error });
  }, [engine, live, fitted, onReport]);

  const paint = () => {
    const context = canvas.current?.getContext("2d");
    if (!sim.current || !context || room.width === 0) return;
    sim.current.render();
    const pixels = sim.current.frame();
    if (pixels.width !== canvas.current!.width || pixels.height !== canvas.current!.height) return;
    context.putImageData(new ImageData(pixels.data as Uint8ClampedArray<ArrayBuffer>, pixels.width, pixels.height), 0, 0);
  };

  useEffect(() => {
    if (live) return;
    sim.current?.seek(time);
    paint();
  });

  const clock = useRef(time);
  clock.current = time;
  const duration = file.emitterTrack?.duration ?? 0;
  useEffect(() => {
    if (!playing && !live) return;
    let last = performance.now();
    let from = { ...pointer.current };
    let request = requestAnimationFrame(function tick(now) {
      const dt = Math.min((now - last) / 1000, 0.1);
      last = now;
      if (live && sim.current) {
        const at = pointer.current;
        // Px per second, as the engine works out for a path.
        const speed = dt > 0 ? 1 / dt : 0;
        sim.current.setEmitter(at.x, at.y, (at.x - from.x) * speed, (at.y - from.y) * speed, at.active);
        from = { ...at };
        sim.current.advance(dt);
        paint();
      } else {
        const next = clock.current + dt;
        setTime(next < duration ? next : 0);
      }
      request = requestAnimationFrame(tick);
    });
    return () => cancelAnimationFrame(request);
  }, [playing, live, duration, setTime, width, height]);

  // Positions in the file's own frame, whatever the preview shows.
  const toFile = (event: { clientX: number; clientY: number }, target = FRAME) => {
    const box = canvas.current!.getBoundingClientRect();
    return { x: ((event.clientX - box.left) / box.width) * target.width, y: ((event.clientY - box.top) / box.height) * target.height };
  };
  const handles = !live && path.keyframes.length <= EDITABLE_POINTS;
  const place = (index: number, x: number, y: number, key: string) => {
    const rounded = { x: Math.round(x), y: Math.round(y) };
    change((doc) => {
      const now = pathOf(doc, owner);
      const { vx: _, vy: __, ...kept } = now.keyframes[index] as Keyframe & { vx?: number; vy?: number };
      return setPath(doc, owner, placeItem(now, "keyframes", { ...kept, ...rounded }, index)[0]);
    }, key);
  };

  return (
    <main className="stage" ref={holder}>
      <div className="frame" style={{ width, height, background: backdrop }}>
        <canvas
          ref={canvas} width={pixelWidth} height={pixelHeight} aria-label="Effect preview"
          style={{ cursor: live ? "crosshair" : undefined }}
          onPointerMove={(event) => { pointer.current = { ...toFile(event, frame), active: true }; }}
          onPointerLeave={() => { pointer.current.active = false; }}
          onPointerDown={(event) => {
            if (!live) return setItem(null);
            pointer.current = { ...toFile(event, frame), active: true };
            sim.current?.setEmitter(pointer.current.x, pointer.current.y, 0, 0, true);
            sim.current?.triggerBurst();
          }}
        />
        {handles && (
          <svg viewBox={`0 0 ${width} ${height}`} aria-label="Emitter path">
            <polyline points={path.keyframes.map((k) => `${(k.x / FRAME.width) * width},${(k.y / FRAME.height) * height}`).join(" ")} />
            {path.keyframes.map((keyframe, index) => {
              const held = item?.list === "keyframes" && item.owner === owner && item.index === index;
              return (
                <circle
                  key={index} r={held ? 8 : 6} className={held ? "held" : undefined} tabIndex={0} role="button"
                  aria-label={`Keyframe at ${keyframe.time.toFixed(2)} seconds`}
                  cx={(keyframe.x / FRAME.width) * width} cy={(keyframe.y / FRAME.height) * height}
                  onFocus={() => setItem({ owner, list: "keyframes", index })}
                  onPointerDown={(event) => {
                    event.currentTarget.setPointerCapture(event.pointerId);
                    setItem({ owner, list: "keyframes", index });
                  }}
                  onPointerMove={(event) => {
                    if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
                    const { x, y } = toFile(event);
                    place(index, x, y, `drag ${owner} ${index}`);
                  }}
                  onKeyDown={(event) => {
                    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[event.key];
                    if (!by) return;
                    event.preventDefault();
                    const reach = event.shiftKey ? 20 : 2;
                    place(index, keyframe.x + by[0] * reach, keyframe.y + by[1] * reach, `nudge ${owner} ${index}`);
                  }}
                />
              );
            })}
          </svg>
        )}
      </div>
      {live && <p className="hint">Move the pointer over the preview to emit, and click for a burst.</p>}
    </main>
  );
}
