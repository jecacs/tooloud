import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-articulation-"));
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

const labels = ["Let ring", "Palm mute", "Dead note", "Staccato", "Accent", "Heavy accent", "Tenuto"] as const;
type Technique = (typeof labels)[number];
const button = (window: TestWindow, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const inspector = (window: TestWindow) => window.page.getByRole("complementary", { name: "Inspector" });
const ink = (window: TestWindow, text: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: text });
const deadHead = /^\uE0AA$/;
const deadTab = /^x$/;
const heavySign = /^[\uE4AC\uE4AD]$/;

async function call<T>(window: TestWindow, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      const path = new URL(response.url()).pathname;
      if (path !== "/session" && path !== "/session/import") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

function tones(page: Page, bar = 1, track = 0) {
  const measure = page.score.measures.find(({ number }) => number === bar)?.measure;
  return page.score.parts[track]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices.flatMap(({ cells }) => cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])));
}

const marks = (page: Page, bar = 1, track = 0) =>
  tones(page, bar, track)?.map(({ stop, midi, articulation }) => [stop?.string, stop?.fret, midi, articulation]);

async function checkControls(window: TestWindow, active: Technique | null) {
  await expect.poll(() => button(window, active ?? "Dead note").isEnabled()).toBe(true);
  for (const name of labels) {
    const control = button(window, name);
    expect(await control.evaluate((element) => (element as HTMLButtonElement).disabled)).toBe(
      active !== null && active !== name,
    );
    expect(await control.getAttribute("aria-pressed")).toBe(String(name === active));
  }
  if (active) {
    expect(await inspector(window).getByText("Technique", { exact: true }).isVisible()).toBe(true);
    expect(await inspector(window).getByText(active, { exact: true }).isVisible()).toBe(true);
    expect(await window.page.getByText(`Clear ${active} to switch techniques.`, { exact: true }).isVisible()).toBe(
      true,
    );
  }
}

async function change(window: TestWindow, name: Technique, key = false) {
  const control = button(window, name);
  const result = await call<Submitted>(window, "submit", () => (key ? control.press("Space") : control.click()));
  expect(result.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

function inkPoint(window: TestWindow, glyph: RegExp) {
  return ink(window, glyph).evaluate((element) => {
    if (!(element instanceof SVGTextElement)) throw new Error("Missing SVG text.");
    const matrix = element.getScreenCTM();
    if (!matrix) throw new Error("Missing glyph coordinates.");
    const start = element.getStartPositionOfChar(0).matrixTransform(matrix);
    const end = element.getEndPositionOfChar(element.getNumberOfChars() - 1).matrixTransform(matrix);
    return { x: (start.x + end.x) / 2, y: start.y };
  });
}

test("a Dead note on one tone keeps its linked selection, fingering and keyboard input", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    expect(await button(window, "Dead note").isDisabled()).toBe(true);
    await window.choose("guitarDuo");
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    const chord = await window.change("ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "0");
    const [, low] = tones(chord.page) ?? [];
    if (!low) throw new Error("Missing low E.");
    expect(low.stop).toEqual({ string: 6, fret: 0 });
    await checkControls(window, null);
    expect(
      await page
        .locator(".palette-techniques")
        .evaluate(
          (grid) =>
            grid.scrollWidth <= grid.clientWidth &&
            Array.from(grid.querySelectorAll("button")).every((control) => control.scrollWidth <= control.clientWidth),
        ),
    ).toBe(true);

    const marked = await change(window, "Dead note", true);
    expect(marks(marked)).toEqual([
      [1, 0, 64, undefined],
      [6, 0, 40, "dead"],
    ]);
    expect(marks(marked, 1, 1)).toEqual(marks(chord.page, 1, 1));
    expect(await ink(window, deadHead).count()).toBe(1);
    expect(await ink(window, deadTab).count()).toBe(1);
    await checkControls(window, "Dead note");
    expect(await inspector(window).getByText("Unpitched stroke", { exact: true }).isVisible()).toBe(true);
    expect(await window.text()).toContain("unpitched stroke, string 6 fret 0");
    expect(await window.text()).not.toContain("sounds");

    await window.press(window.shortcuts.zoomIn);
    await checkControls(window, "Dead note");
    const tab = await inkPoint(window, deadTab);
    const high = (await window.frets()).find(({ x, y }) => Math.abs(x - tab.x) < 3 && y < tab.y);
    await window.click(high);
    expect(await window.text()).toContain("string 1 fret 0");
    await checkControls(window, null);
    const accented = await change(window, "Accent");
    expect(marks(accented)).toEqual([
      [1, 0, 64, "accent"],
      [6, 0, 40, "dead"],
    ]);

    await window.click(await inkPoint(window, deadHead));
    expect(await window.text()).toContain("unpitched stroke, string 6 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);
    await checkControls(window, "Dead note");
    await window.click(await inkPoint(window, deadTab));
    expect(await window.text()).toContain("string 6 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);

    const refretted = await window.change("4");
    expect(tones(refretted.page)?.[1]).toMatchObject({
      note: low.note,
      stop: { string: 6, fret: 4 },
      articulation: "dead",
    });
    expect(await ink(window, deadTab).count()).toBe(1);
    await window.press("1");
    expect(await button(window, "Dead note").isDisabled()).toBe(true);
    await window.press("Escape");
    await checkControls(window, "Dead note");
    const cleared = await change(window, "Dead note");
    expect(marks(cleared)).toEqual([
      [1, 0, 64, "accent"],
      [6, 4, 44, undefined],
    ]);
    expect(await window.text()).toContain("sounds G♯2, string 6 fret 4");
    await window.click((await window.frets()).find(({ text }) => text === "4"));
    expect(await window.text()).toContain("string 6 fret 4");
    await checkControls(window, null);
    expect(await ink(window, deadHead).count()).toBe(0);
    expect(await ink(window, deadTab).count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("an original imported chord keeps both marks through selection, history, copy and reopen", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  try {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
    await chooser.setFiles(
      fileURLToPath(new URL("../../../tests/fixtures/import/articulation/mixed.gp", import.meta.url)),
    );
    const imported = await call<ImportAccepted>(window, "importAccept", () =>
      button(window, "Open imported score").click(),
    );
    if (!imported.page) throw new Error("Missing accepted score.");
    const source = marks(imported.page);
    expect(source).toEqual([
      [6, 0, 40, "dead"],
      [1, 0, 64, "heavyAccent"],
      [2, 0, 59, undefined],
      [1, 0, 64, undefined],
    ]);
    const [low] = tones(imported.page) ?? [];
    if (!low) throw new Error("Missing imported dead tone.");
    expect(await ink(window, heavySign).count()).toBe(1);
    await window.press(shortcuts.zoomIn);
    const tab = await inkPoint(window, deadTab);
    await window.click((await window.frets()).find(({ x, y }) => Math.abs(x - tab.x) < 3 && y < tab.y));
    await checkControls(window, "Heavy accent");
    expect(await window.text()).toContain("string 1 fret 0");
    await window.click(await inkPoint(window, deadHead));
    await checkControls(window, "Dead note");
    await window.click(tab);
    expect(await window.text()).toContain("unpitched stroke, string 6 fret 0");

    const cleared = await change(window, "Dead note");
    expect(tones(cleared)?.[0]).toEqual({ ...low, articulation: undefined });
    expect(tones(cleared)?.slice(1)).toEqual(tones(imported.page)?.slice(1));
    expect(await ink(window, deadHead).count()).toBe(0);
    expect(await ink(window, heavySign).count()).toBe(1);
    const undone = await window.change(shortcuts.undo);
    expect(marks(undone.page)).toEqual(source);
    expect(await ink(window, deadTab).count()).toBe(1);
    const redone = await window.change(shortcuts.redo);
    expect(marks(redone.page)).toEqual(marks(cleared));
    expect(await ink(window, deadTab).count()).toBe(0);
    await window.change(shortcuts.undo);

    await button(window, "Select bar 1").click();
    await window.settle();
    expect(await button(window, "Dead note").isDisabled()).toBe(true);
    const copied = await window.change(shortcuts.copyBars);
    expect(copied.page.clipboard?.count).toBe(1);
    const pasted = await window.change(shortcuts.pasteBefore);
    expect(pasted.page.score.measureCount).toBe(2);
    expect([marks(pasted.page, 1), marks(pasted.page, 2)]).toEqual([source, source]);
    const sourceIds = new Set(tones(imported.page)?.map(({ note }) => note));
    expect(tones(pasted.page, 2)?.map(({ note }) => note)).toEqual([...sourceIds]);
    expect(tones(pasted.page, 1)?.some(({ note }) => sourceIds.has(note))).toBe(false);

    const saved = await call<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    await button(window, `Project library, Project ${saved.project.id} · Saved`).click();
    await call<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");

    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await button(fresh, /^Project library, Unsaved score/).click();
      const reopened = await call<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${saved.project.id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
      expect(reopened.page.score.session).not.toBe(pasted.page.score.session);
      expect(reopened.page.canUndo).toBe(false);
      expect([marks(reopened.page, 1), marks(reopened.page, 2)]).toEqual([source, source]);
      expect(await ink(fresh, deadHead).count()).toBe(2);
      expect(await ink(fresh, deadTab).count()).toBe(2);
      expect(await ink(fresh, heavySign).count()).toBe(2);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

declare global {
  interface Window {
    setArticulationClock(frame: number): Promise<void>;
  }
}

async function installSilentClock(window: TestWindow) {
  await window.page.evaluate(() => {
    let frame = 0;
    let reads = 0;
    const noop = () => {};
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      state = "suspended";

      get currentTime() {
        reads += 1;
        return frame / this.sampleRate;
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
        return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
      }
    }

    globalThis.window.setArticulationClock = async (target) => {
      // Let the scheduler look ahead at each step of the real preview plan.
      while (frame < target) {
        frame = Math.min(frame + 3600, target);
        const prior = reads;
        while (reads === prior) await new Promise((resolve) => requestAnimationFrame(resolve));
      }
    };
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  });
}

test("a passive playback page makes articulation controls natively unavailable until editing returns", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    const opened = await call<Page>(window, "open", () => window.choose("longGuitar"));
    const [openingTone] = tones(opened, 16) ?? [];
    if (!openingTone) throw new Error("Missing bar 16 opening tone.");
    expect(openingTone).toMatchObject({ stop: { string: 4, fret: 0 }, midi: 50 });

    await window.goTo(16);
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);
    await expect.poll(() => window.caretInSight()).toBe(true);
    const [guide] = await window.boxes("guide");
    if (!guide) throw new Error("Missing bar 16 beat guide.");
    const frets = (await window.frets()).filter(
      ({ x, y }) => Math.abs(x - guide.x) < 3 && y >= guide.y && y <= guide.y + guide.height,
    );
    expect(frets.map(({ text }) => text)).toEqual(["0"]);
    await window.click(frets[0]);
    const caret = await window.text();
    expect(caret).toBe("Bar 16, beat 1, string 4: D4, sounds D3, string 4 fret 0, quarter");
    await checkControls(window, null);
    const writes: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") writes.push(body.intent);
    });

    await installSilentClock(window);
    await window.press("Space");
    await page.locator('.playing-measure[data-bar="16"]').waitFor({ state: "visible" });
    await page.evaluate(() => globalThis.window.setArticulationClock(97_440));
    await page.locator(".playback-page .score-playhead").waitFor({ state: "visible" });
    expect(await page.locator(".playing-measure").getAttribute("data-bar")).toBe("17");

    for (const name of labels) {
      const control = button(window, name);
      expect(await control.evaluate((element) => (element as HTMLButtonElement).disabled)).toBe(true);
      await control.evaluate((element) => (element as HTMLButtonElement).click());
    }
    await window.settle();
    expect(writes).toEqual([]);
    expect(await window.text()).toBe(caret);

    await window.press("Space");
    const playbackPage = page.locator(".playback-page");
    await playbackPage.waitFor({ state: "hidden" });
    expect(await playbackPage.evaluate((element) => element instanceof HTMLElement && element.hidden)).toBe(true);
    expect(await playbackPage.locator(".playback-drawing svg, .score-playhead").count()).toBe(0);
    expect(await page.locator(".editable-score .drawing > div").isVisible()).toBe(true);
    expect(await window.text()).toBe(caret);
    await checkControls(window, null);
    const marked = await change(window, "Tenuto");
    expect(tones(marked, 16)?.[0]).toEqual({ ...openingTone, articulation: "tenuto" });
    expect(writes).toEqual([
      expect.objectContaining({
        session: opened.score.session,
        expected: opened.score.revision,
        action: {
          do: "edit",
          edits: [{ do: "setArticulation", note: openingTone.note, articulation: "tenuto", enabled: true }],
        },
      }),
    ]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
