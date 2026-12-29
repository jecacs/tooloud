import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  Page,
  ProjectResult,
  RestoreVersionResult,
  SavedVersionComparison,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let library: string;
let desk: Desk;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-tremolo-bar-"));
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
const inspector = (window: Window) => window.page.getByRole("complementary", { name: "Inspector" });
const slight = "Slight tremolo-bar vibrato";
const wide = "Wide tremolo-bar vibrato";

async function reply<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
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

async function use(window: Window, label: string, key = false) {
  const control = button(window, label);
  const result = await reply<Submitted>(window, "submit", () => (key ? control.press("Space") : control.click()));
  expect(result.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

async function save(window: Window) {
  const result = await reply<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (result.kind !== "saved") throw new Error("Missing saved project.");
  return result;
}

function secondGuitar(page: Page, number = 1) {
  const measure = page.score.measures.find((bar) => bar.number === number)?.measure;
  return (
    page.score.parts[1]?.staves[0]?.bars
      .find((bar) => bar.measure === measure)
      ?.voices[0]?.cells.filter((cell) => cell.kind === "notes") ?? []
  );
}

const effect = (window: Window, glyph: RegExp) => window.page.locator(".drawing svg text").filter({ hasText: glyph });
const noteSlight = /^\uEAB2+$/u;
const barSlight = /^\uEABA+$/u;
const barWide = /^\uEABB+$/u;

async function visibleBands(window: Window, beatGlyph: RegExp) {
  const [firstHead] = await window.heads();
  const [firstFret] = await window.frets();
  if (!firstHead || !firstFret) throw new Error("Missing staff and TAB.");
  const bands = [];
  for (const glyph of [noteSlight, beatGlyph]) {
    const marks = effect(window, glyph);
    expect(await marks.count()).toBe(2);
    for (const mark of await marks.all()) expect(await mark.isVisible()).toBe(true);
    const points = await marks.evaluateAll((elements) =>
      elements.map((element) => {
        if (!(element instanceof SVGTextElement)) throw new Error("Missing effect text.");
        const { width, height } = element.getBBox();
        const matrix = element.getScreenCTM();
        if (!matrix) throw new Error("Missing effect position.");
        const { x, y } = element.getStartPositionOfChar(0).matrixTransform(matrix);
        return { width, height, x, y };
      }),
    );
    const [staff, tab] = points.sort((a, b) => a.y - b.y);
    if (!staff || !tab) throw new Error("Missing staff or TAB effect.");
    expect(staff.y).toBeLessThan(firstHead.y);
    expect(tab.y).toBeGreaterThan(firstHead.y);
    expect(tab.y).toBeLessThan(firstFret.y);
    for (const { width, height, x } of points) {
      expect(width).toBeGreaterThan(0);
      expect(height).toBeGreaterThan(0);
      expect(Math.abs(x - firstHead.x)).toBeLessThan(20);
    }
    bands.push({ staff: staff.y, tab: tab.y });
  }
  expect(bands[0]?.staff).not.toBe(bands[1]?.staff);
  expect(bands[0]?.tab).not.toBe(bands[1]?.tab);
}

async function selected(window: Window, string: number, fret: number, shared: string, own: boolean) {
  expect(await window.text()).toContain(`string ${string} fret ${fret}`);
  expect(await window.boxes("selection")).toHaveLength(2);
  for (const width of [slight, wide]) {
    expect(await button(window, width).getAttribute("aria-pressed")).toBe(String(width === shared));
  }
  expect(await button(window, "Slight vibrato").getAttribute("aria-pressed")).toBe(String(own));
  expect(await inspector(window).getByText(shared, { exact: true }).isVisible()).toBe(true);
  expect(await inspector(window).getByText("Preview pitch", { exact: true }).isVisible()).toBe(true);
  expect(
    await inspector(window)
      .locator("dt", { hasText: /^Preview pitch$/ })
      .locator("xpath=following-sibling::dd[1]")
      .innerText(),
  ).toBe(own ? "Note and tremolo-bar vibrato" : "Tremolo-bar vibrato");
}

test("the chord's two glyphs and both tone owners remain independent through Copy, Save and Restore", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  try {
    await window.choose("guitarDuo");
    await inspector(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    await window.change("ArrowDown", "1", "Enter");
    const unmarked = await use(window, "Slight vibrato");
    const [plain, later] = secondGuitar(unmarked);
    if (!plain || !later) throw new Error("Missing opening chord and later attack.");
    const combined = await use(window, wide, true);
    expect(secondGuitar(combined)).toEqual([{ ...plain, tremoloBarVibrato: "wide" }, later]);
    await visibleBands(window, barWide);
    expect(await effect(window, barSlight).count()).toBe(0);

    await window.click((await window.frets()).find(({ text }) => text === "1"));
    await selected(window, 2, 1, wide, true);
    const firstHead = (await window.heads())[0];
    if (!firstHead) throw new Error("Missing opening chord heads.");
    const chordHeads = (await window.heads()).filter(({ x }) => Math.abs(x - firstHead.x) < 3);
    expect(chordHeads).toHaveLength(2);
    await window.click(chordHeads[0]);
    await selected(window, 1, 0, wide, false);
    await window.click(chordHeads[1]);
    await selected(window, 2, 1, wide, true);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await selected(window, 1, 0, wide, false);

    expect(secondGuitar(await use(window, slight))).toEqual([{ ...plain, tremoloBarVibrato: "slight" }, later]);
    await visibleBands(window, barSlight);
    expect(await effect(window, barWide).count()).toBe(0);
    expect(secondGuitar(await use(window, slight))).toEqual([plain, later]);
    expect(await effect(window, barSlight).count()).toBe(0);
    expect(await effect(window, noteSlight).count()).toBe(2);
    await window.change(window.shortcuts.undo);
    await visibleBands(window, barSlight);
    await window.press("ArrowRight");
    expect(await window.text()).toContain("string 1 fret 0");
    expect(await button(window, slight).getAttribute("aria-pressed")).toBe("false");
    expect(await inspector(window).getByText("Tremolo-bar vibrato", { exact: true }).count()).toBe(0);

    await button(window, "Select bar 1 on all tracks").click();
    await window.settle();
    expect(await button(window, slight).isDisabled()).toBe(true);
    const copied = await window.change(window.shortcuts.copyBars);
    expect(copied.page.clipboard?.count).toBe(1);
    const pasted = await window.change(window.shortcuts.pasteBefore);
    const [copy, plainRepeat] = secondGuitar(pasted.page);
    expect(copy).toMatchObject({
      tremoloBarVibrato: "slight",
      notes: [{ stop: { string: 1, fret: 0 } }, { stop: { string: 2, fret: 1 }, vibrato: "slight" }],
    });
    expect(copy?.event).not.toBe(plain.event);
    expect(copy?.notes.map(({ note }) => note)).not.toEqual(plain.notes.map(({ note }) => note));
    expect(plainRepeat).not.toHaveProperty("tremoloBarVibrato");
    expect(secondGuitar(pasted.page, 2)).toEqual([{ ...plain, tremoloBarVibrato: "slight" }, later]);
    const first = await save(window);

    await window.click((await window.frets()).find(({ text }) => text === "1"));
    const widened = await use(window, wide);
    expect(secondGuitar(widened)[0]).toEqual({ ...copy, tremoloBarVibrato: "wide" });
    expect(secondGuitar(widened, 2)).toEqual([{ ...plain, tremoloBarVibrato: "slight" }, later]);
    const second = await save(window);
    await button(window, /^Project library,/u).click();
    await reply<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await window.page.close();

    window = await desk.open({ width: 1440, height: 900 });
    await button(window, /^Project library,/u).click();
    const reopened = await reply<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${first.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
    expect(reopened.page.canUndo).toBe(false);
    expect(secondGuitar(reopened.page)[0]).toMatchObject({ tremoloBarVibrato: "wide" });
    expect(secondGuitar(reopened.page, 2)[0]).toMatchObject({ tremoloBarVibrato: "slight" });
    await inspector(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    await window.click((await window.frets()).find(({ text }) => text === "1"));
    await selected(window, 2, 1, wide, true);
    expect(await effect(window, noteSlight).count()).toBe(4);
    expect(await effect(window, barWide).count()).toBe(2);
    expect(await effect(window, barSlight).count()).toBe(2);

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await reply(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(first.version);
    await window.page.getByRole("combobox", { name: "After", exact: true }).selectOption(second.version);
    const comparison = await reply<SavedVersionComparison>(
      window,
      "project",
      () => button(window, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison).toMatchObject({
      scoreChanged: true,
      notes: { added: 0, removed: 0, changed: 0 },
      events: {
        added: 0,
        removed: 0,
        changed: 1,
        sample: [{ before: { tremoloBarVibrato: "slight" }, after: { tremoloBarVibrato: "wide" } }],
      },
    });
    const detail = window.page.getByRole("table", { name: "Events detail", exact: true });
    expect(await detail.getByText(slight, { exact: true }).isVisible()).toBe(true);
    expect(await detail.getByText(wide, { exact: true }).isVisible()).toBe(true);

    await button(window, "Restore Save 1…").click();
    const confirm = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const restored = await reply<RestoreVersionResult>(
      window,
      "project",
      () => confirm.getByRole("button", { name: "Restore Save", exact: true }).click(),
      "restoreVersion",
    );
    expect(restored.kind).toBe("restored");
    expect(secondGuitar(restored.page)[0]).toMatchObject({ tremoloBarVibrato: "slight" });
    expect(secondGuitar(restored.page, 2)[0]).toMatchObject({ tremoloBarVibrato: "slight" });
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("compact palette keeps note and tremolo-bar controls reachable in keyboard order", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  try {
    await window.choose("guitarDuo");
    const palette = window.page.getByRole("complementary", { name: "Editing palette" });
    if (!(await palette.isVisible())) await button(window, "Editing palette").click();
    const group = palette.getByRole("group", { name: "Playing techniques" });
    const paths = [];
    for (const label of ["Slight vibrato", "Wide vibrato", slight, wide]) {
      const control = group.getByRole("button", { name: label, exact: true });
      await expect.poll(() => control.isEnabled()).toBe(true);
      const shape = await control.evaluate((element) => {
        const { width, height } = element.getBoundingClientRect();
        return { width, height, fits: element.scrollWidth <= element.clientWidth };
      });
      expect(shape.width).toBeGreaterThanOrEqual(23);
      expect(shape.height).toBeGreaterThanOrEqual(24);
      expect(shape.fits).toBe(true);
      paths.push(await control.locator("svg path").getAttribute("d"));
    }
    expect(new Set(paths).size).toBe(4);
    await button(window, "Wide vibrato").focus();
    for (const label of [slight, wide]) {
      await window.press("Tab");
      expect(await button(window, label).evaluate((element) => element === document.activeElement)).toBe(true);
    }
    await use(window, wide, true);
    expect(await effect(window, barWide).count()).toBe(2);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
