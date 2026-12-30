import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Page, ProjectResult, SavedVersionComparison } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-pick-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { force: true, recursive: true });
  }
});

const fixtures = new URL("../../../tests/fixtures/import/pick-stroke/", import.meta.url);
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const windowSize = { width: 1440, height: 1000 };
const glyphs = ["\uE612", "\uE610", "\uE612", "\uE610"];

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

async function importScore(window: Window, name: "plain.gp" | "repeated.gp") {
  const [chooser] = await Promise.all([
    window.page.waitForEvent("filechooser"),
    button(window, "Import score…").click(),
  ]);
  await chooser.setFiles({ name, mimeType: "application/zip", buffer: await readFile(new URL(name, fixtures)) });
  const review = window.page.getByRole("region", { name: "Review score import" });
  const open = review.getByRole("button", { name: "Open imported score", exact: true });
  await open.waitFor();
  expect(
    await review.getByText("Preview does not distinguish upstrokes and downstrokes.", { exact: true }).count(),
  ).toBe(name === "repeated.gp" ? 1 : 0);
  const { page } = await reply<ImportAccepted>(window, "/session/import", "importAccept", () => open.click());
  if (!page) throw new Error("Missing imported page.");
  return page;
}

function cells(page: Page) {
  return page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells ?? [];
}

function music(page: Page, includeDirection = true) {
  return cells(page).map((cell) => {
    const written = { kind: cell.kind, onset: cell.onset, value: cell.value };
    if (cell.kind !== "notes") return written;
    return {
      ...written,
      ...(includeDirection && cell.pickStroke && { pickStroke: cell.pickStroke }),
      notes: cell.notes.map(({ midi, sounding, written, stop }) => ({ midi, sounding, written, stop })),
    };
  });
}

function pickSigns(window: Window) {
  return window.page.locator(".drawing svg text").filter({ hasText: /^[\uE610\uE612]+$/u });
}

async function visibleSigns(window: Window, firstHasSibling = false) {
  await expect.poll(() => pickSigns(window).count()).toBe(4);
  await window.page.evaluate(() => document.fonts.ready.then(() => undefined));
  const points = await pickSigns(window).evaluateAll((marks) =>
    marks.map((mark) => {
      const { x, y, width, height } = mark.getBoundingClientRect();
      return { x: x + width / 2, y: y + height / 2, width, height, text: mark.textContent };
    }),
  );
  const ordered = points.sort((a, b) => a.x - b.x);
  expect(ordered.map(({ text }) => text)).toEqual(glyphs);
  const frets = (await window.frets()).filter((_, index) => !firstHasSibling || index !== 1);
  expect(frets.map(({ text }) => text).slice(1)).toEqual(["1", "0", "1", "0", "0", "0"]);
  const frame = await window.sheetClient();
  for (const [index, mark] of ordered.entries()) {
    const fret = frets[index];
    if (!fret) throw new Error("Missing fret under pick sign.");
    expect(mark.width).toBeGreaterThan(0);
    expect(mark.height).toBeGreaterThan(0);
    expect(mark.x).toBeGreaterThan(frame.x);
    expect(mark.x).toBeLessThan(frame.x + frame.width);
    expect(mark.y).toBeGreaterThan(frame.y);
    expect(Math.abs(mark.x - fret.x)).toBeLessThan(8);
    expect(mark.y).toBeLessThan(fret.y);
  }
}

function inspectorFact(window: Window, label: string) {
  return window.page
    .locator(".inspector-selection dt")
    .filter({ hasText: new RegExp(`^${label}$`, "u") })
    .locator("..")
    .locator("dd");
}

async function trackInspector(window: Window) {
  await window.page.getByRole("tab", { name: "Track", exact: true }).click();
  await window.settle();
}

async function selectFirst(window: Window, view: "staff" | "tab", expectedFret: number) {
  const [fret] = await window.frets();
  const [head] = await window.heads();
  expect(fret?.text).toBe(String(expectedFret));
  await window.click(view === "staff" ? head : fret);
  expect(await inspectorFact(window, "Pick stroke").innerText()).toBe("Upstroke");
  expect(await inspectorFact(window, "Fingering").innerText()).toBe(`String 1, fret ${expectedFret}`);
  expect(await window.boxes("selection")).toHaveLength(2);
}

async function save(window: Window) {
  const saved = await reply<ProjectResult>(
    window,
    "/session",
    "project",
    () => button(window, "Save project").click(),
    "save",
  );
  if (saved.kind !== "saved") throw new Error("Missing saved project.");
  return saved;
}

test("keeps each written pick direction through linked editing, history and a fresh Host", async () => {
  const window = await desk.open(windowSize);
  const { page, shortcuts } = window;
  let saved: Awaited<ReturnType<typeof save>>;
  let edited: Page;
  try {
    const plain = await importScore(window, "plain.gp");
    expect(await pickSigns(window).count()).toBe(0);
    const initial = await importScore(window, "repeated.gp");
    expect(initial.canUndo).toBe(false);
    expect(initial.canRedo).toBe(false);
    expect(initial.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
    expect(music(initial, false)).toEqual(music(plain, false));
    const expected = [
      ["notes", "0", "eighth", "up", 1],
      ["notes", "1/2", "eighth", "down", 1],
      ["notes", "1", "eighth", "up", 1],
      ["notes", "3/2", "eighth", "down", 1],
      ["notes", "2", "quarter", undefined, 3],
      ["rest", "3", "quarter", undefined, 0],
    ];
    const initialCells = cells(initial);
    expect(
      initialCells.map((cell) => [
        cell.kind,
        cell.onset,
        cell.value.base,
        cell.kind === "notes" ? cell.pickStroke : undefined,
        cell.kind === "notes" ? cell.notes.length : 0,
      ]),
    ).toEqual(expected);
    expect(new Set(initialCells.map((cell) => (cell.kind === "space" ? null : cell.event))).size).toBe(6);
    const [opening] = initialCells;
    if (opening?.kind !== "notes" || !opening.notes[0]) throw new Error("Missing opening attack.");
    await trackInspector(window);
    await visibleSigns(window);
    await selectFirst(window, "staff", 0);
    expect(await window.text()).toMatch(/at E5: E5/u);
    await selectFirst(window, "tab", 0);
    expect(await window.text()).toMatch(/string 1: E5/u);

    await window.click((await window.frets())[1]);
    expect(await inspectorFact(window, "Pick stroke").innerText()).toBe("Downstroke");
    // The following chord is unmarked even though marked attacks precede it in the same bar.
    await window.click((await window.frets())[4]);
    expect(await inspectorFact(window, "Fingering").innerText()).toBe("String 1, fret 0");
    expect(await inspectorFact(window, "Pick stroke").count()).toBe(0);

    await selectFirst(window, "tab", 0);
    const changed = await window.change("2", "Enter");
    expect(changed.reply.result).toBe("done");
    edited = changed.page;
    expect(cells(edited)[0]).toMatchObject({
      event: opening.event,
      pickStroke: "up",
      notes: [{ note: opening.notes[0].note, midi: 66, stop: { string: 1, fret: 2 } }],
    });
    expect(cells(edited).slice(1)).toEqual(initialCells.slice(1));
    expect(cells((await window.change(shortcuts.undo)).page)).toEqual(initialCells);
    expect(cells((await window.change(shortcuts.redo)).page)).toEqual(cells(edited));
    await visibleSigns(window);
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
    await page.close();
  }

  const reopened = await desk.open(windowSize);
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
    expect(restored.page.canUndo).toBe(false);
    expect(restored.page.canRedo).toBe(false);
    expect(music(restored.page)).toEqual(music(edited));
    await trackInspector(reopened);
    await visibleSigns(reopened);
    await selectFirst(reopened, "tab", 2);

    const chord = await reopened.change("ArrowDown", "0");
    expect(chord.reply.result).toBe("done");
    expect(cells(chord.page)[0]).toMatchObject({ pickStroke: "up", notes: [{}, {}] });
    await visibleSigns(reopened, true);
    for (const [index, fingering] of ["String 1, fret 2", "String 2, fret 0"].entries()) {
      await reopened.click((await reopened.frets())[index]);
      expect(await inspectorFact(reopened, "Pick stroke").innerText()).toBe("Upstroke");
      expect(await inspectorFact(reopened, "Fingering").innerText()).toBe(fingering);
      expect(await reopened.boxes("selection")).toHaveLength(2);
    }

    const second = await save(reopened);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await reply(reopened, "/session", "project", () => button(reopened, "Saved versions").click(), "listVersions");
    await reopened.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(saved.version);
    await reopened.page.getByRole("combobox", { name: "After", exact: true }).selectOption(second.version);
    const comparison = await reply<SavedVersionComparison>(
      reopened,
      "/session",
      "project",
      () => button(reopened, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison.events).toMatchObject({
      changed: 1,
      sample: [{ before: { noteCount: 1, pickStroke: "up" }, after: { noteCount: 2, pickStroke: "up" } }],
    });
    const eventTable = reopened.page.getByRole("table", { name: "Events detail", exact: true });
    expect(await eventTable.getByText("Upstroke", { exact: true }).count()).toBe(2);
    expect(reopened.complaints).toEqual([]);
  } finally {
    await reopened.page.close();
  }
});
