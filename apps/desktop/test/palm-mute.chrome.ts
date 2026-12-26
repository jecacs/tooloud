import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-palm-mute-"));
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

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const mute = (window: Window) => button(window, "Palm mute");
const ring = (window: Window) => button(window, "Let ring");
const inspector = (window: Window) => window.page.getByRole("complementary", { name: "Inspector" });
const ink = (window: Window, text: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: text });
const palmInk = /^P\.M\.$/;
const ringInk = /^LetRing$/;

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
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
  tones(page, bar, track)?.map(({ stop, midi, palmMute, letRing }) => [
    stop?.string,
    stop?.fret,
    midi,
    palmMute,
    letRing,
  ]);

async function checkControls(window: Window, active: "Palm mute" | "Let ring" | null) {
  await expect.poll(() => mute(window).isEnabled()).toBe(active !== "Let ring");
  expect(await ring(window).isEnabled()).toBe(active !== "Palm mute");
  expect(await mute(window).getAttribute("aria-pressed")).toBe(String(active === "Palm mute"));
  expect(await ring(window).getAttribute("aria-pressed")).toBe(String(active === "Let ring"));
  for (const name of ["Let ring", "Palm mute"] as const) {
    expect(await inspector(window).getByText(name, { exact: true }).count()).toBe(active === name ? 1 : 0);
  }
  if (active) {
    expect(await window.page.getByText(`Clear ${active} to switch techniques.`, { exact: true }).isVisible()).toBe(
      true,
    );
  }
}

async function changeMute(window: Window, key = false) {
  const reply = await call<Submitted>(window, "submit", () =>
    key ? mute(window).press("Space") : mute(window).click(),
  );
  expect(reply.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return reply.page;
}

test("keyboard editing in the two-guitar exercise marks only one chord tone and keeps typing focused", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  expect(await mute(window).isDisabled()).toBe(true);
  await window.choose("guitarDuo");
  const { page } = window;
  await page.getByRole("application", { name: "Score", exact: true }).focus();
  await window.press("ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "0");
  expect(await window.text()).toContain("string 6 fret 0");
  await checkControls(window, null);
  const marked = await changeMute(window, true);
  expect(marks(marked)).toEqual([
    [1, 0, 64, undefined, undefined],
    [6, 0, 40, true, undefined],
  ]);
  expect(marks(marked, 1, 1)).toEqual([
    [1, 0, 64, undefined, undefined],
    [1, 0, 64, undefined, undefined],
  ]);
  expect(await ink(window, palmInk).isVisible()).toBe(true);
  await checkControls(window, "Palm mute");
  const refretted = await window.change("4");
  expect(tones(refretted.page)?.[1]).toMatchObject({
    note: tones(marked)?.[1]?.note,
    stop: { string: 6, fret: 4 },
    palmMute: true,
  });
  await window.press("1");
  expect(await mute(window).isDisabled()).toBe(true);
  await window.press("Escape");
  await checkControls(window, "Palm mute");
  const cleared = await changeMute(window);
  expect(tones(cleared)?.[1]?.palmMute).toBeUndefined();
  expect(await ink(window, palmInk).count()).toBe(0);
  await window.choose("piano");
  expect(await mute(window).isDisabled()).toBe(true);
  expect(await window.complaints).toEqual([]);
});

test("an open import panel natively disables both techniques until it closes", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  const original = await call<Page>(window, "open", () => window.choose("guitarDuo"));
  const selected = tones(original)?.[0];
  if (!selected) throw new Error("Missing original guitar tone.");
  const caret = await window.text();
  const selection = await window.marks("selection");
  expect(selection).toHaveLength(2);
  expect(caret).toContain("string 1 fret 0");
  await checkControls(window, null);

  const edits: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") {
      edits.push(request.postDataJSON().intent.action.edits?.[0]?.do ?? request.postDataJSON().intent.action.do);
    }
  });
  const panel = page.getByRole("region", { name: "Review score import" });
  const choose = async (file: Parameters<import("playwright-core").FileChooser["setFiles"]>[0]) => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
    await chooser.setFiles(file);
  };
  const checkBlocked = async () => {
    for (const label of ["Let ring", "Palm mute", "Dead note", "Staccato", "Accent", "Heavy accent", "Tenuto"]) {
      const control = button(window, label);
      await expect.poll(() => control.evaluate((button) => (button as HTMLButtonElement).disabled)).toBe(true);
      expect(await control.getAttribute("aria-pressed")).toBe("false");
      await control.evaluate((button) => (button as HTMLButtonElement).click());
    }
    await window.settle();
    expect(edits).toEqual([]);
    expect(await ink(window, palmInk).count()).toBe(0);
    expect(await ink(window, ringInk).count()).toBe(0);
  };
  const checkRestored = async () => {
    await panel.waitFor({ state: "hidden" });
    await checkControls(window, null);
    expect(await window.hasFocus()).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(await window.marks("selection")).toEqual(selection);
  };

  await choose(fileURLToPath(new URL("../../../tests/fixtures/import/let-ring/ring.gp", import.meta.url)));
  await panel.getByRole("button", { name: "Open imported score", exact: true }).waitFor();
  const decline = panel.getByRole("button", { name: "Decline", exact: true });
  await expect.poll(() => decline.evaluate((button) => button === document.activeElement)).toBe(true);
  await checkBlocked();
  expect(await decline.evaluate((button) => button === document.activeElement)).toBe(true);
  await decline.click();
  await checkRestored();

  await choose({ name: "empty.musicxml", mimeType: "application/xml", buffer: Buffer.alloc(0) });
  expect(await panel.getByRole("alert").innerText()).toContain("Choose a score between 1 byte and");
  await checkBlocked();
  await panel.getByRole("button", { name: "Close", exact: true }).click();
  await checkRestored();

  const marked = await changeMute(window);
  expect(marked.score.session).toBe(original.score.session);
  expect(tones(marked)).toEqual([{ ...selected, palmMute: true }]);
  expect(edits).toEqual(["setPalmMute"]);
  expect(window.complaints).toEqual([]);
});

// The original GP8 chord lists the low E before the high E.
const mixedMarks = [
  [6, 0, 40, true, undefined],
  [1, 0, 64, undefined, true],
  [2, 0, 59, undefined, undefined],
  [1, 0, 64, undefined, undefined],
];

test("a mixed GP8 chord paints both marks and retains the individual tones through editing and reopening", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  const exercise = fileURLToPath(new URL("../../../tests/fixtures/import/palm-mute/mixed.gp", import.meta.url));
  await chooser.setFiles(exercise);
  const imported = await call<ImportAccepted>(window, "importAccept", () =>
    button(window, "Open imported score").click(),
  );
  if (!imported.page) throw new Error("Missing accepted score.");
  expect(imported.page.score.parts).toHaveLength(1);
  expect(imported.page.score.measureCount).toBe(1);
  expect(marks(imported.page)).toEqual(mixedMarks);
  expect(await ink(window, palmInk).isVisible()).toBe(true);
  expect(await ink(window, ringInk).isVisible()).toBe(true);

  const frets = await window.frets();
  const first = frets[0];
  if (!first) throw new Error("Missing first chord.");
  const firstBeat = frets.filter(({ x }) => Math.abs(x - first.x) < 3).sort((a, b) => a.y - b.y);
  const heads = (await window.heads())
    .filter(({ x, y }) => Math.abs(x - first.x) < 3 && y < first.y)
    .sort((a, b) => a.y - b.y);
  expect(firstBeat).toHaveLength(2);
  expect(heads).toHaveLength(2);
  await window.click(firstBeat[0]);
  await checkControls(window, "Let ring");
  expect(await window.boxes("selection")).toHaveLength(2);
  await window.click(heads[1]);
  expect(await window.text()).toContain("string 6 fret 0");
  await checkControls(window, "Palm mute");
  expect(await window.boxes("selection")).toHaveLength(2);
  await window.click(firstBeat[1]);
  await checkControls(window, "Palm mute");

  const cleared = await changeMute(window);
  const low = tones(imported.page)?.find(({ stop }) => stop?.string === 6);
  if (!low) throw new Error("Missing imported low E.");
  const clearedLow = tones(cleared)?.find(({ stop }) => stop?.string === 6);
  expect(clearedLow?.note).toBe(low.note);
  expect(clearedLow?.palmMute).toBeUndefined();
  expect(tones(cleared)?.filter(({ note }) => note !== low.note)).toEqual(
    tones(imported.page)?.filter(({ note }) => note !== low.note),
  );
  expect(await ink(window, palmInk).count()).toBe(0);
  expect(await ink(window, ringInk).isVisible()).toBe(true);
  await checkControls(window, null);
  const undone = await window.change(shortcuts.undo);
  expect(marks(undone.page)).toEqual(mixedMarks);
  expect(tones(undone.page)?.find(({ palmMute }) => palmMute)?.note).toBe(low.note);
  expect(await ink(window, palmInk).isVisible()).toBe(true);
  const redone = await window.change(shortcuts.redo);
  expect(marks(redone.page)).toEqual(marks(cleared));
  expect(await ink(window, palmInk).count()).toBe(0);
  const restored = await window.change(shortcuts.undo);
  expect(marks(restored.page)).toEqual(mixedMarks);

  await button(window, "Select bar 1").click();
  await window.settle();
  expect(await mute(window).isDisabled()).toBe(true);
  const copied = await window.change(shortcuts.copyBars);
  expect(copied.page.clipboard?.count).toBe(1);
  const pasted = await window.change(shortcuts.pasteBefore);
  expect(pasted.page.score.measureCount).toBe(2);
  expect(marks(pasted.page, 1)).toEqual(mixedMarks);
  expect(marks(pasted.page, 2)).toEqual(mixedMarks);
  expect(tones(pasted.page, 2)?.map(({ note }) => note)).toEqual(tones(imported.page)?.map(({ note }) => note));
  const sourceIds = new Set(tones(pasted.page, 2)?.map(({ note }) => note));
  expect(tones(pasted.page, 1)?.some(({ note }) => sourceIds.has(note))).toBe(false);
  expect(await ink(window, palmInk).count()).toBe(2);
  expect(await ink(window, ringInk).count()).toBe(2);

  const saved = await call<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (saved.kind !== "saved") throw new Error("Missing saved project.");
  await button(window, `Project library, Project ${saved.project.id} · Saved`).click();
  await call<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
  const fresh = await desk.open({ width: 1280, height: 800 });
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
  expect([marks(reopened.page, 1), marks(reopened.page, 2)]).toEqual([mixedMarks, mixedMarks]);
  expect(await ink(fresh, palmInk).count()).toBe(2);
  expect(await ink(fresh, ringInk).count()).toBe(2);
  expect(window.complaints).toEqual([]);
  expect(fresh.complaints).toEqual([]);
});
