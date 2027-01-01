import { mkdtemp, readFile, rm } from "node:fs/promises";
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

async function ok<T>(response: Pick<Response, "json">) {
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

function cells(page: Page, number: number, track = 0) {
  const measure = page.score.measures.find((head) => head.number === number)?.measure;
  const bar = page.score.parts[track]?.staves[0]?.bars.find((bar) => bar.measure === measure);
  if (!bar) throw new Error(`Bar ${number} is outside the projected score.`);
  return bar.voices.flatMap(({ cells }) => cells.filter((cell) => cell.kind !== "space"));
}

const notes = (page: Page, number: number) =>
  cells(page, number).flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));

async function chooseMenu(window: Window, title: "Edit" | "Bar", label: string) {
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
  const copied = await bars(window, "copy", () => chooseMenu(window, "Edit", "Copy"));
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
  const cutTime = (await readFile(guitar, "utf8")).replace(
    "<time><beats>4</beats><beat-type>4</beat-type></time>",
    "<time><beats>2</beats><beat-type>2</beat-type></time>",
  );
  await chooser.setFiles({ name: "cut-time.musicxml", mimeType: "application/xml", buffer: Buffer.from(cutTime) });
  await pick(window, "Open imported score").click();
  await window.settle();
  await chooseMenu(window, "Bar", "Insert bars…");
  const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
  expect(await dialog.getByRole("combobox", { name: "Time signature" }).inputValue()).toBe("");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  const inserted = await bars(window, "insertAfter", () => chooseMenu(window, "Bar", "Insert bar after"));
  expect(inserted.page.score.measureCount).toBe(2);
  expect(inserted.page.score.measures.map(({ meter }) => meter)).toEqual([
    { beats: 2, unit: 2 },
    { beats: 2, unit: 2 },
  ]);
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

test("the compact chooser keeps its opening range and restores focus on Escape or Cancel", async () => {
  const window = await open(720, 480);
  const { page } = window;
  const score = page.getByRole("application", { name: "Score" });
  const barMenu = pick(window, "Bar");
  const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
  const count = dialog.getByRole("textbox", { name: "Number of bars" });
  const placement = dialog.getByRole("combobox", { name: "Placement" });
  const meter = dialog.getByRole("combobox", { name: "Time signature" });
  const apply = dialog.getByRole("button", { name: "Apply", exact: true });
  const follow = pick(window, "Follow playback");
  const stop = pick(window, "Stop MIDI preview");
  await window.change("0");
  await silentOutput(window);
  const submits: unknown[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const data = request.postDataJSON();
    if (data?.call === "submit") submits.push(data);
  });
  await score.focus();
  await window.press(window.shortcuts.extendBars);
  await expect.poll(() => range(window)).toEqual([1, 2]);
  const original = await range(window);
  const caret = await window.text();
  await pick(window, "Play MIDI preview").click();
  if ((await follow.getAttribute("aria-pressed")) !== "true") await follow.click();
  await expect.poll(() => follow.getAttribute("aria-pressed")).toBe("true");
  await barMenu.press("ArrowUp");
  expect(await active(menu(window, "Delete bars"))).toBe(true);
  await window.press("ArrowUp", "Enter");
  expect(await dialog.isVisible()).toBe(true);
  expect(await active(count)).toBe(true);
  expect(await placement.inputValue()).toBe("insertAfter");
  expect(await count.inputValue()).toBe("1");
  expect(await meter.inputValue()).toBe("4/4");
  expect((await dialog.boundingBox())?.width).toBeLessThan(720);
  for (const invalid of ["0", "65", "1.5", "x", ""]) {
    await count.fill(invalid);
    expect(await apply.isDisabled()).toBe(true);
  }
  await count.press("Escape");
  expect(await active(barMenu)).toBe(true);
  expect(await range(window)).toEqual(original);
  expect(await window.text()).toBe(caret);
  expect(await stop.isEnabled()).toBe(true);
  expect(await follow.getAttribute("aria-pressed")).toBe("true");
  await stop.click();

  await score.focus();
  await window.press("Shift+F10");
  await menu(window, "Insert bars…").click();
  await placement.selectOption("insertBefore");
  await count.fill("2");
  await meter.selectOption("12/8");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(await active(score)).toBe(true);
  expect(await range(window)).toEqual(original);
  expect(await window.text()).toBe(caret);
  expect(submits).toEqual([]);

  await window.press("Shift+F10");
  await menu(window, "Insert bars…").click();
  await placement.selectOption("insertBefore");
  await count.fill("2");
  await meter.selectOption("12/8");
  const inserted = await bars(window, "insertBefore", () => apply.click());
  expect(inserted.request.action).toMatchObject({
    from: { number: 1 },
    to: { number: 2 },
    insert: { count: 2, meter: { beats: 12, unit: 8 } },
  });
  expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
  expect(inserted.page.score.measures.slice(0, 2).map(({ meter }) => meter)).toEqual([
    { beats: 12, unit: 8 },
    { beats: 12, unit: 8 },
  ]);
  expect(window.complaints).toEqual([]);
});

test.each([
  { start: 24, end: 1, missing: "insertAfter", loaded: "insertBefore", edge: 24, expected: "3/4", choose: "6/8" },
  { start: 1, end: 24, missing: "insertBefore", loaded: "insertAfter", edge: 1, expected: "6/8", choose: "3/4" },
] as const)(
  "requires a deliberate meter when $missing is outside the projection",
  async ({ start, end, missing, loaded, edge, expected, choose }) => {
    const window = await open();
    const { page, shortcuts } = window;
    const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
    const count = dialog.getByRole("textbox", { name: "Number of bars" });
    const placement = dialog.getByRole("combobox", { name: "Placement" });
    const meter = dialog.getByRole("combobox", { name: "Time signature" });
    const apply = dialog.getByRole("button", { name: "Apply", exact: true });
    const openInsert = () => chooseMenu(window, "Bar", "Insert bars…");
    try {
      await window.choose("guitarDuo");
      await openInsert();
      await placement.selectOption("insertBefore");
      await count.fill("22");
      await meter.selectOption("3/4");
      const seed = await bars(window, "insertBefore", () => apply.click());
      expect(seed.page.score.measureCount).toBe(42);
      await window.goTo(23);
      await openInsert();
      await placement.selectOption("insertBefore");
      await count.fill("2");
      await meter.selectOption("6/8");
      const compound = await bars(window, "insertBefore", () => apply.click());
      expect(compound.page.score.measureCount).toBe(44);
      await window.goTo(start);
      await window.press(...(end === 1 ? [shortcuts.extendToStart] : Array(23).fill(shortcuts.extendBars)));
      expect(await status(window).innerText()).toContain("Selected bars 1–24");
      expect(await map(window, edge).count()).toBe(0);
      const submissions: unknown[] = [];
      page.on("request", (request) => {
        if (new URL(request.url()).pathname !== "/session") return;
        const data = request.postDataJSON();
        if (data?.call === "submit") submissions.push(data);
      });
      await openInsert();
      await placement.selectOption(loaded);
      expect(await meter.inputValue()).toBe(expected);
      await placement.selectOption(missing);
      expect.soft(await meter.inputValue()).toBe("");
      expect(await apply.isDisabled()).toBe(true);
      await count.press("Enter");
      expect(await dialog.isVisible()).toBe(true);
      expect(submissions).toEqual([]);

      await count.fill("2");
      await meter.selectOption(choose);
      await placement.selectOption(loaded);
      expect(await meter.inputValue()).toBe(choose);
      await placement.selectOption(missing);
      const inserted = await bars(window, missing, () => apply.click());
      const [beats, unit] = choose.split("/").map(Number);
      expect(inserted.request.action.insert).toEqual({ count: 2, meter: { beats, unit } });
      expect(inserted.page.score.measureCount).toBe(46);
      const firstNew = missing === "insertAfter" ? 25 : 1;
      const neighborNumber = missing === "insertAfter" ? 24 : 3;
      const outside = [firstNew, firstNew + 1, neighborNumber].find(
        (number) => !inserted.page.score.measures.some((measure) => measure.number === number),
      );
      const projection =
        outside === undefined
          ? inserted.page
          : await ok<Page>((await Promise.all([waitCall(window, "read"), window.goTo(outside)]))[0]);
      for (const number of [firstNew, firstNew + 1]) {
        expect(projection.score.measures.find((measure) => measure.number === number)?.meter).toEqual({ beats, unit });
        expect(projection.score.parts).toHaveLength(2);
        expect(cells(projection, number, 0)).toEqual([]);
        expect(cells(projection, number, 1)).toEqual([]);
      }
      const neighbor =
        missing === "insertAfter"
          ? compound.page.score.measures.find(({ number }) => number === 24)
          : seed.page.score.measures.find(({ number }) => number === 1);
      expect(neighbor?.measure).toBeTruthy();
      expect(projection.score.measures.find(({ number }) => number === neighborNumber)?.measure).toBe(
        neighbor?.measure,
      );
      const undone = await window.change(shortcuts.undo);
      expect(undone.page.score.measureCount).toBe(44);
      expect(submissions).toHaveLength(2);
    } finally {
      await page.close();
    }
  },
);

test("Apply reports a retired insertion drawing after resize without submitting", async () => {
  const window = await open();
  const { page } = window;
  const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
  const submits: unknown[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const data = request.postDataJSON();
    if (data?.call === "submit") submits.push(data);
  });
  const caret = await window.text();
  const width = await window.drawingWidth();
  await chooseMenu(window, "Bar", "Insert bars…");
  await page.setViewportSize({ width: 720, height: 480 });
  await expect.poll(() => window.drawingWidth()).not.toBe(width);
  await window.settle();
  await dialog.getByRole("button", { name: "Apply", exact: true }).click();
  await expect.poll(() => status(window).innerText()).toContain("The score or bar selection changed.");
  expect(await dialog.isVisible()).toBe(false);
  expect(await window.text()).toBe(caret);
  expect(submits).toEqual([]);
});

test("after a lost insert reply, Enter checks the same two-track edit once and Undo restores the original grid", async () => {
  const window = await open();
  const { page } = window;
  const score = page.getByRole("application", { name: "Score" });
  await window.choose("guitarDuo");
  await window.goTo(2);
  await score.focus();
  await window.change("2", "Enter");
  await pick(window, "Go to track 2 bar 2").click();
  await window.settle();
  await score.focus();
  const original = (await window.change("3", "Enter")).page;
  await window.goTo(1);
  await chooseMenu(window, "Bar", "Insert bars…");
  const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
  const count = dialog.getByRole("textbox", { name: "Number of bars" });
  await count.fill("2");
  await dialog.getByRole("combobox", { name: "Time signature" }).selectOption("9/8");

  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  const inserts: unknown[] = [];
  await page.route("**/session", async (route) => {
    const request = route.request().postDataJSON();
    if (!request?.intent?.action?.insert) return route.continue();
    inserts.push(request);
    const response = await route.fetch();
    await held;
    await route.fulfill({ response });
  });
  try {
    await page.clock.install();
    await count.focus();
    await page.keyboard.down("Enter");
    await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    await expect.poll(() => inserts.length).toBe(1);
    for (const attempts of [2, 3]) {
      await page.clock.fastForward(5_001);
      await expect.poll(() => inserts.length).toBe(attempts);
    }
    await page.clock.fastForward(5_001);
    await expect.poll(() => page.getByText(/^No bar action answer came\./).isVisible()).toBe(true);
    expect(await active(score)).toBe(true);
    const [checked] = await Promise.all([waitCall(window, "read"), page.keyboard.press("Enter")]);
    const result = await ok<Page>(checked);
    release();
    await window.settle();
    expect(result.score.measureCount).toBe(22);
    expect(result.score.measures.slice(1, 3).map(({ meter }) => meter)).toEqual([
      { beats: 9, unit: 8 },
      { beats: 9, unit: 8 },
    ]);
    expect(inserts).toEqual([inserts[0], inserts[0], inserts[0]]);
    for (const track of [0, 1]) {
      expect(cells(result, 2, track)).toEqual([]);
      expect(cells(result, 3, track)).toEqual([]);
      expect(cells(result, 4, track)).toEqual(cells(original, 2, track));
    }
    expect(await window.text()).toMatch(/^Bar 2, beat 1,/);
    const undone = await window.change(window.shortcuts.undo);
    expect(undone.page.score.measures).toEqual(original.score.measures);
    expect(undone.page.score.parts).toEqual(original.score.parts);
    const redone = await window.change(window.shortcuts.redo);
    expect(redone.page.score.measures).toEqual(result.score.measures);
    expect(redone.page.score.parts).toEqual(result.score.parts);
  } finally {
    release();
    await page.unrouteAll({ behavior: "wait" });
  }
  expect(window.complaints).toEqual([]);
});

test("Escape drops the pending insertion placement and the next note survives its late page", async () => {
  const window = await open();
  const { page } = window;
  await chooseMenu(window, "Bar", "Insert bars…");
  const dialog = page.getByRole("dialog", { name: "Insert bars", exact: true });
  let release = () => {};
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  let inserts = 0;
  let focusedReads = 0;
  await page.route("**/session", async (route) => {
    const request = route.request().postDataJSON();
    if (request?.intent?.action?.insert) {
      inserts += 1;
      const response = await route.fetch();
      expect((await ok<Submitted>(response)).reply.result).toBe("done");
      await route.fulfill({ response, json: { ok: null } });
      return;
    }
    if (request?.call === "read" && request.page?.caret?.number === 2) {
      const response = await route.fetch();
      focusedReads += 1;
      await held;
      await route.fulfill({ response });
      return;
    }
    await route.continue();
  });
  try {
    await dialog.getByRole("button", { name: "Apply", exact: true }).click();
    await expect.poll(() => focusedReads).toBe(1);
    await expect.poll(() => status(window).innerText()).toContain("Escape to keep the current caret.");
    await page.keyboard.press("Escape");
    await expect.poll(() => status(window).innerText()).toMatch(/Bars inserted\.$/);
    expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
    const [edited] = await Promise.all([waitCall(window, "submit"), page.keyboard.press("5")]);
    const result = await ok<Submitted>(edited);
    expect(result.reply.result).toBe("done");
    expect(result.page.score.measureCount).toBe(9);
    expect(notes(result.page, 1)[0]?.stop?.fret).toBe(5);
    expect(cells(result.page, 2)).toEqual([]);
    release();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 1, beat 1,.*fret 5/);
    expect(inserts).toBe(1);
    expect(focusedReads).toBe(1);
  } finally {
    release();
    await page.unrouteAll({ behavior: "wait" });
  }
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
