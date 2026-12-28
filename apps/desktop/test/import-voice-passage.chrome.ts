import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Cell, NoteView, View } from "@too-loud/notation-adapter";
import { type BrowserServer, chromium } from "playwright-core";
import { expect, test } from "vitest";
import type {
  ImportAccepted,
  ImportStatus,
  Intent,
  Page,
  PageRequest,
  Passage,
  PassageCaret,
  PassageRange,
  ProjectResult,
  Submitted,
} from "../src/session/protocol.ts";
import { type Ink, openWindow, type Window } from "./chrome.ts";
import { voicePassageMusicXml } from "./voice-passage.fixture.ts";

const desktop = fileURLToPath(new URL("..", import.meta.url));
const viewport = { width: 1440, height: 1000 };
const quarter = { base: "quarter", dots: 0, tuplet: null } as const;

/** Bound startup and shutdown even when the browser is waiting for a session reply. */
async function within<T>(pending: Promise<T>, description: string, milliseconds = 6000): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      pending,
      new Promise<never>((_, reject) => {
        timer = setTimeout(() => reject(new Error(`${description} timed out after ${milliseconds} ms.`)), milliseconds);
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}

function startServer(library: string) {
  // Closing Vite ends every session's stdin. Node exits only after those child processes exit.
  // A separate group lets failure cleanup stop owned descendants if graceful shutdown stalls.
  const child = spawn(
    process.execPath,
    [
      "--input-type=module",
      "-e",
      `import { createServer } from "vite";
       const starting = createServer({ root: process.argv[1], server: { port: 5300, strictPort: false }, logLevel: "error" })
         .then(async server => {
           try {
             await server.listen();
             return server;
           } catch (error) {
             await server.close();
             throw error;
           }
         });
       let closing;
       const stop = () => {
         closing ??= starting.then(server => server.close()).finally(() => {
           if (process.connected) process.disconnect();
         });
       };
       process.once("message", stop);
       process.once("disconnect", stop);
       if (!process.connected) stop();
       const server = await starting;
       if (!closing && process.connected) process.send(server.resolvedUrls.local[0]);`,
      desktop,
    ],
    {
      detached: true,
      env: { ...process.env, TOO_LOUD_PREVIEW_LIBRARY: library },
      stdio: ["ignore", "inherit", "inherit", "ipc"],
    },
  );
  // IPC can close from either end. Wait for process exit independently of the channel.
  const exited = new Promise<{ code: number | null; signal: NodeJS.Signals | null }>((resolve) => {
    if (child.pid) child.once("exit", (code, signal) => resolve({ code, signal }));
    else resolve({ code: null, signal: null });
  });
  const address = new Promise<string>((resolve, reject) => {
    child.once("message", (value) => resolve(String(value)));
    child.once("error", reject);
    child.once("close", (code) => reject(new Error(`The preview server ended during startup (${code}).`)));
  });

  function signalGroup(signal: NodeJS.Signals | 0) {
    if (!child.pid) return false;
    try {
      return process.kill(-child.pid, signal);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ESRCH") return false;
      throw error;
    }
  }

  return {
    address,
    async stop() {
      if (child.connected) child.send("close", () => {});
      let forced = false;
      const exit = await within(exited, "Preview server shutdown").catch(() => {
        forced = true;
        signalGroup("SIGKILL");
        return within(exited, "Forced preview server shutdown");
      });
      if (signalGroup(0)) {
        if (!forced) signalGroup("SIGKILL");
        forced = true;
        const deadline = performance.now() + 6000;
        while (signalGroup(0)) {
          if (performance.now() >= deadline) {
            throw new Error(`Preview group ${child.pid} is still present after forced shutdown.`);
          }
          await new Promise((resolve) => setTimeout(resolve, 25));
        }
      }
      return { ...exit, forced };
    },
  };
}

async function stopBrowser(chrome: BrowserServer) {
  try {
    await within(chrome.close(), "Chrome shutdown");
    return "closed";
  } catch {
    await within(chrome.kill(), "Forced Chrome shutdown");
    return "killed";
  }
}

function startPreview(library: string) {
  const server = startServer(library);
  const launching = chromium.launchServer({ channel: "chrome", timeout: 10_000 });
  const stop = async () => {
    const [rust, chrome] = await Promise.allSettled([
      server.stop(),
      launching.then(stopBrowser, () => "launch failed"),
    ]);
    if (rust.status === "rejected" || chrome.status === "rejected") {
      const errors = [rust, chrome].flatMap((result) => (result.status === "rejected" ? [result.reason] : []));
      throw new AggregateError(errors, `Could not verify shutdown of the preview using ${library}.`);
    }
    return { server: rust.value, chrome: chrome.value };
  };
  let closing: ReturnType<typeof stop> | undefined;
  return {
    async open() {
      const [address, chrome] = await Promise.all([
        within(server.address, "Preview server startup", 10_000),
        launching,
      ]);
      const browser = await chromium.connect(chrome.wsEndpoint(), { timeout: 6000 });
      return openWindow(browser, address, viewport);
    },
    stop: () => (closing ??= stop()),
  };
}

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const scope = (window: Window) =>
  window.page.getByRole("status", { name: "Beat selection scope", exact: true }).locator(".bar-action-target");
const shortcut = (window: Window, key: string) => `${window.shortcuts.undo.split("+")[0]}+${key}`;
const barNumbers = (page: Page) => page.score.measures.map(({ number }) => number);
const bars = (first: number) => Array.from({ length: 16 }, (_, index) => first + index);

async function answer<T>(response: { json(): Promise<unknown> }): Promise<T> {
  const reply = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in reply) throw new Error(reply.error.message);
  return reply.ok;
}

function waitCall(window: Window, call: string, action?: string) {
  return window.page.waitForResponse((response) => {
    if (!["/session", "/session/import"].includes(new URL(response.url()).pathname)) return false;
    const sent = response.request().postDataJSON();
    return sent?.call === call && (action === undefined || sent.action === action);
  });
}

async function perform<T>(window: Window, reply: ReturnType<typeof waitCall>, activate: () => Promise<unknown>) {
  const [response] = await Promise.all([reply, activate()]);
  const result = await answer<T>(response);
  await window.settle();
  return { result, request: response.request() };
}

async function install(window: Window) {
  const { page } = window;
  const name = "voice-passage.musicxml";
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  const reviewing = page.waitForResponse(async (response) => {
    if (
      new URL(response.url()).pathname !== "/session/import" ||
      response.request().postDataJSON()?.call !== "importStatus"
    )
      return false;
    return (await answer<ImportStatus>(response)).state === "review";
  });
  const [review] = await Promise.all([
    reviewing,
    chooser.setFiles({ name, mimeType: "application/xml", buffer: voicePassageMusicXml() }),
  ]);
  const status = await answer<ImportStatus>(review);
  expect(status).toMatchObject({ state: "review", report: { editable: true, fatal: 0, losses: 0, diagnostics: [] } });
  const region = page.getByRole("region", { name: "Review score import" });
  await region.getByText(name, { exact: true }).waitFor();
  const accepted = await perform<ImportAccepted>(window, waitCall(window, "importAccept"), () =>
    button(window, "Open imported score").click(),
  );
  if (!accepted.result.page) throw new Error("Missing the approved score.");
  return { page: accepted.result.page, client: await clientOf(accepted.request) };
}

async function clientOf(request: { headerValue(name: string): Promise<string | null> }) {
  const client = await request.headerValue("x-client");
  if (!client) throw new Error("Missing the mounted session's preview client.");
  return client;
}

type SnapshotInstrument = Page["score"]["parts"][number]["instrument"] | undefined;
type Event = Exclude<Cell, { kind: "space" }>;
type Slot = readonly [voice: number, bar: number, onset: string];
const SOURCE = [
  [4, 16, "3"],
  [4, 17, "0"],
] as const;
const TARGET = [
  [4, 18, "3"],
  [4, 19, "0"],
] as const;
const slotKey = (slot: Slot) => slot.join(".");

async function snapshot(window: Window, client: string, current: Page) {
  const cells = new Map<string, Event>();
  const measures = new Map<number, Page["score"]["measures"][number]>();
  let instrument: SnapshotInstrument;
  // Read overlapping projections without moving the editor, replacing its clipboard or drawing a new caret.
  for (const [first, start] of [
    [1, 1],
    [9, 5],
  ] as const) {
    const page = await answer<Page>(
      await window.page.request.post(new URL("/session", window.page.url()).href, {
        headers: { "x-client": client },
        data: {
          call: "read",
          session: current.score.session,
          page: { first, count: 16, staff: current.staff, voice: 4, step: quarter, caret: null },
        },
      }),
    );
    expect(page).toMatchObject({
      staff: current.staff,
      voice: 4,
      lastOperation: current.lastOperation,
      canUndo: current.canUndo,
      canRedo: current.canRedo,
      score: { session: current.score.session, revision: current.score.revision, measureCount: 20 },
    });
    expect(barNumbers(page)).toEqual(bars(start));
    expect(page.score.parts).toHaveLength(1);
    const [part] = page.score.parts;
    expect(part?.staves).toHaveLength(1);
    const staff = part?.staves[0];
    if (!staff) throw new Error("Missing the guitar staff.");
    expect(staff.staff).toBe(current.staff);
    expect(staff.bars.map(({ measure }) => measure)).toEqual(page.score.measures.map(({ measure }) => measure));
    for (const [index, head] of page.score.measures.entries()) {
      if (measures.has(head.number)) expect(measures.get(head.number)).toEqual(head);
      measures.set(head.number, head);
      const voices = staff.bars[index]?.voices ?? [];
      expect(voices.map(({ voice }) => voice)).toEqual([1, 4]);
      for (const lane of voices) {
        expect(lane).toMatchObject({ cellCount: 4, hasGap: false });
        expect(lane.cells.map(({ onset }) => onset)).toEqual(["0", "1", "2", "3"]);
        for (const cell of lane.cells) {
          expect(cell.value).toEqual(quarter);
          if (cell.kind === "space")
            throw new Error("The exercise should contain only written quarters or quarter rests.");
          const key = slotKey([lane.voice, head.number, cell.onset]);
          if (cells.has(key)) expect(cells.get(key)).toEqual(cell);
          cells.set(key, cell);
        }
      }
    }
    const tuning = part?.instrument;
    if (instrument) expect(tuning).toEqual(instrument);
    instrument = tuning;
  }
  expect(measures.size).toBe(20);
  expect(cells.size).toBe(160);
  expect(instrument).toMatchObject({
    kind: "fretted",
    capo: 0,
    strings: [
      { string: 1, midi: 64 },
      { string: 2, midi: 59 },
      { string: 3, midi: 55 },
      { string: 4, midi: 50 },
      { string: 5, midi: 45 },
      { string: 6, midi: 40 },
    ],
  });
  return { measures, cells, instrument };
}

type Snapshot = Awaited<ReturnType<typeof snapshot>>;
function located(score: Snapshot, page: Page, slot: Slot): PassageCaret {
  const [voice, number, onset] = slot;
  const bar = score.measures.get(number);
  const part = page.score.parts[0]?.part;
  if (!bar || !part) throw new Error(`Missing the scope of ${slotKey(slot)}.`);
  return { part, staff: page.staff, voice, bar: { number, measure: bar.measure }, onset };
}

function eventAt(score: Snapshot, slot: Slot) {
  const cell = score.cells.get(slotKey(slot));
  if (!cell) throw new Error(`Missing the event at ${slotKey(slot)}.`);
  return cell;
}

function range(score: Snapshot, page: Page, first: Slot, last = first): PassageRange {
  const { part, staff, voice, bar, onset } = located(score, page, first);
  const to = located(score, page, last);
  return {
    part,
    staff,
    voice,
    from: { bar, onset, event: eventAt(score, first).event },
    to: { bar: to.bar, onset: to.onset, event: eventAt(score, last).event },
  };
}

function notes(cell: Event): readonly NoteView[] {
  return cell.kind === "notes" ? cell.notes : [];
}

function fingerings(score: Snapshot, slots: readonly Slot[]) {
  return slots.map((slot) => notes(eventAt(score, slot)).map(({ midi, stop }) => [midi, stop?.string, stop?.fret]));
}

/** Event IDs are session-local and a candidate is a derived editing affordance. */
function music(cell: Event) {
  const { event, ...written } = cell;
  if (written.kind === "rest") return written;
  return {
    ...written,
    notes: written.notes.map(({ note, tieTo, tieFrom, tieCandidate, ...tone }) => tone),
  };
}

function sameLiveMusic(cell: Event) {
  if (cell.kind === "rest") return cell;
  return { ...cell, notes: cell.notes.map(({ tieCandidate, ...tone }) => tone) };
}

function ties(score: Snapshot, passages: readonly (readonly [Slot, Slot])[]) {
  const linked = [...score.cells.values()].flatMap(notes);
  const origins: string[][] = [];
  const destinations: string[][] = [];
  for (const [first, last] of passages) {
    const [origin, chordMember] = notes(eventAt(score, first));
    const [destination] = notes(eventAt(score, last));
    expect([origin?.stop?.string, chordMember?.stop?.string, destination?.stop?.string]).toEqual([2, 3, 2]);
    if (!origin || !destination) throw new Error("Missing the notes connected by the tie.");
    origins.push([origin.note, destination.note]);
    destinations.push([destination.note, origin.note]);
  }
  expect(linked.flatMap(({ note, tieTo }) => (tieTo ? [[note, tieTo]] : []))).toEqual(origins);
  expect(linked.flatMap(({ note, tieFrom }) => (tieFrom ? [[note, tieFrom]] : []))).toEqual(destinations);
}

async function submit(window: Window, before: Page, action: Intent["action"], activate: () => Promise<unknown>) {
  const { request, result } = await perform<Submitted>(window, waitCall(window, "submit"), activate);
  const sent = request.postDataJSON() as { intent: Intent; page: PageRequest };
  expect(sent.intent).toEqual({
    session: before.score.session,
    expected: before.score.revision,
    operation: expect.stringMatching(/^[0-9a-f]{32}$/u),
    action,
  });
  expect(sent.page).toMatchObject({ staff: before.staff, voice: 4 });
  return { ...result, operation: sent.intent.operation };
}

function history(page: Page) {
  return [page.score.revision, page.lastOperation, page.canUndo, page.canRedo, page.scratchDirty, page.project];
}

function nextRevision(before: Page, after: Submitted, kind: "edited" | "undone" | "redone") {
  const revision = String(BigInt(before.score.revision) + 1n);
  expect(after.reply).toMatchObject({ result: "done", revision, change: { kind } });
  expect(after.page.score.revision).toBe(revision);
}

async function selectVoiceFour(window: Window) {
  const voice = button(window, "Voice 4");
  expect(await voice.textContent()).toBe("4");
  await voice.press("Space");
  await window.settle();
  expect(await voice.getAttribute("aria-current")).toBe("true");
}

async function linkedChord(window: Window, bar: number) {
  await window.goTo(bar);
  await window.press("ArrowRight", "ArrowRight", "ArrowRight");
  expect(await window.text()).toMatch(new RegExp(`^Bar ${bar}, beat 4,`));
  const [caret] = await window.marks("caret");
  if (!caret) throw new Error("Missing the caret over the chord.");
  const column = ({ x, y }: Ink) => Math.abs(x - caret.x) < 8 && Math.abs(y - caret.y) < 180;
  const heads = (await window.heads()).filter(column).sort((a, b) => a.y - b.y);
  const frets = (await window.frets()).filter(column).sort((a, b) => a.y - b.y);
  expect(heads).toHaveLength(3);
  expect(frets.map(({ text }) => text)).toEqual(["0", "0", "0"]);
  for (const [string, pitch, sounds] of [
    [3, "G4", "G3"],
    [2, "B4", "B3"],
  ] as const) {
    for (const [ink, view, location] of [
      [heads[string - 1], "staff", `at ${pitch}`],
      [frets[string - 1], "tab", `string ${string}`],
    ] as const) {
      await window.click(ink);
      expect(await window.text()).toBe(
        `Bar ${bar}, beat 4, ${location}: ${pitch}, sounds ${sounds}, string ${string} fret 0, quarter`,
      );
      expect(await button(window, "Voice 4").getAttribute("aria-current")).toBe("true");
      expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe(String(string === 2));
      const selection = await window.marks("selection");
      expect(selection).toHaveLength(2);
      for (const [index, linked] of [heads[string - 1], frets[string - 1]].entries()) {
        expect(linked, `${view} hit has matching layer ${index}`).toBeDefined();
        expect(
          selection.some(({ x, y }) => Math.abs(x - (linked?.x ?? 0)) < 3 && Math.abs(y - (linked?.y ?? 0)) < 4),
        ).toBe(true);
      }
    }
  }
  for (const [view, tone] of [
    ["staff", heads[1]],
    ["tab", frets[1]],
  ] as const) {
    if (!tone) throw new Error(`Missing the tied ${view} tone.`);
    const starts = await window.page.locator(`.drawing path[data-tie="${view}"]`).evaluateAll((paths) =>
      paths.map((element) => {
        const path = element as SVGPathElement;
        const { x, y } = path.getPointAtLength(0).matrixTransform(path.getScreenCTM() ?? undefined);
        return { x, y, length: path.getTotalLength() };
      }),
    );
    expect(
      starts.some(({ x, y, length }) => length > 2 && Math.abs(x - tone.x) < 18 && Math.abs(y - tone.y) < 7),
      `The ${view} tie starts beside the selected string-2 tone in bar ${bar}.`,
    ).toBe(true);
  }
}

async function highlight(window: Window, page: Page, numbers: readonly [number, number], anchorSize: 1 | 2) {
  const [caret] = await window.marks("caret");
  if (!caret) throw new Error("Missing the range's anchor caret.");
  // Find the two adjacent attacks from the rendered score. The caret identifies the first column
  // and its system. The highest note of each column is the separate voice 1 attack.
  const ink = await window.page.evaluate(({ x, y }) => {
    const texts = [...document.querySelectorAll<SVGTextElement>(".drawing text")].flatMap((element) => {
      const glyph = element.textContent ?? "";
      const kind =
        /^[0-9]+$/.test(glyph) && element.style.dominantBaseline === "middle"
          ? "tab"
          : /^[\uE0A2-\uE0A4\uE0A9]$/u.test(glyph)
            ? "staff"
            : glyph === "\uE4E5"
              ? "rest"
              : null;
      if (!kind || element.getNumberOfChars() === 0) return [];
      const scale = element.getScreenCTM() ?? undefined;
      const start = element.getStartPositionOfChar(0).matrixTransform(scale);
      const end = element.getEndPositionOfChar(element.getNumberOfChars() - 1).matrixTransform(scale);
      return [{ kind, x: (start.x + end.x) / 2, y: start.y, width: end.x - start.x, system: element.ownerSVGElement }];
    });
    const first = texts
      .filter((tone) => tone.kind === "tab" && Math.abs(tone.x - x) < tone.width / 2)
      .sort((a, b) => Math.abs(a.y - y) - Math.abs(b.y - y))[0];
    if (!first) throw new Error("Missing rendered fret ink on the anchor column.");
    const system = texts.filter((tone) => tone.system === first.system);
    const second = system
      .filter((tone) => tone.kind === "tab" && tone.x > first.x + first.width / 2)
      .sort((a, b) => a.x - b.x)[0];
    const previous = system
      .filter((tone) => tone.kind !== "tab" && tone.x < first.x - first.width)
      .sort((a, b) => b.x - a.x)[0];
    if (!second || !previous) throw new Error("Missing the next attack or preceding beat on the printed system.");
    const lowerVoice = (column: typeof first, view: "staff" | "tab") =>
      system
        .filter((tone) => tone.kind === view && Math.abs(tone.x - column.x) < column.width / 2)
        .sort((a, b) => a.y - b.y)
        .slice(1)
        .map(({ x, y }) => ({ x, y }));
    return {
      endpoints: [first, second].map((column) => ({
        staff: lowerVoice(column, "staff"),
        tab: lowerVoice(column, "tab"),
      })),
      previous: { x: previous.x, y: previous.y },
    };
  }, caret);
  const box = await window.sheetClient();
  const contains = (rect: typeof box, point: { x: number; y: number }) =>
    rect.x < point.x && point.x < rect.x + rect.width && rect.y < point.y && point.y < rect.y + rect.height;
  expect(contains(box, ink.previous), "The preceding unselected beat is visible in the sheet").toBe(true);
  const selected = await window.page.locator(".beat-selection").evaluateAll((marks) =>
    marks.map((mark) => {
      const { x, y, width, height } = mark.getBoundingClientRect();
      return {
        bar: mark.getAttribute("data-measure"),
        view: mark.getAttribute("data-view"),
        visible: mark.checkVisibility({ opacityProperty: true, visibilityProperty: true }),
        box: { x, y, width, height },
      };
    }),
  );
  const views: View[] = ["staff", "tab"];
  const expected = numbers.flatMap((number) =>
    views.map((view) => ({
      bar: page.score.measures.find((measure) => measure.number === number)?.measure,
      view,
    })),
  );
  expect(selected.map(({ bar, view }) => ({ bar, view }))).toEqual(expected);
  for (const [index, endpoint] of ink.endpoints.entries()) {
    for (const [layer, view] of views.entries()) {
      const mark = selected[index * views.length + layer];
      if (!mark) throw new Error("Missing the highlight for the selected tone.");
      const measure = numbers[index];
      expect(endpoint[view], `Voice 4 rendered ${view} notes in bar ${measure}`).toHaveLength(
        index === 0 ? anchorSize : 1,
      );
      expect(mark.visible, `Bar ${measure} ${view} highlight is visible`).toBe(true);
      for (const point of endpoint[view]) {
        expect(contains(box, point), `Bar ${measure} ${view} ink is inside the sheet viewport`).toBe(true);
        expect(contains(mark.box, point), `Bar ${measure} ${view} highlight covers the selected note ink`).toBe(true);
      }
      expect(ink.previous.x, `Adjacent unselected beat is left of the bar ${measure} ${view} highlight`).toBeLessThan(
        mark.box.x,
      );
    }
  }
}

test("copies an imported voice 4 tie across the first page and reopens the replacement", async ({ onTestFinished }) => {
  const cleanShutdown = { server: { code: 0, signal: null, forced: false }, chrome: "closed" };
  const library = mkdtemp(join(tmpdir(), "too-loud-voice-passage-"));
  let preview: ReturnType<typeof startPreview> | undefined;
  let finished = false;
  const start = async () => {
    const directory = await library;
    if (finished) throw new Error("The passage test has already finished.");
    preview = startPreview(directory);
    return preview.open();
  };
  onTestFinished(async () => {
    finished = true;
    const directory = await library;
    const stopped = await preview?.stop();
    await rm(directory, { recursive: true, force: true });
    if (stopped) expect(stopped).toEqual(cleanShutdown);
  });

  const window = await start();
  const { page: initial, client } = await install(window);
  expect(barNumbers(initial)).toEqual(bars(1));
  expect(initial.voice).toBe(1);
  expect(initial.canUndo).toBe(false);
  expect(initial.canRedo).toBe(false);
  expect(await button(window, "Earlier bars").count()).toBe(0);
  expect(await button(window, "Later bars").count()).toBe(1);

  const original = await snapshot(window, client, initial);
  expect(original.measures.get(1)?.meter).toEqual({ beats: 4, unit: 4 });
  expect(fingerings(original, SOURCE)).toEqual([
    [
      [59, 2, 0],
      [55, 3, 0],
    ],
    [[59, 2, 0]],
  ]);
  expect(fingerings(original, TARGET)).toEqual([[[50, 4, 0]], [[45, 5, 0]]]);
  expect(
    fingerings(
      original,
      [...SOURCE, ...TARGET].map(([, bar, onset]) => [1, bar, onset]),
    ),
  ).toEqual(Array.from({ length: 4 }, () => [[64, 1, 0]]));
  ties(original, [SOURCE]);

  const edits: Intent[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const call = request.postDataJSON();
    if (call.call === "submit") edits.push(call.intent as Intent);
  });
  await selectVoiceFour(window);
  await linkedChord(window, 16);
  const anchor = await window.text();
  const crossed = await perform<Page>(window, waitCall(window, "read"), () => window.press("Shift+ArrowRight"));
  const shown = crossed.result;
  expect(barNumbers(shown)).toEqual(bars(2));
  expect(shown.voice).toBe(4);
  expect(shown.stops[shown.caret]).toMatchObject({
    number: 16,
    onset: "3",
    event: eventAt(original, SOURCE[0]).event,
  });
  expect(await window.text()).toBe(anchor);
  expect(await button(window, "Earlier bars").count()).toBe(1);
  expect(await button(window, "Later bars").count()).toBe(1);
  expect(await scope(window).innerText()).toMatch(/^Selected beats 16\.4–17\.1 · Fretted instrument · Voice 4$/);
  await highlight(window, shown, [16, 17], 2);
  expect(edits).toHaveLength(0);

  const beat = (passage: Passage, activate: () => Promise<unknown>) =>
    submit(window, shown, { do: "beats", passage }, activate);
  const copy = () => window.press(shortcut(window, "c"));
  const copied = await beat({ command: "copy", range: range(original, shown, ...SOURCE), previous: null }, copy);
  expect(copied.reply).toMatchObject({ result: "done", change: { kind: "unchanged" } });
  const clipboard = `${shown.score.session}:${copied.operation}`;
  expect(copied.beatClipboard).toEqual({ token: clipboard, count: 2 });
  expect(history(copied.page)).toEqual(history(initial));
  expect(await window.text()).toBe(anchor);
  await highlight(window, shown, [16, 17], 2);

  await window.press("Escape");
  expect(await scope(window).count()).toBe(0);
  const partial = await beat({ command: "copy", range: range(original, shown, SOURCE[0]), previous: clipboard }, copy);
  expect(partial.reply).toMatchObject({ result: "refused", refusal: { reason: "beatTieBoundary" } });
  expect(partial.beatClipboard).toEqual(copied.beatClipboard);
  expect(history(partial.page)).toEqual(history(initial));
  expect(await window.text()).toBe(anchor);

  const targetPage = (await perform<Page>(window, waitCall(window, "read"), () => window.goTo(18))).result;
  expect(barNumbers(targetPage)).toEqual(bars(5));
  expect(targetPage.voice).toBe(4);
  await window.press("ArrowRight", "ArrowRight", "ArrowRight", "Shift+ArrowRight");
  const landing = await window.text();
  expect(landing).toMatch(/^Bar 18, beat 4,/);
  const selected = await scope(window).innerText();
  expect(selected).toMatch(/^Selected beats 18\.4–19\.1 · Fretted instrument · Voice 4$/);
  await highlight(window, targetPage, [18, 19], 1);
  const dialog = window.page.getByRole("dialog", { name: "Replace selected beats?", exact: true });
  const destination = {
    command: "paste",
    at: located(original, targetPage, TARGET[0]),
    range: range(original, targetPage, ...TARGET),
    clipboard,
    replace: false,
  } as const;
  const paste = () => window.press(shortcut(window, "v"));
  const propose = async () => {
    const refusal = await beat(destination, paste);
    expect(refusal.reply).toMatchObject({ result: "refused", refusal: { reason: "beatReplacementRequired" } });
    expect(refusal.beatClipboard).toEqual(copied.beatClipboard);
    expect(history(refusal.page)).toEqual(history(initial));
    await dialog.getByText("Replace the notes and rests covered by this passage in the current voice?").waitFor();
    return refusal.operation;
  };

  for (const cancel of [
    () => dialog.getByRole("button", { name: "Cancel", exact: true }).click(),
    () => window.press("Escape"),
  ]) {
    await propose();
    const attempts = edits.length;
    await cancel();
    await window.settle();
    expect(await dialog.count()).toBe(0);
    expect(edits).toHaveLength(attempts);
    expect(await window.text()).toBe(landing);
    expect(await scope(window).innerText()).toBe(selected);
    await highlight(window, targetPage, [18, 19], 1);
    expect(await snapshot(window, client, initial)).toEqual(original);
  }

  const proposal = await propose();
  const pasted = await beat({ ...destination, replace: true }, () =>
    dialog.getByRole("button", { name: "Replace contents", exact: true }).click(),
  );
  expect(pasted.operation).not.toBe(proposal);
  expect(edits).toHaveLength(6);
  expect(new Set(edits.map(({ operation }) => operation)).size).toBe(6);
  expect(pasted.beatClipboard).toEqual(copied.beatClipboard);
  expect(await dialog.count()).toBe(0);
  nextRevision(initial, pasted, "edited");
  expect(pasted.page.canUndo).toBe(true);
  expect(pasted.page.canRedo).toBe(false);
  const edited = await snapshot(window, client, pasted.page);
  expect(edited.measures).toEqual(original.measures);
  expect(edited.instrument).toEqual(original.instrument);
  const destinations = new Set(TARGET.map(slotKey));
  const otherEvents = ({ cells }: Snapshot) =>
    [...cells].filter(([key]) => !destinations.has(key)).map(([key, cell]) => [key, sameLiveMusic(cell)]);
  expect(otherEvents(edited)).toHaveLength(158);
  expect(otherEvents(edited)).toEqual(otherEvents(original));
  expect(fingerings(edited, TARGET)).toEqual(fingerings(original, SOURCE));
  const identities = (cell: Event) => [cell.event, ...notes(cell).map(({ note }) => note)];
  const priorIds = new Set([...original.cells.values()].flatMap(identities));
  const created = TARGET.flatMap((slot) => identities(eventAt(edited, slot)));
  expect(new Set(created).size).toBe(5);
  expect(created.some((id) => priorIds.has(id))).toBe(false);
  ties(edited, [SOURCE, TARGET]);
  await linkedChord(window, 18);

  const undone = await submit(window, pasted.page, { do: "undo" }, () => window.press(window.shortcuts.undo));
  nextRevision(pasted.page, undone, "undone");
  expect([undone.page.canUndo, undone.page.canRedo]).toEqual([false, true]);
  expect(await snapshot(window, client, undone.page)).toEqual(original);
  const redone = await submit(window, undone.page, { do: "redo" }, () => window.press(window.shortcuts.redo));
  nextRevision(undone.page, redone, "redone");
  expect([redone.page.canUndo, redone.page.canRedo]).toEqual([true, false]);
  expect(await snapshot(window, client, redone.page)).toEqual(edited);

  const { result: saved } = await perform<ProjectResult>(window, waitCall(window, "project", "save"), () =>
    button(window, "Save project").click(),
  );
  if (saved.kind !== "saved") throw new Error("Missing the saved passage.");
  expect(saved.project.dirty).toBe(false);
  await button(window, /^Project library, Project \d+ · Saved$/).click();
  const { result: closed } = await perform<ProjectResult>(window, waitCall(window, "project", "closeProject"), () =>
    button(window, "Close project…").click(),
  );
  expect(closed).toEqual({ kind: "closed", session: initial.score.session });
  expect(window.complaints).toEqual([]);
  expect(await preview?.stop()).toEqual(cleanShutdown);

  const fresh = await start();
  await button(fresh, /^Project library,/).click();
  const opened = await perform<ProjectResult>(fresh, waitCall(fresh, "project", "open"), () =>
    button(fresh, `Open Project ${saved.project.id}`).click(),
  );
  if (opened.result.kind !== "opened") throw new Error("Missing the reopened passage.");
  const reopened = opened.result.page;
  expect(reopened.score.session).not.toBe(initial.score.session);
  expect(reopened.project).toEqual(saved.project);
  expect([reopened.canUndo, reopened.canRedo]).toEqual([false, false]);
  const stored = await snapshot(fresh, await clientOf(opened.request), reopened);
  expect(stored.instrument).toEqual(edited.instrument);
  expect([...stored.measures.values()].map(({ meter }) => meter)).toEqual(
    [...edited.measures.values()].map(({ meter }) => meter),
  );
  const written = ({ cells }: Snapshot) => [...cells].map(([key, cell]) => [key, music(cell)]);
  expect(written(stored)).toEqual(written(edited));
  ties(stored, [SOURCE, TARGET]);
  await selectVoiceFour(fresh);
  await linkedChord(fresh, 18);
  expect(fresh.complaints).toEqual([]);
});
