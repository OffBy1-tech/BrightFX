// The preset library, each drawn by the engine as it looks at 3 seconds.
import { useEffect, useRef, useState } from "react";
import type { BrightFX, EffectConfig } from "brightfx-js";
import { FRAME, MIN_SCALE } from "./doc.ts";

const files = import.meta.glob<string>("../../../presets/*.brightfx.json", { query: "?url", import: "default", eager: true });

const SIZE = { width: FRAME.width * MIN_SCALE, height: FRAME.height * MIN_SCALE };

function Preset({ engine, url, onPick }: { engine: BrightFX; url: string; onPick: (config: unknown) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [config, setConfig] = useState<EffectConfig | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current = true;
    fetch(url)
      .then((response) => response.json())
      .then((loaded: EffectConfig) => {
        if (!current) return;
        const sim = engine.create(7);
        sim.setConfig(loaded);
        sim.setViewport(SIZE.width, SIZE.height, MIN_SCALE);
        sim.seek(3);
        sim.render();
        const { data, width, height } = sim.frame();
        sim.dispose();
        canvas.current?.getContext("2d")?.putImageData(new ImageData(data as Uint8ClampedArray<ArrayBuffer>, width, height), 0, 0);
        setConfig(loaded);
      })
      .catch(() => current && setFailed(true));
    return () => { current = false; };
  }, [engine, url]);
  return (
    <button className="preset" disabled={!config} onClick={() => onPick(config)}>
      <canvas ref={canvas} {...SIZE} />
      <strong>{failed ? "Didn't load" : ((config?.name as string) ?? "Loading")}</strong>
      <span>{(config?.description as string) ?? ""}</span>
    </button>
  );
}

export function Gallery({ engine, onPick, onClose }: { engine: BrightFX; onPick: (config: unknown) => void; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => dialog.current!.showModal(), []);
  return (
    <dialog ref={dialog} className="gallery" onClose={onClose} aria-labelledby="gallery-title">
      <header>
        <h2 id="gallery-title">Start from a preset</h2>
        <button onClick={() => dialog.current!.close()}>Close</button>
      </header>
      <div className="presets">
        {Object.values(files).map((url) => <Preset key={url} engine={engine} url={url} onPick={onPick} />)}
      </div>
    </dialog>
  );
}
