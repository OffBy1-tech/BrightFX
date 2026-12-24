// The built editor in a real browser: what the tests of its document model
// cannot see. It needs Google Chrome, which CI's runners have.
import { after, afterEach, before, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { chromium, type Browser, type Locator, type Page } from "playwright-core";
import { preview, type PreviewServer } from "vite";
import type { EffectConfig, Layer } from "brightfx-js";

let server: PreviewServer;
let browser: Browser;
let url: string;
let page: Page;
let errors: string[];

before(async () => {
  // Under a folder, as GitHub Pages serves it.
  server = await preview({
    root: fileURLToPath(new URL("..", import.meta.url)), base: "/BrightFX/", logLevel: "error",
    preview: { port: 0, host: "127.0.0.1" },
  });
  url = server.resolvedUrls!.local[0];
  browser = await chromium.launch({ channel: "chrome" });
});
after(async () => {
  await browser?.close();
  await server?.close();
});

beforeEach(async () => {
  // Reduced motion: the preview starts paused, so frames can be compared.
  page = await browser.newPage({ viewport: { width: 1500, height: 900 }, reducedMotion: "reduce" });
  page.setDefaultTimeout(10_000);
  errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  page.on("console", (message) => { if (message.type() === "error") errors.push(message.text()); });
  await page.goto(url);
  await button("Play").waitFor();
});
afterEach(async () => {
  await page.close();
  assert.deepEqual(errors, []);
});

const button = (name: string) => page.getByRole("button", { name, exact: true });
const settings = () => page.getByRole("complementary", { name: "Settings" });
/** The layers' names, front to back. */
const rows = () => page.locator(".layer:not(.effect) .pick").allTextContents();
const add = (kind: string) => page.getByLabel("Add a layer").selectOption(kind);
const scrub = (time: number) => page.getByLabel("Playhead, in seconds").fill(String(time));

/** The preview's pixels, once two frames in a row agree. */
async function picture(): Promise<string> {
  const read = () => page.getByLabel("Effect preview").evaluate((canvas) => new Promise<string>((resolve) =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve((canvas as HTMLCanvasElement).toDataURL())))));
  let last = await read();
  for (;;) {
    const next = await read();
    if (next === last) return next;
    last = next;
  }
}

/** The file the editor would save, and its name. */
async function save(): Promise<{ name: string; file: EffectConfig }> {
  const [download] = await Promise.all([page.waitForEvent("download"), button("Save file").click()]);
  return { name: download.suggestedFilename(), file: JSON.parse(await readFile(await download.path(), "utf8")) };
}
const layers = async (): Promise<Layer[]> => (await save()).file.layers ?? [];

async function drag(what: Locator, dx: number, dy: number) {
  const box = (await what.boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 4 });
  await page.mouse.move(x + dx, y + dy, { steps: 4 });
  await page.mouse.up();
}

test("every preset is in the gallery, and one opens and saves as it was", async () => {
  await button("Presets").click();
  const presets = page.locator(".preset:enabled");
  await presets.nth(7).waitFor();
  assert.equal(await presets.count(), await page.locator(".preset").count());
  await presets.filter({ hasText: "Moon Seal" }).click();
  assert.equal(await page.getByRole("heading", { level: 1 }).textContent(), "Moon Seal");
  const { name, file } = await save();
  assert.equal(name, "moon-seal.brightfx.json");
  assert.deepEqual(file, JSON.parse(await readFile(new URL("../../../presets/moon-seal.brightfx.json", import.meta.url), "utf8")));
});

test("layers are added, copied, reordered, hidden, renamed, and removed", async () => {
  await add("ring");
  await add("petals");
  assert.deepEqual(await rows(), ["Petals 1", "Ring 1", "Particles"]);

  await button("Send Petals 1 back").click();
  assert.deepEqual(await rows(), ["Ring 1", "Petals 1", "Particles"]);
  await button("Bring Petals 1 forward").click();
  assert.deepEqual(await rows(), ["Petals 1", "Ring 1", "Particles"]);
  assert.ok(await button("Bring Petals 1 forward").isDisabled());
  assert.ok(await button("Send Particles back").isDisabled());

  const shown = await picture();
  await page.getByLabel("Show Petals 1").uncheck();
  assert.notEqual(await picture(), shown, "hiding a layer changes the picture");
  assert.deepEqual((await layers()).map((layer) => layer.enabled), [undefined, undefined, false]);
  await page.getByLabel("Show Petals 1").check();
  assert.equal(await picture(), shown);

  await button("Ring 1").click();
  await button("Duplicate").click();
  assert.equal(await page.getByLabel("Layer name").inputValue(), "Ring 1 copy", "the copy is selected");
  const saved = await layers();
  assert.equal(saved.length, 4);
  assert.equal(new Set(saved.map((layer) => layer.id)).size, 4, "a copy has an id of its own");

  await page.getByLabel("Layer name").fill("Halo");
  assert.deepEqual(await rows(), ["Petals 1", "Halo", "Ring 1", "Particles"]);
  await button("Remove").click();
  assert.deepEqual(await rows(), ["Petals 1", "Ring 1", "Particles"]);
});

test("no more than eight layers", async () => {
  for (let i = 0; i < 7; i++) await add("ring");
  assert.equal((await rows()).length, 8);
  assert.ok(await page.getByLabel("Add a layer").isDisabled());
});

test("a slider changes the picture, and one undo takes a whole drag back", async () => {
  await scrub(1);
  const before = await picture();
  const rate = page.getByLabel("Rate while on slider");
  const value = await rate.inputValue();
  const box = (await rate.boundingBox())!;
  await drag(rate, box.width * 0.3, 0);
  assert.notEqual(await rate.inputValue(), value);
  assert.notEqual(await picture(), before);
  await button("Undo").click();
  assert.equal(await rate.inputValue(), value);
  assert.equal(await picture(), before);
  assert.ok(await button("Undo").isDisabled());
});

test("undo works from the keyboard with a checkbox or a slider in focus, and leaves typing alone", async () => {
  const glow = settings().getByLabel("Glow", { exact: true });
  await glow.uncheck();
  await page.keyboard.press("ControlOrMeta+z");
  assert.ok(await glow.isChecked(), "undone from the checkbox");
  await page.keyboard.press("ControlOrMeta+Shift+z");
  assert.ok(!(await glow.isChecked()), "redone from the checkbox");

  // Its slider shows only while it is on.
  await glow.check();
  const slider = page.getByLabel("Glow radius slider");
  const value = await slider.inputValue();
  await slider.press("ArrowRight");
  assert.notEqual(await slider.inputValue(), value);
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await slider.inputValue(), value, "undone from the slider");

  // In a text field the shortcut belongs to the text.
  await page.getByLabel("Layer name").fill("Dust");
  const past = await glow.isChecked();
  await page.keyboard.press("ControlOrMeta+z");
  assert.equal(await glow.isChecked(), past);
});

test("a keyframe is dragged in space and a trigger in time", async () => {
  await scrub(2);
  await button("Add keyframe").click();
  await drag(page.getByLabel("Keyframe at 2.00 seconds"), 120, -80);
  await button("Add burst").click();
  await drag(button("Burst at 2 seconds"), 150, 0);
  const { file } = await save();
  const track = file.emitterTrack!;
  const [, moved] = track.keyframes;
  assert.ok(moved.x > 1000 && moved.y < 500, JSON.stringify(moved));
  const burst = track.triggers.find((trigger) => trigger.kind === "burst")!;
  assert.ok(burst.time > 2.2 && burst.time < 3.2, JSON.stringify(burst));

  await page.locator("body").click({ position: { x: 700, y: 20 } });
  await page.keyboard.press("Delete");
  assert.equal((await save()).file.emitterTrack!.triggers.length, 1, "Delete removes the selected trigger");
});

test("bloom, the tall frame, and following the pointer", async () => {
  await scrub(1);
  const plain = await picture();
  await button("Whole effect").click();
  await page.getByLabel("Spread bright light").check();
  assert.notEqual(await picture(), plain);

  await button("9:16").click();
  const canvas = page.getByLabel("Effect preview");
  const size = (await canvas.boundingBox())!;
  assert.ok(size.height > size.width);

  await button("16:9").click();
  await button("Follow pointer").click();
  const box = (await canvas.boundingBox())!;
  const empty = await canvas.evaluate((element) => (element as HTMLCanvasElement).toDataURL());
  await page.mouse.click(box.x + box.width / 3, box.y + box.height / 2);
  await page.waitForFunction((was) => document.querySelector("canvas")!.toDataURL() !== was, empty);
});

test("a file that is not an effect says so and changes nothing", async () => {
  const picker = page.getByLabel("Open an effect file");
  const open = (text: string) => picker.setInputFiles({ name: "x.json", mimeType: "application/json", buffer: Buffer.from(text) });
  for (const [text, says] of [["nope", /isn't JSON/], ["{}", /no schemaVersion/], ['{"schemaVersion":9}', /version 9/], ['{"schemaVersion":5,"id":"x"}', /can't play/]] as const) {
    await open(text);
    await page.getByRole("alert").filter({ hasText: says }).waitFor();
  }
  assert.deepEqual(await rows(), ["Particles"]);
  assert.ok(await button("Undo").isDisabled());
});
