import { randomUUID } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { PracticeScope } from "../src/playback/practice.ts";
import type { Page, Submitted } from "../src/session/protocol.ts";
import { type Window as BrowserWindow, Desk } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-technique-sound-"));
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
const tripletEighth = { base: "eighth", dots: 0, tuplet: { actual: 3, normal: 2 } } as const;
const view = { first: 1, count: 8, voice: 1, step: quarter };
const at = (page: Page, number: number) => {
  const measure = page.score.measures.find((bar) => bar.number === number)?.measure;
  if (!measure) throw new Error(`Missing written bar ${number}.`);
  return { number, measure };
};

function notesAt(page: Page, bar: number, onset: string) {
  const measure = at(page, bar).measure;
  const cell = page.score.parts[0]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices[0]?.cells.find((cell) => cell.onset === onset);
  if (cell?.kind !== "notes") throw new Error(`Missing notes in bar ${bar} at ${onset}.`);
  return cell;
}

function tone(page: Page, bar: number, onset: string, string: number) {
  const note = notesAt(page, bar, onset).notes.find((note) => note.stop?.string === string);
  if (!note) throw new Error(`Missing string ${string} in bar ${bar} at ${onset}.`);
  return note;
}

function connect(browser: BrowserWindow, client: string = randomUUID()) {
  const url = new URL("/session", browser.page.url()).href;
  const send = async <T>(data: object): Promise<T> => {
    const response = await browser.page.request.post(url, { headers: { "x-client": client }, data });
    const answer = (await response.json()) as { ok?: T; error?: { reason: string; message: string } };
    if (!answer.ok) throw new Error(JSON.stringify(answer));
    return answer.ok;
  };
  const editAt = async (page: Page, bar: number, ...edits: readonly object[]) => {
    const { session, revision } = page.score;
    const next = await send<Submitted>({
      call: "submit",
      page: { ...view, staff: page.staff, caret: { measure: at(page, bar).measure, onset: "0" } },
      intent: {
        session,
        expected: revision,
        operation: randomUUID().replaceAll("-", ""),
        action: { do: "edit", edits },
      },
    });
    if (next.reply.result !== "done" || next.reply.change.kind !== "edited") {
      throw new Error(JSON.stringify(next.reply));
    }
    return next.page;
  };
  return {
    open: (score: string) => send<Page>({ call: "open", score, page: view }),
    edit: (page: Page, ...edits: readonly object[]) => editAt(page, 1, ...edits),
    editAt,
    preview: (page: Page, rate: number, practice?: PracticeScope) =>
      send<Preview>({ call: "preview", session: page.score.session, revision: page.score.revision, rate, practice }),
  };
}

const fret = (
  page: Page,
  bar: number,
  onset: string,
  string: number,
  fret: number,
  value: typeof quarter | typeof tripletEighth = quarter,
) => ({
  do: "insertFret",
  at: { staff: page.staff, voice: 1, measure: at(page, bar).measure, onset },
  value,
  stop: { string, fret },
});
const mark = (note: string, articulation: string, enabled = true) => ({
  do: "setArticulation",
  note,
  articulation,
  enabled,
});

async function openAudio() {
  const browser = await desk.open();
  try {
    await browser.page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    await browser.page.waitForFunction(() => typeof window.offlineTransportFor === "function");
    return browser;
  } catch (error) {
    await browser.page.close();
    throw error;
  }
}

interface Render {
  readonly preview: Preview;
  readonly length: number;
  readonly scope?: PracticeScope;
  readonly stopAt?: number;
}

async function render(browser: BrowserWindow, render: Render) {
  const result = await browser.page.evaluate(async ({ preview, length, scope, stopAt }) => {
    const { rate } = preview;
    const lead = Math.ceil(0.03 * rate);
    const context = new OfflineAudioContext(1, lead + length, rate);
    const sources: { type: OscillatorType; hz: number; start: number; end?: number }[] = [];
    const createOscillator = context.createOscillator.bind(context);
    context.createOscillator = () => {
      const source = createOscillator();
      const start = source.start.bind(source);
      const stop = source.stop.bind(source);
      let started: (typeof sources)[number] | undefined;
      source.start = (when = 0) => {
        start(when);
        started = { type: source.type, hz: source.frequency.value, start: Math.round(when * rate) - lead };
        sources.push(started);
      };
      source.stop = (when = 0) => {
        stop(when);
        if (started && when > 0) started.end = Math.round(when * rate) - lead;
      };
      return source;
    };
    const throughBar = scope?.throughBar;
    const transport = window.offlineTransportFor(
      context,
      preview,
      scope?.startBar ?? 1,
      throughBar == null ? false : { throughBar },
      1,
      undefined,
      scope,
    );
    let stopped: number | undefined;
    try {
      transport.update();
      const cadence = 0.06;
      const updates = Array.from({ length: Math.floor((context.length / rate - 0.005) / cadence) }, (_, index) =>
        context.suspend(cadence * (index + 1)).then(() => {
          const now = Math.round(context.currentTime * rate);
          if (stopAt !== undefined && now >= lead + stopAt) {
            if (stopped === undefined) {
              stopped = now - lead;
              transport.dispose();
            }
          } else {
            transport.update();
          }
          return context.resume();
        }),
      );
      const [audio] = await Promise.all([context.startRendering(), ...updates]);
      const samples = audio.getChannelData(0);
      const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
      const chunks = [];
      for (let offset = 0; offset < bytes.length; offset += 8192) {
        chunks.push(String.fromCharCode(...bytes.subarray(offset, offset + 8192)));
      }
      return { data: btoa(chunks.join("")), sources, stopped, lead };
    } finally {
      transport.dispose();
    }
  }, render);
  const bytes = Buffer.from(result.data, "base64");
  const samples = new Float32Array(bytes.buffer, bytes.byteOffset, bytes.length / Float32Array.BYTES_PER_ELEMENT);
  return { ...result, samples };
}

type Rendered = Awaited<ReturnType<typeof render>>;
const peak = (values: Float32Array) => values.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
const slice = ({ lead, samples }: Rendered, from: number, to?: number) =>
  samples.subarray(lead + from, to === undefined ? undefined : lead + to);
const rms = (values: Float32Array) =>
  Math.sqrt(values.reduce((energy, value) => energy + value ** 2, 0) / values.length);

function pitch(values: Float32Array, rate: number) {
  const crossings: number[] = [];
  for (let frame = 1; frame < values.length; frame += 1) {
    const left = Number(values[frame - 1]);
    const right = Number(values[frame]);
    if (left <= 0 && right > 0) crossings.push(frame - 1 - left / (right - left));
  }
  return (rate * (crossings.length - 1)) / (Number(crossings.at(-1)) - Number(crossings[0]));
}

function component(values: Float32Array, rate: number, hz: number) {
  let sine = 0;
  let cosine = 0;
  for (const [index, value] of values.entries()) {
    const phase = (2 * Math.PI * hz * index) / rate;
    const weighted = value * (1 - Math.cos((2 * Math.PI * index) / values.length));
    sine += weighted * Math.sin(phase);
    cosine += weighted * Math.cos(phase);
  }
  return Math.hypot(sine, cosine) / values.length;
}

test.each([44_100, 48_000])(
  "renders a keyboard-authored harmonic at the performed key and distinguishes its equal-pitch control at %i Hz",
  async (rate) => {
    const browser = await openAudio();
    try {
      await browser.page.getByRole("application", { name: "Score", exact: true }).focus();
      const [request, { page: seven }] = await Promise.all([
        browser.page.waitForRequest(
          (request) => new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit",
        ),
        browser.change("7"),
      ]);
      const client = request.headers()["x-client"];
      if (!client) throw new Error("Missing browser session client.");
      const session = connect(browser, client);
      const harmonicButton = browser.page.getByRole("button", { name: "Natural harmonic", exact: true });
      const toggle = async () => {
        const [reply] = await Promise.all([
          browser.page.waitForResponse(
            (response) =>
              new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
          ),
          harmonicButton.press("Space"),
        ]);
        const { ok } = (await reply.json()) as { ok?: Submitted };
        if (ok?.reply.result !== "done") throw new Error("Harmonic toggle did not commit.");
        await browser.settle();
        return ok.page;
      };

      const sevenHarmonic = await toggle();
      expect(tone(sevenHarmonic, 1, "0", 1)).toMatchObject({
        note: tone(seven, 1, "0", 1).note,
        midi: 71,
        harmonic: { key: 83, touch: 7 },
      });
      const overtone = await session.preview(sevenHarmonic, rate);
      const cleared = await toggle();
      expect(tone(cleared, 1, "0", 1)).toEqual(tone(seven, 1, "0", 1));
      const duration = rate / 2;
      const length = duration + Math.round(0.05 * rate);
      const base = await session.preview(cleared, rate);
      expect(base.holds).toMatchObject([{ key: 71, start: 0, end: duration }]);
      expect(overtone.holds).toMatchObject([{ key: 83, start: 0, end: duration, harmonic: true }]);
      const [stoppedTone, harmonicTone] = await Promise.all([
        render(browser, { preview: base, length }),
        render(browser, { preview: overtone, length }),
      ]);
      expect(pitch(slice(stoppedTone, rate / 10, rate / 3), rate)).toBeCloseTo(493.883, 1);
      expect(pitch(slice(harmonicTone, rate / 10, rate / 3), rate)).toBeCloseTo(987.767, 1);

      const { page: twelve } = await browser.change("1", "2");
      const equalKey = await session.preview(twelve, rate);
      const twelveHarmonic = await toggle();
      expect(tone(twelveHarmonic, 1, "0", 1)).toMatchObject({ midi: 76, harmonic: { key: 76, touch: 12 } });
      const sameKeyHarmonic = await session.preview(twelveHarmonic, rate);
      const [triangle, sine] = await Promise.all([
        render(browser, { preview: equalKey, length }),
        render(browser, { preview: sameKeyHarmonic, length }),
      ]);
      const spectra = [triangle, sine].map((audio) => {
        const sustained = slice(audio, rate / 10, rate / 3);
        const hz = 659.255;
        expect(pitch(sustained, rate)).toBeCloseTo(hz, 1);
        expect(peak(audio.samples.subarray(0, audio.lead))).toBe(0);
        expect(peak(slice(audio, duration + 2))).toBe(0);
        expect(rms(sustained)).toBeGreaterThan(0.008);
        return component(sustained, rate, 3 * hz) / component(sustained, rate, hz);
      });
      expect(triangle.sources).toMatchObject([{ type: "triangle", start: 0, end: duration }]);
      expect(sine.sources).toMatchObject([{ type: "sine", start: 0, end: duration }]);
      expect(spectra[0]).toBeGreaterThan(0.1);
      expect(spectra[0]).toBeLessThan(0.12);
      expect(spectra[1]).toBeLessThan(0.002);
      expect(browser.complaints).toEqual([]);
      console.info(
        `${rate} Hz harmonic PCM ${JSON.stringify({ base: 71, performed: 83, equalPitchThirdPartialRatios: spectra })}`,
      );
    } finally {
      await browser.page.close();
    }
  },
);

test.each([44_100, 48_000])(
  "keeps Ghost pitched and a same-key companion independent within one route and across tracks at %i Hz",
  async (rate) => {
    const browser = await openAudio();
    try {
      const session = connect(browser);
      const blank = await session.open("guitar");
      const stopped = await session.edit(blank, fret(blank, 1, "0", 1, 3));
      const first = tone(stopped, 1, "0", 1).note;
      const single = await session.preview(stopped, rate);
      const ghostPage = await session.edit(stopped, mark(first, "ghost"));
      const ghost = await session.preview(ghostPage, rate);
      const chord = await session.edit(ghostPage, {
        do: "addFret",
        event: notesAt(ghostPage, 1, "0").event,
        stop: { string: 2, fret: 8 },
      });
      const ghostFirst = await session.preview(chord, rate);
      const ghostOther = await session.edit(
        chord,
        mark(first, "ghost", false),
        mark(tone(chord, 1, "0", 2).note, "ghost"),
      );
      const ghostSecond = await session.preview(ghostOther, rate);
      const duration = rate / 2;
      expect(ghost.holds).toEqual(single.holds.map((hold) => ({ ...hold, velocity: 40 })));
      for (const plan of [ghostFirst, ghostSecond]) {
        expect(plan.holds).toHaveLength(2);
        expect(plan.holds.map(({ key, start, end }) => [key, start, end])).toEqual([
          [67, 0, duration],
          [67, 0, duration],
        ]);
        expect(plan.holds.map(({ velocity }) => velocity).sort((a, b) => a - b)).toEqual([40, 80]);
        expect(plan.holds[0]?.part).toBe(plan.holds[1]?.part);
      }
      expect(ghostFirst.holds.map(({ velocity }) => velocity)).toEqual(
        ghostSecond.holds.map(({ velocity }) => velocity).reverse(),
      );

      const length = duration + rate / 20;
      const renderPlan = (preview: Preview) => render(browser, { preview, length });
      const [normal, quiet, unisonFirst, unisonSecond] = await Promise.all(
        [single, ghost, ghostFirst, ghostSecond].map(renderPlan),
      );
      if (!normal || !quiet || !unisonFirst || !unisonSecond) throw new Error("Missing rendered unison controls.");
      const steady = (audio: Rendered) => slice(audio, rate / 10, rate / 3);
      const normalRms = rms(steady(normal));
      const quietRatio = rms(steady(quiet)) / normalRms;
      const unisonRatios = [unisonFirst, unisonSecond].map((audio) => rms(steady(audio)) / normalRms);
      expect(pitch(steady(quiet), rate)).toBeCloseTo(391.995, 1);
      expect(quietRatio).toBeCloseTo(0.5, 6);
      for (const ratio of unisonRatios) expect(ratio).toBeCloseTo(1.5 / Math.sqrt(2), 6);
      for (const audio of [quiet, unisonFirst, unisonSecond]) {
        expect(audio.sources.map(({ type, start, end }) => [type, start, end])).toEqual(
          audio === quiet
            ? [["triangle", 0, duration]]
            : [
                ["triangle", 0, duration],
                ["triangle", 0, duration],
              ],
        );
        expect(peak(slice(audio, duration + 2))).toBe(0);
      }

      const duo = await session.open("guitarDuo");
      const originalDuo = await session.preview(duo, rate);
      const duoOwner = tone(duo, 1, "0", 1).note;
      const duoPage = await session.edit(duo, mark(duoOwner, "ghost"));
      const markedDuo = await session.preview(duoPage, rate);
      const opening = markedDuo.holds.filter(({ start }) => start === 0);
      expect(opening).toHaveLength(2);
      expect(opening.map(({ key }) => key)).toEqual([64, 64]);
      expect(new Set(opening.map(({ part }) => part)).size).toBe(2);
      const ghostDuo = opening.find(({ velocity }) => velocity === 40);
      if (!ghostDuo) throw new Error("Missing Ghost in the opening unison.");
      expect(markedDuo.holds).toEqual(
        originalDuo.holds.map((hold) =>
          hold.start === 0 && hold.part === ghostDuo.part ? { ...hold, velocity: 40 } : hold,
        ),
      );
      const [plainDuo, quietDuo] = await Promise.all(
        [originalDuo, markedDuo].map((preview) => render(browser, { preview, length: rate / 4 })),
      );
      if (!plainDuo || !quietDuo) throw new Error("Missing rendered guitar duo.");
      const duoRatio = rms(slice(quietDuo, rate / 10, rate / 5)) / rms(slice(plainDuo, rate / 10, rate / 5));
      expect(duoRatio).toBeCloseTo(0.75, 6);
      expect(browser.complaints).toEqual([]);
      console.info(`${rate} Hz Ghost PCM ${JSON.stringify({ quietRatio, unisonRatios, duoRatio })}`);
    } finally {
      await browser.page.close();
    }
  },
);

test.each([44_100, 48_000])(
  "renders all picking rates beside a real glide, half speed and fractional loop passes at %i Hz",
  async (rate) => {
    const browser = await openAudio();
    try {
      const session = connect(browser);
      const blank = await session.open("guitar");
      const short = await session.editAt(blank, 2, {
        do: "setMeter",
        staff: blank.staff,
        at: at(blank, 2),
        meter: { beats: 3, unit: 4 },
      });
      const placed = await session.edit(
        short,
        fret(short, 1, "0", 1, 0),
        fret(short, 1, "1", 1, 3),
        fret(short, 1, "2", 1, 4),
        fret(short, 1, "3", 1, 5, tripletEighth),
        fret(short, 2, "0", 1, 7),
        fret(short, 2, "2", 1, 6),
      );
      const linked = await session.edit(placed, {
        do: "setTransition",
        from: tone(placed, 1, "0", 1).note,
        to: tone(placed, 1, "1", 1).note,
        kind: "legatoSlide",
      });
      const marked = await session.edit(
        linked,
        mark(tone(linked, 1, "2", 1).note, "tremoloEighth"),
        mark(tone(linked, 1, "3", 1).note, "tremoloSixteenth"),
        mark(tone(linked, 2, "0", 1).note, "naturalHarmonic"),
        mark(tone(linked, 2, "2", 1).note, "tremoloThirtySecond"),
      );
      const speed = { startBar: 1, throughBar: null, percent: 50 } as const;
      const slow = await session.preview(marked, rate, speed);
      const edges = (key: number, positions: readonly number[]) =>
        positions.slice(1).map((end, index) => ({ key, start: positions[index], end }));
      const expected = [
        { key: 64, start: 0, end: rate, transition: { to: 1, kind: "legatoSlide" } },
        { key: 67, start: rate, end: 2 * rate },
        ...edges(68, [2 * rate, 2.5 * rate, 3 * rate]),
        ...edges(69, [3 * rate, 3 * rate + rate / 4, 3 * rate + rate / 3]),
        { key: 83, start: 4 * rate, end: 5 * rate, harmonic: true },
        ...edges(
          70,
          Array.from({ length: 9 }, (_, index) => Math.round(((48 + index) * rate) / 8)),
        ),
      ];
      expect(slow.holds).toMatchObject(expected);
      expect(slow.cursor?.[0]?.map(([onset]) => onset)).not.toContain("5/2");
      expect(slow.cursor?.[1]?.map(([onset]) => onset)).not.toContain("9/4");
      const slowSound = await render(browser, { preview: slow, scope: speed, length: Math.round(7.1 * rate) });
      expect(slowSound.sources).toMatchObject([
        { type: "triangle", start: 0, end: 2 * rate },
        ...expected.slice(2).map(({ key, start, end }) => ({ type: key === 83 ? "sine" : "triangle", start, end })),
      ]);
      expect(pitch(slice(slowSound, rate / 2, (3 * rate) / 4), rate)).toBeCloseTo(329.628, 1);
      expect(pitch(slice(slowSound, 1.2 * rate, 1.4 * rate), rate)).toBeCloseTo(391.995, 1);
      expect(pitch(slice(slowSound, 2.11 * rate, 2.25 * rate), rate)).toBeCloseTo(415.305, 1);
      for (const { start, end } of expected.slice(2)) {
        if (start === undefined) throw new Error("Missing expected picking attack.");
        const early = rms(slice(slowSound, start + rate * 0.004, start + rate * 0.012));
        const late = rms(slice(slowSound, end - rate * 0.002, end));
        expect(early).toBeGreaterThan(0.025);
        expect(late).toBeLessThan(early / 5);
      }
      expect(peak(slice(slowSound, 7 * rate + 2))).toBe(0);

      const scope = { startBar: 2, throughBar: 2, percent: rate === 44_100 ? 80 : 70 } as const;
      const loop = await session.preview(marked, rate, scope);
      expect(loop.practice?.mode).toBe("fractional");
      // One quarter is 5/8 seconds at 80%, or 5/7 at 70%. Bar 2 starts after four quarters.
      const divisor = scope.percent === 80 ? 64 : 56;
      const absolute = (eighths: number) => Math.round((5 * rate * eighths) / divisor);
      const origin = absolute(32);
      const edge = (steps: number) => absolute(32 + steps) - origin;
      const looped = await render(browser, { preview: loop, scope, length: edge(75), stopAt: edge(65) });
      const intervals = [0, 24].flatMap((pass) =>
        edges(
          70,
          Array.from({ length: 9 }, (_, index) => edge(pass + index + 16)),
        ),
      );
      const loopStrokes = looped.sources.filter(({ type }) => type === "triangle").slice(0, 16);
      expect(loopStrokes).toMatchObject(intervals.map(({ start, end }) => ({ start, end })));
      const harmonicPasses = looped.sources.filter(({ type }) => type === "sine");
      expect(harmonicPasses).toMatchObject([0, 24, 48].map((pass) => ({ start: edge(pass), end: edge(pass + 8) })));
      for (const { start } of harmonicPasses) {
        const held = slice(looped, start + rate / 10, start + rate / 4);
        expect(pitch(held, rate)).toBeCloseTo(987.767, 1);
        expect(component(held, rate, 2963.301) / component(held, rate, 987.767)).toBeLessThan(0.002);
      }
      for (const [index, { start, end }] of intervals.entries()) {
        const offset = Number(start);
        const before = index % 8 === 0 ? 0.01 * rate : 0.002 * rate;
        expect(rms(slice(looped, offset - before, offset))).toBeLessThan(0.002);
        expect(rms(slice(looped, offset + 0.004 * rate, offset + 0.012 * rate))).toBeGreaterThan(0.025);
        expect(rms(slice(looped, end - 0.002 * rate, end))).toBeLessThan(0.002);
      }
      expect(looped.stopped).toBeGreaterThanOrEqual(edge(65));
      expect(looped.stopped).toBeLessThan(edge(67));
      expect(peak(slice(looped, Number(looped.stopped) + 128))).toBe(0);
      expect(browser.complaints).toEqual([]);
      console.info(
        `${rate} Hz actual picking attacks at half speed and fractional loop ${JSON.stringify({ slow: slowSound.sources.slice(1), loopStrokes, harmonicPasses, stopped: looped.stopped })}`,
      );
    } finally {
      await browser.page.close();
    }
  },
);
