import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Stop, WrittenValue } from "@too-loud/notation-adapter";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { TrackMix } from "../src/playback/track-mix.ts";
import type { Action, Page, ScoreChoice, Submitted } from "../src/session/protocol.ts";
import { type Window as BrowserWindow, Desk } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-bass-sound-"));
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

const quarter = { base: "quarter", dots: 0, tuplet: null } as const;
const view = { first: 1, count: 8, voice: 1, step: quarter };
const bassHertz = [41.2034, 55, 73.4162, 97.9989];

async function exercise(browser: BrowserWindow, score: ScoreChoice) {
  const headers = { "x-client": randomUUID() };
  const url = new URL("/session", browser.page.url()).href;
  const send = async <T>(data: object): Promise<T> => {
    const response = await browser.page.request.post(url, { headers, data });
    const result = (await response.json()) as { ok: T } | { error: { message: string } };
    if ("error" in result) throw new Error(result.error.message);
    return result.ok;
  };
  let page = await send<Page>({ call: "open", score, page: view });
  const measure = page.score.measures[0]?.measure;
  const original = page.score.parts[0]?.part;
  if (!measure || !original) throw new Error("Missing the first track or measure.");

  const submit = async (action: Action) => {
    const { session, revision } = page.score;
    const result = await send<Submitted>({
      call: "submit",
      page: { ...view, staff: page.staff, caret: { measure, onset: "0" } },
      intent: { session, expected: revision, operation: randomUUID().replaceAll("-", ""), action },
    });
    expect(result.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    page = result.page;
  };

  return {
    original,
    async addBass() {
      await submit({ do: "addGuitar", part: original, preset: "bass4" });
      const bass = page.score.parts[1];
      expect(bass?.staves[0]?.staff).toBe(page.staff);
      if (!bass || bass.part === original) throw new Error("Missing a distinct appended bass route.");
      return bass.part;
    },
    write: (stops: readonly (Stop & { readonly value?: WrittenValue })[]) =>
      submit({
        do: "edit",
        edits: stops.map(({ value = quarter, ...stop }, beat) => ({
          do: "insertFret",
          at: { staff: page.staff, voice: 1, measure, onset: String(beat) },
          value,
          stop,
        })),
      }),
    preview: (rate: number) =>
      send<Preview>({ call: "preview", session: page.score.session, revision: page.score.revision, rate }),
  };
}

interface OfflineSettings {
  readonly mix?: readonly (readonly [string, NonNullable<ReturnType<TrackMix["get"]>>])[];
  readonly master?: number;
  readonly stopAt?: number;
  readonly referenceScale?: number;
}

async function render(
  browser: BrowserWindow,
  preview: Preview,
  onsets: readonly number[],
  renders: readonly OfflineSettings[],
) {
  return browser.page.evaluate(
    async ({ preview, onsets, renders }) => {
      const { rate } = preview;
      const lead = Math.ceil(0.03 * rate);
      // The exercise occupies one bar. Leave a small interval after the last release.
      const length = lead + Math.round(2.08 * rate);
      const reference: Float32Array[] = [];
      const results = [];
      const peak = (clip: Float32Array) => clip.reduce((max, sample) => Math.max(max, Math.abs(sample)), 0);

      for (const { mix, master, stopAt, referenceScale = 1 } of renders) {
        const context = new OfflineAudioContext(2, length, rate);
        const transport = window.offlineTransportFor(context, preview, 1, false, master, mix && new Map(mix));
        let stopFrame: number | undefined;
        try {
          transport.update();
          // Tick the production lookahead on the OfflineAudioContext sample clock.
          const updates = Array.from({ length: 26 }, (_, index) =>
            context.suspend(0.08 * (index + 1)).then(() => {
              if (stopFrame === undefined) {
                if (stopAt !== undefined && context.currentTime >= stopAt) {
                  stopFrame = Math.round(context.currentTime * rate);
                  transport.dispose();
                } else {
                  transport.update();
                }
              }
              return context.resume();
            }),
          );
          const [pcm] = await Promise.all([context.startRendering(), ...updates]);
          results.push({
            stopFrame,
            channels: Array.from({ length: 2 }, (_, index) => {
              const samples = pcm.getChannelData(index);
              const control = reference[index];
              if (!control) reference[index] = samples;
              const tones = onsets.map((onset) => {
                const frame = lead + onset;
                const range = (from: number, to: number) =>
                  samples.subarray(Math.max(0, frame + Math.round(from * rate)), frame + Math.round(to * rate));
                const steady = range(0.08, 0.32);
                const crossings: number[] = [];
                for (let i = 1; i < steady.length; i++) {
                  const left = Number(steady[i - 1]);
                  const right = Number(steady[i]);
                  if (left <= 0 && right > 0) crossings.push(i - 1 - left / (right - left));
                }
                return {
                  hertz: (rate * (crossings.length - 1)) / (Number(crossings.at(-1)) - Number(crossings[0])),
                  attack: range(0, 0.01).findIndex((sample) => Math.abs(sample) > 0.001),
                  attackPeak: peak(range(0, 0.012)),
                  beforePeak: peak(range(-0.004, 0)),
                  steadyPeak: peak(steady),
                  latePeak: peak(range(0.34, 0.43)),
                };
              });
              return {
                finite: samples.every(Number.isFinite),
                beforeLead: peak(samples.subarray(0, lead)),
                peak: peak(samples),
                tail: peak(samples.subarray(lead + 2 * rate)),
                afterStop: stopFrame === undefined ? null : peak(samples.subarray(stopFrame + 128)),
                beforeStop: stopFrame === undefined ? null : peak(samples.subarray(stopFrame - 256, stopFrame)),
                difference: control
                  ? samples.reduce(
                      (max, sample, frame) => Math.max(max, Math.abs(sample - Number(control[frame]) * referenceScale)),
                      0,
                    )
                  : 0,
                tones,
              };
            }),
          });
        } finally {
          transport.dispose();
        }
      }
      return results;
    },
    { preview, onsets, renders },
  );
}

async function offline(browser: BrowserWindow) {
  await browser.page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
  await browser.page.waitForFunction(() => typeof window.offlineTransportFor === "function");
}

type Tone = Awaited<ReturnType<typeof render>>[number]["channels"][number]["tones"][number];

function expectTone(tone: Tone | undefined, hertz: number, rate: number) {
  if (!tone) throw new Error("Missing measured tone.");
  expect(Math.abs(tone.hertz - hertz)).toBeLessThan(0.3);
  expect(tone.steadyPeak).toBeGreaterThan(0.01);
  expect(tone.attack).toBeGreaterThanOrEqual(0);
  expect(tone.attack).toBeLessThan(rate * 0.004);
  expect(tone.attackPeak).toBeGreaterThan(tone.beforePeak * 3);
}

test.each([44_100, 48_000])("renders four authored bass opens and the guitar/bass E2 unison at %i Hz", async (rate) => {
  const browser = await desk.open();
  try {
    await offline(browser);
    const bass = await exercise(browser, "bass4");
    await bass.write([4, 3, 2, 1].map((string) => ({ string, fret: 0 })));
    const opens = await bass.preview(rate);
    const onsets = [0, rate / 2, rate, (3 * rate) / 2];
    expect(opens.endFrame).toBe(16 * rate);
    expect(opens.holds.map(({ part, key, start, end }) => [part, key, start, end])).toEqual(
      [28, 33, 38, 43].map((key, index) => [bass.original, key, onsets[index], ((index + 1) * rate) / 2]),
    );
    const [plain] = await render(browser, opens, onsets, [{}]);
    for (const channel of plain?.channels ?? []) {
      expect(channel).toMatchObject({ finite: true, beforeLead: 0, tail: 0 });
      expect(channel.tones).toHaveLength(4);
      for (const [index, hertz] of bassHertz.entries()) expectTone(channel.tones[index], hertz, rate);
    }
    expect(plain?.channels).toHaveLength(2);

    const mixed = await exercise(browser, "guitar");
    await mixed.write([{ string: 6, fret: 0 }]);
    const added = await mixed.addBass();
    await mixed.write([
      { string: 4, fret: 12, value: { ...quarter, base: "eighth" } },
      { string: 4, fret: 0 },
    ]);
    const plan = await mixed.preview(rate);
    const routes = plan.holds.map(({ part, key, start, end }) => [part, key, start, end]);
    expect(routes).toHaveLength(3);
    expect(routes).toEqual(
      expect.arrayContaining([
        [mixed.original, 40, 0, rate / 2],
        [added, 40, 0, rate / 4],
        [added, 28, rate / 2, rate],
      ]),
    );
    const guitarLeft = { pan: -100, volume: 100, muted: false, solo: false };
    const bassRight = { ...guitarLeft, pan: 100 };
    const config = (settings: Partial<typeof bassRight> = {}): NonNullable<OfflineSettings["mix"]> => [
      [mixed.original, guitarLeft],
      [added, { ...bassRight, ...settings }],
    ];
    const [full, muted, solo, reduced, master, stopped] = await render(
      browser,
      plan,
      [0, rate / 2],
      [
        { mix: config() },
        { mix: config({ muted: true }) },
        { mix: config({ solo: true }) },
        { mix: config({ volume: 30 }) },
        { mix: config(), master: 0.5, referenceScale: 0.5 },
        { mix: config(), stopAt: 0.2 },
      ],
    );
    const [left, right] = full?.channels ?? [];
    expectTone(left?.tones[0], 82.4069, rate);
    expectTone(right?.tones[0], 82.4069, rate);
    expectTone(right?.tones[1], 41.2034, rate);
    expect(left?.tones[0]?.latePeak).toBeGreaterThan(0.01);
    expect(right?.tones[0]?.latePeak).toBe(0);
    expect(left?.tones[1]?.steadyPeak).toBe(0);
    expect(muted?.channels[0]?.difference).toBe(0);
    expect(muted?.channels[1]?.peak).toBe(0);
    expect(solo?.channels[0]?.peak).toBe(0);
    expect(solo?.channels[1]?.difference).toBe(0);
    expect(reduced?.channels[0]?.difference).toBe(0);
    expect(Number(reduced?.channels[1]?.peak) / Number(right?.peak)).toBeCloseTo(0.3, 6);
    for (const channel of master?.channels ?? []) expect(channel.difference).toBeLessThan(0.0000001);
    // Both unison voices are sounding at Stop. The later open E must stay silent as well.
    expect(stopped?.stopFrame).toBeGreaterThan(rate * 0.2);
    expect(stopped?.stopFrame).toBeLessThan(rate * 0.5);
    for (const channel of stopped?.channels ?? []) {
      expect(channel.beforeStop).toBeGreaterThan(0.01);
      expect(channel.afterStop).toBe(0);
    }
    console.info("Offline standard bass", {
      rate,
      hertz: plain?.channels[0]?.tones.map(({ hertz }) => hertz),
      unison: [left?.tones[0]?.hertz, right?.tones[0]?.hertz],
      stopFrame: stopped?.stopFrame,
    });
    expect(browser.complaints).toEqual([]);
  } finally {
    await browser.page.close();
  }
});

interface OutputTrace {
  readonly gestures: readonly boolean[];
  readonly closes: number;
  readonly state: string;
  readonly watching: boolean;
  readonly nodes: readonly { readonly connections: number; readonly disconnects: number }[];
  readonly tones: readonly {
    readonly hertz: number;
    readonly start: number | null;
    readonly stop: number | null;
    readonly watching: boolean;
  }[];
}

declare global {
  interface Window {
    bassAuditionProbe: {
      inspect(): readonly OutputTrace[];
      holdNextResume(): void;
      releaseResume(index: number): void;
    };
  }
}

/** Observes the mounted audition and score player without creating device-backed audio. */
async function observeOutput(browser: BrowserWindow) {
  await browser.page.evaluate(() => {
    const outputs: ControlledContext[] = [];
    let hold = false;
    const noop = () => {};

    class Node {
      connections = 0;
      disconnects = 0;
      connect() {
        this.connections++;
      }
      disconnect() {
        this.disconnects++;
      }
    }

    class Tone extends Node {
      readonly frequency = { value: 0 };
      startAt: number | null = null;
      stopAt: number | null = null;
      onended: (() => void) | null = null;
      start(when: number) {
        this.startAt = when;
      }
      stop(when: number = 0) {
        this.stopAt = when;
      }
    }

    class ControlledContext {
      readonly sampleRate = 48_000;
      readonly destination = {};
      readonly currentTime = 1.25;
      readonly gestures: boolean[] = [];
      readonly nodes: Node[] = [];
      readonly tones: Tone[] = [];
      state = "suspended";
      onstatechange: (() => void) | null = null;
      closes = 0;
      releaseResume: (() => void) | undefined;

      constructor() {
        outputs.push(this);
      }

      async resume() {
        this.gestures.push(navigator.userActivation.isActive);
        if (hold) {
          hold = false;
          await new Promise<void>((resolve) => {
            this.releaseResume = resolve;
          });
        }
        if (this.state !== "closed") this.state = "running";
      }

      async close() {
        this.closes++;
        this.state = "closed";
      }

      createGain() {
        const node = Object.assign(new Node(), {
          gain: {
            value: 0,
            setValueAtTime: noop,
            linearRampToValueAtTime: noop,
            exponentialRampToValueAtTime: noop,
            cancelScheduledValues: noop,
          },
        });
        this.nodes.push(node);
        return node;
      }

      createChannelMerger() {
        const node = new Node();
        this.nodes.push(node);
        return node;
      }

      createOscillator() {
        const node = new Tone();
        this.nodes.push(node);
        this.tones.push(node);
        return node;
      }
    }

    Object.defineProperty(globalThis, "AudioContext", { value: ControlledContext });
    window.bassAuditionProbe = {
      inspect: () =>
        outputs.map(({ gestures, closes, state, onstatechange, nodes, tones }) => ({
          gestures,
          closes,
          state,
          watching: onstatechange !== null,
          nodes: nodes.map(({ connections, disconnects }) => ({ connections, disconnects })),
          tones: tones.map(({ frequency, startAt, stopAt, onended }) => ({
            hertz: frequency.value,
            start: startAt,
            stop: stopAt,
            watching: onended !== null,
          })),
        })),
      holdNextResume: () => {
        hold = true;
      },
      releaseResume: (index) => {
        const output = outputs[index];
        if (!output?.releaseResume) throw new Error("Missing deferred resume.");
        output.releaseResume();
        output.releaseResume = undefined;
      },
    };
  });
  return () => browser.page.evaluate(() => window.bassAuditionProbe.inspect());
}

const inspectorTrack = (browser: BrowserWindow) => browser.page.getByRole("tabpanel", { name: "Track", exact: true });
const tune = (browser: BrowserWindow) =>
  inspectorTrack(browser).getByRole("button", { name: "Play tuning", exact: true });
const button = (browser: BrowserWindow, name: string) => browser.page.getByRole("button", { name, exact: true });

function watchWrites(browser: BrowserWindow) {
  const writes: unknown[] = [];
  browser.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit" || body?.call === "project" || body?.call === "restoreVersion") writes.push(body);
  });
  return writes;
}

function expectBassSweep(output: OutputTrace | undefined) {
  expect(output).toMatchObject({ gestures: [true], closes: 0, state: "running", watching: true });
  expect(output?.nodes).toHaveLength(11);
  expect(output?.nodes.every(({ connections, disconnects }) => connections > 0 && disconnects === 0)).toBe(true);
  expect(output?.tones).toHaveLength(4);
  for (const [index, tone] of (output?.tones ?? []).entries()) {
    expect(tone.hertz).toBeCloseTo(Number(bassHertz[index]), 3);
    expect(tone.start).toBeCloseTo(1.28 + index * 0.235, 8);
    expect(tone.stop).toBeCloseTo(1.48 + index * 0.235, 8);
  }
}

function expectReleased(output: OutputTrace | undefined) {
  expect(output).toMatchObject({ gestures: [true], closes: 1, state: "closed", watching: false });
  expect(output?.nodes.every(({ disconnects }) => disconnects === 1)).toBe(true);
  expect(output?.tones.every(({ watching }) => !watching)).toBe(true);
}

test("auditions the selected bass read-only and releases its output on mute, track switch and score Play", async () => {
  const browser = await desk.open();
  const { page } = browser;
  try {
    const track = inspectorTrack(browser);
    await track.getByRole("button", { name: "Track actions", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Track actions", exact: true });
    await dialog.getByRole("combobox", { name: "Guitar preset", exact: true }).selectOption("bass4");
    await dialog.getByRole("button", { name: "Add bass", exact: true }).click();
    await tune(browser).waitFor();
    const { page: written } = await browser.change("0", "Enter");
    expect(written.canUndo).toBe(true);
    const readOutputs = await observeOutput(browser);
    const writes = watchWrites(browser);
    const playTuning = tune(browser);
    expect(await track.getByRole("button", { name: "Edit tuning", exact: true }).count()).toBe(0);

    await playTuning.click();
    expectBassSweep((await readOutputs())[0]);
    const mute = button(browser, "Mute track 2 (Bass 2)");
    await mute.click();
    expect(await mute.getAttribute("aria-pressed")).toBe("true");
    expectReleased((await readOutputs())[0]);
    if (await playTuning.isEnabled()) await playTuning.click();
    expect(await readOutputs()).toHaveLength(1);
    await mute.click();

    await playTuning.click();
    expectBassSweep((await readOutputs())[1]);
    await track.getByRole("button", { name: "Select track 1", exact: true }).click();
    await browser.settle();
    expectReleased((await readOutputs())[1]);
    expect(await playTuning.count()).toBe(0);
    await track.getByRole("button", { name: "Select track 2", exact: true }).click();
    await playTuning.click();
    expectBassSweep((await readOutputs())[2]);

    const [prepared] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
      ),
      button(browser, "Play MIDI preview").click(),
    ]);
    expect(await prepared.json()).toMatchObject({
      ok: { session: written.score.session, revision: written.score.revision },
    });
    expectReleased((await readOutputs())[2]);
    const scoreOutput = () => readOutputs().then((outputs) => outputs[3]);
    await expect.poll(async () => (await scoreOutput())?.tones.length).toBe(1);
    expect((await scoreOutput())?.closes).toBe(0);
    await button(browser, "Stop MIDI preview").click();
    expectReleased(await scoreOutput());
    expect(writes).toEqual([]);
    expect(await button(browser, "Undo").isEnabled()).toBe(true);
    expect(browser.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a delayed tuning resume cannot reclaim output after the bass tab loses ownership", async () => {
  const browser = await desk.open();
  const { page } = browser;
  try {
    await browser.choose("bass4");
    const readOutputs = await observeOutput(browser);
    const writes = watchWrites(browser);
    const tabs = page.getByRole("tablist", { name: "Open scores", exact: true });
    const bass = tabs.getByRole("tab", { name: "Bass", exact: true });
    const guitar = tabs.getByRole("tab", { name: "Guitar", exact: true });

    await page.evaluate(() => window.bassAuditionProbe.holdNextResume());
    await tune(browser).click();
    expect((await readOutputs())[0]).toMatchObject({ gestures: [true], closes: 0, state: "suspended", nodes: [] });
    await guitar.click();
    expect(await guitar.getAttribute("aria-selected")).toBe("true");
    expectReleased((await readOutputs())[0]);
    await bass.click();
    await tune(browser).click();
    expectBassSweep((await readOutputs())[1]);

    await page.evaluate(() => window.bassAuditionProbe.releaseResume(0));
    await browser.settle();
    const [retired, active] = await readOutputs();
    expectReleased(retired);
    expect(retired?.nodes).toEqual([]);
    expectBassSweep(active);
    expect(writes).toEqual([]);

    await bass.hover({ position: { x: 10, y: 10 } });
    await bass.locator("..").getByRole("button", { name: "Close Bass", exact: true }).click();
    expectReleased((await readOutputs())[1]);
    expect(await bass.count()).toBe(0);
    expect(writes).toMatchObject([{ call: "project", action: "closeProject", revision: "0", discard: false }]);
    expect(browser.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

async function setBrowserVisibility(browser: BrowserWindow, visibility: DocumentVisibilityState) {
  await browser.page.evaluate((state) => {
    Object.defineProperties(document, {
      visibilityState: { configurable: true, value: state },
      hidden: { configurable: true, value: state === "hidden" },
    });
    document.dispatchEvent(new Event("visibilitychange"));
  }, visibility);
  await browser.settle();
}

test("panning the bass caret out of the score viewport still retires tuning output", async () => {
  const browser = await desk.open({ width: 1280, height: 800 });
  const { page } = browser;
  try {
    await browser.choose("bass4");
    await button(browser, "Fixed page width").click();
    await browser.settle();
    const readOutputs = await observeOutput(browser);
    const writes = watchWrites(browser);
    const caret = await browser.text();
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const play = tune(browser);
    expect(await browser.caretInSight()).toBe(true);
    await play.click();
    expectBassSweep((await readOutputs())[0]);

    const pan = await sheet.evaluate((element) => {
      element.scrollLeft = element.scrollWidth;
      return element.scrollLeft;
    });
    expect(pan).toBeGreaterThan(0);
    await browser.settle();
    expect(await browser.caretInSight()).toBe(false);
    expect(await browser.text()).toBe(caret);
    expect(await play.isDisabled()).toBe(true);
    expectReleased((await readOutputs())[0]);

    await sheet.evaluate((element) => element.scrollTo(0, 0));
    await browser.settle();
    expect(await browser.caretInSight()).toBe(true);
    expect(await play.isEnabled()).toBe(true);
    expect(await readOutputs()).toHaveLength(1);
    expect(writes).toEqual([]);
    expect(browser.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each([
  { score: "electricGuitar6", strings: 6, phase: "running" },
  { score: "electricGuitar6", strings: 6, phase: "pending" },
  { score: "bass4", strings: 4, phase: "running" },
  { score: "bass4", strings: 4, phase: "pending" },
] as const)(
  "keeps $score $phase tuning output during browser visibility changes",
  async ({ score, strings, phase }) => {
    const browser = await desk.open();
    const { page } = browser;
    try {
      await browser.choose(score);
      const readOutputs = await observeOutput(browser);
      const writes = watchWrites(browser);
      const selected = page
        .getByRole("tablist", { name: "Open scores", exact: true })
        .getByRole("tab", { selected: true });
      const owner = await selected.getAttribute("data-document");
      const caret = await browser.text();
      expect(owner).toBeTruthy();

      if (phase === "pending") await page.evaluate(() => window.bassAuditionProbe.holdNextResume());
      const play = tune(browser);
      await play.click();
      const started = await readOutputs();
      expect(started).toHaveLength(1);
      expect(started[0]).toMatchObject({
        gestures: [true],
        closes: 0,
        state: phase === "pending" ? "suspended" : "running",
      });
      expect(started[0]?.tones).toHaveLength(phase === "pending" ? 0 : strings);

      await setBrowserVisibility(browser, "hidden");
      expect(await selected.getAttribute("data-document")).toBe(owner);
      expect(await browser.text()).toBe(caret);
      expect(await readOutputs(), `${phase} output on the same Too Loud tab while the browser is hidden`).toEqual(
        started,
      );

      if (phase === "pending") {
        await page.evaluate(() => window.bassAuditionProbe.releaseResume(0));
        await expect.poll(async () => (await readOutputs())[0]?.tones.length).toBe(strings);
      }
      const scheduled = await readOutputs();
      expect(scheduled[0]).toMatchObject({ gestures: [true], closes: 0, state: "running" });
      if (score === "bass4") {
        // Exercise the real pointer path even if a hidden command is exposed as aria-disabled.
        await play.click({ force: true });
        await browser.settle();
        expect(await readOutputs(), "a new Bass audition must still require a visible viewport").toEqual(scheduled);
      }

      await setBrowserVisibility(browser, "visible");
      expect(await readOutputs()).toEqual(scheduled);
      expect(await selected.getAttribute("data-document")).toBe(owner);
      expect(writes).toEqual([]);
      expect(browser.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);
