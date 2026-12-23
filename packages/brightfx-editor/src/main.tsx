import { createRoot } from "react-dom/client";
import { BrightFX } from "brightfx-js";
import wasmUrl from "brightfx-js/brightfx_wasm_bg.wasm?url";
import { App } from "./App.tsx";
import "./style.css";

const root = createRoot(document.getElementById("root")!);
try {
  root.render(<App engine={await BrightFX.init(new URL(wasmUrl, document.baseURI))} />);
} catch (error) {
  root.render(
    <p className="fatal">
      The effects engine didn't load, so there is nothing to edit with. Reload the page to try again. ({String(error)})
    </p>,
  );
}
