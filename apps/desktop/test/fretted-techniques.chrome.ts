import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { NoteView } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type {
  Intent,
  Page,
  ProjectResult,
  RestoreVersionResult,
  SavedVersionComparison,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-fretted-techniques-"));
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

const techniques = {
  ghost: "Ghost note",
  naturalHarmonic: "Natural harmonic",
  artificialHarmonic: "Artificial harmonic",
  tremoloEighth: "Tremolo picking, eighths",
  tremoloSixteenth: "Tremolo picking, sixteenths",
  tremoloThirtySecond: "Tremolo picking, thirty-seconds",
} as const;

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const palette = (window: Window) => window.page.getByRole("group", { name: "Playing techniques", exact: true });
const tabs = (window: Window) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const score = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const fact = (window: Window, name: string) =>
  window.page.locator(".inspector-selection").getByText(name, { exact: true }).locator("..").locator("dd");
const ink = (window: Window, text: string) =>
  window.page.locator(".editable-score .drawing svg").getByText(text, { exact: true });

async function clickTabFret(window: Window, text: string) {
  const box = await ink(window, text).boundingBox();
  if (!box) throw new Error(`Missing fret ${text}.`);
  await window.click({ x: box.x + box.width / 2, y: box.y + box.height / 2 });
}

function tabFrame(window: Window, text: string) {
  return ink(window, text).evaluate((element) => {
    const caret = element.closest(".editable-score")?.querySelector(".marks .caret");
    if (!(element instanceof SVGTextElement) || !caret) throw new Error("Missing the drawn fret or TAB caret.");
    const label = element.getBoundingClientRect();
    const frame = caret.getBoundingClientRect();
    const border = getComputedStyle(caret);
    return {
      labelLeft: label.left,
      labelRight: label.right,
      row: (label.top + label.bottom) / 2,
      frameLeft: frame.left,
      frameRight: frame.right,
      insideLeft: frame.left + Number.parseFloat(border.borderLeftWidth),
      insideRight: frame.right - Number.parseFloat(border.borderRightWidth),
    };
  });
}

async function expectFretFramed(window: Window, text: string) {
  const bounds = await tabFrame(window, text);
  if (process.env.TOO_LOUD_FRETTED_CAPTURES) {
    process.stdout.write(`TAB frame ${text} ${JSON.stringify(bounds)}\n`);
  }
  expect(bounds.labelLeft - bounds.insideLeft, `Left clearance around ${text}`).toBeGreaterThan(0);
  expect(bounds.insideRight - bounds.labelRight, `Right clearance around ${text}`).toBeGreaterThan(0);
  return bounds;
}

function tones(page: Page, bar = 1, voice = 1): readonly NoteView[] {
  const number = page.score.measures.find(({ number }) => number === bar)?.measure;
  return (
    page.score.parts[0]?.staves[0]?.bars
      .find(({ measure }) => measure === number)
      ?.voices.find((lane) => lane.voice === voice)
      ?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? []
  );
}

function toneAt(page: Page, string: number, fret: number, voice = 1): NoteView {
  const note = tones(page, 1, voice).find(({ stop }) => stop?.string === string && stop.fret === fret);
  if (!note) throw new Error(`Missing string ${string}, fret ${fret} in voice ${voice}.`);
  return note;
}

async function reply<T>(window: Window, call: string, run: () => Promise<unknown>, action?: string) {
  const answering = window.page
    .waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const body = response.request().postDataJSON();
      return body?.call === call && (action === undefined || body.action === action);
    })
    .then(async (response) => ({
      result: (await response.json()) as { ok: T } | { error: { message: string } },
      request: response.request().postDataJSON(),
    }));
  const [{ result, request }] = await Promise.all([answering, run()]);
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return { result: result.ok, request };
}

function submitted(window: Window) {
  const intents: Intent[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit") intents.push(body.intent);
  });
  return intents;
}

async function chooseTechnique(
  window: Window,
  articulation: keyof typeof techniques,
  tone: NoteView,
  enabled: boolean,
  key?: "Space" | "Enter",
) {
  const control = button(window, techniques[articulation]);
  await expect.poll(() => control.isEnabled()).toBe(true);
  const { result, request } = await reply<Submitted>(window, "submit", () =>
    key ? control.press(key) : control.click(),
  );
  expect((request.intent as Intent).action).toEqual({
    do: "edit",
    edits: [{ do: "setArticulation", note: tone.note, articulation, enabled }],
  });
  expect(result.reply.result).toBe("done");
  expect(await window.hasFocus()).toBe(true);
  return result.page;
}

async function save(window: Window) {
  const { result } = await reply<ProjectResult>(
    window,
    "project",
    () => button(window, "Save project").click(),
    "save",
  );
  if (result.kind !== "saved") throw new Error("Missing explicit Save.");
  return result;
}

async function screenshot(window: Window, file: string) {
  const directory = process.env.TOO_LOUD_FRETTED_CAPTURES;
  if (directory) await window.page.screenshot({ path: join(directory, file) });
}

test("a natural harmonic keeps one linked unison owner through edit, copy, saved comparison and reopen", async () => {
  let window = await desk.open({ width: 1440, height: 900 });
  try {
    await score(window).focus();
    await window.change("7");
    const { page: chord } = await window.change("ArrowDown", "1", "2", "Enter");
    const high = toneAt(chord, 1, 7);
    const sibling = toneAt(chord, 2, 12);
    expect(high.midi).toBe(71);
    expect(sibling.midi).toBe(71);
    const first = await save(window);

    await window.click((await window.frets()).find(({ text }) => text === "7"));
    const plain = await expectFretFramed(window, "7");
    const marked = await chooseTechnique(window, "naturalHarmonic", high, true);
    expect(toneAt(marked, 1, 7)).toEqual({ ...high, articulation: "naturalHarmonic", harmonic: { key: 83, touch: 7 } });
    expect(toneAt(marked, 2, 12)).toEqual(sibling);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await ink(window, "<7>").isVisible()).toBe(true);
    expect(await fact(window, "Written").innerText()).toBe("B5");
    expect(await fact(window, "Stopped pitch").innerText()).toBe("B4 (MIDI 71)");
    expect(await fact(window, "Preview pitch").innerText()).toBe("B5 (MIDI 83)");
    expect(await fact(window, "Touch fret").innerText()).toBe("7");
    expect(await fact(window, "Fingering").innerText()).toBe("String 1, fret 7");
    expect(await fact(window, "Technique").innerText()).toBe("Natural harmonic");
    expect(await window.page.locator("#technique-help").innerText()).toBe(
      "Clear Natural harmonic to switch techniques.",
    );
    expect(await button(window, "Ghost note").isDisabled()).toBe(true);
    expect(await button(window, "Slight tremolo-bar vibrato").isDisabled()).toBe(true);
    await screenshot(window, "natural-harmonic-linked.png");
    await expectFretFramed(window, "<7>");

    const refused = await window.change("6");
    expect(refused.reply.result).toBe("refused");
    expect(refused.page.score.revision).toBe(marked.score.revision);
    expect(tones(refused.page)).toEqual(tones(marked));
    expect(await window.hasFocus()).toBe(true);
    expect(await fact(window, "Fingering").innerText()).toBe("String 1, fret 7");

    await window.click((await window.frets()).find(({ text }) => text === "12"));
    const twoDigits = await expectFretFramed(window, "12");
    expect(twoDigits.frameRight - twoDigits.frameLeft).toBeCloseTo(plain.frameRight - plain.frameLeft, 2);
    expect(await button(window, "Natural harmonic").getAttribute("aria-pressed")).toBe("false");
    expect(await fact(window, "Fingering").innerText()).toBe("String 2, fret 12");
    await clickTabFret(window, "<7>");
    const [staff] = (await window.marks("selection")).sort((a, b) => a.y - b.y);
    await window.click(staff);
    expect(await fact(window, "Notation").innerText()).toMatch(/^Treble/u);
    const cleared = await chooseTechnique(window, "naturalHarmonic", high, false, "Space");
    expect(tones(cleared)).toEqual(tones(chord));
    expect(await fact(window, "Sounding").innerText()).toBe("B4");

    const { shortcuts } = window;
    expect(tones((await window.change(shortcuts.undo)).page)).toEqual(tones(marked));
    expect(tones((await window.change(shortcuts.redo)).page)).toEqual(tones(chord));
    await window.change(shortcuts.undo);
    const second = await save(window);
    expect(second.project.id).toBe(first.project.id);

    await button(window, "Select bar 1").click();
    await window.settle();
    for (const label of Object.values(techniques)) {
      expect(await button(window, label).isDisabled()).toBe(true);
      expect(await button(window, label).getAttribute("aria-pressed")).toBe("false");
    }
    await window.change(shortcuts.copyBars);
    const { page: pasted } = await window.change(shortcuts.pasteBefore);
    const copy = toneAt(pasted, 1, 7);
    expect(copy.note).not.toBe(high.note);
    expect(copy).toEqual({ ...toneAt(marked, 1, 7), note: copy.note });
    expect(tones(pasted, 2)).toEqual(tones(marked));
    await window.change(shortcuts.undo);

    const libraryToggle = button(window, /^Project library,/u);
    if ((await libraryToggle.getAttribute("aria-expanded")) !== "true") await libraryToggle.click();
    await reply<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    expect(window.complaints).toEqual([]);
    await window.page.close();
    window = await desk.open({ width: 1440, height: 900 });
    await button(window, "Project library, Unsaved score").click();
    const { result: reopened } = await reply<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${first.project.id}`).click(),
      "open",
    );
    if (reopened.kind !== "opened") throw new Error("Missing fresh reopen.");
    expect(reopened.page.score.session).not.toBe(marked.score.session);
    expect(reopened.page.canUndo).toBe(false);
    expect(toneAt(reopened.page, 1, 7)).toMatchObject({
      midi: 71,
      articulation: "naturalHarmonic",
      harmonic: { key: 83, touch: 7 },
    });
    expect(toneAt(reopened.page, 2, 12).articulation).toBeUndefined();
    await ink(window, "<7>").waitFor();

    const project = button(window, /^Project library,/u);
    if ((await project.getAttribute("aria-expanded")) !== "true") await project.click();
    await reply(window, "project", () => button(window, "Saved versions").click(), "listVersions");
    await window.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(first.version);
    await window.page.getByRole("combobox", { name: "After", exact: true }).selectOption(second.version);
    const { result: comparison } = await reply<SavedVersionComparison>(
      window,
      "project",
      () => button(window, "Compare Saves").click(),
      "compareVersions",
    );
    expect(comparison.notes).toMatchObject({
      added: 0,
      removed: 0,
      changed: 1,
      sample: [
        {
          before: { stop: { string: 1, fret: 7 }, midi: 71 },
          after: {
            stop: { string: 1, fret: 7 },
            midi: 71,
            articulation: "naturalHarmonic",
            harmonic: { key: 83, touch: 7 },
          },
        },
      ],
    });
    const details = window.page.getByRole("table", { name: "Notes detail" });
    const [before, after] = await details.getByRole("cell").all();
    expect(await before?.innerText()).not.toContain("Natural harmonic");
    expect(await after?.innerText()).toContain("Natural harmonic");
    expect(await after?.innerText()).toContain("Preview pitch B5 (MIDI 83)");
    expect(await after?.innerText()).toContain("Touch fret 7");
    expect(await details.getByText("Outside the displayed detail").count()).toBe(0);
    await screenshot(window, "natural-harmonic-saved-comparison.png");
    await button(window, "Restore Save 1…").click();
    const confirm = window.page.getByRole("dialog", { name: "Restore Save 1?" });
    const { result: restored } = await reply<RestoreVersionResult>(
      window,
      "project",
      () => confirm.getByRole("button", { name: "Restore Save", exact: true }).click(),
      "restoreVersion",
    );
    if (restored.kind !== "restored") throw new Error("Missing restored Save.");
    expect(toneAt(restored.page, 1, 7).articulation).toBeUndefined();
    expect(await ink(window, "<7>").count()).toBe(0);
    await score(window).focus();
    const { page: restoredUndo } = await window.change(window.shortcuts.undo);
    expect(tones(restoredUndo)).toEqual(tones(reopened.page));
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("compact technique controls retain keyboard order, distinguish rates and respect voice and tie ownership", async () => {
  const window = await desk.open({ width: 880, height: 820, scale: 1.5 });
  const { page } = window;
  try {
    await window.choose("electricGuitar9");
    await window.togglePane("Editing palette");
    await window.press(...Array(8).fill("ArrowDown"));
    const { page: entered } = await window.change("2", "4");
    const low = toneAt(entered, 9, 24);
    expect(low.midi).toBe(49);
    expect(await button(window, "Harmonic").count()).toBe(0);
    expect(await button(window, "Downstroke").isDisabled()).toBe(true);
    expect(await button(window, "Artificial harmonic").isDisabled()).toBe(true);
    expect(
      await palette(window).evaluate((group) =>
        Array.from(group.querySelectorAll("button")).every(
          (control) => control.clientWidth >= 22 && control.clientWidth >= control.scrollWidth,
        ),
      ),
    ).toBe(true);

    const ghost = button(window, "Ghost note");
    await expect.poll(() => ghost.isEnabled()).toBe(true);
    await ghost.focus();
    const keyboardOrder = [
      "Ghost note",
      "Natural harmonic",
      "Tremolo picking, eighths",
      "Tremolo picking, sixteenths",
      "Tremolo picking, thirty-seconds",
    ];
    for (const label of keyboardOrder.slice(1)) {
      await page.keyboard.press("Tab");
      expect(await button(window, label).evaluate((control) => control === document.activeElement)).toBe(true);
    }
    for (const label of keyboardOrder.slice(0, -1).reverse()) {
      await page.keyboard.press("Shift+Tab");
      expect(await button(window, label).evaluate((control) => control === document.activeElement)).toBe(true);
    }
    const natural = await chooseTechnique(window, "naturalHarmonic", low, true, "Space");
    expect(toneAt(natural, 9, 24)).toMatchObject({ note: low.note, harmonic: { key: 49, touch: 24 } });
    expect(await ink(window, "<24>").isVisible()).toBe(true);
    await chooseTechnique(window, "naturalHarmonic", low, false);
    for (const rate of ["tremoloEighth", "tremoloSixteenth", "tremoloThirtySecond"] as const) {
      const picked = await chooseTechnique(window, rate, low, true);
      expect(toneAt(picked, 9, 24)).toEqual({ ...low, articulation: rate });
      expect(await button(window, techniques[rate]).getAttribute("aria-pressed")).toBe("true");
      if (rate === "tremoloEighth") {
        const { result: short } = await reply<Submitted>(window, "submit", () => button(window, "Eighth").click());
        expect(short.reply.result).toBe("refused");
        expect(short.page.score.revision).toBe(picked.score.revision);
        expect(toneAt(short.page, 9, 24)).toEqual(toneAt(picked, 9, 24));
      }
      await chooseTechnique(window, rate, low, false);
    }

    await window.press("ArrowRight");
    await window.change("2", "4");
    await window.press("ArrowLeft");
    const ghosted = await chooseTechnique(window, "ghost", low, true);
    expect(toneAt(ghosted, 9, 24)).toEqual({ ...low, articulation: "ghost" });
    expect(await ink(window, "(24)").isVisible()).toBe(true);
    expect(await button(window, "Tie").isDisabled()).toBe(true);
    const writes = submitted(window);
    await window.press("t");
    expect(writes).toEqual([]);
    await window.press("Shift+ArrowRight");
    for (const label of Object.values(techniques)) {
      expect(await button(window, label).isDisabled()).toBe(true);
      expect(await button(window, label).getAttribute("aria-pressed")).toBe("false");
    }
    expect(await window.page.locator("#technique-help").innerText()).toBe(
      "Select individual tones to change these playing techniques.",
    );
    expect(writes).toEqual([]);
    await window.press("Escape");
    await clickTabFret(window, "(24)");
    await chooseTechnique(window, "ghost", low, false);
    await expect.poll(() => button(window, "Tie").isEnabled()).toBe(true);
    const tied = await window.change("t");
    expect(toneAt(tied.page, 9, 24).tieTo).toBeDefined();
    expect(await ghost.isDisabled()).toBe(true);
    await window.press("ArrowRight");
    expect(await ghost.isDisabled()).toBe(true);
    await window.press("ArrowLeft");
    await window.change("t");

    await reply<Submitted>(window, "submit", () => button(window, "Voice 4").click());
    await expect.poll(() => button(window, "Voice 4").getAttribute("aria-current")).toBe("true");
    await window.press(...Array(8).fill("ArrowUp"), ...Array(7).fill("ArrowDown"));
    const { page: upper } = await window.change("3");
    const voiceFour = toneAt(upper, 8, 3, 4);
    const artificial = await chooseTechnique(window, "artificialHarmonic", voiceFour, true);
    expect(toneAt(artificial, 8, 3, 4)).toMatchObject({
      note: voiceFour.note,
      articulation: "artificialHarmonic",
      harmonic: { key: 45, touch: 15 },
    });
    expect(await ink(window, "3<15>").isVisible()).toBe(true);
    expect(toneAt(artificial, 9, 24).articulation).toBeUndefined();
    await button(window, "Voice 1").click();
    await expect.poll(() => button(window, "Voice 1").getAttribute("aria-current")).toBe("true");
    expect(await button(window, "Artificial harmonic").getAttribute("aria-pressed")).toBe("false");
    await button(window, "Voice 4").click();
    await expect.poll(() => button(window, "Voice 4").getAttribute("aria-current")).toBe("true");
    await clickTabFret(window, "3<15>");
    await expect.poll(() => button(window, "Artificial harmonic").isEnabled()).toBe(true);
    expect(await button(window, "Artificial harmonic").getAttribute("aria-pressed")).toBe("true");
    await screenshot(window, "artificial-harmonic-compact.png");
    const isolated = await expectFretFramed(window, "3<15>");
    const lower = await ink(window, "24").first().boundingBox();
    if (!lower) throw new Error("Missing the ordinary fret on string 9.");
    expect(lower.y + lower.height / 2).toBeGreaterThan(isolated.row);
    const clear = await chooseTechnique(window, "artificialHarmonic", voiceFour, false);
    expect(toneAt(clear, 8, 3, 4)).toEqual(voiceFour);

    await chooseTechnique(window, "artificialHarmonic", voiceFour, true);
    const { page: adjacent } = await window.change("ArrowRight", "8");
    const neighbor = toneAt(adjacent, 8, 8, 4);
    expect(neighbor.note).not.toBe(voiceFour.note);
    expect(neighbor.articulation).toBeUndefined();
    const ordinary = await expectFretFramed(window, "8");
    await clickTabFret(window, "3<15>");
    const withNeighbor = await expectFretFramed(window, "3<15>");
    expect(ordinary.row).toBeCloseTo(withNeighbor.row, 1);
    expect(ordinary.frameLeft).toBeGreaterThan(withNeighbor.labelRight);
    expect(withNeighbor.frameRight).toBeLessThan(ordinary.labelLeft);
    await screenshot(window, "artificial-harmonic-adjacent.png");
    const refretted = await window.change("4");
    expect(refretted.reply.result).toBe("done");
    expect(toneAt(refretted.page, 8, 4, 4)).toMatchObject({
      note: voiceFour.note,
      articulation: "artificialHarmonic",
      harmonic: { key: 46, touch: 16 },
    });
    expect(toneAt(refretted.page, 8, 8, 4)).toEqual(neighbor);
    await expectFretFramed(window, "4<16>");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a held palette key expires across tabs and a crossed receipt waits for the authoritative read", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  let release = () => {};
  const acknowledgement = new Promise<void>((ready) => {
    release = ready;
  });
  let fetched = () => {};
  const upstreamAnswer = new Promise<void>((ready) => {
    fetched = ready;
  });
  let releaseRead = () => {};
  const readGate = new Promise<void>((ready) => {
    releaseRead = ready;
  });
  let sawRead = () => {};
  const checking = new Promise<void>((ready) => {
    sawRead = ready;
  });
  let sentCrossedReceipt = false;
  try {
    await score(window).focus();
    const { page: original } = await window.change("6");
    expect(await button(window, "Natural harmonic").isDisabled()).toBe(true);
    await window.press(window.shortcuts.staff);
    const { page: entered } = await window.change("Shift+ArrowUp");
    const note = toneAt(entered, 1, 7);
    expect(note.note).toBe(toneAt(original, 1, 6).note);
    await window.choose("piano");
    const guitar = tabs(window).getByRole("tab", { name: "Guitar", exact: true });
    const piano = tabs(window).getByRole("tab", { name: "Piano", exact: true });
    await guitar.click();
    const ghost = button(window, "Ghost note");
    await expect.poll(() => ghost.isEnabled()).toBe(true);
    const writes = submitted(window);

    await ghost.focus();
    await page.keyboard.down("Space");
    await piano.click();
    await expect.poll(() => piano.getAttribute("aria-selected")).toBe("true");
    await guitar.click();
    await expect.poll(() => guitar.getAttribute("aria-selected")).toBe("true");
    await page.keyboard.up("Space");
    await window.settle();
    expect(writes).toEqual([]);
    await expect.poll(() => ghost.isEnabled()).toBe(true);
    expect(await ghost.getAttribute("aria-pressed")).toBe("false");

    await page.route(/\/session$/u, async (route) => {
      const body = route.request().postDataJSON();
      if (sentCrossedReceipt && body?.call === "read") {
        sawRead();
        await readGate;
      }
      if (body?.call !== "submit") {
        if (!page.isClosed()) await route.continue();
        return;
      }
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Submitted };
      fetched();
      await acknowledgement;
      if (!page.isClosed()) {
        sentCrossedReceipt = true;
        const reply = { ...ok.reply, operation: "1234567890abcdef1234567890abcdef" };
        await route.fulfill({ response, json: { ok: { ...ok, reply } } });
      }
    });
    await ghost.press("Enter");
    await upstreamAnswer;
    await piano.click({ force: true });
    expect(await guitar.getAttribute("aria-selected")).toBe("true");
    expect(await ghost.isDisabled()).toBe(true);
    await page.keyboard.press("Control+Tab");
    expect(await guitar.getAttribute("aria-selected")).toBe("true");
    expect(writes).toHaveLength(1);
    expect(writes[0]).toMatchObject({
      session: entered.score.session,
      expected: entered.score.revision,
      action: { do: "edit", edits: [{ do: "setArticulation", articulation: "ghost", note: note.note, enabled: true }] },
    });
    release();
    await checking;
    expect(await ghost.getAttribute("aria-pressed")).toBe("false");
    expect(await ghost.isDisabled()).toBe(true);
    expect(await ink(window, "(7)").count()).toBe(0);
    expect(await guitar.getAttribute("aria-selected")).toBe("true");
    expect(writes).toHaveLength(1);
    releaseRead();
    await window.settle();
    await expect.poll(() => ghost.getAttribute("aria-pressed")).toBe("true");
    expect(await ink(window, "(7)").isVisible()).toBe(true);
    expect(writes).toHaveLength(1);
    await piano.click();
    await expect.poll(() => piano.getAttribute("aria-selected")).toBe("true");
    expect(await ghost.isDisabled()).toBe(true);
    await guitar.click();
    await expect.poll(() => ghost.getAttribute("aria-pressed")).toBe("true");
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    releaseRead();
    await page.close();
  }
});

function signal() {
  let release = () => {};
  const wait = new Promise<void>((ready) => {
    release = ready;
  });
  return { wait, release };
}

test.each([
  "keyboard",
  "pointer",
  "later Tab",
  "later pointer",
  "recovered refusal",
  "recovered later Tab",
  "recovered success",
] as const)("a checked technique result respects %s focus ownership", async (mode) => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  const arrived = signal();
  const release = signal();
  const readingAgain = signal();
  const releaseRead = signal();
  const recover = mode.startsWith("recovered");
  const succeeds = mode === "recovered success";
  let delivery: Submitted | undefined;
  let delivered = false;
  let reads = 0;
  try {
    await score(window).focus();
    const { page: before } = await window.change("3");
    const note = toneAt(before, 1, 3);
    const guitar = tabs(window).getByRole("tab", { name: "Guitar", exact: true });
    if (recover) {
      await window.choose("piano");
      await guitar.click();
      await window.settle();
    }
    const writes = submitted(window);
    const ghost = button(window, "Ghost note");
    const origin = await ghost.elementHandle();
    if (!origin) throw new Error("Missing the Ghost note control.");
    await expect.poll(() => ghost.isEnabled()).toBe(true);

    await page.route(/\/session$/u, async (route) => {
      const body = route.request().postDataJSON();
      if (recover && delivered && body.call === "read") {
        reads += 1;
        if (reads === 1) {
          await route.fulfill({ json: { error: { reason: "unavailable", message: "Read unavailable." } } });
          return;
        }
        readingAgain.release();
        await releaseRead.wait;
      }
      const intent = body.intent as Intent;
      const edit = intent?.action.do === "edit" ? intent.action.edits[0] : undefined;
      if (body.call !== "submit" || edit?.do !== "setArticulation" || edit.articulation !== "ghost") {
        if (!page.isClosed()) await route.continue();
        return;
      }
      // The refusal cases ask Rust for an unsupported natural touch in place of the Ghost request.
      const substitute: Intent = {
        ...intent,
        operation: randomUUID().replaceAll("-", ""),
        action: { do: "edit", edits: [{ ...edit, articulation: "naturalHarmonic" }] },
      };
      const response = succeeds
        ? await route.fetch()
        : await route.fetch({ postData: { ...body, intent: substitute } });
      delivery = ((await response.json()) as { ok: Submitted }).ok;
      arrived.release();
      await release.wait;
      if (!page.isClosed()) {
        delivered = true;
        await route.fulfill({ response });
      }
    });

    await ghost.focus();
    expect(await origin.evaluate((control) => control === document.activeElement)).toBe(true);
    if (mode === "pointer") await ghost.click();
    else await page.keyboard.press("Enter");
    await arrived.wait;
    if (!delivery) throw new Error("Missing the Host response.");
    const refusalMessage = delivery.reply.result === "refused" ? delivery.reply.refusal.message : undefined;
    if (succeeds) {
      expect(delivery.reply.result).toBe("done");
      expect(delivery.page.score.revision).not.toBe(before.score.revision);
      expect(toneAt(delivery.page, 1, 3)).toEqual({ ...note, articulation: "ghost" });
    } else {
      expect(refusalMessage).toBeTruthy();
      expect(delivery.page.score.revision).toBe(before.score.revision);
      expect(toneAt(delivery.page, 1, 3)).toEqual(note);
    }
    expect(writes).toHaveLength(1);
    expect(writes[0]?.action).toEqual({
      do: "edit",
      edits: [{ do: "setArticulation", articulation: "ghost", note: note.note, enabled: true }],
    });
    await expect.poll(() => ghost.isDisabled()).toBe(true);
    expect(await window.hasFocus()).toBe(true);

    const track = page.getByRole("tab", { name: "Track", exact: true });
    if (mode === "later Tab") {
      await page.keyboard.press("Tab");
      expect(await track.evaluate((control) => control === document.activeElement)).toBe(true);
    } else if (mode === "later pointer") {
      const [blank] = await window.blankPoints("header.bar");
      if (!blank) throw new Error("Missing a blank point in the toolbar.");
      await page.mouse.click(blank.x, blank.y);
      expect(await window.hasFocus()).toBe(true);
    }

    if (recover) {
      release.release();
      await expect.poll(() => window.message()).toContain("Press Enter to check and retry, or Escape to check");
      expect(reads).toBe(1);
      expect(await window.hasFocus()).toBe(true);
      expect(await ghost.isDisabled()).toBe(true);
      expect(await ink(window, "(3)").count()).toBe(0);
      await page.keyboard.press("Control+Tab");
      expect(await guitar.getAttribute("aria-selected")).toBe("true");
      expect(await window.hasFocus()).toBe(true);
    }
    const { result: checked } = await reply<Page>(window, "read", async () => {
      if (!recover) {
        release.release();
        return;
      }
      await page.keyboard.press("Escape");
      await readingAgain.wait;
      expect(await ghost.isDisabled()).toBe(true);
      if (mode === "recovered later Tab") {
        await page.keyboard.press("Tab");
        expect(await track.evaluate((control) => control === document.activeElement)).toBe(true);
      }
      releaseRead.release();
    });
    expect(checked.score.revision).toBe(delivery.page.score.revision);
    expect(toneAt(checked, 1, 3)).toEqual(succeeds ? { ...note, articulation: "ghost" } : note);
    expect(writes).toHaveLength(1);
    await expect.poll(() => ghost.isEnabled()).toBe(true);
    expect(await ghost.getAttribute("aria-pressed")).toBe(String(succeeds));
    expect(await ink(window, "(3)").count()).toBe(succeeds ? 1 : 0);
    if (refusalMessage) await expect.poll(() => window.message()).toContain(refusalMessage);
    if (recover) expect(reads).toBe(2);

    if (mode === "keyboard" || mode === "recovered refusal") {
      await expect.poll(() => origin.evaluate((control) => control === document.activeElement)).toBe(true);
    }
    if (mode === "keyboard") {
      await page.unroute(/\/session$/u);
      const marked = await chooseTechnique(window, "ghost", note, true, "Space");
      expect(toneAt(marked, 1, 3)).toMatchObject({ note: note.note, articulation: "ghost" });
      expect(writes).toHaveLength(2);
    } else if (mode === "later Tab" || mode === "recovered later Tab") {
      expect(await track.evaluate((control) => control === document.activeElement)).toBe(true);
    } else if (mode !== "recovered refusal") {
      expect(await window.hasFocus()).toBe(true);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    release.release();
    releaseRead.release();
    await page.close();
  }
});
