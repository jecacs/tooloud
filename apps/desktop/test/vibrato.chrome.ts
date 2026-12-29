import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let library: string;
let desk: Desk;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-vibrato-"));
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
const slight = "Slight vibrato";
const wide = "Wide vibrato";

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

function secondGuitar(page: Page, number = 1) {
  const measure = page.score.measures.find((bar) => bar.number === number)?.measure;
  return page.score.parts[1]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices[0]?.cells.filter((cell) => cell.kind === "notes")
    .map(({ notes }) => notes);
}

const effect = (window: Window, label: typeof slight | typeof wide) =>
  window.page.locator(".drawing svg text").filter({ hasText: label === slight ? /^\uEAB2+$/ : /^\uEAB3+$/ });

async function ink(window: Window, label: typeof slight | typeof wide) {
  const glyph = effect(window, label);
  expect(await glyph.count()).toBe(2);
  for (const mark of await glyph.all()) expect(await mark.isVisible()).toBe(true);
  const boxes = await glyph.evaluateAll((elements) =>
    elements.map((element) => {
      if (!(element instanceof SVGTextElement)) throw new Error("Missing vibrato glyph.");
      const { width, height } = element.getBBox();
      const matrix = element.getScreenCTM();
      if (!matrix) throw new Error("Missing vibrato position.");
      const { x, y } = element.getStartPositionOfChar(0).matrixTransform(matrix);
      return { width, height, x, y };
    }),
  );
  const [staffBand, tabBand] = boxes.map(({ y }) => y).sort((a, b) => a - b);
  const firstHead = Math.min(...(await window.heads()).map(({ y }) => y));
  const firstFret = Math.min(...(await window.frets()).map(({ y }) => y));
  const positions = JSON.stringify({ boxes, firstHead, firstFret });
  expect(staffBand, positions).toBeLessThan(firstHead);
  expect(tabBand, positions).toBeGreaterThan(firstHead);
  expect(tabBand, positions).toBeLessThan(firstFret);
  expect(boxes.every(({ width, height }) => width > 0 && height > 0)).toBe(true);
}

async function use(window: Window, label: string, key = false) {
  const control = button(window, label);
  const result = await reply<Submitted>(window, "submit", () => (key ? control.press("Space") : control.click()));
  expect(result.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

async function checkSelection(window: Window, string: number, fret: number, mark?: string) {
  expect(await window.text()).toContain(`string ${string} fret ${fret}`);
  expect(await window.boxes("selection")).toHaveLength(2);
  expect(await button(window, slight).getAttribute("aria-pressed")).toBe(String(mark === slight));
  expect(await button(window, wide).getAttribute("aria-pressed")).toBe(String(mark === wide));
  if (mark) expect(await inspector(window).getByText(mark, { exact: true }).isVisible()).toBe(true);
}

test("the second guitar chord keeps both strengths and independent staff and TAB owners through Save", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await inspector(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    await use(window, "Palm mute");
    expect(await button(window, slight).isDisabled()).toBe(true);
    expect(await button(window, wide).isDisabled()).toBe(true);
    const added = await window.change("ArrowDown", "1", "Enter");
    const [[muted, target] = [], [later] = []] = secondGuitar(added.page) ?? [];
    if (!muted || !target || !later) throw new Error("Missing opening chord and later attack.");
    expect(muted).toMatchObject({ stop: { string: 1, fret: 0 }, palmMute: true });
    expect(target.stop).toEqual({ string: 2, fret: 1 });
    expect(await effect(window, slight).count()).toBe(0);
    expect(await effect(window, wide).count()).toBe(0);

    const soft = await use(window, slight, true);
    expect(secondGuitar(soft)).toEqual([[muted, { ...target, vibrato: "slight" }], [later]]);
    await ink(window, slight);
    expect(await effect(window, wide).count()).toBe(0);
    await checkSelection(window, 2, 1, slight);
    expect(await inspector(window).getByText("Preview pitch", { exact: true }).isVisible()).toBe(true);
    expect(await inspector(window).getByText("Note vibrato", { exact: true }).isVisible()).toBe(true);

    const strong = await use(window, wide);
    expect(secondGuitar(strong)).toEqual([[muted, { ...target, vibrato: "wide" }], [later]]);
    expect(await effect(window, slight).count()).toBe(0);
    await ink(window, wide);
    await checkSelection(window, 2, 1, wide);
    await window.press("1");
    expect(await button(window, slight).isDisabled()).toBe(true);
    expect(await button(window, wide).isDisabled()).toBe(true);
    await window.press("Escape");
    await expect.poll(() => button(window, wide).isEnabled()).toBe(true);
    const cleared = await use(window, wide);
    expect(secondGuitar(cleared)).toEqual([[muted, target], [later]]);
    expect(await effect(window, wide).count()).toBe(0);
    await window.change(shortcuts.undo);
    await ink(window, wide);

    const triple = await window.change("ArrowDown", "2", "Enter");
    const third = secondGuitar(triple.page)?.[0]?.[2];
    if (!third) throw new Error("Missing third string.");
    expect(third.stop).toEqual({ string: 3, fret: 2 });
    await use(window, slight);
    const mixed = (await window.change("ArrowDown", "3")).page;
    const plain = secondGuitar(mixed)?.[0]?.[3];
    if (!plain) throw new Error("Missing unmarked fourth string.");
    expect(plain.stop).toEqual({ string: 4, fret: 3 });
    expect(plain).not.toHaveProperty("vibrato");
    expect(secondGuitar(mixed)).toEqual([
      [muted, { ...target, vibrato: "wide" }, { ...third, vibrato: "slight" }, plain],
      [later],
    ]);
    await ink(window, slight);
    await ink(window, wide);

    // Click the actual labels and heads after the effect bands have changed the layout.
    const selectFret = async (label: string) => window.click((await window.frets()).find(({ text }) => text === label));
    await selectFret("1");
    await checkSelection(window, 2, 1, wide);
    await selectFret("2");
    await checkSelection(window, 3, 2, slight);
    await selectFret("3");
    await checkSelection(window, 4, 3);
    // Written E, C, A and F have separate heads at the first event, in that vertical order.
    const firstHead = (await window.heads())[0];
    if (!firstHead) throw new Error("Missing opening noteheads.");
    const heads = (await window.heads()).filter(({ x }) => Math.abs(x - firstHead.x) < 3);
    expect(heads).toHaveLength(4);
    await window.click(heads[1]);
    await checkSelection(window, 2, 1, wide);
    await window.click(heads[2]);
    await checkSelection(window, 3, 2, slight);
    await window.click(heads[3]);
    await checkSelection(window, 4, 3);
    await window.click(heads[0]);
    await checkSelection(window, 1, 0, "Palm mute");
    expect(await button(window, slight).isDisabled()).toBe(true);
    expect(await button(window, wide).isDisabled()).toBe(true);

    await window.press("ArrowRight");
    await checkSelection(window, 1, 0);
    expect(await inspector(window).getByText("Technique", { exact: true }).count()).toBe(0);
    await button(window, "Select bar 1 on all tracks").click();
    await window.settle();
    expect(await button(window, slight).isDisabled()).toBe(true);
    expect(await button(window, wide).isDisabled()).toBe(true);
    const copied = await window.change(shortcuts.copyBars);
    expect(copied.page.clipboard?.count).toBe(1);
    const pasted = await window.change(shortcuts.pasteBefore);
    const source = secondGuitar(mixed)?.flat() ?? [];
    const pastedTones = secondGuitar(pasted.page)?.flat() ?? [];
    const newNames = new Map(
      source.map(({ note }, index) => {
        const fresh = pastedTones[index]?.note;
        if (!fresh) throw new Error("Missing copied note.");
        expect(source.some((original) => original.note === fresh)).toBe(false);
        return [note, fresh];
      }),
    );
    expect(muted.tieCandidate).toBe(later.note);
    expect(pastedTones).toEqual(
      source.map((tone) => ({
        ...tone,
        note: newNames.get(tone.note),
        ...(tone.tieCandidate ? { tieCandidate: newNames.get(tone.tieCandidate) } : {}),
      })),
    );
    expect(secondGuitar(pasted.page, 2)).toEqual(secondGuitar(mixed));

    const saved = await reply<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
    if (saved.kind !== "saved") throw new Error("Missing saved project.");
    await button(window, `Project library, Project ${saved.project.id} · Saved`).click();
    await reply<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");

    // The fresh window has its own document state and reads the saved project from Rust.
    const fresh = await desk.open({ width: 1440, height: 900 });
    try {
      await button(fresh, /^Project library, Unsaved score/).click();
      const reopened = await reply<ProjectResult>(
        fresh,
        "project",
        () => button(fresh, `Open Project ${saved.project.id}`).click(),
        "open",
      );
      if (reopened.kind !== "opened") throw new Error("Missing reopened project.");
      expect(reopened.page.canUndo).toBe(false);
      expect(
        secondGuitar(reopened.page)
          ?.flat()
          .map(({ stop, vibrato, palmMute }) => [stop, vibrato, palmMute]),
      ).toEqual([
        [{ string: 1, fret: 0 }, undefined, true],
        [{ string: 2, fret: 1 }, "wide", undefined],
        [{ string: 3, fret: 2 }, "slight", undefined],
        [{ string: 4, fret: 3 }, undefined, undefined],
        [{ string: 1, fret: 0 }, undefined, undefined],
      ]);
      await inspector(fresh).getByRole("button", { name: "Select track 2", exact: true }).click();
      await fresh.settle();
      const originalLabel = (await fresh.frets()).find(({ text }) => text === "1");
      await fresh.click(originalLabel);
      await checkSelection(fresh, 2, 1, wide);
      expect(await effect(fresh, slight).count()).toBe(4);
      expect(await effect(fresh, wide).count()).toBe(4);
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("both buttons fit in the compact palette and native keyboard activation returns focus", async () => {
  const window = await desk.open({ width: 980, height: 720 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const palette = page.getByRole("complementary", { name: "Editing palette" });
    if (!(await palette.isVisible())) await button(window, "Editing palette").click();
    const group = palette.getByRole("group", { name: "Playing techniques" });
    const shapes = [];
    for (const label of [slight, wide]) {
      const control = group.getByRole("button", { name: label, exact: true });
      await expect.poll(() => control.isEnabled()).toBe(true);
      const shape = await control.evaluate((element) => {
        const { width, height } = element.getBoundingClientRect();
        return { width, height, fits: element.scrollWidth <= element.clientWidth };
      });
      expect(shape.width).toBeGreaterThanOrEqual(23);
      expect(shape.height).toBeGreaterThanOrEqual(24);
      expect(shape.fits).toBe(true);
      shapes.push(await control.locator("svg path").getAttribute("d"));
    }
    expect(shapes[0]).not.toBe(shapes[1]);
    await use(window, wide, true);
    await ink(window, wide);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
