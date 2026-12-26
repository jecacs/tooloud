import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk | undefined;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-playhead-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

declare global {
  interface Window {
    setPlayheadFrame: (frame: number) => void;
  }
}

async function silentClock(window: TestWindow) {
  await window.page.evaluate(() => {
    let output: SilentOutput | undefined;
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      currentTime = 0;
      state = "suspended";

      constructor() {
        output = this;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
      }

      createChannelMerger() {
        return { connect() {}, disconnect() {} };
      }

      createGain() {
        const noop = () => {};
        return {
          connect: noop,
          disconnect: noop,
          gain: {
            value: 0,
            cancelScheduledValues: noop,
            setValueAtTime: noop,
            linearRampToValueAtTime: noop,
            exponentialRampToValueAtTime: noop,
          },
        };
      }

      createOscillator() {
        return { frequency: { value: 0 }, connect() {}, disconnect() {}, start() {}, stop() {} };
      }
    }

    globalThis.window.setPlayheadFrame = (frame) => {
      if (!output) throw new Error("Missing silent playback output.");
      output.currentTime = frame / output.sampleRate;
    };
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  });
}

async function finishLayout(window: TestWindow) {
  await window.page.waitForFunction(() => globalThis.window.layouts.length > 0);
  await window.page.evaluate(() => {
    for (const complete of globalThis.window.layouts.splice(0).reverse()) complete();
  });
  await window.settle();
}

test("the moving line follows linked ink, releases held geometry and preserves input and history", async () => {
  if (!desk) throw new Error("Missing browser test window.");
  const window = await desk.open({ width: 1440, height: 900, path: "test/chrome/slow.html" });
  const { page } = window;
  try {
    await finishLayout(window);
    await window.choose("guitarDuo");
    await finishLayout(window);
    await silentClock(window);
    const sheet = page.getByRole("application", { name: "Score" });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const playhead = page.locator(".score-playhead");
    const playingBar = page.locator(".playing-measure");
    const drawing = page.locator(".drawing > div");
    const firstDrawing = await drawing.elementHandle();
    const [fret] = await window.frets();
    const head = await window.headOf("0");
    if (!fret || !head || !firstDrawing) throw new Error("Missing linked opening note.");
    let previewCalls = 0;
    let writes = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call = request.postDataJSON()?.call;
      if (call === "preview") previewCalls += 1;
      if (call === "submit") writes += 1;
    });

    await sheet.focus();
    const before = await window.text();
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
      ),
      window.press("Space"),
    ]);
    const reply = (await response.json()) as { ok?: Preview };
    const firstBar = reply.ok?.cursor?.[0];
    const nextAnchor = firstBar?.[1];
    if (!firstBar || !nextAnchor) throw new Error("Rust did not provide the opening display anchors.");
    expect(firstBar[0]).toEqual(["0", 0, 0]);
    await playingBar.waitFor({ state: "visible" });
    expect(await playingBar.getAttribute("data-bar")).toBe("1");
    expect(await playhead.count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(await button("Undo").isDisabled()).toBe(true);

    const lead = 1440;
    await page.evaluate((frame) => globalThis.window.setPlayheadFrame(frame), lead);
    await playhead.waitFor({ state: "visible" });
    const start = await playhead.boundingBox();
    if (!start) throw new Error("The score line has no painted bounds.");
    expect(Math.abs(start.x + start.width / 2 - fret.x)).toBeLessThan(3);
    expect(start.y).toBeLessThan(head.y);
    expect(start.y + start.height).toBeGreaterThan(fret.y);
    expect(await playhead.evaluate((line) => getComputedStyle(line).pointerEvents)).toBe("none");

    await page.evaluate((frame) => globalThis.window.setPlayheadFrame(frame), lead + Math.floor(nextAnchor[1] / 2));
    await expect.poll(async () => (await playhead.boundingBox())?.x ?? 0).toBeGreaterThan(start.x + 2);
    expect(await playhead.count()).toBe(1);
    expect(await drawing.evaluate((node, first) => node === first, firstDrawing)).toBe(true);
    expect(await window.text()).toBe(before);
    expect(await window.hasFocus()).toBe(true);
    await window.press("ArrowRight");
    expect(await window.text()).not.toBe(before);
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(writes).toBe(0);

    const secondTrack = page
      .getByRole("region", { name: "Global view" })
      .getByRole("button", { name: "Select track 2" });
    await secondTrack.click();
    await expect.poll(() => secondTrack.getAttribute("aria-pressed")).toBe("true");
    await page.waitForFunction(() => globalThis.window.layouts.length > 0);
    expect(await playhead.count()).toBe(0);
    expect(await playingBar.count()).toBe(0);
    expect(await button("Stop MIDI preview").isVisible()).toBe(true);
    await finishLayout(window);
    await playhead.waitFor({ state: "visible" });
    expect(await drawing.evaluate((node, first) => node === first, firstDrawing)).toBe(false);
    expect(await window.frets()).toHaveLength(2);
    expect(previewCalls).toBe(1);
    expect(writes).toBe(0);
    expect(await button("Undo").isDisabled()).toBe(true);

    await button("Stop MIDI preview").click();
    await playhead.waitFor({ state: "hidden" });
    expect(await playingBar.count()).toBe(0);
    await sheet.focus();
    const edit = await window.change("2", "Enter");
    expect(edit.reply.result).toBe("done");
    expect(await button("Undo").isDisabled()).toBe(false);
    expect(writes).toBe(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
