import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Bend } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type {
  ImportAccepted,
  Page,
  ProjectResult,
  SavedVersionComparison,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-bends-"));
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

const fixtures = new URL("../../../tests/fixtures/import/bends/", import.meta.url);
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const dialog = (window: Window) => window.page.getByRole("dialog", { name: "Bend", exact: true });
const marks = (window: Window) => window.page.locator(".drawing svg g[data-bend]");
const cells = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells ?? [];
const tones = (page: Page) => cells(page).flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));
const EARLY: Bend = [
  [0, 0],
  [50, 4],
  [100, 4],
];
const LATE: Bend = [
  [0, 0],
  [73, 4],
  [100, 4],
];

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
  const body = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in body) throw new Error(body.error.message);
  await window.settle();
  return { result: body.ok, client: await response.request().headerValue("x-client") };
}

async function project<T>(window: Window, client: string, page: Page, action: "list" | "preview"): Promise<T> {
  const target = { session: page.score.session, revision: page.score.revision };
  const response = await window.page.request.post(new URL("/session", window.page.url()).href, {
    headers: { "x-client": client },
    data: action === "preview" ? { call: "preview", rate: 48_000, ...target } : { call: "project", action, ...target },
  });
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function reviewScore(window: Window, name: string) {
  const [chooser] = await Promise.all([
    window.page.waitForEvent("filechooser"),
    button(window, "Import score…").click(),
  ]);
  await chooser.setFiles({ name, mimeType: "application/zip", buffer: await readFile(new URL(name, fixtures)) });
  const review = window.page.getByRole("region", { name: "Review score import" });
  await review.getByText(name, { exact: true }).waitFor();
  await window.settle();
  return review;
}

async function drawnPaths(window: Window, note: string) {
  await expect.poll(() => marks(window).count()).toBe(2);
  return Promise.all(
    ["staff", "tab"].map(async (view) => {
      const group = marks(window).and(window.page.locator(`[data-view="${view}"]`));
      expect(await group.getAttribute("data-bend")).toBe(note);
      const path = group.locator("path[data-bend-curve]");
      const box = await path.boundingBox();
      expect(box?.width).toBeGreaterThan(0);
      expect(box?.height).toBeGreaterThan(0);
      return path.getAttribute("d");
    }),
  );
}

async function checkPreview(window: Window, client: string, page: Page, expected: Bend) {
  const preview = await project<Preview>(window, client, page, "preview");
  expect(preview).toMatchObject({ rate: 48_000, endFrame: 96_000 });
  const holds = preview.holds.map(({ part: _part, ...hold }) => hold);
  expect(holds).toHaveLength(3);
  expect(holds).toEqual(
    expect.arrayContaining([
      { key: 67, start: 0, end: 24_000, velocity: 80, bend: expected },
      { key: 67, start: 0, end: 24_000, velocity: 80 },
      { key: 64, start: 24_000, end: 48_000, velocity: 80 },
    ]),
  );
}

async function save(window: Window) {
  const { result } = await reply<ProjectResult>(
    window,
    "project",
    () => button(window, "Save project").click(),
    "save",
  );
  if (result.kind !== "saved") throw new Error("Missing the saved version.");
  return result;
}

test("opens an authored bend, retimes its middle point and compares two Saves after reopening", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    const { result: original, client } = await reply<Submitted>(window, "submit", () => window.change("5"));
    if (!client) throw new Error("Missing the preview client.");
    const dirty = original.page;
    const libraryBefore = await project(window, client, dirty, "list");
    const documents = window.page.locator('[role="tab"][data-document]');
    const count = await documents.count();

    const rejected = await reviewScore(window, "gp7-missing-marker.gp");
    expect(await rejected.getByRole("button", { name: "Open imported score" }).count()).toBe(0);
    expect(await rejected.getByRole("listitem").filter({ hasText: /bend/iu }).count()).toBeGreaterThan(0);
    await rejected.getByRole("button", { name: "Decline", exact: true }).click();
    await expect.poll(() => rejected.count()).toBe(0);
    expect(await documents.count()).toBe(count);
    expect(await project(window, client, dirty, "list")).toEqual(libraryBefore);

    const review = await reviewScore(window, "gp7-early-sibling.gp");
    expect(
      await review
        .getByRole("listitem")
        .filter({ hasText: /bend.*preview|preview.*bend/iu })
        .count(),
    ).toBe(1);
    const { result } = await reply<ImportAccepted>(window, "importAccept", () =>
      review.getByRole("button", { name: "Open imported score", exact: true }).click(),
    );
    const opening = result.page;
    if (!opening) throw new Error("Missing the imported score.");
    await expect.poll(() => documents.count()).toBe(count + 1);
    expect(opening.score.session).not.toBe(dirty.score.session);
    expect(opening.canUndo).toBe(false);
    expect(opening.canRedo).toBe(false);
    expect(cells(opening).map(({ kind, onset }) => [kind, onset])).toEqual([
      ["notes", "0"],
      ["notes", "1"],
      ["rest", "2"],
      ["rest", "3"],
    ]);
    const chord = cells(opening)[0];
    if (chord?.kind !== "notes") throw new Error("Missing the opening chord.");
    const marked = chord.notes.find((note) => note.stop?.string === 1);
    const sibling = chord.notes.find((note) => note.stop?.string === 2);
    if (!marked || !sibling) throw new Error("Missing the two stopped G notes.");
    const g = { midi: 67, written: { step: "G", alteration: 0, octave: 5 } };
    expect(marked).toMatchObject({ ...g, stop: { string: 1, fret: 3 }, bend: EARLY });
    expect(sibling).toMatchObject({ ...g, stop: { string: 2, fret: 8 } });
    expect(sibling).not.toHaveProperty("bend");

    await window.click((await window.frets()).find(({ text }) => text === "3"));
    const inspector = window.page.getByRole("complementary", { name: "Inspector" });
    expect(await inspector.getByText("Bend up to +2 semitones", { exact: true }).isVisible()).toBe(true);
    const originalPaths = await drawnPaths(window, marked.note);
    await checkPreview(window, client, opening, EARLY);
    const before = await save(window);

    await button(window, "Bend").click();
    const shape = dialog(window);
    expect(await shape.getByText("G5 · String 1, fret 3", { exact: true }).isVisible()).toBe(true);
    const middle = shape.getByRole("spinbutton", { name: "Point 2 time (%)", exact: true });
    expect(await middle.inputValue()).toBe("50");
    await middle.fill("73");
    const { result: edit } = await reply<Submitted>(window, "submit", () =>
      shape.getByRole("button", { name: "Apply", exact: true }).click(),
    );
    expect(edit.reply.result).toBe("done");
    expect(tones(edit.page)).toEqual(
      tones(opening).map((tone) => (tone.note === marked.note ? { ...tone, bend: LATE } : tone)),
    );
    const updatedPaths = await drawnPaths(window, marked.note);
    for (const [index, path] of originalPaths.entries()) expect(updatedPaths[index]).not.toBe(path);
    await checkPreview(window, client, edit.page, LATE);
    expect(tones((await window.change(window.shortcuts.undo)).page)).toEqual(tones(opening));
    expect(tones((await window.change(window.shortcuts.redo)).page)).toEqual(tones(edit.page));
    const after = await save(window);
    expect(after.project.id).toBe(before.project.id);
    expect(after.version).not.toBe(before.version);

    const priorTab = documents.and(window.page.locator(`[data-document="${dirty.score.session}"]`));
    await priorTab.click();
    await window.settle();
    expect((await window.frets()).map(({ text }) => text)).toEqual(["5"]);
    await documents.and(window.page.locator(`[data-document="${opening.score.session}"]`)).click();
    await window.settle();
    await button(window, /^Project library,/u).click();
    await reply<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");

    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await button(fresh, /^Project library,/u).click();
      const { result: reopened, client: freshClient } = await reply<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${before.project.id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened" || !freshClient) throw new Error("Missing a fresh project or its preview client.");
      expect(reopened.page.score.session).not.toBe(opening.score.session);
      expect(reopened.page.canUndo).toBe(false);
      expect(reopened.page.canRedo).toBe(false);
      const restored = tones(reopened.page).find((note) => note.bend !== undefined);
      if (!restored) throw new Error("Missing the reopened bend.");
      expect(restored).toMatchObject({ ...g, stop: { string: 1, fret: 3 }, bend: LATE });
      await drawnPaths(fresh, restored.note);
      await checkPreview(fresh, freshClient, reopened.page, LATE);

      const libraryToggle = button(fresh, /^Project library,/u);
      if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
      await reply(fresh, "project", () => button(fresh, "Saved versions").click(), "listVersions");
      await fresh.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(before.version);
      await fresh.page.getByRole("combobox", { name: "After", exact: true }).selectOption(after.version);
      const { result: compare } = await reply<SavedVersionComparison>(
        fresh,
        "project",
        () => button(fresh, "Compare Saves").click(),
        "compareVersions",
      );
      expect(compare.unchanged).toBe(false);
      expect(compare.notes).toMatchObject({
        added: 0,
        removed: 0,
        changed: 1,
        sample: [{ before: { bend: EARLY, midi: 67 }, after: { bend: LATE, midi: 67 } }],
      });
      expect(compare.events).toMatchObject({ added: 0, removed: 0, changed: 0, sample: [] });
      const row = compare.notes.sample[0];
      expect(row?.after).toEqual({ ...row?.before, bend: LATE });
      const table = fresh.page.getByRole("table", { name: "Notes detail" });
      for (const time of [50, 73]) {
        expect(
          await table.getByText(`Bend 0% / +0 → ${time}% / +2 → 100% / +2 semitones`, { exact: true }).isVisible(),
        ).toBe(true);
      }
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
}, 60_000);
