import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Pitch } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, ProjectResult, ScoreChoice, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-electric-guitar-"));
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

const tuning = [
  ["E", 0, 4, 64, "E4"],
  ["B", 0, 3, 59, "B3"],
  ["G", 0, 3, 55, "G3"],
  ["D", 0, 3, 50, "D3"],
  ["A", 0, 2, 45, "A2"],
  ["E", 0, 2, 40, "E2"],
  ["B", 0, 1, 35, "B1"],
  ["F", 1, 1, 30, "F♯1"],
  ["C", 1, 1, 25, "C♯1"],
] as const;

const presets = [
  { count: 6, score: "electricGuitar6", place: -7, blankPitch: "E3", written: "E3" },
  { count: 7, score: "electricGuitar7", place: -10, blankPitch: "B2", written: "B2" },
  { count: 8, score: "electricGuitar8", place: -13, blankPitch: "F♯2", written: "F♯2" },
  { count: 9, score: "electricGuitar9", place: -16, blankPitch: "C2", written: "C♯2" },
] as const satisfies readonly {
  count: number;
  score: ScoreChoice;
  place: number;
  blankPitch: string;
  written: string;
}[];

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const chooser = (window: Window) => window.page.getByRole("combobox", { name: "Open a score" });
const selectedDocument = (window: Window) =>
  window.page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab", { selected: true });
const track = (window: Window) => window.page.getByRole("tabpanel", { name: "Track", exact: true });
const heading = (window: Window) => window.page.getByRole("region", { name: "Score heading", exact: true });
const highestFret = (window: Window) =>
  track(window).getByText("Highest fret", { exact: true }).locator("..").locator("dd");

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string): Promise<T> {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const body = response.request().postDataJSON();
      return body?.call === name && (action === undefined || body.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

const openChoice = (window: Window, score: ScoreChoice) => call<Page>(window, "open", () => window.choose(score));

const notesOf = (page: Page) =>
  page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells.flatMap((cell) =>
    cell.kind === "notes" ? cell.notes.map((note) => ({ ...note, onset: cell.onset })) : [],
  );

function openTone(string: number, onset: string) {
  const open = tuning[string - 1];
  if (!open) throw new Error(`String ${string} has no open pitch.`);
  const [step, alteration, octave, midi] = open;
  return {
    onset,
    stop: { string, fret: 0 },
    midi,
    written: { step, alteration, octave: octave + 1 },
    sounding: { step, alteration, octave },
  };
}

async function expectElectric(window: Window, page: Page, count: number) {
  const strings = tuning.slice(0, count);
  expect(page.score.measureCount).toBe(8);
  expect(page.score.measures.map(({ meter }) => meter)).toEqual(Array(8).fill({ beats: 4, unit: 4 }));
  expect(page.score.parts[0]?.instrument).toEqual({
    kind: "fretted",
    electricGuitar: true,
    strings: strings.map(([step, alteration, octave, midi], index) => ({
      string: index + 1,
      open: { step, alteration, octave } satisfies Pitch,
      midi,
    })),
    capo: 0,
    highestFret: 24,
  });
  expect(page.score.parts[0]?.staves[0]?.bars[0]).toMatchObject({ clef: "trebleOctaveDown", writtenKey: 1 });
  expect(await heading(window).locator(".score-heading-track").innerText()).toBe(`Electric ${count}`);
  expect(await heading(window).locator(".score-heading-facts").innerText()).toContain(
    `Tuning ${strings
      .toReversed()
      .map(([, , , , name]) => name)
      .join(" ")}`,
  );
  expect(await track(window).locator(".inspector-identity strong").innerText()).toBe(
    `Electric guitar, ${count} strings`,
  );
  expect(await highestFret(window).innerText()).toBe("24");
  expect(await track(window).getByRole("button", { name: "Edit tuning", exact: true }).isVisible()).toBe(true);
  expect(await track(window).locator(".inspector-open").allTextContents()).toEqual(
    strings.map(([, , , , name]) => name),
  );
}

/** Read the painted lines of the first system independently of the editor's hit boxes. */
async function firstSystem(window: Window, count: number) {
  const ys = await window.page.evaluate(() => {
    const lines = [...document.querySelectorAll(".drawing rect[fill='#A5A5A5']")]
      .map((line) => line.getBoundingClientRect())
      .filter(({ width }) => width > 50)
      .map(({ top, height }) => top + height / 2);
    return [...new Set(lines)].sort((a, b) => a - b);
  });
  const staff = ys.slice(0, 5);
  const tab = ys.slice(5, 5 + count);
  const [staffTop] = staff;
  const [tabTop] = tab;
  const staffBottom = staff.at(-1);
  const tabBottom = tab.at(-1);
  if (staffTop === undefined || staffBottom === undefined || tabTop === undefined || tabBottom === undefined)
    throw new Error("Missing staff or TAB lines.");
  expect(staff).toHaveLength(5);
  expect(tab).toHaveLength(count);
  const staffGap = (staffBottom - staffTop) / 4;
  const tabGap = (tabBottom - tabTop) / (count - 1);
  for (const [index, y] of tab.entries()) expect(y - (tabTop + index * tabGap)).toBeCloseTo(0, 0);
  const next = ys[5 + count];
  if (next !== undefined) expect(next - tabBottom).toBeGreaterThan(tabGap);
  return { staffGap, staffBottom, tabGap, tabTop, tabBottom };
}

test("the ordinary startup guitar and all four chooser entries keep their own identity", async () => {
  const window = await desk.open({ width: 1440, height: 980 });
  try {
    expect(await selectedDocument(window).getAttribute("title")).toBe("Guitar");
    expect(await heading(window).locator(".score-heading-track").innerText()).toBe("Guitar");
    expect(await track(window).locator(".inspector-identity strong").innerText()).toBe("Guitar");
    expect(await track(window).locator(".inspector-open").count()).toBe(6);
    await window.press(...Array(6).fill("ArrowDown"));
    expect(await window.text()).toBe("Bar 1, beat 1, string 6: empty");
    const standard = (await window.change("0")).page;
    expect(standard.score.parts[0]?.instrument).not.toHaveProperty("electricGuitar");
    expect(standard.score.parts[0]?.instrument).toMatchObject({ highestFret: 22 });
    expect(await highestFret(window).innerText()).toBe("22");
    expect(notesOf(standard)).toMatchObject([openTone(6, "0")]);
    for (const { count, score } of presets) {
      expect(await chooser(window).locator(`option[value="${score}"]`).textContent()).toBe(
        `Electric guitar, ${count} strings`,
      );
      const page = await openChoice(window, score);
      expect(await selectedDocument(window).getAttribute("title")).toBe(`Electric ${count}`);
      expect(await selectedDocument(window).getAttribute("data-document")).toBe(page.score.session);
      expect(notesOf(page)).toEqual([]);
      expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
      await expectElectric(window, page, count);
    }
    await openChoice(window, "guitar");
    expect(await track(window).locator(".inspector-identity strong").innerText()).toBe("Guitar");
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([
  { preset: presets[1], zoom: 100, steps: 0, width: 1440 },
  { preset: presets[2], zoom: 100, steps: 0, width: 1440 },
  { preset: presets[3], zoom: 100, steps: 0, width: 1440 },
  { preset: presets[3], zoom: 125, steps: 1, width: 980 },
  { preset: presets[3], zoom: 200, steps: 3, width: 720 },
])(
  "edits and selects the linked bass note on $preset.count strings at $zoom%",
  async ({ preset, zoom, steps, width }) => {
    const window = await desk.open({ width, height: 1050 });
    const { count, place, blankPitch, written, score } = preset;
    try {
      await openChoice(window, score);
      await window.press(...Array(steps).fill(window.shortcuts.zoomIn), ...Array(count).fill("ArrowDown"));
      expect(await window.size()).toBe(`${zoom} %`);
      expect(await window.text()).toBe(`Bar 1, beat 1, string ${count}: empty`);
      const [guide] = await window.marks("guide");
      if (!guide) throw new Error("Missing the guide on beat 1.");
      const { staffGap, staffBottom, tabGap, tabTop, tabBottom } = await firstSystem(window, count);
      const ledger = staffBottom - (place * staffGap) / 2;
      expect(tabTop - ledger).toBeGreaterThan(tabGap / 2 + staffGap / 5);
      await window.click({ x: guide.x, y: ledger + staffGap / 5 });
      expect(await window.text()).toBe(`Bar 1, beat 1, at ${blankPitch}: empty`);
      expect(await button(window, "Undo").isDisabled()).toBe(true);
      await window.click({ x: guide.x, y: tabTop - tabGap / 3 });
      expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
      await window.click({ x: guide.x, y: tabBottom });
      expect(await window.text()).toBe(`Bar 1, beat 1, string ${count}: empty`);

      const entered = (await window.change("0")).page;
      const [note] = notesOf(entered) ?? [];
      expect(notesOf(entered)).toMatchObject([openTone(count, "0")]);
      const [head] = await window.heads();
      const [fret] = await window.frets();
      if (!head || !fret) throw new Error("Missing the linked ink of the open bass string.");
      const painted = await firstSystem(window, count);
      const headHeight = painted.staffBottom - (place * painted.staffGap) / 2;
      expect(Math.abs(head.y - headHeight)).toBeLessThan(1);
      expect(painted.tabTop - head.y).toBeGreaterThan(painted.tabGap / 2);
      expect(Math.abs(fret.y - painted.tabBottom)).toBeLessThan(1);
      await window.click(head);
      expect(await window.text()).toContain(
        `at ${written}: ${written}, sounds ${tuning[count - 1]?.[4]}, string ${count} fret 0`,
      );
      expect(await window.marks("selection")).toHaveLength(2);
      await window.click(fret);
      expect(await window.text()).toContain(
        `string ${count}: ${written}, sounds ${tuning[count - 1]?.[4]}, string ${count} fret 0`,
      );
      expect(await window.marks("selection")).toHaveLength(2);
      expect(notesOf((await window.change(window.shortcuts.undo)).page)).toEqual([]);
      expect(notesOf((await window.change(window.shortcuts.redo)).page)).toMatchObject([
        { ...openTone(count, "0"), note: note?.note },
      ]);
      expect(window.complaints).toEqual([]);
    } finally {
      await window.page.close();
    }
  },
);

test("Save and a fresh window keep the nine-string identity, tuning and bass fingerings", async () => {
  let window = await desk.open({ width: 1440, height: 980 });
  try {
    const original = await openChoice(window, "electricGuitar9");
    await window.press(...Array(6).fill("ArrowDown"));
    expect(notesOf((await window.change("0")).page)).toMatchObject([openTone(7, "0")]);
    await window.press("ArrowRight", "ArrowDown");
    await window.change("0");
    await window.press("ArrowRight", "ArrowDown");
    const edited = (await window.change("5")).page;
    const bass = [openTone(7, "0"), openTone(8, "1"), { ...openTone(8, "2"), stop: { string: 9, fret: 5 } }];
    expect(notesOf(edited)).toMatchObject(bass);

    const saved = await call<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
    if (saved.kind !== "saved") throw new Error("Missing the saved project.");
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await call<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    expect(window.complaints).toEqual([]);
    await window.page.close();

    window = await desk.open({ width: 1440, height: 980 });
    expect(await selectedDocument(window).getAttribute("title")).toBe("Guitar");
    await button(window, /^Project library, Unsaved score/).click();
    const reopened = await call<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing the reopened project.");
    expect(reopened.page.score.session).not.toBe(original.score.session);
    expect(reopened.page).toMatchObject({ canUndo: false, project: { id: saved.project.id, dirty: false } });
    expect(await selectedDocument(window).getAttribute("title")).toBe(`Project ${saved.project.id}`);
    await expectElectric(window, reopened.page, 9);
    expect(notesOf(reopened.page)).toMatchObject(bass);

    const selected = (await window.frets()).find(({ text }) => text === "5");
    await window.click(selected);
    expect(await track(window).locator(".inspector-string[data-selected] .inspector-open").innerText()).toBe("C♯1");
    expect(await track(window).getByText("String 9, fret 5", { exact: true }).count()).toBe(1);

    const dirty = (await window.change("0")).page;
    const openedEight = await openChoice(window, "electricGuitar8");
    expect(openedEight.score.session).not.toBe(dirty.score.session);
    await expectElectric(window, openedEight, 8);
    expect(await selectedDocument(window).getAttribute("title")).toBe("Electric 8");
    const tabs = window.page.getByRole("tablist", { name: "Open scores", exact: true });
    expect(await tabs.getByRole("tab").count()).toBe(3);
    const originalTab = tabs.locator(`[data-document="${dirty.score.session}"]`);
    await originalTab.click();
    await window.settle();
    expect(await originalTab.getAttribute("aria-selected")).toBe("true");
    expect(await selectedDocument(window).getAttribute("title")).toBe(`Project ${saved.project.id}`);
    expect(await button(window, "Undo").isEnabled()).toBe(true);
    await button(window, /^Project library, Project \d+ · Edited$/).click();
    await button(window, "Close project…").click();
    await button(window, "Cancel").click();
    expect(await selectedDocument(window).getAttribute("title")).toBe(`Project ${saved.project.id}`);
    expect(await window.text()).toContain("C♯2, sounds C♯1, string 9 fret 0");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

async function retuneNinth(window: Window, open: string) {
  const hidden = (await track(window).count()) === 0;
  if (hidden) await window.togglePane("Inspector");
  await track(window).getByRole("button", { name: "Edit tuning", exact: true }).click();
  const dialog = window.page.getByRole("dialog", { name: "Tuning", exact: true });
  await dialog.getByRole("textbox", { name: "String 9 pitch", exact: true }).fill(open);
  const applied = await call<Submitted>(window, "submit", () =>
    dialog.getByRole("button", { name: "Keep the Fingering", exact: true }).click(),
  );
  expect(applied.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  expect(await dialog.count()).toBe(0);
  if (hidden) await window.togglePane("Inspector");
  await window.page.locator(".sheet").focus();
  return applied.page;
}

const atPlace = (system: Awaited<ReturnType<typeof firstSystem>>, place: number) =>
  system.staffBottom - (place * system.staffGap) / 2;

test.each([
  { zoom: 100, steps: 0, width: 1440 },
  { zoom: 125, steps: 1, width: 980 },
  { zoom: 200, steps: 3, width: 720 },
])("the 24-fret staff and TAB keep the high and retuned low hit targets at $zoom%", async ({ zoom, steps, width }) => {
  const window = await desk.open({ width, height: 1050 });
  try {
    await openChoice(window, "electricGuitar9");
    const blank = await retuneNinth(window, "B0");
    expect(blank.score.parts[0]?.instrument).toMatchObject({
      highestFret: 24,
      strings: [
        ...tuning.slice(0, 8).map(([step, alteration, octave, midi], index) => ({
          string: index + 1,
          open: { step, alteration, octave },
          midi,
        })),
        { string: 9, open: { step: "B", alteration: 0, octave: 0 }, midi: 23 },
      ],
    });
    expect(notesOf(blank)).toEqual([]);
    await window.press(...Array(steps).fill(window.shortcuts.zoomIn));
    expect(await window.size()).toBe(`${zoom} %`);

    const guideX = async () => {
      const [guide] = await window.marks("guide");
      if (!guide) throw new Error("Missing the score guide.");
      return guide.x;
    };
    const initial = await firstSystem(window, 9);
    // E7 is 21 staff steps above the bottom treble line, E4.
    await window.click({ x: await guideX(), y: atPlace(initial, 21) });
    expect(await window.text()).toBe("Bar 1, beat 1, at E7: empty");
    const highTab = await firstSystem(window, 9);
    await window.click({ x: await guideX(), y: highTab.tabTop - highTab.tabGap / 3 });
    expect(await window.text()).toBe("Bar 1, beat 1, string 1: empty");
    const high23 = await window.change("2", "3");
    expect(high23.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(notesOf(high23.page)).toMatchObject([{ onset: "0", midi: 87, stop: { string: 1, fret: 23 } }]);
    const high24 = await window.change("2", "4");
    expect(high24.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    const high = {
      onset: "0",
      midi: 88,
      written: { step: "E", alteration: 0, octave: 7 },
      sounding: { step: "E", alteration: 0, octave: 6 },
      stop: { string: 1, fret: 24 },
    };
    expect(notesOf(high24.page)).toMatchObject([high]);
    const high25 = await window.change("2", "5");
    expect(high25.reply).toMatchObject({
      result: "refused",
      refusal: { reason: "fretOutOfRange", message: "There is no fret 25. The highest fret is 24." },
    });
    expect(high25.page.score).toEqual(high24.page.score);

    await window.press("ArrowRight");
    const withHigh = await firstSystem(window, 9);
    // B1 is 17 steps below E4, outside the standard nine-string ladder.
    const bottomLedger = atPlace(withHigh, -17);
    expect(withHigh.tabTop - bottomLedger).toBeGreaterThan(withHigh.tabGap / 2);
    await window.click({ x: await guideX(), y: bottomLedger });
    expect(await window.text()).toBe("Bar 1, beat 2, at B1: empty");
    const lowTab = await firstSystem(window, 9);
    await window.click({ x: await guideX(), y: lowTab.tabBottom + lowTab.tabGap / 3 });
    expect(await window.text()).toBe("Bar 1, beat 2, string 9: empty");

    const low23 = await window.change("2", "3");
    expect(low23.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(notesOf(low23.page)).toMatchObject([high, { onset: "1", midi: 46, stop: { string: 9, fret: 23 } }]);
    const low24 = await window.change("2", "4");
    expect(low24.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(notesOf(low24.page)).toMatchObject([high, { onset: "1", midi: 47, stop: { string: 9, fret: 24 } }]);
    const low25 = await window.change("2", "5");
    expect(low25.reply).toMatchObject({ result: "refused", refusal: { reason: "fretOutOfRange" } });
    expect(low25.page.score).toEqual(low24.page.score);

    const opened = await window.change("0");
    const [priorHigh, priorLow] = notesOf(opened.page) ?? [];
    expect(notesOf(opened.page)).toMatchObject([high, { onset: "1", midi: 23, stop: { string: 9, fret: 0 } }]);
    const applied = await retuneNinth(window, "A0");
    expect(notesOf(applied)).toEqual([
      priorHigh,
      {
        ...priorLow,
        midi: 21,
        written: { step: "A", alteration: 0, octave: 1 },
        sounding: { step: "A", alteration: 0, octave: 0 },
      },
    ]);
    expect(await window.text()).toBe("Bar 1, beat 2, string 9: A1, sounds A0, string 9 fret 0, quarter");
    expect(await window.size()).toBe(`${zoom} %`);

    for (const [fret, place, beat, string, written, sounding] of [
      ["24", 21, 1, 1, "E7", "E6"],
      ["0", -18, 2, 9, "A1", "A0"],
    ] as const) {
      const heads = await window.heads();
      expect(heads).toHaveLength(2);
      const head = heads[beat - 1];
      const system = await firstSystem(window, 9);
      expect(head?.y).toBeCloseTo(atPlace(system, place), 0);
      await window.click(head);
      const selected = `${written}, sounds ${sounding}, string ${string} fret ${fret}, quarter`;
      expect(await window.text()).toBe(`Bar 1, beat ${beat}, at ${written}: ${selected}`);
      expect(await window.marks("selection")).toHaveLength(2);
      const number = (await window.frets()).find(({ text }) => text === fret);
      const painted = await firstSystem(window, 9);
      expect(number?.y).toBeCloseTo(string === 1 ? painted.tabTop : painted.tabBottom, 0);
      await window.click(number);
      expect(await window.text()).toBe(`Bar 1, beat ${beat}, string ${string}: ${selected}`);
      expect(await window.marks("selection")).toHaveLength(2);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
