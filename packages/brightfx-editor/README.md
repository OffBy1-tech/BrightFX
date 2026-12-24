# BrightFX editor

A web page for authoring a BrightFX effect: layers, their settings, the
emitter's path and triggers, and bloom. It opens and saves `.brightfx.json`
files. The preview is the engine itself, through
[`brightfx-js`](../brightfx-js), so it shows what a host will draw.

**Use it at https://offby1-tech.github.io/BrightFX/.** It is a static site with
no server and no accounts: a file you open stays on your computer. It is not
published to npm.

`.github/workflows/pages.yml` publishes it from `main`, so its engine can be
ahead of the last release.

## Running it

From the repository root, with `wasm-pack` installed:

```bash
(cd core && wasm-pack build brightfx-wasm --target web --out-dir pkg-web)
cd packages && npm ci && npm run build -w brightfx-js
npm run dev -w brightfx-editor
```

`npm run build -w brightfx-editor` writes the site to `dist/`, which any static
host can serve from any folder.

## Using it

- **Presets** starts from the library in `presets/`. **Open**, or a file
  dropped on the page, opens your own.
- The strip at the bottom has a row for each layer, front to back. A checkbox
  shows or hides a layer, and the arrows change its order.
- Drag the diamonds (keyframes) and markers (triggers) to change when they
  happen. Drag a keyframe's circle on the preview to change where.
- **Follow pointer** plays the effect live: move to emit, click for a burst.
- **9:16** shows what `fitTrack` makes of the effect in a tall frame. The file
  itself is always authored at 1920x1080.
- Space plays and pauses, Cmd or Ctrl with Z undoes, with Shift redoes, and
  with S saves. Delete removes the selected keyframe or trigger.

## How files are kept

Everything is layered (schema version 6) while you edit. A flat file opens as
one layer and is saved flat again, unchanged but for your edits, unless you use
something only layers have: a second layer, opacity, a delay, an offset, its
own path, or bloom.

Generated paths, such as those of most presets, can have thousands of points.
Those play but are not shown as handles. Replace one with a single point to
draw your own.

## Layout

| file | what it does |
|---|---|
| `src/doc.ts` | the document and every change to it |
| `src/fields.ts` | the settings each kind of layer shows, with their limits |
| `src/history.ts` | undo and redo |
| `src/Stage.tsx`, `Timeline.tsx`, `Inspector.tsx`, `Gallery.tsx` | the interface |

`npm test -w brightfx-editor` type-checks and builds the site, then runs the
document model against the real engine: every preset must draw the same frame
once opened and save as the file it was, and every limit in `fields.ts` must be
the engine's own. Last, it uses the built site in Google Chrome, which must be
installed: layers, dragging, undo, presets, and files.
