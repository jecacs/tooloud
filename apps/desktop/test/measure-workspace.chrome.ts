import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Action, BarCommand, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk | undefined;
let library: string | undefined;
const previousLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
const guitar = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-measures-chrome-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (previousLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = previousLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

function open(width = 1280, height = 800) {
  if (!desk) throw new Error("The editor did not start.");
  return desk.open({ width, height });
}

const pick = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const header = (window: Window, bar: number) => pick(window, `Select bar ${bar}`);
const map = (window: Window, bar: number) => pick(window, `Go to bar ${bar}`);
const menu = (window: Window, command: string) => window.page.getByRole("menuitem", { name: command, exact: true });
const marks = (window: Window) => window.page.locator(".measure-selection");
const range = (window: Window) =>
  marks(window).evaluateAll((elements) => elements.map((mark) => Number(mark.getAttribute("data-bar"))));
const status = (window: Window) => window.page.locator(".bar-status");
const active = (locator: Locator) => locator.evaluate((element) => document.activeElement === element);

async function select(window: Window, from: number, to = from) {
  await header(window, from).click();
  await window.settle();
  if (to !== from) {
    await header(window, to).click({ modifiers: ["Shift"] });
    await window.settle();
  }
}

function waitCall(window: Window, call: string, command?: string) {
  return window.page.waitForResponse((response) => {
    if (new URL(response.url()).pathname !== "/session") return false;
    const request = response.request().postDataJSON();
    return (
      request.call === call &&
      (command === undefined || request.action === command || request.intent?.action.command === command)
    );
  });
}

async function ok<T>(response: Response) {
  const answer = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in answer) throw new Error(answer.error.message);
  return answer.ok;
}

async function bars(window: Window, command: BarCommand, run: () => Promise<unknown>) {
  const [response] = await Promise.all([waitCall(window, "submit", command), run()]);
  await window.settle();
  const { intent: request } = response.request().postDataJSON() as {
    intent: { operation: string; expected: string; action: Extract<Action, { do: "bars" }> };
  };
  return { ...(await ok<Submitted>(response)), request };
}

function cells(page: Page, number: number) {
  const measure = page.score.measures.find((head) => head.number === number)?.measure;
  const bar = page.score.parts[0]?.staves[0]?.bars.find((bar) => bar.measure === measure);
  if (!bar) throw new Error(`Bar ${number} is outside the projected score.`);
  return bar.voices.flatMap(({ cells }) => cells.filter((cell) => cell.kind !== "space"));
}

const notes = (page: Page, number: number) =>
  cells(page, number).flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));

async function useMenu(window: Window, title: "Edit" | "Bar", label: string) {
  await pick(window, title).click();
  await menu(window, label).click();
}

/** Keep the real preview planner and player, with silent Web Audio output. */
async function silentOutput(window: Window) {
  await window.page.evaluate(() => {
    const noop = () => {};
    class AudioOutput {
      sampleRate = 48000;
      currentTime = 0;
      state = "suspended";
      destination = {};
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
            exponentialRampToValueAtTime: noop,
            linearRampToValueAtTime: noop,
          },
        };
      }
      createOscillator() {
        return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { value: AudioOutput });
  });
}

test("copy snapshots a chord and rest, the pasted note edits independently and survives Save and reopen", async () => {
  const window = await open();
  const { shortcuts } = window;
  await window.press("0", "ArrowDown", "0", "ArrowUp", "ArrowRight", "r");
  await window.goTo(2);
  await window.press("7", "ArrowRight", "9");
  const caret = await window.text();
  const selection = await window.boxes("selection");
  expect(selection).toHaveLength(2);
  expect(caret).toMatch(/^Bar 2, beat 2,/);
  await select(window, 1, 2);
  expect(await range(window)).toEqual([1, 2]);
  const copied = await bars(window, "copy", () => useMenu(window, "Edit", "Copy"));
  expect(copied.reply).toMatchObject({
    result: "done",
    revision: copied.request.expected,
    change: { kind: "unchanged" },
  });
  expect(copied.page.clipboard).toEqual({ token: copied.request.operation, count: 2 });
  expect(await window.text()).toBe(caret);
  expect(await window.boxes("selection")).toEqual(selection);
  expect(cells(copied.page, 1).map(({ kind }) => kind)).toEqual(["notes", "rest"]);
  expect(notes(copied.page, 1).map(({ stop }) => stop)).toEqual([
    { string: 1, fret: 0 },
    { string: 2, fret: 0 },
  ]);

  await map(window, 1).click();
  await window.settle();
  const sourceEdit = await window.change("8");
  expect(notes(sourceEdit.page, 1)[0]?.stop?.fret).toBe(8);
  await select(window, 4, 5);
  const pasted = await bars(window, "paste", () => window.press(shortcuts.pasteBars));
  expect(pasted.reply).toMatchObject({ result: "done" });
  expect(pasted.request.action).toMatchObject({
    from: { number: 4 },
    to: { number: 5 },
    clipboard: copied.request.operation,
  });
  expect(await window.text()).toMatch(/^Bar 4, beat 1,/);
  expect(cells(pasted.page, 1)).toEqual(cells(sourceEdit.page, 1));
  expect(cells(pasted.page, 4).map(({ kind }) => kind)).toEqual(["notes", "rest"]);
  expect(notes(pasted.page, 4).map(({ stop }) => stop)).toEqual(notes(copied.page, 1).map(({ stop }) => stop));
  expect(notes(pasted.page, 5).map(({ stop }) => stop)).toEqual(notes(copied.page, 2).map(({ stop }) => stop));
  const clone = notes(pasted.page, 4)[0]?.note;
  expect(clone).not.toBe(notes(copied.page, 1)[0]?.note);

  const edit = await window.change("2", "Enter");
  expect(notes(edit.page, 4)[0]).toMatchObject({ note: clone, stop: { string: 1, fret: 2 }, midi: 66 });
  expect(cells(edit.page, 1)).toEqual(cells(sourceEdit.page, 1));
  expect(await window.boxes("selection")).toHaveLength(2);
  const undo = await window.change(shortcuts.undo);
  expect(notes(undo.page, 4)[0]).toMatchObject({ note: clone, stop: { fret: 0 } });
  const redo = await window.change(shortcuts.redo);
  expect(notes(redo.page, 4)[0]).toMatchObject({ note: clone, stop: { fret: 2 } });

  await window.goTo(4);
  await silentOutput(window);
  const [preview] = await Promise.all([waitCall(window, "preview"), pick(window, "Play MIDI preview").click()]);
  const plan = await ok<Preview>(preview);
  const bar = plan.bars.find(({ number }) => number === 4);
  expect(bar).toBeDefined();
  expect(plan.holds).toEqual(expect.arrayContaining([expect.objectContaining({ key: 66, start: bar?.start })]));
  expect(plan.revision).toBe(redo.page.score.revision);
  await pick(window, "Stop MIDI preview").click();

  await pick(window, "Save project").click();
  await pick(window, /^Project library, Project 1 · Saved$/).click();
  await pick(window, "Close project…").click();
  await window.settle();
  await pick(window, /^Project library, Unsaved score/).click();
  const [opened] = await Promise.all([waitCall(window, "project", "open"), pick(window, "Open Project 1").click()]);
  const result = await ok<ProjectResult>(opened);
  if (result.kind !== "opened") throw new Error("The saved measure edit did not reopen.");
  await window.settle();
  expect(result.page.score.session).not.toBe(redo.page.score.session);
  expect(result.page.clipboard ?? null).toBeNull();
  expect(result.page.canUndo).toBe(false);
  expect(notes(result.page, 1)[0]?.stop?.fret).toBe(8);
  expect(notes(result.page, 4)[0]?.stop?.fret).toBe(2);
  expect(await range(window)).toEqual([]);
  await pick(window, /^Project library, Project 1 · Saved$/).click();
  await pick(window, "Close project…").click();
  await window.settle();
  expect(await pick(window, /^Project library, Unsaved score/).isVisible()).toBe(true);
  expect(window.complaints).toEqual([]);
});

test("an occupied paste at beat two keeps its focus and drawing until explicit replacement", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.press("0");
  const copied = await bars(window, "copy", () => window.press(shortcuts.copyBars));
  await window.goTo(2);
  await window.press("ArrowRight", "7");
  const previous = await window.text();
  const drawing = await window.frets();
  const selection = await window.boxes("selection");
  expect(previous).toMatch(/^Bar 2, beat 2,/);

  const denied = await bars(window, "paste", () => window.press(shortcuts.pasteBars));
  expect(denied.reply).toMatchObject({ result: "refused", refusal: { reason: "replaceRequired" } });
  expect(denied.request.action.replace).toBeUndefined();
  const dialog = page.getByRole("dialog", { name: "Replace bar contents?" });
  expect(await dialog.isVisible()).toBe(true);
  expect(await active(dialog.getByRole("button", { name: "Cancel" }))).toBe(true);
  expect(await window.text()).toBe(previous);
  expect(await window.boxes("selection")).toEqual(selection);
  await window.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  expect(await window.hasFocus()).toBe(true);
  expect(await window.text()).toBe(previous);
  expect(await window.frets()).toEqual(drawing);

  await window.press(shortcuts.pasteBars);
  const replacement = await bars(window, "paste", () =>
    dialog.getByRole("button", { name: "Replace contents" }).click(),
  );
  expect(replacement.request.operation).not.toBe(denied.request.operation);
  expect(replacement.request.expected).toBe(denied.request.expected);
  expect(replacement.request.action).toEqual({ ...denied.request.action, replace: true });
  expect(replacement.page.clipboard?.token).toBe(copied.request.operation);
  expect(notes(replacement.page, 2).map(({ stop }) => stop)).toEqual([{ string: 1, fret: 0 }]);
  expect(await window.text()).toMatch(/^Bar 2, beat 1,/);

  await window.press(shortcuts.deleteBars);
  const deletion = page.getByRole("dialog", { name: "Delete selected bars?" });
  await deletion.getByRole("button", { name: "Cancel" }).click();
  await window.settle();
  expect(await map(window, 8).isVisible()).toBe(true);
  await window.press(shortcuts.deleteBars);
  const deleted = await bars(window, "delete", () => deletion.getByRole("button", { name: "Delete bars" }).click());
  expect(deleted.page.score.measureCount).toBe(7);
  expect(await window.text()).toMatch(/^Bar 2, beat 1,/);
  expect(window.complaints).toEqual([]);
});

async function middle(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("Cannot measure the interaction target.");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

test("menus, shift-click, and overview drags preserve note hits across resize and 200 percent zoom", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.press("7");
  await window.goTo(2);
  await window.press("9");
  await window.goTo(1);
  const [start, end] = await Promise.all([middle(map(window, 1)), middle(map(window, 3))]);
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  await page.mouse.move(end.x, end.y, { steps: 4 });
  expect(await page.locator("button.overview-bar[data-drag]").count()).toBe(3);
  await page.mouse.up();
  await window.settle();
  expect(await range(window)).toEqual([1, 2, 3]);
  expect(await window.boxes("selection")).toHaveLength(2);
  expect(await map(window, 1).getAttribute("aria-current")).toBe("location");
  expect(await header(window, 3).getAttribute("aria-pressed")).toBe("true");
  await window.press("Escape");
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  await page.mouse.move(end.x, end.y, { steps: 4 });
  await page.mouse.move(end.x, start.y - 65);
  await page.mouse.up();
  await window.settle();
  expect(await range(window)).toEqual([]);
  expect(await map(window, 1).getAttribute("aria-current")).toBe("location");

  await select(window, 1);
  async function pickInk(view: "staff" | "tab", button: "left" | "right") {
    const ink = view === "staff" ? await window.headOf("9") : (await window.frets()).find(({ text }) => text === "9");
    if (!ink) throw new Error(`Cannot measure score bar two in ${view}.`);
    await page.mouse.click(ink.x, ink.y, { button });
    await window.settle();
  }
  await page.keyboard.down("Shift");
  await pickInk("staff", "left");
  await page.keyboard.up("Shift");
  expect(await range(window)).toEqual([1, 2]);
  await pickInk("tab", "right");
  expect(await page.getByRole("menu", { name: "Measure actions" }).isVisible()).toBe(true);
  expect(await range(window)).toEqual([1, 2]);
  expect(await active(menu(window, "Cut"))).toBe(true);
  await window.press("ArrowDown");
  expect(await active(menu(window, "Copy"))).toBe(true);
  await bars(window, "copy", () => window.press("Enter"));
  expect(await window.hasFocus()).toBe(true);
  expect(await range(window)).toEqual([1, 2]);

  await window.press("Escape");
  await select(window, 1);
  await page.keyboard.down("Shift");
  await pickInk("tab", "left");
  await page.keyboard.up("Shift");
  expect(await range(window)).toEqual([1, 2]);
  await pick(window, "Edit").press("ArrowDown");
  await window.press("ArrowRight", "End");
  expect(await active(menu(window, "Delete bars"))).toBe(true);
  await window.press("Escape");
  expect(await active(pick(window, "Bar"))).toBe(true);
  await pick(window, "Edit").click();
  await page.getByLabel("Bar", { exact: true }).click();
  expect(await page.getByRole("menu").count()).toBe(0);

  await page.setViewportSize({ width: 720, height: 480 });
  await window.settle();
  expect(await range(window)).toEqual([1, 2]);
  expect(await page.locator(".global-view").count()).toBe(0);
  expect(await page.locator("main").evaluate((paper) => paper.clientHeight)).toBeGreaterThan(300);
  const chromeFits = await page.locator("header.bar").evaluate((bar) => bar.scrollWidth <= bar.clientWidth);
  expect(chromeFits).toBe(true);
  await page.getByRole("application", { name: "Score" }).focus();
  await window.press(shortcuts.zoomIn, shortcuts.zoomIn, shortcuts.zoomIn);
  expect(await window.size()).toBe("200 %");
  const seven = (await window.frets()).find(({ text }) => text === "7");
  await window.click(seven);
  expect(await window.text()).toContain("string 1 fret 7");
  const head = await window.headOf("7");
  await window.click(head);
  expect(await window.text()).toContain("string 1 fret 7");
  expect(await window.boxes("selection")).toHaveLength(2);
  expect(window.complaints).toEqual([]);
});

test("keyboard selection crosses the 16-to-17 boundary and reports the 64-bar limit", async () => {
  const window = await open();
  await window.choose("longGuitar");
  await map(window, 16).click();
  await window.settle();
  await select(window, 16);
  expect(await range(window)).toEqual([16]);
  await window.press(window.shortcuts.extendBars);
  expect(await range(window)).toEqual([16, 17]);
  expect(await status(window).innerText()).toContain("Selected bars 16–17");
  expect(await window.page.locator(".overview-range").innerText()).toBe("9–24 of 256");
  const copy = await bars(window, "copy", () => window.press(window.shortcuts.copyBars));
  expect(copy.request.action).toMatchObject({ from: { number: 16 }, to: { number: 17 } });
  expect(copy.page.clipboard?.count).toBe(2);
  await window.press(window.shortcuts.selectAllBars);
  expect(await status(window).innerText()).toContain("64 bars");
  expect(await range(window)).toEqual([16, 17]);
  await window.press("Escape");
  expect(await range(window)).toEqual([]);
  expect(window.complaints).toEqual([]);
});

test("an imported score supports the same insert, copy and paste-before flow", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), pick(window, "Import score…").click()]);
  await chooser.setFiles(guitar);
  await pick(window, "Open imported score").click();
  await window.settle();
  const inserted = await bars(window, "insertAfter", () => useMenu(window, "Bar", "Insert bar after"));
  expect(inserted.page.score.measureCount).toBe(2);
  expect(await window.text()).toMatch(/^Bar 2, beat 1,/);
  await page.getByRole("application", { name: "Score" }).focus();
  await window.press("7");
  await select(window, 1, 2);
  const copied = await bars(window, "copy", () => window.press(shortcuts.copyBars));
  await map(window, 2).click();
  await window.settle();
  const pasted = await bars(window, "pasteInsert", () => window.press(shortcuts.pasteBefore));
  expect(pasted.page.score.measureCount).toBe(4);
  expect(cells(pasted.page, 1)).toEqual(cells(copied.page, 1));
  expect(cells(pasted.page, 2).map(({ kind }) => kind)).toEqual(["notes", "rest", "rest", "rest"]);
  expect(notes(pasted.page, 2)[0]?.note).not.toBe(notes(copied.page, 1)[0]?.note);
  expect(notes(pasted.page, 3)[0]?.stop?.fret).toBe(7);
  expect(cells(pasted.page, 4)).toEqual(cells(copied.page, 2));
  expect(window.complaints).toEqual([]);
});

test("map focus cannot mutate an off-focus caret or confirm a pending digit after a refused selection", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.press("7");
  const caret = await window.text();
  const submits: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit")
      submits.push(request.url());
  });
  await map(window, 1).focus();
  await window.press("ArrowRight", shortcuts.cutBars, shortcuts.duplicateBars, "Delete");
  expect(await active(map(window, 2))).toBe(true);
  expect(await window.text()).toBe(caret);
  expect(submits).toEqual([]);

  const score = page.getByRole("application", { name: "Score" });
  await score.focus();
  await window.press("1");
  const target = header(window, 2);
  await target.focus();
  await page.keyboard.down("Enter");
  try {
    await window.settle();
    expect(await active(target)).toBe(true);
    expect(await status(window).innerText()).toContain("finish the fret");
    await page.keyboard.down("Enter");
    expect(await active(target)).toBe(true);
    await score.focus();
    await page.keyboard.down("Enter");
    await window.settle();
    expect(await page.locator(".caret.typing").innerText()).toBe("1");
    expect(await range(window)).toEqual([]);
    expect(submits).toEqual([]);
  } finally {
    await page.keyboard.up("Enter");
  }
  await window.press("Escape");
  expect(await window.text()).toBe(caret);
  expect(window.complaints).toEqual([]);
});
