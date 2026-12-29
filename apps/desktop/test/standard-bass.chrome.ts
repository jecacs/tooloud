import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { PartView } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { GuitarPreset, Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-standard-bass-"));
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
const chooser = (window: Window) => window.page.getByRole("combobox", { name: "Open a score", exact: true });
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const track = (window: Window) => window.page.getByRole("tabpanel", { name: "Track", exact: true });
const opener = (window: Window) => track(window).getByRole("button", { name: "Track actions", exact: true });
const dialog = (window: Window) => window.page.getByRole("dialog", { name: "Track actions", exact: true });
const preset = (window: Window) => dialog(window).getByRole("combobox", { name: "Guitar preset", exact: true });
const tabs = (window: Window) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const currentTab = (window: Window) => tabs(window).getByRole("tab", { selected: true });
const heading = (window: Window) => window.page.locator(".score-heading-track");
const identity = (window: Window) => track(window).locator(".inspector-identity strong");
const rowNames = (window: Window) => window.page.locator(".overview-map tbody .overview-track-name").allTextContents();

const opens = [
  { step: "G", octave: 2, alteration: 0 },
  { step: "D", octave: 2, alteration: 0 },
  { step: "A", octave: 1, alteration: 0 },
  { step: "E", octave: 1, alteration: 0 },
] as const;
const midi = [43, 38, 33, 28] as const;
const expectedBass = {
  kind: "fretted",
  standardBass: true,
  strings: opens.map((open, index) => ({ string: index + 1, open, midi: midi[index] })),
  capo: 0,
  highestFret: 20,
};

function notes(part: PartView | undefined, bar = 1, voice = 1) {
  return part?.staves[0]?.bars[bar - 1]?.voices
    .find((slot) => slot.voice === voice)
    ?.cells.flatMap((cell) =>
      cell.kind === "notes" ? cell.notes.map((note) => ({ ...note, onset: cell.onset })) : [],
    );
}

async function answer<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (!response.url().endsWith("/session")) return false;
      const request = response.request().postDataJSON();
      return request.call === call && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return { body: result.ok, request: response.request().postDataJSON() };
}

async function submit(window: Window, run: () => Promise<unknown>) {
  const { body, request } = await answer<Submitted>(window, "submit", run);
  expect(body.reply.result).toBe("done");
  return { page: body.page, intent: request.intent as Intent };
}

async function openActions(window: Window) {
  await opener(window).press("Enter");
  await dialog(window).waitFor();
}

async function add(window: Window, choice: GuitarPreset) {
  await openActions(window);
  await preset(window).selectOption(choice);
  return submit(window, () =>
    dialog(window)
      .getByRole("button", { name: choice === "bass4" ? "Add bass" : "Add guitar", exact: true })
      .press("Space"),
  );
}

function submissions(window: Window) {
  const calls: Intent[] = [];
  window.page.on("request", (request) => {
    if (!request.url().endsWith("/session")) return;
    const body = request.postDataJSON();
    if (body.call === "submit") calls.push(body.intent);
  });
  return calls;
}

async function expectBassLabel(window: Window, name: string) {
  expect(await heading(window).innerText()).toBe(name);
  expect(await identity(window).innerText()).toBe(name);
  expect(await track(window).locator(".inspector-open").allTextContents()).toEqual(["G2", "D2", "A1", "E1"]);
  expect(await track(window).getByText("Highest fret", { exact: true }).locator("..").locator("dd").innerText()).toBe(
    "20",
  );
  expect(await track(window).getByRole("button", { name: "Play tuning", exact: true }).isEnabled()).toBe(true);
  expect(await button(window, /Edit (?:capo|tuning)/).count()).toBe(0);
  expect(await window.page.getByRole("combobox", { name: "Tuning preset", exact: true }).count()).toBe(0);
}

/** Independently read the upper five staff lines and four TAB lines painted in the first system. */
async function firstSystem(window: Window) {
  const lines = await window.page.evaluate(() => {
    const ys = [...document.querySelectorAll(".drawing rect[fill='#A5A5A5']")]
      .map((line) => line.getBoundingClientRect())
      .filter(({ width }) => width > 50)
      .map(({ top, height }) => top + height / 2);
    return [...new Set(ys)].sort((a, b) => a - b);
  });
  const staff = lines.slice(0, 5);
  const tab = lines.slice(5, 9);
  const [staffTop] = staff;
  const [tabTop] = tab;
  const staffBottom = staff.at(-1);
  const tabBottom = tab.at(-1);
  if (staffTop === undefined || staffBottom === undefined || tabTop === undefined || tabBottom === undefined)
    throw new Error("Missing staff or TAB lines.");
  expect(staff).toHaveLength(5);
  expect(tab).toHaveLength(4);
  const staffGap = (staffBottom - staffTop) / 4;
  const tabGap = (tabBottom - tabTop) / 3;
  for (const [index, y] of tab.entries()) expect(y - (tabTop + index * tabGap)).toBeCloseTo(0, 0);
  if (lines[9] !== undefined) expect(lines[9] - tabBottom).toBeGreaterThan(tabGap);
  return { tab, staffBottom, staffGap, tabTop, tabGap };
}

test.each([
  { width: 1440, zoom: 100, steps: 0 },
  { width: 980, zoom: 125, steps: 1 },
])("opens a blank Bass and writes all four linked strings at $width px and $zoom%", async ({ width, zoom, steps }) => {
  const window = await desk.open({ width, height: 980 });
  try {
    expect(await chooser(window).locator('option[value="bass4"]').textContent()).toBe("Bass, 4 strings");
    const { body: opened } = await answer<Page>(window, "open", () => window.choose("bass4"));
    expect(await currentTab(window).getAttribute("title")).toBe("Bass");
    expect(await heading(window).innerText()).toBe("Bass");
    expect(opened.score.measures.map(({ meter }) => meter)).toEqual(Array(8).fill({ beats: 4, unit: 4 }));
    expect(opened.constantQuarterTempo).toBe("120");
    expect(opened.score.parts).toHaveLength(1);
    const [part] = opened.score.parts;
    expect(part?.instrument).toEqual(expectedBass);
    expect(part?.staves).toHaveLength(1);
    expect(part?.staves[0]?.staff).toBe(opened.staff);
    expect(part?.staves[0]?.bars[0]).toMatchObject({ clef: "bassOctaveDown", writtenKey: 0, voices: [{ voice: 1 }] });
    expect(notes(part)).toEqual([]);

    await window.press(...Array(steps).fill(window.shortcuts.zoomIn));
    expect(await window.size()).toBe(`${zoom} %`);
    expect(
      await window.page
        .locator(".drawing text")
        .filter({ hasText: /^\uE064$/u })
        .count(),
    ).toBeGreaterThan(0);
    const [guide] = await window.marks("guide");
    if (!guide) throw new Error("Missing the opening beat guide.");
    const initial = await firstSystem(window);
    await window.click({ x: guide.x, y: initial.staffBottom + initial.staffGap });
    expect(await window.text()).toBe("Bar 1, beat 1, at E2: empty");
    const choice = await window.change("Enter");
    expect(choice.reply).toMatchObject({
      result: "refused",
      refusal: { choices: [{ string: 4, fret: 0 }] },
    });
    expect(choice.page.score.revision).toBe(opened.score.revision);
    expect(notes(choice.page.score.parts[0])).toEqual([]);
    let result = (await window.change("Enter")).page;
    expect(notes(result.score.parts[0])).toMatchObject([{ stop: { string: 4, fret: 0 }, midi: 28 }]);
    await window.press(window.shortcuts.tab);
    for (const string of [3, 2, 1]) {
      await window.press("ArrowRight", "ArrowUp");
      expect(await window.text()).toBe(`Bar 1, beat ${5 - string}, string ${string}: empty`);
      result = (await window.change("0")).page;
    }
    const expected = [...opens].reverse().map((open, index) => ({
      midi: midi[3 - index],
      onset: String(index),
      stop: { string: 4 - index, fret: 0 },
      sounding: open,
      written: { ...open, octave: open.octave + 1 },
    }));
    expect(notes(result.score.parts[0])).toMatchObject(expected);

    const painted = await firstSystem(window);
    const frets = (await window.frets()).sort((a, b) => a.x - b.x);
    const heads = (await window.heads()).sort((a, b) => a.x - b.x);
    expect(frets.map(({ text }) => text)).toEqual(["0", "0", "0", "0"]);
    expect(heads).toHaveLength(4);
    for (const [index, fret] of frets.entries()) expect(fret.y - (painted.tab[3 - index] ?? -100)).toBeCloseTo(0, 0);
    const [low] = heads;
    expect(low?.y).toBeCloseTo(painted.staffBottom + painted.staffGap, 0);
    expect(painted.tabTop - (low?.y ?? Infinity)).toBeGreaterThan(painted.tabGap / 2);
    await window.click(low);
    expect(await window.text()).toContain("E2, sounds E1, string 4 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);
    await window.click(frets[0]);
    expect(await window.text()).toContain("string 4: E2, sounds E1, string 4 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);

    await window.click(frets[3]);
    const high = (await window.change("2", "0", "Enter")).page;
    expect(notes(high.score.parts[0])?.[3]).toMatchObject({
      note: notes(result.score.parts[0])?.[3]?.note,
      stop: { string: 1, fret: 20 },
      midi: 63,
      written: { step: "D", octave: 5, alteration: 1 },
    });
    const highFret = (await window.frets()).find(({ text }) => text === "20");
    const highHead = await window.headOf("20");
    await window.click(highHead);
    expect(await window.text()).toContain("D♯5, sounds D♯4, string 1 fret 20");
    await window.click(highFret);
    expect(await window.boxes("selection")).toHaveLength(2);
    const rejected = await window.change("2", "1", "Enter");
    expect(rejected.reply.result).toBe("refused");
    expect(rejected.page.score.revision).toBe(high.score.revision);
    expect(notes(rejected.page.score.parts[0])).toEqual(notes(high.score.parts[0]));

    await window.goTo(2);
    await window.press(window.shortcuts.staff, ...Array(25).fill("ArrowDown"), "ArrowUp", "ArrowUp", "ArrowUp");
    expect(await window.text()).toBe("Bar 2, beat 1, at A2: empty");
    const alternatives = await window.change("Enter");
    expect(alternatives.reply).toMatchObject({
      result: "refused",
      refusal: {
        choices: [
          { string: 3, fret: 0 },
          { string: 4, fret: 5 },
        ],
      },
    });
    const fingered = (await window.change("ArrowDown", "Enter")).page;
    expect(notes(fingered.score.parts[0], 2)).toMatchObject([{ midi: 33, stop: { string: 4, fret: 5 } }]);
    expect(await window.boxes("selection")).toHaveLength(2);
    await window.press("ArrowRight");
    const rest = await window.change("r");
    expect(rest.reply.result).toBe("done");
    const { page: shorter } = await submit(window, () => button(window, "Eighth").press("Space"));
    expect(shorter.score.parts[0]?.staves[0]?.bars[1]?.voices[0]?.cells).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ kind: "rest", onset: "1", value: { base: "eighth", dots: 0, tuplet: null } }),
      ]),
    );
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("rejects a wrong blank-bass clef and attaches only the checked same Open", async () => {
  const window = await desk.open({ width: 1440, height: 980 });
  const { page } = window;
  try {
    const guitar = await currentTab(window).getAttribute("data-document");
    const attempts: string[] = [];
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request.call !== "open" || request.score !== "bass4") return route.continue();
      attempts.push(request.documentOperation);
      if (attempts.length > 1) return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Page };
      const part = ok.score.parts[0];
      const staff = part?.staves[0];
      if (!part || !staff?.bars[0]) throw new Error("Missing real bass reply to perturb.");
      const bars = [{ ...staff.bars[0], clef: "trebleOctaveDown" }, ...staff.bars.slice(1)];
      const score = { ...ok.score, parts: [{ ...part, staves: [{ ...staff, bars }] }] };
      await route.fulfill({ json: { ok: { ...ok, score } } });
    });
    await chooser(window).selectOption("bass4");
    const check = button(window, "Check Open result");
    await check.waitFor();
    expect(await currentTab(window).getAttribute("data-document")).toBe(guitar);
    expect(await tabs(window).getByRole("tab").count()).toBe(1);
    expect(await heading(window).innerText()).toBe("Guitar");
    await check.press("Enter");
    await check.waitFor({ state: "detached" });
    await window.settle();
    expect(attempts).toHaveLength(2);
    expect(attempts[0]).toMatch(/^[a-f0-9]{32}$/);
    expect(attempts[1]).toBe(attempts[0]);
    expect(await tabs(window).getByRole("tab").count()).toBe(2);
    expect(await currentTab(window).getAttribute("title")).toBe("Bass");
    await expectBassLabel(window, "Bass");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a Bass example keeps its document title while track names follow reorder, switch and confirmed deletion", async () => {
  const window = await desk.open({ width: 1440, height: 980 });
  try {
    await window.choose("bass4");
    await expectBassLabel(window, "Bass");
    await openActions(window);
    expect(await button(window, "Delete track").isDisabled()).toBe(true);
    expect(await preset(window).inputValue()).toBe("guitar");
    await window.press("Escape");
    expect(await opener(window).evaluate((element) => document.activeElement === element)).toBe(true);
    const { page: withGuitar } = await add(window, "guitar");
    expect(await rowNames(window)).toEqual(["Bass 1", "Guitar 2"]);
    expect(await heading(window).innerText()).toBe("Guitar 2");
    expect(await button(window, "Edit capo").isEnabled()).toBe(true);
    await track(window).getByRole("button", { name: "Select track 1", exact: true }).press("Space");
    await window.settle();
    await expectBassLabel(window, "Bass 1");
    await openActions(window);
    const { page: moved } = await submit(window, () => button(window, "Move down").press("Space"));
    expect(moved.score.parts.map(({ part }) => part)).toEqual(withGuitar.score.parts.map(({ part }) => part).reverse());
    expect(await currentTab(window).getAttribute("title")).toBe("Bass");
    expect(await rowNames(window)).toEqual(["Guitar 1", "Bass 2"]);
    await expectBassLabel(window, "Bass 2");

    const calls = submissions(window);
    await openActions(window);
    await button(window, "Delete track").press("Space");
    const confirm = window.page.getByRole("dialog", { name: "Delete track 2?", exact: true });
    expect(await confirm.innerText()).toContain("Bass 2");
    expect(
      await confirm
        .getByRole("button", { name: "Cancel", exact: true })
        .evaluate((element) => document.activeElement === element),
    ).toBe(true);
    await window.press("Escape");
    expect(calls).toEqual([]);
    expect(await rowNames(window)).toEqual(["Guitar 1", "Bass 2"]);

    await openActions(window);
    await button(window, "Delete track").press("Space");
    const { page: afterDelete } = await submit(window, () => button(window, "Delete").press("Space"));
    expect(afterDelete.score.parts.map(({ part }) => part)).toEqual([withGuitar.score.parts[1]?.part]);
    expect(await currentTab(window).getAttribute("title")).toBe("Bass");
    expect(await rowNames(window)).toEqual(["Guitar"]);
    expect(await heading(window).innerText()).toBe("Guitar");
    expect(await identity(window).innerText()).toBe("Guitar");
    expect(await button(window, "Play tuning").count()).toBe(0);
    await window.change(window.shortcuts.undo);
    expect(await rowNames(window)).toEqual(["Guitar 1", "Bass 2"]);
    await window.change(window.shortcuts.redo);
    expect(await rowNames(window)).toEqual(["Guitar"]);
    await answer<Page>(window, "open", () => button(window, "New score").click());
    expect(await currentTab(window).getAttribute("title")).toBe("Guitar");
    expect(await heading(window).innerText()).toBe("Guitar");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("appends to a saved guitar once, edits the shared grid, then opens the reordered bass in a fresh session", async () => {
  let window = await desk.open({ width: 1440, height: 980 });
  try {
    await window.press(...Array(6).fill("ArrowDown"));
    const { page: guitar } = await window.change("0");
    const save = () => answer<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
    const { body: firstSave } = await save();
    if (firstSave.kind !== "saved") throw new Error("Missing first Save.");
    expect(notes(guitar.score.parts[0])).toMatchObject([{ midi: 40, stop: { string: 6, fret: 0 } }]);

    const calls = submissions(window);
    await openActions(window);
    expect(await preset(window).getByRole("option", { name: "Bass, 4 strings", exact: true }).count()).toBe(1);
    expect(await preset(window).evaluate((element) => document.activeElement === element)).toBe(true);
    await preset(window).selectOption("bass4");
    expect(await dialog(window).getByRole("button", { name: "Add guitar", exact: true }).count()).toBe(0);
    expect(calls).toEqual([]);
    await window.press("Escape");
    expect(await opener(window).evaluate((element) => document.activeElement === element)).toBe(true);
    expect(calls).toEqual([]);

    await openActions(window);
    expect(await preset(window).inputValue()).toBe("guitar");
    await preset(window).selectOption("bass4");
    const { page: mixed, intent } = await submit(window, async () => {
      await button(window, "Add bass").focus();
      await window.page.keyboard.down("Enter");
      await window.page.keyboard.down("Enter");
      await window.page.keyboard.up("Enter");
    });
    expect(calls).toEqual([intent]);
    expect(intent.action).toEqual({ do: "addGuitar", part: guitar.score.parts[0]?.part, preset: "bass4" });
    expect(mixed.score.session).toBe(guitar.score.session);
    expect(mixed.score.parts).toHaveLength(2);
    expect(mixed.score.parts[0]).toEqual(guitar.score.parts[0]);
    expect(mixed.score.parts[1]?.instrument).toEqual(expectedBass);
    expect(mixed.staff).toBe(mixed.score.parts[1]?.staves[0]?.staff);
    expect(mixed.voice).toBe(1);
    expect(mixed.score.parts[1]?.staves[0]?.bars[0]?.clef).toBe("bassOctaveDown");
    expect(await rowNames(window)).toEqual(["Guitar 1", "Bass 2"]);
    await expectBassLabel(window, "Bass 2");
    expect(await button(window, "Mute track 2 (Bass 2)").count()).toBe(1);

    await sheet(window).focus();
    await window.press(...Array(4).fill("ArrowDown"));
    const { page: low } = await window.change("0");
    expect(notes(low.score.parts[1])).toMatchObject([{ midi: 28, stop: { string: 4, fret: 0 } }]);
    expect(notes(low.score.parts[0])).toEqual(notes(guitar.score.parts[0]));

    const { page: sparse } = await submit(window, () => button(window, "Voice 4").press("Space"));
    expect(sparse.voice).toBe(4);
    await window.page.locator('.editable-score .marks[data-voice="4"] .caret').waitFor();
    await button(window, "Voice 1").press("Space");
    await window.settle();
    expect(await button(window, "Voice 1").getAttribute("aria-current")).toBe("true");
    await button(window, "Select bar 1 on all tracks").click();
    await window.settle();
    await sheet(window).focus();
    const { page: duplicated } = await window.change(window.shortcuts.duplicateBars);
    expect(duplicated.score.measureCount).toBe(9);
    for (const [index, expected] of [40, 28].entries()) {
      const part = duplicated.score.parts[index];
      expect(notes(part, 2)?.map(({ midi }) => midi)).toEqual([expected]);
      expect(notes(part, 2)?.[0]?.note).not.toBe(notes(part, 1)?.[0]?.note);
    }

    await button(window, "Go to track 2 bar 2").click();
    await window.settle();
    await button(window, "Clef").click();
    const context = window.page.locator(".bar-context-dialog[open]");
    await context.getByRole("combobox", { name: "Clef", exact: true }).selectOption("alto");
    const { page: alto } = await submit(window, () =>
      context.getByRole("button", { name: "Apply", exact: true }).click(),
    );
    expect(alto.score.parts[1]?.staves[0]?.bars[1]).toMatchObject({
      clef: "alto",
      explicitClef: true,
      inheritedClef: "bassOctaveDown",
    });
    expect(notes(alto.score.parts[1], 2)).toMatchObject([{ midi: 28, stop: { string: 4, fret: 0 } }]);

    await button(window, "Alternate ending").click();
    const repeat = window.page.getByRole("dialog", { name: "Repeat section", exact: true });
    const { page: repeated } = await submit(window, () =>
      repeat.getByRole("button", { name: "Apply", exact: true }).press("Space"),
    );
    expect(repeated.score.repeatSections).toEqual([{ kind: "alternate", start: 1, first: 2, second: 3, last: 3 }]);
    expect(notes(repeated.score.parts[0], 2)).toEqual(notes(alto.score.parts[0], 2));
    expect(notes(repeated.score.parts[1], 2)).toEqual(notes(alto.score.parts[1], 2));

    // The form is written independently of movement. Clear it to return to the linear track-editing profile.
    await window.change(window.shortcuts.undo);
    await openActions(window);
    const { page: moved } = await submit(window, () => button(window, "Move up").press("Space"));
    expect(moved.score.parts.map(({ part }) => part)).toEqual(mixed.score.parts.map(({ part }) => part).reverse());
    expect(await rowNames(window)).toEqual(["Bass 1", "Guitar 2"]);
    const { body: lastSave } = await save();
    if (lastSave.kind !== "saved") throw new Error("Missing second Save.");
    expect(lastSave.project.id).toBe(firstSave.project.id);
    expect(lastSave.project.dirty).toBe(false);
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await answer<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    expect(window.complaints).toEqual([]);
    await window.page.close();

    window = await desk.open({ width: 1440, height: 980 });
    await button(window, /^Project library, Unsaved score/).click();
    const { body: reopened } = await answer<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${lastSave.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing fresh Open.");
    expect(reopened.page.score.session).not.toBe(moved.score.session);
    expect(reopened.page.score.parts[0]?.instrument).toEqual(expectedBass);
    expect(reopened.page.score.parts[0]?.staves[0]?.bars[1]?.clef).toBe("alto");
    expect(notes(reopened.page.score.parts[0], 2)).toMatchObject([{ midi: 28, stop: { string: 4, fret: 0 } }]);
    expect(notes(reopened.page.score.parts[1], 2)).toMatchObject([{ midi: 40, stop: { string: 6, fret: 0 } }]);
    expect(await currentTab(window).getAttribute("title")).toBe(`Project ${lastSave.project.id}`);
    expect(await rowNames(window)).toEqual(["Bass 1", "Guitar 2"]);
    await expectBassLabel(window, "Bass 1");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("rechecks an interrupted Bass Add with the same operation and correct four-string landing", async () => {
  const window = await desk.open({ width: 1440, height: 980 });
  try {
    let pass = false;
    const calls: Intent[] = [];
    const landed: Page[] = [];
    await window.page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (
        request.call === "submit" &&
        request.intent.action.do === "addGuitar" &&
        request.intent.action.preset === "bass4"
      ) {
        calls.push(request.intent);
        const response = await route.fetch();
        const { ok } = (await response.json()) as { ok: Submitted };
        landed.push(ok.page);
        if (pass) await route.fulfill({ response });
        else await route.fulfill({ status: 200, json: { ok: null } });
      } else if (request.call === "read" && !pass && calls.length > 0) {
        await route.fulfill({ status: 200, json: { ok: null } });
      } else {
        await route.continue();
      }
    });
    await add(window, "electricGuitar9");
    expect(await heading(window).innerText()).toBe("Electric 9 2");
    const check = button(window, "Check edit result");
    await sheet(window).focus();
    await window.press(...Array(9).fill("ArrowDown"));
    expect(await window.text()).toMatch(/string 9:/);
    await openActions(window);
    await preset(window).selectOption("bass4");
    await button(window, "Add bass").press("Space");
    await check.waitFor();
    expect(await heading(window).innerText()).toBe("Electric 9 2");
    expect(await opener(window).isDisabled()).toBe(true);
    expect(await button(window, "New score").isDisabled()).toBe(true);
    expect(await rowNames(window)).toEqual(["Guitar 1", "Electric 9 2"]);
    const first = calls[0];
    if (!first) throw new Error("Missing the sent Add Bass action.");
    expect(first.action).toMatchObject({ do: "addGuitar", preset: "bass4" });
    pass = true;
    await check.press("Enter");
    await check.waitFor({ state: "detached" });
    await window.settle();
    expect(calls.length).toBeGreaterThan(1);
    expect(calls).toEqual(Array(calls.length).fill(first));
    expect(new Set(landed.map(({ lastOperation }) => lastOperation))).toEqual(new Set([first.operation]));
    expect(new Set(landed.map(({ score }) => score.revision)).size).toBe(1);
    expect(landed.at(-1)?.score.parts).toHaveLength(3);
    expect(await rowNames(window)).toEqual(["Guitar 1", "Electric 9 2", "Bass 3"]);
    await expectBassLabel(window, "Bass 3");
    expect(await window.text()).toMatch(/string [1-4]: empty$/);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
