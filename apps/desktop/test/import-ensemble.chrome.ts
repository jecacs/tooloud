import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { crc32 } from "node:zlib";
import type { Response } from "playwright-core";
import { expect, test } from "vitest";
import type { Preview, PreviewHold } from "../src/playback/player.ts";
import type { ImportAccepted, ImportStatus, Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { type Window as BrowserWindow, Desk, type Point } from "./chrome.ts";

const viewport = { width: 1440, height: 1000 };
const button = (window: BrowserWindow, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const review = (window: BrowserWindow) => window.page.getByRole("region", { name: "Review score import" });
const approve = (window: BrowserWindow) =>
  review(window).getByRole("button", { name: "Open imported score", exact: true });
const tabs = (window: BrowserWindow) => window.page.getByRole("tablist", { name: "Open scores", exact: true });
const activeTab = (window: BrowserWindow) =>
  tabs(window).getByRole("tab", { selected: true }).getAttribute("data-document");
const voice = (window: BrowserWindow, number: number) => button(window, `Voice ${number}`);
const trackMap = (window: BrowserWindow) => window.page.getByRole("navigation", { name: "Score bar map", exact: true });
const evidence = process.env.TOO_LOUD_IMPORT_EVIDENCE;

function from(window: BrowserWindow, endpoint: string, call: string, action?: string) {
  return window.page.waitForResponse((response) => {
    if (new URL(response.url()).pathname !== endpoint) return false;
    const request = response.request().postDataJSON();
    return request?.call === call && (action === undefined || request.action === action);
  });
}

async function answer<T>(response: Response): Promise<T> {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

async function project(window: BrowserWindow, action: string, activate: () => Promise<unknown>) {
  const [response] = await Promise.all([from(window, "/session", "project", action), activate()]);
  const result = await answer<ProjectResult>(response);
  await window.settle();
  return result;
}

async function history(window: BrowserWindow, name: "Undo" | "Redo") {
  const [response] = await Promise.all([from(window, "/session", "submit"), button(window, name).click()]);
  const result = await answer<Submitted>(response);
  await window.settle();
  return result.page;
}

async function inspect(window: BrowserWindow, name: string, buffer: Buffer) {
  const panel = review(window);
  const reportReply = window.page.waitForResponse(async (response) => {
    if (new URL(response.url()).pathname !== "/session/import") return false;
    if (response.request().postDataJSON()?.call !== "importStatus") return false;
    const { ok } = (await response.json()) as { ok?: ImportStatus };
    return ok?.state === "review" && ok.report.source.displayName === name;
  });
  const choose = async () => {
    const [chooser] = await Promise.all([
      window.page.waitForEvent("filechooser"),
      button(window, "Import score…").click(),
    ]);
    await chooser.setFiles({ name, mimeType: "application/zip", buffer });
    await panel.getByText(name, { exact: true }).waitFor();
  };
  const [response] = await Promise.all([reportReply, choose()]);
  const result = await answer<ImportStatus>(response);
  if (result.state !== "review") throw new Error("Missing import review.");
  const { token } = response.request().postDataJSON() as { token: string };
  return { report: result.report, token };
}

async function decline(window: BrowserWindow, token: string) {
  const [response] = await Promise.all([
    from(window, "/session/import", "importCancel"),
    review(window).getByRole("button", { name: "Decline", exact: true }).click(),
  ]);
  expect(response.request().postDataJSON()).toEqual({ call: "importCancel", token });
  expect(await answer<null>(response)).toBeNull();
  await review(window).waitFor({ state: "hidden" });
  await window.settle();
}

/** Shorten only the last lane of the second guitar in the stored GPIF entry. */
function shortLane(original: Buffer): Buffer {
  const zip = Buffer.from(original);
  const name = "Content/score.gpif";
  const local = zip.indexOf(name) - 30;
  const central = zip.lastIndexOf(name) - 46;
  expect(zip.readUInt32LE(local)).toBe(0x04034b50);
  expect(zip.readUInt16LE(local + 8)).toBe(0); // stored
  expect(zip.readUInt32LE(central)).toBe(0x02014b50);
  const start = local + 30 + zip.readUInt16LE(local + 26) + zip.readUInt16LE(local + 28);
  const score = zip.subarray(start, start + zip.readUInt32LE(local + 18));
  const before = '<Voice id="7"><Beats>2 3 4 4 4</Beats></Voice>';
  const at = score.indexOf(before);
  expect(at).toBeGreaterThanOrEqual(0);
  score.write(before.replace("2 3 4 4 4", "2 3 4 4  "), at);
  zip.writeUInt32LE(crc32(score), local + 14);
  zip.writeUInt32LE(crc32(score), central + 16);
  return zip;
}

function bar(page: Page, track: number, number: number) {
  const result = page.score.parts[track - 1]?.staves[0]?.bars[number - 1];
  if (!result) throw new Error(`Missing guitar ${track}, bar ${number}.`);
  return result;
}

function written(page: Page) {
  return page.score.parts.flatMap(({ staves }, track) =>
    staves.flatMap(({ bars }) =>
      bars.flatMap(({ voices }, measure) =>
        voices.flatMap(({ voice, cells }) =>
          cells.map((cell) => {
            if (cell.kind === "space") throw new Error("The imported bar has unwritten time.");
            const place = { track: track + 1, bar: measure + 1, voice, onset: cell.onset, value: cell.value };
            return {
              ...place,
              event: cell.event,
              tone:
                cell.kind === "notes"
                  ? cell.notes.map(({ note, midi, written, sounding, stop }) => ({
                      note,
                      midi,
                      written,
                      sounding,
                      stop,
                    }))
                  : [],
            };
          }),
        ),
      ),
    ),
  );
}

function assertLayout(page: Page, chords = false) {
  expect(page.score.parts.map(({ staves }) => staves.length)).toEqual([1, 1]);
  expect(page.score.measures.map(({ number, meter }) => [number, meter])).toEqual([
    [1, { beats: 4, unit: 4 }],
    [2, { beats: 4, unit: 4 }],
  ]);
  expect(page.constantQuarterTempo).toBe("120");
  for (const number of [1, 2]) {
    const single = bar(page, 1, number);
    const paired = bar(page, 2, number);
    expect(single.voices.map(({ voice, cells }) => [voice, cells.length])).toEqual([[1, 8]]);
    expect(paired.voices.map(({ voice, cells }) => [voice, cells.length])).toEqual([
      [1, 8],
      [2, 5],
    ]);
    const rests = paired.voices[1]?.cells.filter(({ kind }) => kind === "rest");
    expect(rests).toEqual([
      { kind: "rest", event: expect.any(String), onset: "0", value: { base: "eighth", dots: 1, tuplet: null } },
    ]);
    expect(single.dynamics?.map(({ level, voice }) => [level, voice])).toEqual(Array(8).fill(["mf", null]));
    expect(paired.dynamics).toHaveLength(13);
    expect(paired.dynamics?.filter(({ voice }) => voice === 2)).toEqual(
      ["0", "3/4", "1", "2", "3"].map((onset) => ({ level: "mf", onset, voice: 2 })),
    );
    expect(paired.dynamics?.filter(({ voice, level }) => voice === 1 && level === "mf")).toHaveLength(8);
  }
  const events = written(page);
  expect(new Set(events.map(({ event }) => event)).size).toBe(42);
  expect(new Set(events.flatMap(({ tone }) => tone.map(({ note }) => note))).size).toBe(chords ? 46 : 40);
}

function openingNote(page: Page, voice: 1 | 2, number = 1) {
  const cell = bar(page, 2, number).voices[voice - 1]?.cells[voice === 1 ? 0 : 1];
  if (cell?.kind !== "notes" || !cell.notes[0])
    throw new Error(`Missing guitar 2, bar ${number}, voice ${voice} note.`);
  expect(cell.notes).toHaveLength(1);
  return { event: cell.event, onset: cell.onset, ...cell.notes[0] };
}

function assertRefret(before: Page, after: Page, voice: 1 | 2, midi: number, fret: number) {
  const original = openingNote(before, voice);
  expect(openingNote(after, voice)).toMatchObject({
    event: original.event,
    onset: original.onset,
    note: original.note,
    midi,
    stop: { string: voice, fret },
  });
  const otherEvents = (page: Page) => written(page).filter(({ event }) => event !== original.event);
  expect(otherEvents(after)).toEqual(otherEvents(before));
}

async function selectTrackTwo(window: BrowserWindow) {
  await trackMap(window).getByRole("button", { name: "Select track 2", exact: true }).click();
  await window.settle();
}

async function selectVoiceTwo(window: BrowserWindow) {
  expect(await voice(window, 2).textContent()).toBe("2");
  await voice(window, 2).press("Space");
  await window.goTo(1);
  expect(await voice(window, 2).getAttribute("aria-current")).toBe("true");
}

function near(a: Point, b: Point) {
  return Math.abs(a.x - b.x) < 3 && Math.abs(a.y - b.y) < 5;
}

const rests = (window: BrowserWindow) =>
  window.page.locator(".editable-score .drawing svg text").filter({ hasText: /^\uE4E6$/ });

async function firstRest(window: BrowserWindow) {
  const box = await rests(window).first().boundingBox();
  if (!box) throw new Error("Missing the first written rest.");
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

async function linkedAttack(window: BrowserWindow, fret: number, writtenPitch: RegExp, soundingPitch: RegExp) {
  const heads = await window.heads();
  const frets = await window.frets();
  const rest = await firstRest(window);
  const onColumn = (x: number) => (point: Point) => Math.abs(point.x - x) < 3;
  const [stringOne] = frets.filter(onColumn(rest.x));
  if (!stringOne) throw new Error("Missing the Voice 1 fret above the target string.");
  // The first fret on the lower string after the rest has one head on its column.
  const headOn = (x: number) => heads.filter(onColumn(x));
  const fretInk = frets
    .filter(({ text, x, y }) => text === String(fret) && y > stringOne.y + 3 && x > rest.x && headOn(x).length === 1)
    .sort((a, b) => a.y - b.y || a.x - b.x)[0];
  const headInk = fretInk && headOn(fretInk.x)[0];
  if (!fretInk || !headInk) throw new Error("Missing the linked guitar 2 attack.");
  expect(fretInk.y - headInk.y).toBeGreaterThan(20);
  for (const [ink, view] of [
    [headInk, "at"],
    [fretInk, "string 2"],
  ] as const) {
    await window.click(ink);
    const caret = await window.text();
    expect(caret).toMatch(new RegExp(`^Bar 1, beat 1 3/4, ${view}`));
    expect(caret).toMatch(writtenPitch);
    expect(caret).toMatch(soundingPitch);
    expect(caret).toContain(`string 2 fret ${fret}, sixteenth`);
    expect(await voice(window, 2).getAttribute("aria-current")).toBe("true");
    const selection = await window.marks("selection");
    expect(selection).toHaveLength(2);
    expect(selection.some((point) => near(point, headInk))).toBe(true);
    expect(selection.some((point) => near(point, fretInk))).toBe(true);
  }
  return { headInk, fretInk };
}

declare global {
  interface Window {
    renderEnsembleOpening: () => Promise<number[]>;
  }
}

/** Use Chromium's actual Web Audio graph, with a short offline destination and no physical output. */
async function offlineOutput(window: BrowserWindow) {
  await window.page.evaluate(() => {
    let active: OfflineAudioContext | undefined;
    class Output {
      readonly sampleRate = 48_000;
      readonly currentTime = 0;
      readonly context = new OfflineAudioContext(2, 4800, this.sampleRate);
      readonly destination = this.context.destination;
      readonly createGain = this.context.createGain.bind(this.context);
      readonly createChannelMerger = this.context.createChannelMerger.bind(this.context);
      readonly createOscillator = this.context.createOscillator.bind(this.context);
      state = "suspended";

      constructor() {
        active = this.context;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
      }
    }

    Object.defineProperty(globalThis, "AudioContext", { value: Output });
    globalThis.window.renderEnsembleOpening = async () => {
      if (!active) throw new Error("No preview output to render.");
      const buffer = await active.startRendering();
      return [0, 1].map((channel) =>
        buffer.getChannelData(channel).reduce((max, value) => Math.max(max, Math.abs(value)), 0),
      );
    };
  });
}

async function play(window: BrowserWindow, score: Page, { unison = false, refretted = false, chords = false } = {}) {
  await window.settle();
  const [response] = await Promise.all([
    from(window, "/session", "preview"),
    button(window, "Play MIDI preview").click(),
  ]);
  const preview = await answer<Preview>(response);
  expect(preview).toMatchObject({ session: score.score.session, revision: score.score.revision, rate: 48_000 });
  expect(preview.bars).toEqual([
    { number: 1, start: 0, end: 96_000 },
    { number: 2, start: 96_000, end: 192_000 },
  ]);
  expect(preview.holds).toHaveLength(chords ? 46 : 40);
  for (const [track, part] of score.score.parts.entries()) {
    const expected: PreviewHold[] = [];
    const hold = (start: number, end: number, key: number) => ({ part: part.part, key, velocity: 80, start, end });
    for (const start of [0, 96_000]) {
      const pitches = track === 0 ? [67, 66, 67, 66, 67, 66, 67, 66] : [66, 67, 66, 67, 66, 67, 66, 67];
      if (track === 1 && start === 0 && unison) pitches[0] = 67;
      expected.push(...pitches.map((key, eighth) => hold(start + eighth * 12_000, start + (eighth + 1) * 12_000, key)));
      if (track === 1) {
        expected.push(hold(start + 18_000, start + 24_000, !chords && refretted && start === 0 ? 63 : 62));
        expected.push(
          hold(start + 24_000, start + 48_000, chords && refretted && start === 0 ? 63 : 62),
          hold(start + 48_000, start + 72_000, 62),
          hold(start + 72_000, start + 96_000, 62),
        );
        if (chords) {
          for (const onset of [24_000, 48_000, 72_000]) {
            expected.push(hold(start + onset, start + onset + 24_000, 55));
          }
        }
      }
    }
    expect(preview.holds.filter((hold) => hold.part === part.part)).toEqual(expect.arrayContaining(expected));
    expect(preview.holds.filter((hold) => hold.part === part.part)).toHaveLength(expected.length);
  }
  const stop = button(window, "Stop MIDI preview");
  await stop.waitFor();
  const peaks = unison ? await window.page.evaluate(() => globalThis.window.renderEnsembleOpening()) : [];
  await stop.click();
  await window.settle();
  return peaks;
}

async function checkUnison(window: BrowserWindow, initial: Page) {
  const opening = openingNote(initial, 1);
  expect(opening).toMatchObject({ onset: "0", midi: 66, stop: { string: 1, fret: 2 } });
  await window.goTo(1);
  const [caret] = await window.marks("caret");
  const fretInk = (await window.frets()).find(({ x, text }) => text === "2" && caret && Math.abs(x - caret.x) < 3);
  await window.click(fretInk);
  expect(await window.text()).toBe("Bar 1, beat 1, string 1: F♯5, sounds F♯4, string 1 fret 2, eighth");
  const { page: unison, reply } = await window.change("3", "Enter");
  expect(reply).toMatchObject({ result: "done", change: { kind: "edited" } });
  assertRefret(initial, unison, 1, 67, 3);
  const beforeMix = await window.text();
  const namespace = (track: number) => `track ${track} (Guitar ${track})`;
  const mixButton = (action: string, track: number) =>
    trackMap(window).getByRole("button", { name: `${action} ${namespace(track)}`, exact: true });
  const pan = (track: number) =>
    trackMap(window).getByRole("slider", { name: `Preview pan for ${namespace(track)}`, exact: true });
  await pan(1).press("Home");
  await pan(2).press("End");
  const both = await play(window, unison, { unison: true });
  await mixButton("Solo", 2).click();
  const right = await play(window, unison, { unison: true });
  await mixButton("Solo", 2).click();
  await mixButton("Mute", 2).click();
  const left = await play(window, unison, { unison: true });
  expect(both[0]).toBeGreaterThan(0.01);
  expect(both[1]).toBeGreaterThan(0.01);
  expect(right).toEqual([0, both[1]]);
  expect(left).toEqual([both[0], 0]);
  await mixButton("Mute", 2).click();
  for (const track of [1, 2]) {
    await mixButton("Reset preview pan for", track).click();
    expect(await pan(track).inputValue()).toBe("0");
  }
  expect(await window.text()).toBe(beforeMix);
  expect(await voice(window, 1).getAttribute("aria-current")).toBe("true");
  const restored = await history(window, "Undo");
  expect(written(restored)).toEqual(written(initial));
  expect([restored.canUndo, restored.canRedo]).toEqual([false, true]);
  await play(window, restored);
  return restored;
}

test.each([
  { name: "mixed.gp", label: "Guitar Pro 8 8.0.0", major: 8, version: "8.0.0" },
  { name: "mixed-gp7.gp", label: "Guitar Pro 7 7.2", major: 7, version: "7.2" },
])("reviews, plays, edits and reopens two guitars from $name", async ({ name, label, major, version }) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-import-ensemble-"));
  const previous = process.env.TOO_LOUD_PREVIEW_LIBRARY;
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  let desk: Desk | undefined;
  try {
    desk = await Desk.start();
    const window = await desk.open(viewport);
    await offlineOutput(window);
    const { page: prior } = await window.change("5");
    const priorCaret = await window.text();
    const tabCount = await tabs(window).getByRole("tab").count();
    const bytes = await readFile(new URL(`../../../tests/fixtures/import/ensemble/${name}`, import.meta.url));
    const first = await inspect(window, name, bytes);
    expect(first.report, await review(window).innerText()).toMatchObject({
      editable: true,
      fatal: 0,
      source: { format: `gp${major}`, version, displayName: name },
    });
    await review(window).getByText(label, { exact: true }).waitFor();
    expect(await approve(window).isEnabled()).toBe(true);
    expect(await activeTab(window)).toBe(prior.score.session);
    await decline(window, first.token);
    expect(await tabs(window).getByRole("tab").count()).toBe(tabCount);
    expect(await activeTab(window)).toBe(prior.score.session);
    expect(await window.text()).toBe(priorCaret);
    expect(await button(window, "Undo").isEnabled()).toBe(true);

    if (major === 8) {
      const bad = await inspect(window, "short-second-voice.gp", shortLane(bytes));
      expect(bad.report.editable).toBe(false);
      expect(bad.report.diagnostics.find(({ severity }) => severity === "fatal")).toMatchObject({
        code: "gpEmptyBeat",
        location: { part: 2, staff: 1, voice: 2, measure: 2 },
      });
      await review(window)
        .getByText(/Blocked.*part 2, staff 1, voice 2, measure 2/)
        .waitFor();
      expect(await approve(window).count()).toBe(0);
      await decline(window, bad.token);
      expect(await tabs(window).getByRole("tab").count()).toBe(tabCount);
      expect(await activeTab(window)).toBe(prior.score.session);
      expect(await window.text()).toBe(priorCaret);
    }
    const priorUndo = await history(window, "Undo");
    expect([priorUndo.canUndo, priorUndo.canRedo]).toEqual([false, true]);
    const priorRedo = await history(window, "Redo");
    expect(priorRedo.score.parts).toEqual(prior.score.parts);
    expect(await window.text()).toBe(priorCaret);

    const next = await inspect(window, name, bytes);
    expect(next.token).not.toBe(first.token);
    expect(next.report).toEqual(first.report);
    const [response] = await Promise.all([from(window, "/session/import", "importAccept"), approve(window).click()]);
    const { page: initial, receipt } = await answer<ImportAccepted>(response);
    if (!initial) throw new Error("Missing the approved score.");
    expect(receipt.token).toBe(next.token);
    await window.settle();
    expect(await activeTab(window)).toBe(initial.score.session);
    expect(await tabs(window).getByRole("tab").count()).toBe(tabCount + 1);
    expect([initial.canUndo, initial.canRedo]).toEqual([false, false]);
    assertLayout(initial);
    const source = openingNote(initial, 2);
    expect(source).toMatchObject({
      onset: "3/4",
      midi: 62,
      written: { step: "D", alteration: 0, octave: 5 },
      sounding: { step: "D", alteration: 0, octave: 4 },
      stop: { string: 2, fret: 3 },
    });
    expect(openingNote(initial, 2, 2).note).not.toBe(source.note);
    await play(window, initial);
    await selectTrackTwo(window);
    const original = await checkUnison(window, initial);
    await selectVoiceTwo(window);
    expect(await window.text()).toMatch(/^Bar 1, beat 1\b.*: dotted eighth rest$/);
    expect(await window.page.locator('.editable-score .marks[data-voice="2"] .caret').count()).toBe(1);
    expect(await rests(window).count()).toBe(2);
    const openingRest = await firstRest(window);
    const [caret] = await window.marks("caret");
    if (!caret) throw new Error("Missing the caret of the first written rest.");
    expect(Math.abs(openingRest.x - caret.x)).toBeLessThan(3);
    const dynamics = window.page.getByRole("list", { name: "Written dynamics in bar 1" });
    await dynamics.getByText("mf · Voice 2 · start of bar", { exact: true }).waitFor();

    const intents: Intent[] = [];
    window.page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") {
        intents.push(request.postDataJSON().intent);
      }
    });
    const { headInk } = await linkedAttack(window, 3, /D5/, /sounds D4/);
    await window.click(headInk);
    expect(intents).toEqual([]);
    const staffEdit = await window.change("Shift+ArrowUp");
    expect(intents.at(-1)?.action).toEqual({
      do: "edit",
      edits: [{ do: "changePitch", note: source.note, pitch: { step: "D", alteration: 1, octave: 5 }, string: null }],
    });
    assertRefret(original, staffEdit.page, 2, 63, 4);
    await play(window, staffEdit.page, { refretted: true });
    const staffUndo = await history(window, "Undo");
    expect(written(staffUndo)).toEqual(written(original));

    await linkedAttack(window, 3, /D5/, /sounds D4/);
    const tabEdit = await window.change("4");
    expect(intents.at(-1)?.action).toEqual({
      do: "edit",
      edits: [{ do: "changeFret", note: source.note, stop: { string: 2, fret: 4 } }],
    });
    assertRefret(original, tabEdit.page, 2, 63, 4);
    const raised = /(?:D♯|E♭)/;
    await linkedAttack(window, 4, new RegExp(`${raised.source}5`), new RegExp(`sounds ${raised.source}4`));
    await play(window, tabEdit.page, { refretted: true });
    const undone = await history(window, "Undo");
    expect([undone.canUndo, undone.canRedo]).toEqual([false, true]);
    expect(written(undone)).toEqual(written(original));
    const redone = await history(window, "Redo");
    expect([redone.canUndo, redone.canRedo]).toEqual([true, false]);
    expect(written(redone)).toEqual(written(tabEdit.page));
    if (evidence) await window.page.screenshot({ path: join(evidence, `ensemble-gp${major}-edited.png`) });

    const saved = await project(window, "save", () => button(window, "Save project").click());
    if (saved.kind !== "saved") throw new Error("Missing the saved ensemble.");
    expect(saved.project.dirty).toBe(false);
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    expect(await project(window, "closeProject", () => button(window, "Close project…").click())).toEqual({
      kind: "closed",
      session: initial.score.session,
    });
    expect(window.complaints).toEqual([]);
    await window.page.close();

    // Vite starts a separate Rust Host for each new page's client.
    const fresh = await desk.open(viewport);
    await offlineOutput(fresh);
    await button(fresh, /^Project library,/).click();
    const restored = await project(fresh, "open", () => button(fresh, `Open Project ${saved.project.id}`).click());
    if (restored.kind !== "opened") throw new Error("Missing the reopened ensemble.");
    expect(restored.page.score.session).not.toBe(initial.score.session);
    expect([restored.page.canUndo, restored.page.canRedo]).toEqual([false, false]);
    assertLayout(restored.page);
    const music = (page: Page) =>
      written(page).map(({ event: _, tone, ...place }) => ({
        ...place,
        tone: tone.map(({ note: _note, ...facts }) => facts),
      }));
    expect(music(restored.page)).toEqual(music(redone));
    await selectTrackTwo(fresh);
    await selectVoiceTwo(fresh);
    await linkedAttack(fresh, 4, new RegExp(`${raised.source}5`), new RegExp(`sounds ${raised.source}4`));
    await play(fresh, restored.page, { refretted: true });
    expect(fresh.complaints).toEqual([]);
  } finally {
    try {
      await desk?.end();
    } finally {
      if (previous === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
      else process.env.TOO_LOUD_PREVIEW_LIBRARY = previous;
      await rm(library, { recursive: true, force: true });
    }
  }
});

async function linkedChord(window: BrowserWindow, fret: number, raised = false) {
  const opening = await linkedAttack(window, 3, /D5/, /sounds D4/);
  const frets = await window.frets();
  const low = frets.find(
    ({ x, y, text }) =>
      text === "0" && x > opening.fretInk.x && y > opening.fretInk.y + 3 && y < opening.fretInk.y + 30,
  );
  if (!low) throw new Error("Missing the first chord's open third string.");
  const high = frets.find(
    ({ x, y, text }) => Math.abs(x - low.x) < 3 && Math.abs(y - opening.fretInk.y) < 3 && text === String(fret),
  );
  if (!high) throw new Error("Missing the first chord's second string.");
  const heads = (await window.heads()).filter(({ x }) => Math.abs(x - low.x) < 3).sort((a, b) => a.y - b.y);
  const [d, g] = heads.slice(-2);
  if (!d || !g) throw new Error("Missing the first chord's written pitches.");
  for (const [head, tab, pitch] of [
    [d, high, raised ? /(?:D♯|E♭)5, sounds (?:D♯|E♭)4, string 2 fret 4/ : /D5, sounds D4, string 2 fret 3/],
    [g, low, /G4, sounds G3, string 3 fret 0/],
  ] as const) {
    for (const ink of [head, tab]) {
      await window.click(ink);
      const caret = await window.text();
      expect(caret).toMatch(/^Bar 1, beat 2\b/);
      expect(caret).toMatch(pitch);
      expect(caret).toMatch(/quarter$/);
      expect(await voice(window, 2).getAttribute("aria-current")).toBe("true");
      const selection = await window.marks("selection");
      expect(selection).toHaveLength(2);
      expect(selection.some((point) => near(point, head))).toBe(true);
      expect(selection.some((point) => near(point, tab))).toBe(true);
    }
  }
  return high;
}

test.each([
  { name: "chords-gp7.gp", major: 7, version: "7.2" },
  { name: "chords.gp", major: 8, version: "8.0.0" },
])("edits one chord member through staff and TAB and reopens $name", async ({ name, major, version }) => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-import-chords-"));
  const previous = process.env.TOO_LOUD_PREVIEW_LIBRARY;
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  let desk: Desk | undefined;
  try {
    desk = await Desk.start();
    const window = await desk.open(viewport);
    await offlineOutput(window);
    const bytes = await readFile(new URL(`../../../tests/fixtures/import/ensemble/${name}`, import.meta.url));
    const { report, token } = await inspect(window, name, bytes);
    expect(report, await review(window).innerText()).toMatchObject({
      editable: true,
      fatal: 0,
      source: { format: `gp${major}`, version, displayName: name },
    });
    const [response] = await Promise.all([from(window, "/session/import", "importAccept"), approve(window).click()]);
    const { page: initial, receipt } = await answer<ImportAccepted>(response);
    if (!initial) throw new Error("Missing the approved chord score.");
    expect(receipt.token).toBe(token);
    await window.settle();
    assertLayout(initial, true);
    await play(window, initial, { chords: true });
    await selectTrackTwo(window);
    await selectVoiceTwo(window);
    const high = await linkedChord(window, 3);

    const writtenEvents = written(initial);
    const first = writtenEvents.find(
      ({ track, bar, voice, onset }) => track === 2 && bar === 1 && voice === 2 && onset === "1",
    );
    const target = first?.tone.find(({ stop }) => stop?.string === 2);
    if (!first || !target) throw new Error("Missing the approved D5.");
    expect(first.tone.map(({ midi, stop }) => [midi, stop]).sort((a, b) => Number(a[0]) - Number(b[0]))).toEqual([
      [55, { string: 3, fret: 0 }],
      [62, { string: 2, fret: 3 }],
    ]);
    await window.click(high);
    const [editResponse, edit] = await Promise.all([from(window, "/session", "submit"), window.change("4")]);
    expect(editResponse.request().postDataJSON().intent.action).toEqual({
      do: "edit",
      edits: [{ do: "changeFret", note: target.note, stop: { string: 2, fret: 4 } }],
    });
    expect(edit.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    const edited = written(edit.page);
    const unchanged = (events: typeof edited) =>
      events.map(({ tone, ...event }) => ({
        ...event,
        tone: tone.filter(({ note }) => note !== target.note),
      }));
    expect(unchanged(edited)).toEqual(unchanged(writtenEvents));
    expect(
      edited.find(({ event }) => event === first.event)?.tone.find(({ note }) => note === target.note),
    ).toMatchObject({
      midi: 63,
      stop: { string: 2, fret: 4 },
    });
    await linkedChord(window, 4, true);
    await play(window, edit.page, { chords: true, refretted: true });
    expect(written(await history(window, "Undo"))).toEqual(writtenEvents);
    const redone = await history(window, "Redo");
    expect(written(redone)).toEqual(edited);
    if (evidence) await window.page.screenshot({ path: join(evidence, `chords-gp${major}-edited.png`) });

    const saved = await project(window, "save", () => button(window, "Save project").click());
    if (saved.kind !== "saved") throw new Error("Missing the saved chord score.");
    expect(saved.project.dirty).toBe(false);
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    expect(await project(window, "closeProject", () => button(window, "Close project…").click())).toEqual({
      kind: "closed",
      session: initial.score.session,
    });
    expect(window.complaints).toEqual([]);
    await window.page.close();

    const fresh = await desk.open(viewport);
    await offlineOutput(fresh);
    await button(fresh, /^Project library,/).click();
    const restored = await project(fresh, "open", () => button(fresh, `Open Project ${saved.project.id}`).click());
    if (restored.kind !== "opened") throw new Error("Missing the reopened chord score.");
    expect(restored.page.score.session).not.toBe(initial.score.session);
    expect([restored.page.canUndo, restored.page.canRedo]).toEqual([false, false]);
    const music = (page: Page) =>
      written(page).map(({ event: _, tone, ...place }) => ({
        ...place,
        tone: tone.map(({ note: _note, ...facts }) => facts),
      }));
    expect(music(restored.page)).toEqual(music(redone));
    await selectTrackTwo(fresh);
    await selectVoiceTwo(fresh);
    await linkedChord(fresh, 4, true);
    await play(fresh, restored.page, { chords: true, refretted: true });
    expect(fresh.complaints).toEqual([]);
  } finally {
    try {
      await desk?.end();
    } finally {
      if (previous === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
      else process.env.TOO_LOUD_PREVIEW_LIBRARY = previous;
      await rm(library, { recursive: true, force: true });
    }
  }
});
