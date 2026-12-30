import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { ImportAccepted, Page, ProjectResult, SavedVersionComparison } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const previousLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-beat-annotations-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (previousLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = previousLibrary;
    if (library) await rm(library, { force: true, recursive: true });
  }
});

const fixtures = new URL("../../../tests/fixtures/import/beat-annotations/", import.meta.url);
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const landscape = { width: 1440, height: 1000 };
const inspectText = (window: Window) => window.page.locator(".inspector-selection .beat-text");
const labelSelector = '.drawing svg g[class^="tl-beat-text-"] > text';
const labels = (window: Window) => window.page.locator(labelSelector);
type Fixture =
  "positive.gp" | "padded.gp" | "padded-eighths.gp" | "plain.gp" | "text.gp" | "text-cdata.gp" | "adjacent.gp";

async function reply<T>(window: Window, path: string, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== path) return false;
      const request = response.request().postDataJSON();
      return request?.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

async function importScore(window: Window, name: Fixture) {
  const [chooser] = await Promise.all([
    window.page.waitForEvent("filechooser"),
    button(window, "Import score…").click(),
  ]);
  await chooser.setFiles({ name, mimeType: "application/zip", buffer: await readFile(new URL(name, fixtures)) });
  const review = window.page.getByRole("region", { name: "Review score import" });
  const open = review.getByRole("button", { name: "Open imported score", exact: true });
  await open.waitFor();
  if (name.startsWith("padded")) {
    expect(await review.getByText(/leaves source scale, beaming and stem layout behind/u).count()).toBeGreaterThan(0);
  }
  const { page } = await reply<ImportAccepted>(window, "/session/import", "importAccept", () => open.click());
  if (!page) throw new Error("Missing imported page.");
  return page;
}

function cells(page: Page, number = 1) {
  const index = page.score.measures.findIndex((measure) => measure.number === number);
  return page.score.parts[0]?.staves[0]?.bars[index]?.voices[0]?.cells ?? [];
}

function writtenMusic(page: Page, withBeatText = false) {
  return page.score.measures.map(({ number, meter }) => ({
    meter,
    cells: cells(page, number).map(({ kind, onset, value, ...cell }) => ({
      kind,
      onset,
      value,
      ...("notes" in cell && {
        ...(withBeatText && cell.beatText && { beatText: cell.beatText }),
        notes: cell.notes.map(({ midi, written, sounding, stop }) => ({ midi, written, sounding, stop })),
      }),
    })),
  }));
}

/** Run the mounted transport using Chromium's Web Audio nodes and an offline destination. */
async function preparePlayback(window: Window) {
  await window.page.evaluate(() => {
    class Output {
      readonly sampleRate = 48_000;
      readonly currentTime = 0;
      readonly context = new OfflineAudioContext(2, 4800, this.sampleRate);
      readonly destination = this.context.destination;
      readonly createGain = this.context.createGain.bind(this.context);
      readonly createChannelMerger = this.context.createChannelMerger.bind(this.context);
      readonly createOscillator = this.context.createOscillator.bind(this.context);
      state = "suspended";
      async resume() {
        this.state = "running";
      }
      async close() {
        this.state = "closed";
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { value: Output });
  });
}

async function playback(window: Window, score: Page) {
  const plan = await reply<Preview>(window, "/session", "preview", () => button(window, "Play MIDI preview").click());
  expect(plan).toMatchObject({ session: score.score.session, revision: score.score.revision, rate: 48_000 });
  await button(window, "Stop MIDI preview").click();
  await window.settle();
  return { bars: plan.bars, endFrame: plan.endFrame, holds: plan.holds.map(({ part: _part, ...hold }) => hold) };
}

async function trackInspector(window: Window) {
  const track = window.page.getByRole("tab", { name: "Track", exact: true });
  if (!(await track.isVisible())) await window.togglePane("Inspector");
  await track.click();
  await window.settle();
}

async function selectAttack(window: Window, view: "staff" | "tab", index: number, expectedText: string) {
  const ink = await (view === "staff" ? window.heads() : window.frets());
  await window.click(ink[index]);
  expect(await inspectText(window).textContent()).toBe(expectedText);
  expect(await window.boxes("selection")).toHaveLength(2);
}

async function visibleLabels(
  window: Window,
  instructions: readonly (readonly [index: number, text: string])[],
  mode: "literal" | "fitted" = "literal",
) {
  await expect.poll(() => labels(window).count()).toBe(instructions.length);
  const points = await labels(window).evaluateAll((texts) =>
    texts.map((text) => {
      const { x, y, width, height } = text.getBoundingClientRect();
      return { x, y, width, height, text: text.textContent };
    }),
  );
  const [heads, frets, sheet] = await Promise.all([window.heads(), window.frets(), window.sheetClient()]);
  for (const [index, [attack, instruction]] of instructions.entries()) {
    const label = points[index];
    const head = heads[attack];
    const fret = frets[attack];
    if (!label || !head || !fret) throw new Error("Missing annotated attack ink.");
    if (mode === "fitted" && label.text !== instruction) {
      expect(label.text).toMatch(/.+…$/u);
      const prefix = label.text?.slice(0, -1) ?? "";
      expect(prefix.length).toBeLessThan(instruction.length);
      expect(instruction.startsWith(prefix)).toBe(true);
    } else {
      expect(label.text).toBe(instruction);
    }
    expect(label.width).toBeGreaterThan(0);
    expect(label.height).toBeGreaterThan(0);
    expect(Math.abs(label.x - head.x)).toBeLessThan(12);
    expect(Math.abs(label.x - fret.x)).toBeLessThan(12);
    expect(label.y + label.height).toBeLessThan(head.y);
    expect(label.y).toBeGreaterThanOrEqual(sheet.y - 1);
    expect(label.x).toBeGreaterThanOrEqual(sheet.x - 1);
    expect(label.x + label.width).toBeLessThanOrEqual(sheet.x + sheet.width + 1);
    for (const earlier of points.slice(0, index)) {
      expect(
        earlier.x + earlier.width <= label.x ||
          label.x + label.width <= earlier.x ||
          earlier.y + earlier.height <= label.y ||
          label.y + label.height <= earlier.y,
      ).toBe(true);
    }
  }
  return points.map(({ text }) => text);
}

async function save(window: Window) {
  const result = await reply<ProjectResult>(
    window,
    "/session",
    "project",
    () => button(window, "Save project").click(),
    "save",
  );
  if (result.kind !== "saved") throw new Error("Missing saved project.");
  return result;
}

test("opens the disclosed beaming omission, preserves three written bars and edits the final blank", async () => {
  const window = await desk.open(landscape);
  try {
    await preparePlayback(window);
    const control = await importScore(window, "positive.gp");
    const controlPlan = await playback(window, control);
    const padded = await importScore(window, "padded.gp");
    expect(padded).toMatchObject({ canUndo: false, canRedo: false });
    expect(writtenMusic(padded)).toEqual(writtenMusic(control));
    expect(padded.score.measures.map(({ number, meter }) => [number, meter])).toEqual(
      [1, 2, 3, 4].map((number) => [number, { beats: 2, unit: 4 }]),
    );
    for (const bar of [1, 2, 3]) {
      expect(cells(padded, bar).map(({ kind, onset, value }) => [kind, onset, value.base])).toEqual([
        ["notes", "0", "quarter"],
        ["notes", "1", "quarter"],
      ]);
    }
    const empty = cells(padded, 4);
    expect(empty.map(({ kind, onset }) => [kind, onset])).toEqual([
      ["space", "0"],
      ["space", "1"],
    ]);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "1", "0", "1", "0", "1"]);
    expect(await window.heads()).toHaveLength(6);
    const plan = await playback(window, padded);
    expect(plan).toEqual(controlPlan);
    expect(plan.endFrame).toBe(192_000);
    expect(plan.bars.at(-1)).toEqual({ number: 4, start: 144_000, end: 192_000 });
    expect(plan.holds.map(({ start, end }) => [start, end])).toEqual(
      Array.from({ length: 6 }, (_, index) => [index * 24_000, (index + 1) * 24_000]),
    );
    await window.goTo(4);
    expect(await window.text()).toMatch(/^Bar 4, beat 1,.*empty/u);
    const edit = await window.change("2", "Enter");
    expect(edit.reply.result).toBe("done");
    expect(cells(edit.page, 4)[0]).toMatchObject({
      kind: "notes",
      onset: "0",
      notes: [{ stop: { string: 1, fret: 2 } }],
    });
    const undo = await window.change(window.shortcuts.undo);
    expect(cells(undo.page, 4)).toEqual(empty);
    expect(await window.heads()).toHaveLength(6);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("draws two ordinary beams over each occupied 2/4 bar and none in the blank", async () => {
  const window = await desk.open(landscape);
  try {
    const padded = await importScore(window, "padded-eighths.gp");
    expect(cells(padded, 4).map(({ kind, onset }) => [kind, onset])).toEqual([
      ["space", "0"],
      ["space", "1"],
    ]);
    for (const bar of [1, 2, 3]) {
      expect(cells(padded, bar).map(({ kind, onset, value }) => [kind, onset, value.base])).toEqual(
        ["0", "1/2", "1", "3/2"].map((onset) => ["notes", onset, "eighth"]),
      );
    }
    const heads = await window.heads();
    expect(heads).toHaveLength(12);
    const beams = await window.page.locator(".drawing svg path").evaluateAll((paths) =>
      paths.flatMap((path) => {
        const d = path.getAttribute("d") ?? "";
        if (!(path instanceof SVGPathElement) || !/^\s*M[^MLCZ]+L[^MLCZ]+L[^MLCZ]+L[^MLCZ]+Z\s*$/iu.test(d)) {
          return [];
        }
        // AlphaTab paints a filled four-corner beam from one stem to the next.
        const [start, end, lowerEnd, lowerStart] = [...d.matchAll(/[ML](-?[\d.]+),(-?[\d.]+)/g)].map(([, x, y]) => ({
          x: Number(x),
          y: Number(y),
        }));
        if (!start || !end || !lowerEnd || !lowerStart || start.x !== lowerStart.x || end.x !== lowerEnd.x) {
          return [];
        }
        const thickness = Math.abs(start.y - lowerStart.y);
        const { x, y, width } = path.getBoundingClientRect();
        return width > 10 && thickness >= 2 && thickness < 12 ? [{ x, y, width }] : [];
      }),
    );
    expect(beams).toHaveLength(6);
    for (const [index, head] of heads.entries()) {
      if (index % 2 !== 0) continue;
      const sibling = heads[index + 1];
      if (!sibling) throw new Error("Missing beamed sibling.");
      expect(
        beams.filter(
          ({ x, y, width }) =>
            Math.abs(x - head.x) < 8 && Math.abs(x + width - sibling.x) < 8 && Math.abs(y - head.y) < 55,
        ),
      ).toHaveLength(1);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

const repeated = [
  [0, "Lightly"],
  [2, "Lightly"],
] as const;

test("keeps literal text on each written attack through linked editing, history and a fresh Host", async () => {
  const window = await desk.open(landscape);
  let saved: Awaited<ReturnType<typeof save>>;
  let edited: Page;
  try {
    await preparePlayback(window);
    const plain = await importScore(window, "plain.gp");
    expect(await labels(window).count()).toBe(0);
    const controlPlan = await playback(window, plain);
    const marked = await importScore(window, "text.gp");
    expect(writtenMusic(marked)).toEqual(writtenMusic(plain));
    expect(marked).toMatchObject({ canUndo: false, canRedo: false });
    const initialCells = cells(marked);
    expect(initialCells.map((cell) => [cell.onset, cell.kind === "notes" ? cell.beatText : undefined])).toEqual([
      ["0", "Lightly"],
      ["1/2", undefined],
      ["1", "Lightly"],
      ["3/2", undefined],
      ["2", undefined],
      ["3", undefined],
    ]);
    const [opening, , reuse] = initialCells;
    if (opening?.kind !== "notes" || !opening.notes[0] || reuse?.kind !== "notes" || !reuse.notes[0]) {
      throw new Error("Missing independently written attacks.");
    }
    expect(opening.event).not.toBe(reuse.event);
    expect(opening.notes[0].note).not.toBe(reuse.notes[0].note);
    const plan = await playback(window, marked);
    expect(plan).toEqual(controlPlan);
    expect(plan.holds).toHaveLength(7);
    expect(plan.endFrame).toBe(96_000);
    await trackInspector(window);
    await visibleLabels(window, repeated);
    await selectAttack(window, "staff", 0, "Lightly");
    await selectAttack(window, "tab", 2, "Lightly");
    await window.click((await window.frets())[1]);
    expect(await inspectText(window).count()).toBe(0);
    await selectAttack(window, "tab", 0, "Lightly");
    const edit = await window.change("2", "Enter");
    expect(edit.reply.result).toBe("done");
    edited = edit.page;
    expect(cells(edited)[0]).toMatchObject({
      event: opening.event,
      beatText: "Lightly",
      notes: [{ note: opening.notes[0].note, midi: 66, stop: { string: 1, fret: 2 } }],
    });
    expect(cells(edited).slice(1)).toEqual(initialCells.slice(1));
    expect(cells((await window.change(window.shortcuts.undo)).page)).toEqual(initialCells);
    await visibleLabels(window, repeated);
    expect(cells((await window.change(window.shortcuts.redo)).page)).toEqual(cells(edited));
    await visibleLabels(window, repeated);
    saved = await save(window);
    await button(window, /^Project library,/u).click();
    await reply<ProjectResult>(
      window,
      "/session",
      "project",
      () => button(window, "Close project…").click(),
      "closeProject",
    );
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }

  const reopened = await desk.open(landscape);
  try {
    const libraryToggle = button(reopened, /^Project library,/u);
    await libraryToggle.click();
    const restored = await reply<ProjectResult>(
      reopened,
      "/session",
      "project",
      () => button(reopened, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (restored.kind !== "opened") throw new Error("Missing reopened project.");
    expect(restored.page.score.session).not.toBe(edited.score.session);
    expect(restored.page).toMatchObject({ canUndo: false, canRedo: false });
    // A fresh Host issues new session aliases for the same persisted contents.
    expect(writtenMusic(restored.page, true)).toEqual(writtenMusic(edited, true));
    await trackInspector(reopened);
    await visibleLabels(reopened, repeated);
    await selectAttack(reopened, "staff", 0, "Lightly");
    await selectAttack(reopened, "tab", 0, "Lightly");

    const chord = await reopened.change("ArrowDown", "0");
    expect(chord.reply.result).toBe("done");
    expect(cells(chord.page)[0]).toMatchObject({ beatText: "Lightly", notes: [{}, {}] });
    await visibleLabels(reopened, [
      [0, "Lightly"],
      [3, "Lightly"],
    ]);
    await selectAttack(reopened, "tab", 0, "Lightly");
    await selectAttack(reopened, "tab", 1, "Lightly");

    const next = await save(reopened);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await reply(reopened, "/session", "project", () => button(reopened, "Saved versions").click(), "listVersions");
    await reopened.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(saved.version);
    await reopened.page.getByRole("combobox", { name: "After", exact: true }).selectOption(next.version);
    const comparison = await reply<SavedVersionComparison>(
      reopened,
      "/session",
      "project",
      () => button(reopened, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison.events).toMatchObject({
      changed: 1,
      sample: [{ before: { noteCount: 1, beatText: "Lightly" }, after: { noteCount: 2, beatText: "Lightly" } }],
    });
    const table = reopened.page.getByRole("table", { name: "Events detail", exact: true });
    expect(await table.getByText("Beat text · Lightly", { exact: true }).count()).toBe(2);
    expect(reopened.complaints).toEqual([]);
  } finally {
    await reopened.page.close();
  }
});

test("fits a long literal CDATA instruction in a compact linked layout", async () => {
  const window = await desk.open({ width: 760, height: 980 });
  try {
    const raw = 'Café & "e\u0301" grad — keep it light';
    const marked = await importScore(window, "text-cdata.gp");
    expect(marked.score.measures[0]?.meter).toEqual({ beats: 2, unit: 4 });
    expect(cells(marked).map((cell) => (cell.kind === "notes" ? cell.beatText : undefined))).toEqual([undefined, raw]);
    const [closed] = await visibleLabels(window, [[1, raw]], "fitted");
    expect(closed).toContain('Café & "e\u0301"');
    const room = await window.drawingRoom();
    await trackInspector(window);
    expect(await window.drawingRoom()).toBeLessThan(room);
    const [open] = await visibleLabels(window, [[1, raw]], "fitted");
    expect(open).toContain('Café & "e\u0301"');
    await selectAttack(window, "staff", 1, raw);
    await selectAttack(window, "tab", 1, raw);
    expect(await labels(window).locator("*").count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("keeps adjacent wide instructions clear and both linked attacks usable", async () => {
  const window = await desk.open({ width: 900, height: 980 });
  try {
    const first = "W".repeat(32);
    const second = "M".repeat(32);
    const marked = await importScore(window, "adjacent.gp");
    expect(cells(marked).map((cell) => [cell.onset, cell.kind === "notes" ? cell.beatText : undefined])).toEqual([
      ["0", first],
      ["1/2", second],
      ["1", undefined],
    ]);
    const instructions = [
      [0, first],
      [1, second],
    ] as const;
    await visibleLabels(window, instructions, "fitted");
    const room = await window.drawingRoom();
    await trackInspector(window);
    expect(await window.drawingRoom()).toBeLessThan(room);
    const visible = await visibleLabels(window, instructions, "fitted");
    expect(visible).toEqual([expect.stringMatching(/^W+…$/u), expect.stringMatching(/^M+…$/u)]);
    for (const [attack, instruction] of instructions) {
      await selectAttack(window, "staff", attack, instruction);
      await selectAttack(window, "tab", attack, instruction);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
