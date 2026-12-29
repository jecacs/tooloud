import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { TransitionKind } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { ImportAccepted, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-transitions-"));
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

const fixtures = new URL("../../../tests/fixtures/import/transitions/", import.meta.url);
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const marks = (window: Window) => window.page.locator(".drawing svg g[data-transition]");
const cells = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells ?? [];
const tones = (page: Page) => cells(page).flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));

function checkLinks(page: Page, links: [from: number, to: number, kind: TransitionKind][]) {
  const notes = tones(page);
  expect(new Set(notes.map(({ note }) => note)).size).toBe(notes.length);
  const outgoing = new Map(links.map(([from, to, kind]) => [from, { note: notes[to]?.note, kind }]));
  const incoming = new Map(links.map(([from, to, kind]) => [to, { note: notes[from]?.note, kind }]));
  for (const [index, tone] of notes.entries()) {
    expect(tone.transitionTo).toEqual(outgoing.get(index));
    expect(tone.transitionFrom).toEqual(incoming.get(index));
  }
}

function written(page: Page) {
  return cells(page).map((cell) => ({
    onset: cell.onset,
    value: cell.value,
    notes: cell.kind === "notes" ? cell.notes.map(({ midi, stop, written }) => ({ midi, stop, written })) : cell.kind,
  }));
}

async function reply<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const path = call === "importAccept" ? "/session/import" : "/session";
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
  return { result: result.ok, client: await response.request().headerValue("x-client") };
}

async function reviewScore(window: Window, name: string) {
  const { page } = window;
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  await chooser.setFiles({ name, mimeType: "application/zip", buffer: await readFile(new URL(name, fixtures)) });
  const review = page.getByRole("region", { name: "Review score import" });
  await review.getByText(name, { exact: true }).waitFor();
  await window.settle();
  return review;
}

async function openScore(window: Window, name: string, marked = true) {
  const review = await reviewScore(window, name);
  const accept = review.getByRole("button", { name: "Open imported score", exact: true });
  expect(await accept.count(), (await review.innerText()).trim()).toBe(1);
  expect(await review.getByText(/Only Shift slide picks it again/u).count()).toBe(marked ? 1 : 0);
  const { result, client } = await reply<ImportAccepted>(window, "importAccept", () => accept.click());
  if (!result.page || !client) throw new Error("Missing the approved score or its preview client.");
  expect(result.page.canUndo).toBe(false);
  expect(result.page.canRedo).toBe(false);
  return { page: result.page, client };
}

async function checkDrawing(window: Window, kind: TransitionKind, direction: "up" | "down", pairs = 1) {
  const matching = marks(window).and(window.page.locator(`[data-transition="${kind}"][data-direction="${direction}"]`));
  await expect.poll(() => matching.count()).toBe(pairs * 2);
  for (const view of ["staff", "tab"]) {
    const groups = await matching.and(window.page.locator(`[data-view="${view}"]`)).all();
    expect(groups).toHaveLength(pairs);
    for (const group of groups) {
      const box = await group.locator("path").boundingBox();
      expect(box?.width).toBeGreaterThan(0);
      expect(box?.height).toBeGreaterThan(0);
      expect(await group.locator("text").allTextContents()).toEqual(
        kind === "hammerOn" ? ["H"] : kind === "pullOff" ? ["P"] : [],
      );
    }
  }
}

async function apply(window: Window, label: string) {
  const { result } = await reply<Submitted>(window, "submit", () => button(window, label).click());
  expect(result.reply.result).toBe("done");
  return result.page;
}

async function checkPreview(window: Window, page: Page, client: string, kind?: TransitionKind) {
  const response = await window.page.request.post(new URL("/session", window.page.url()).href, {
    headers: { "x-client": client },
    data: { call: "preview", session: page.score.session, revision: page.score.revision, rate: 48_000 },
  });
  const result = (await response.json()) as { ok: Preview } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  expect(result.ok).toMatchObject({ rate: 48_000, endFrame: 96_000, bars: [{ number: 1, start: 0, end: 96_000 }] });
  const holds = result.ok.holds.map(({ part: _part, ...hold }) => hold);
  expect(holds).toEqual([
    { key: 64, start: 0, end: 24_000, velocity: 80, ...(kind ? { transition: { kind, to: 1 } } : {}) },
    { key: 67, start: 24_000, end: 48_000, velocity: 80 },
  ]);
}

test("opens an ascending Shift slide with both attacks and edits, clears and reopens the link", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const { page: initial, client } = await openScore(window, "shift-up.gp");
    expect(initial.score.measures[0]?.meter).toEqual({ beats: 4, unit: 4 });
    expect(cells(initial).map(({ kind, onset, value }) => [kind, onset, value.base, value.dots])).toEqual([
      ["notes", "0", "quarter", 0],
      ["notes", "1", "quarter", 0],
      ["rest", "2", "quarter", 0],
      ["rest", "3", "quarter", 0],
    ]);
    expect(tones(initial).map(({ midi, stop }) => [midi, stop])).toEqual([
      [64, { string: 1, fret: 0 }],
      [67, { string: 1, fret: 3 }],
    ]);
    checkLinks(initial, [[0, 1, "shiftSlide"]]);
    await checkDrawing(window, "shiftSlide", "up");
    for (const [view, ink] of [
      ["staff", await window.heads()],
      ["tab", await window.frets()],
    ] as const) {
      const [from, to] = [...ink].sort((a, b) => a.x - b.x);
      const path = marks(window)
        .and(window.page.locator(`[data-view="${view}"]`))
        .locator("path");
      const box = await path.boundingBox();
      if (!from || !to || !box) throw new Error(`Missing the ${view} endpoints and Shift ink.`);
      expect(box.x).toBeGreaterThan(from.x);
      expect(box.x + box.width).toBeLessThan(to.x);
    }
    await checkPreview(window, initial, client, "shiftSlide");

    await window.click(await window.headOf("0"));
    expect(await window.text()).toMatch(/^Bar 1, beat 1, at E5:.*string 1 fret 0/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("true");
    const legato = await apply(window, "Legato slide");
    checkLinks(legato, [[0, 1, "legatoSlide"]]);
    await checkPreview(window, legato, client, "legatoSlide");
    await checkDrawing(window, "legatoSlide", "up");

    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1:.*fret 0/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    const hammer = await apply(window, "Hammer-on");
    checkLinks(hammer, [[0, 1, "hammerOn"]]);
    await checkDrawing(window, "hammerOn", "up");
    const cleared = await apply(window, "Hammer-on");
    checkLinks(cleared, []);
    await checkPreview(window, cleared, client);
    expect(await marks(window).count()).toBe(0);
    for (const [key, expected] of [
      [window.shortcuts.undo, hammer],
      [window.shortcuts.redo, cleared],
      [window.shortcuts.undo, hammer],
    ] as const) {
      expect(tones((await window.change(key)).page)).toEqual(tones(expected));
    }
    for (const page of [legato, hammer, cleared]) {
      expect(written(page)).toEqual(written(initial));
      expect(tones(page).map(({ note }) => note)).toEqual(tones(initial).map(({ note }) => note));
    }
    const { result: saved } = await reply<ProjectResult>(
      window,
      "project",
      () => button(window, "Save project").click(),
      "save",
    );
    if (saved.kind !== "saved") throw new Error("Missing the saved project.");
    await button(window, /^Project library,/u).click();
    await reply<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await button(fresh, /^Project library,/u).click();
      const { result: reopened, client: freshClient } = await reply<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${saved.project.id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened" || !freshClient) throw new Error("Missing a fresh project or its preview client.");
      expect(reopened.page.score.session).not.toBe(initial.score.session);
      expect(reopened.page.canUndo).toBe(false);
      expect(reopened.page.canRedo).toBe(false);
      expect(written(reopened.page)).toEqual(written(initial));
      checkLinks(reopened.page, [[0, 1, "hammerOn"]]);
      await checkDrawing(fresh, "hammerOn", "up");
      await checkPreview(fresh, reopened.page, freshClient, "hammerOn");
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([
  ["shift-down.gp", "shiftSlide", "down", [3, 0]],
  ["legato-up.gp", "legatoSlide", "up", [0, 3]],
  ["legato-down.gp", "legatoSlide", "down", [3, 0]],
  ["hammer-up.gp", "hammerOn", "up", [0, 3]],
  ["pull-down.gp", "pullOff", "down", [3, 0]],
] as const)("draws the imported %s link at its physical stops", async (name, kind, direction, frets) => {
  const window = await desk.open();
  try {
    const { page } = await openScore(window, name);
    expect(tones(page).map(({ stop }) => stop)).toEqual(frets.map((fret) => ({ string: 1, fret })));
    checkLinks(page, [[0, 1, kind]]);
    await checkDrawing(window, kind, direction);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("keeps a Shift slide on the low string through reordered chord stops", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const { page } = await openScore(window, "sibling-shift.gp");
    const written = tones(page);
    expect(written).toHaveLength(4);
    const from = written.findIndex(({ stop }) => stop?.string === 6 && stop.fret === 0);
    const to = written.findIndex(({ stop }) => stop?.string === 6 && stop.fret === 3);
    expect(written[from]?.midi).toBe(40);
    expect(written[to]?.midi).toBe(43);
    expect(written.filter(({ stop }) => stop?.string === 1).map(({ midi }) => midi)).toEqual([64, 67]);
    checkLinks(page, [[from, to, "shiftSlide"]]);
    await checkDrawing(window, "shiftSlide", "up");
    const openFrets = (await window.frets()).filter(({ text }) => text === "0").sort((a, b) => a.y - b.y);
    expect(openFrets).toHaveLength(2);
    const [high, low] = openFrets;
    await window.click(high);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1:.*fret 0/u);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("false");
    await window.click(low);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 6:.*fret 0/u);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("edits one of two links whose source occurrences reuse a GPIF definition", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const { page } = await openScore(window, "reused-origin-definition.gp");
    expect(tones(page).map(({ stop }) => stop)).toEqual([0, 3, 0, 5].map((fret) => ({ string: 1, fret })));
    checkLinks(page, [
      [0, 1, "shiftSlide"],
      [2, 3, "shiftSlide"],
    ]);
    await checkDrawing(window, "shiftSlide", "up", 2);
    const [opening] = (await window.frets()).filter(({ text }) => text === "0").sort((a, b) => a.x - b.x);
    await window.click(opening);
    expect(await window.text()).toMatch(/^Bar 1, beat 1, string 1:.*fret 0/u);
    const edited = await apply(window, "Hammer-on");
    checkLinks(edited, [
      [0, 1, "hammerOn"],
      [2, 3, "shiftSlide"],
    ]);
    expect(tones(edited).slice(2)).toEqual(tones(page).slice(2));
    await checkDrawing(window, "hammerOn", "up");
    await checkDrawing(window, "shiftSlide", "up");
    expect(tones((await window.change(window.shortcuts.undo)).page)).toEqual(tones(page));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("keeps mixed Slide flags in review and the edited scratch score in its tab", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const original = (await window.change("9")).page;
    const { page: clean, client } = await openScore(window, "clean.gp", false);
    checkLinks(clean, []);
    await checkPreview(window, clean, client);
    const tabs = window.page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab");
    await window.page.locator(`[role="tab"][data-document="${original.score.session}"]`).click();
    await window.settle();
    const review = await reviewScore(window, "mixed-slide-flags.gp");
    expect(await review.getByRole("button", { name: "Open imported score", exact: true }).count()).toBe(0);
    expect(await review.getByText(/GP slide is outside the editable profile/i).isVisible()).toBe(true);
    await review.getByRole("button", { name: "Decline", exact: true }).click();
    await window.settle();
    expect(await tabs.count()).toBe(2);
    expect(await window.text()).toContain("fret 9");
    const undone = (await window.change(window.shortcuts.undo)).page;
    expect(undone.score.session).toBe(original.score.session);
    expect(tones(undone)).toEqual([]);
    expect(tones((await window.change(window.shortcuts.redo)).page)).toEqual(tones(original));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
