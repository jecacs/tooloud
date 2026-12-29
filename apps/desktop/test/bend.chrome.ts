import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, SavedVersionComparison, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-bend-"));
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

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const dialog = (window: Window) => window.page.getByRole("dialog", { name: "Bend", exact: true });
const control = (window: Window, name: string) => dialog(window).getByRole("button", { name, exact: true });
const field = (window: Window, name: string) => dialog(window).getByRole("spinbutton", { name, exact: true });
const marks = (window: Window) => window.page.locator(".drawing svg g[data-bend]");

function tones(page: Page, voice = 1) {
  return (
    page.score.parts[0]?.staves[0]?.bars[0]?.voices
      .find((lane) => lane.voice === voice)
      ?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? []
  );
}

async function answer<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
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

async function openBend(window: Window) {
  await button(window, "Bend").click();
  expect(await dialog(window).isVisible()).toBe(true);
}

async function apply(window: Window) {
  const result = await answer<Submitted>(window, "submit", () => control(window, "Apply").click());
  expect(result.reply.result).toBe("done");
  await expect.poll(() => dialog(window).count()).toBe(0);
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

async function save(window: Window) {
  const saved = await answer<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (saved.kind !== "saved") throw new Error("Missing saved project.");
  return saved;
}

async function signatures(window: Window, note: string) {
  await expect.poll(() => marks(window).count()).toBe(2);
  return Promise.all(
    ["staff", "tab"].map((view) =>
      marks(window)
        .and(window.page.locator(`[data-view="${view}"]`))
        .evaluate((group, note) => {
          const curve = group.querySelector("path[data-bend-curve]");
          if (!curve) throw new Error("Missing bend path.");
          const box = curve.getBoundingClientRect();
          return {
            owner: group.getAttribute("data-bend") === note,
            shape: curve.getAttribute("d"),
            painted: box.width > 0 && box.height > 0,
            pointer: getComputedStyle(curve).pointerEvents,
          };
        }, note),
    ),
  );
}

test("edits a linked curve by pointer and keyboard, then compares saves with equal curve endpoints", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  const edits: unknown[] = [];
  try {
    const original = await window.change("3");
    await window.press("ArrowRight");
    await window.change("5");
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    const note = tones(original.page)[0];
    if (!note) throw new Error("Missing the written G.");
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const data = request.postDataJSON();
      if (data?.call === "submit") edits.push(data.intent.action);
    });

    await openBend(window);
    expect(await control(window, "Apply").isDisabled()).toBe(true);
    await control(window, "Bend").click();
    await expect.poll(() => field(window, "Point 2 time (%)").inputValue()).toBe("50");
    await control(window, "Add point").click();
    await expect.poll(() => field(window, "Point 2 time (%)").inputValue()).toBe("25");
    expect(await control(window, "Add point").isDisabled()).toBe(true);
    await control(window, "Remove point 2").click();
    expect(await field(window, "Point 2 time (%)").inputValue()).toBe("50");
    await field(window, "Point 2 time (%)").fill("100");
    expect(await control(window, "Apply").isDisabled()).toBe(true);
    expect(await dialog(window).getByRole("alert").textContent()).toContain("increasing times");
    await field(window, "Point 2 time (%)").fill("50");
    await window.page.keyboard.press(window.shortcuts.undo);
    expect(await dialog(window).isVisible()).toBe(true);
    expect(edits).toHaveLength(0);
    await field(window, "Point 2 time (%)").fill("50");

    const graph = dialog(window).locator(".bend-graph");
    const handle = (name: RegExp) => dialog(window).getByRole("button", { name });
    const initialHandle = handle(/^Point 2 handle/);
    const box = await initialHandle.boundingBox();
    const plot = await graph.boundingBox();
    if (!box || !plot) throw new Error("Missing the editable graph.");
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await window.page.mouse.move(x, y);
    await window.page.mouse.down();
    await window.page.mouse.move(x + (plot.width * 462) / 544 / 10, y, { steps: 4 });
    await window.page.mouse.up();
    expect(await field(window, "Point 2 time (%)").inputValue()).toBe("60");
    // A move over the handle after release must leave the retimed point in place.
    await window.page.mouse.move(x + (plot.width * 462) / 544 / 10 + 3, y);
    expect(await field(window, "Point 2 time (%)").inputValue()).toBe("60");
    await handle(/^Point 2 handle/).press("ArrowUp");
    expect(await field(window, "Point 2 height (semitones)").inputValue()).toBe("2.5");
    await field(window, "Point 2 height (semitones)").fill("2");
    expect(edits).toHaveLength(0);

    const first = [
      [0, 0],
      [60, 4],
      [100, 4],
    ];
    expect(tones(await apply(window))[0]).toMatchObject({ note: note.note, stop: note.stop, midi: 67, bend: first });
    expect(edits).toEqual([{ do: "edit", edits: [{ do: "setBend", note: note.note, bend: first }] }]);
    const drawn = await signatures(window, note.note);
    expect(drawn).toMatchObject([
      { owner: true, painted: true, pointer: "none", shape: expect.any(String) },
      { owner: true, painted: true, pointer: "none", shape: expect.any(String) },
    ]);
    const inspector = window.page.getByRole("complementary", { name: "Inspector" });
    expect(await inspector.getByText("Bend up to +2 semitones", { exact: true }).isVisible()).toBe(true);
    const prior = await save(window);

    await window.press(window.shortcuts.zoomIn);
    const beforeRetiming = await signatures(window, note.note);
    await window.click(await window.headOf("3"));
    await openBend(window);
    expect(await field(window, "Point 2 time (%)").inputValue()).toBe("60");
    await field(window, "Point 2 time (%)").fill("35");
    const second = [
      [0, 0],
      [35, 4],
      [100, 4],
    ];
    expect(tones(await apply(window))[0]?.bend).toEqual(second);
    const redrawn = await signatures(window, note.note);
    expect(redrawn.map(({ shape }) => shape)).not.toEqual(beforeRetiming.map(({ shape }) => shape));
    expect(tones((await window.change(window.shortcuts.undo)).page)[0]?.bend).toEqual(first);
    expect(tones((await window.change(window.shortcuts.redo)).page)[0]?.bend).toEqual(second);
    const latest = await save(window);

    await button(window, /^Project library,/u).click();
    await answer(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();
    window = await desk.open({ width: 1440, height: 900 });
    await button(window, "Project library, Unsaved score").click();
    const reopened = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${prior.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    expect(reopened.page.canUndo).toBe(false);
    expect(tones(reopened.page)[0]).toMatchObject({ stop: note.stop, midi: 67, bend: second });
    await expect.poll(() => marks(window).count()).toBe(2);

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await answer(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(prior.version);
    await window.page.getByRole("combobox", { name: "After", exact: true }).selectOption(latest.version);
    const comparison = await answer<SavedVersionComparison>(
      window,
      "project",
      () => button(window, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison.notes).toMatchObject({
      changed: 1,
      sample: [{ before: { bend: first, midi: 67 }, after: { bend: second, midi: 67 } }],
    });
    const table = window.page.getByRole("table", { name: "Notes detail" });
    expect(await table.getByText("Bend 0% / +0 → 60% / +2 → 100% / +2 semitones", { exact: true }).isVisible()).toBe(
      true,
    );
    expect(await table.getByText("Bend 0% / +0 → 35% / +2 → 100% / +2 semitones", { exact: true }).isVisible()).toBe(
      true,
    );
  } finally {
    await window.page.close();
  }
}, 40_000);

test("compact Bend cancels and clears without changing the sibling or losing ordinary fret entry", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  try {
    await window.change("3");
    const original = await window.change("ArrowDown", "8", "Enter");
    const [picked, sibling] = tones(original.page);
    if (!picked || !sibling) throw new Error("Missing the two stopped G notes.");
    expect(picked.midi).toBe(sibling.midi);
    expect(await button(window, "Bend").isEnabled()).toBe(true);
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    await openBend(window);
    await control(window, "Pre-bend").click();
    expect(await field(window, "Point 1 height (semitones)").inputValue()).toBe("2");
    expect(await field(window, "Point 2 height (semitones)").inputValue()).toBe("2");
    await control(window, "Release").click();
    expect(await field(window, "Point 2 height (semitones)").inputValue()).toBe("0");
    const submit = countSubmissions(window);
    await window.page.keyboard.press("Escape");
    await expect.poll(() => dialog(window).count()).toBe(0);
    expect(submit()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    expect(await marks(window).count()).toBe(0);

    await openBend(window);
    await control(window, "Bend and release").click();
    await control(window, "Add point").click();
    expect(await dialog(window).evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
    const marked = await apply(window);
    expect(tones(marked)).toEqual([
      {
        ...picked,
        bend: [
          [0, 0],
          [25, 2],
          [50, 4],
          [100, 0],
        ],
      },
      sibling,
    ]);

    await window.click((await window.frets()).find(({ text }) => text === "8"));
    await openBend(window);
    expect(await control(window, "Clear").isDisabled()).toBe(true);
    await control(window, "Cancel").click();
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    await openBend(window);
    await control(window, "Clear").click();
    expect(await marks(window).count()).toBe(2);
    expect(tones(await apply(window))).toEqual([picked, sibling]);
    await expect.poll(() => marks(window).count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    const changed = await window.change("4");
    expect(tones(changed.page)[0]).toMatchObject({ note: picked.note, stop: { string: 1, fret: 4 } });
  } finally {
    await window.page.close();
  }
}, 40_000);

function countSubmissions(window: Window) {
  let calls = 0;
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") calls += 1;
  });
  return () => calls;
}

test("the bend draft and its focus stay with the originating document when another tab requests activation", async () => {
  const window = await desk.open();
  try {
    const { page: first } = await window.change("3");
    const second = await answer<Page>(window, "open", () => button(window, "New score").click());
    const tab = (page: Page) => window.page.locator(`[role="tab"][data-document="${page.score.session}"]`);
    await tab(first).click();
    await window.settle();
    expect(await tab(first).getAttribute("aria-selected")).toBe("true");
    const opener = button(window, "Bend");
    await opener.press("Enter");
    await control(window, "Pre-bend").click();
    const submissions = countSubmissions(window);

    // Native inertness blocks real input. A synthetic click also exercises the editor's tab guard.
    await tab(second).evaluate((element: HTMLButtonElement) => element.click());
    expect(await tab(first).getAttribute("aria-selected")).toBe("true");
    expect(await dialog(window).isVisible()).toBe(true);
    await window.page.keyboard.press("Escape");
    await expect.poll(() => dialog(window).count()).toBe(0);
    expect(await opener.evaluate((element) => element === document.activeElement)).toBe(true);
    expect(submissions()).toBe(0);

    await tab(second).click();
    await window.settle();
    expect(await tab(second).getAttribute("aria-selected")).toBe("true");
    expect(await button(window, "Bend").isDisabled()).toBe(true);
    await tab(first).click();
    await window.settle();
    await openBend(window);
    expect(await control(window, "Apply").isDisabled()).toBe(true);
    await control(window, "Cancel").click();
  } finally {
    await window.page.close();
  }
});

test("bends and clears a stopped tone while another voice overlaps its string", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.change("3");
    await window.change("ArrowDown", "8", "Enter");
    await window.press("ArrowUp");
    await answer<Submitted>(window, "submit", () => button(window, "Voice 2").press("Space"));
    const { reply, page: overlapped } = await window.change("5");
    expect(reply.result).toBe("done");
    const [target, chordMate] = tones(overlapped);
    const conflictingVoice = tones(overlapped, 2);
    const warning = target?.diagnostics[0];
    if (!target || !chordMate || !warning) throw new Error("Missing the chord and overlap warning.");
    expect(target.stop).toEqual({ string: 1, fret: 3 });
    expect(conflictingVoice).toMatchObject([{ stop: { string: 1, fret: 5 }, diagnostics: [warning] }]);

    await button(window, "Voice 1").click();
    await expect.poll(() => button(window, "Voice 1").getAttribute("aria-current")).toBe("true");
    await window.click((await window.frets()).find(({ text }) => text === "3"));
    expect(await window.message()).toBe(warning);
    expect(await button(window, "Bend").isEnabled()).toBe(true);
    await openBend(window);
    await control(window, "Bend").click();
    const rise = [
      [0, 0],
      [50, 4],
      [100, 4],
    ];
    const bent = await apply(window);
    expect(tones(bent)).toEqual([{ ...target, bend: rise }, chordMate]);
    expect(tones(bent, 2)).toEqual(conflictingVoice);
    expect(await window.message()).toBe(warning);
    expect(await signatures(window, target.note)).toMatchObject([{ owner: true }, { owner: true }]);

    await openBend(window);
    expect(await field(window, "Point 2 time (%)").inputValue()).toBe("50");
    await field(window, "Point 2 time (%)").fill("65");
    const retimed = await apply(window);
    expect(tones(retimed)).toEqual([
      {
        ...target,
        bend: [
          [0, 0],
          [65, 4],
          [100, 4],
        ],
      },
      chordMate,
    ]);
    expect(tones(retimed, 2)).toEqual(conflictingVoice);

    await openBend(window);
    await control(window, "Clear").click();
    const cleared = await apply(window);
    expect(tones(cleared)).toEqual([target, chordMate]);
    expect(tones(cleared, 2)).toEqual(conflictingVoice);
    expect(await window.message()).toBe(warning);
    await expect.poll(() => marks(window).count()).toBe(0);
  } finally {
    await window.page.close();
  }
}, 20_000);
