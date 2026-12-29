import { randomUUID } from "node:crypto";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { PracticeScope } from "../src/playback/practice.ts";
import type { Page, Submitted } from "../src/session/protocol.ts";
import { type Window as BrowserWindow, Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const step = { base: "quarter", dots: 0 };
const view = { first: 1, count: 8, voice: 1, step };
const alternate = { kind: "alternate", start: 1, first: 2, second: 3, last: 3 };

async function exercise(browser: BrowserWindow) {
  const headers = { "x-client": randomUUID() };
  const path = new URL("/session", browser.page.url()).href;
  const send = async <T>(data: object): Promise<T> => {
    const response = await browser.page.request.post(path, { headers, data });
    const answer = (await response.json()) as { ok?: T; error?: { reason: string; message: string } };
    if (!answer.ok) throw new Error(JSON.stringify(answer));
    return answer.ok;
  };
  let page = await send<Page>({ call: "open", score: "guitar", page: view });
  const point = (number: number) => {
    const measure = page.score.measures[number - 1]?.measure;
    if (!measure) throw new Error(`Missing written bar ${number}.`);
    return { number, measure };
  };
  const submit = async (action: object, bar = 1, onset = "0") => {
    const { session, revision } = page.score;
    const { reply, page: next } = await send<Submitted>({
      call: "submit",
      page: { ...view, staff: page.staff, caret: { measure: point(bar).measure, onset } },
      intent: { session, expected: revision, operation: randomUUID().replaceAll("-", ""), action },
    });
    if (reply.result !== "done" || reply.change.kind !== "edited") throw new Error(JSON.stringify(reply));
    page = next;
  };
  const edit = (edits: readonly object[], bar = 1, onset = "0") => submit({ do: "edit", edits }, bar, onset);
  const note = (bar: number, onset: string) => {
    const cell = page.score.parts[0]?.staves[0]?.bars[bar - 1]?.voices[0]?.cells.find((cell) => cell.onset === onset);
    const note = cell?.kind === "notes" && cell.notes[0];
    if (!note) throw new Error(`Missing note in bar ${bar} at ${onset}.`);
    return note.note;
  };
  return {
    fourBars: () => submit({ do: "bars", command: "delete", from: point(5), to: point(8) }, 5),
    edit,
    note,
    fret: (bar: number, onset: string, fret: number) => ({
      do: "insertFret",
      at: { staff: page.staff, voice: 1, measure: point(bar).measure, onset },
      value: step,
      stop: { string: 1, fret },
    }),
    meter: (number: number, beats: number, unit: number) =>
      edit([{ do: "setMeter", staff: page.staff, at: point(number), meter: { beats, unit } }], number),
    repeat: (section: object) => edit([{ do: "setRepeatSection", staff: page.staff, at: point(1), section }]),
    preview: (rate: number, practice?: PracticeScope) =>
      send<Preview>({ call: "preview", session: page.score.session, revision: page.score.revision, rate, practice }),
  };
}

interface Render {
  readonly preview: Preview;
  readonly scope?: PracticeScope;
  /** Expected rendered duration and count-in offset, supplied by the musical fixture. */
  readonly length: number;
  readonly countIn?: number;
  /** Frames relative to the end of the count-in. */
  readonly notes?: readonly number[];
  readonly joins?: readonly number[];
  readonly clicksOnly?: boolean;
  readonly stopAt?: number;
}

async function render(browser: BrowserWindow, input: Render) {
  return browser.page.evaluate(
    async ({ preview, scope, length, countIn = 0, notes = [], joins = [], clicksOnly, stopAt }) => {
      const { rate } = preview;
      const lead = Math.ceil(0.03 * rate);
      const origin = lead + countIn;
      const context = new OfflineAudioContext(1, lead + length + Math.round(0.1 * rate), rate);
      const throughBar = scope?.throughBar;
      const loop = throughBar == null ? false : { throughBar };
      const mutedTracks = clicksOnly
        ? new Map(preview.holds.map(({ part }) => [part, { muted: true, solo: false, volume: 100, pan: 0 }]))
        : undefined;
      const transport = window.offlineTransportFor(context, preview, scope?.startBar ?? 1, loop, 1, mutedTracks, scope);
      const counts: number[] = [];
      const positions: {
        bar: number;
        occurrence: number;
        frame: number;
        beats: number | null;
        progress: number;
        tempo: string;
      }[] = [];
      let stopFrame: number | undefined;
      let ended = false;
      const update = () => {
        const now = Math.round(context.currentTime * rate);
        if (stopAt !== undefined && now >= origin + stopAt) {
          if (stopFrame === undefined) {
            stopFrame = now;
            transport.dispose();
          }
          return;
        }
        const position = transport.update();
        if (!position) {
          ended = true;
        } else if (position.bar === null) {
          if (counts.at(-1) !== position.countBeat) counts.push(position.countBeat);
        } else if (now >= origin) {
          const { bar, cursor, progress, performed } = position;
          if (!cursor || !performed) throw new Error("Missing performed cursor or meter.");
          if (positions.at(-1)?.occurrence !== cursor.occurrence) {
            positions.push({
              bar,
              occurrence: cursor.occurrence,
              frame: cursor.frame,
              beats: performed.meter?.beats ?? null,
              progress,
              tempo: performed.quarterTempo,
            });
          }
        }
      };
      let samples: Float32Array;
      try {
        update();
        const cadence = 0.075;
        const updates = Array.from({ length: Math.floor((context.length / rate - 0.004) / cadence) }, (_, index) =>
          context.suspend(cadence * (index + 1)).then(() => {
            update();
            return context.resume();
          }),
        );
        const [audio] = await Promise.all([context.startRendering(), ...updates]);
        samples = audio.getChannelData(0);
      } finally {
        transport.dispose();
      }
      const rms = (channel: Float32Array) =>
        Math.sqrt(channel.reduce((sum, sample) => sum + sample ** 2, 0) / channel.length);
      const range = (frame: number, from: number, to: number) =>
        samples.subarray(frame + Math.round(from * rate), frame + Math.round(to * rate));
      const tones = notes.map((onset) => {
        const at = origin + onset;
        const clip = range(at, 0.078, 0.194);
        const crossings: number[] = [];
        for (let frame = 1; frame < clip.length; frame += 1) {
          const left = Number(clip[frame - 1]);
          const right = Number(clip[frame]);
          if (left <= 0 && right > 0) crossings.push(frame - 1 - left / (right - left));
        }
        const frequency = (rate * (crossings.length - 1)) / (Number(crossings.at(-1)) - Number(crossings[0]));
        return {
          frequency,
          energy: rms(clip),
          before: rms(range(at, -0.02, 0)),
          attack: range(at, 0, 0.03).findIndex((sample) => Math.abs(sample) > 0.001),
        };
      });
      const jointEnergy = joins.map((frame) => {
        const at = origin + frame;
        return rms(range(at, -0.002, 0.001)) / rms(range(at, -0.034, -0.019));
      });
      const clicks: { frame: number; energy: number }[] = [];
      if (clicksOnly) {
        let prior = -rate;
        for (let frame = 0; frame < samples.length; frame += 1) {
          if (Math.abs(Number(samples[frame])) < 0.001) continue;
          if (frame - prior > rate * 0.04) {
            clicks.push({ frame: frame - lead, energy: rms(range(frame, 0, 0.012)) });
          }
          prior = frame;
        }
      }
      return {
        tones,
        jointEnergy,
        clicks,
        positions,
        counts,
        ended,
        stopFrame,
        beforeLead: samples.subarray(0, lead).every((sample) => sample === 0),
        silentAfterStop: stopFrame !== undefined && samples.subarray(stopFrame + 128).every((sample) => sample === 0),
      };
    },
    input,
  );
}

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

function expectPitches(tones: Awaited<ReturnType<typeof render>>["tones"], keys: readonly number[]) {
  expect(tones).toHaveLength(keys.length);
  for (const [index, tone] of tones.entries()) {
    const hz = 440 * 2 ** ((Number(keys[index]) - 69) / 12);
    expect(Math.abs(1200 * Math.log2(tone.frequency / hz))).toBeLessThan(3);
    expect(tone.energy).toBeGreaterThan(0.01);
  }
}

test.each([44_100, 48_000])("renders the written fret change on both visits at %i Hz", async (rate) => {
  const browser = await openAudio();
  try {
    const riff = await exercise(browser);
    await riff.fourBars();
    await riff.edit([0, 2, 6, 9].map((fret, index) => riff.fret(index + 1, "0", fret)));
    const note = riff.note(1, "0");
    const plain = await riff.preview(rate);
    await riff.repeat(alternate);
    const before = await riff.preview(rate);
    await riff.edit([{ do: "changeFret", note, stop: { string: 1, fret: 3 } }]);
    expect(riff.note(1, "0")).toBe(note);
    const after = await riff.preview(rate);
    for (const { preview, order, keys } of [
      { preview: plain, order: [1, 2, 3, 4], keys: [64, 66, 70, 73] },
      { preview: before, order: [1, 2, 1, 3, 4], keys: [64, 66, 64, 70, 73] },
      { preview: after, order: [1, 2, 1, 3, 4], keys: [67, 66, 67, 70, 73] },
    ]) {
      const notes = order.map((_, index) => 2 * rate * index);
      const length = 2 * rate * order.length;
      expect(preview.bars.map(({ number, start }) => [number, start])).toEqual(
        order.map((number, i) => [number, notes[i]]),
      );
      expect(preview.endFrame).toBe(length);
      const audio = await render(browser, { preview, length, notes });
      expectPitches(audio.tones, keys);
      expect(audio.positions.map(({ bar, occurrence }) => [bar, occurrence])).toEqual(order.map((bar, i) => [bar, i]));
      expect(audio.beforeLead).toBe(true);
      expect(audio.ended).toBe(true);
      for (const tone of audio.tones.slice(1)) {
        expect(tone.before).toBe(0);
        expect(tone.attack).toBeGreaterThanOrEqual(0);
        expect(tone.attack).toBeLessThan(rate * 0.003);
      }
      console.info("Offline alternate endings", { rate, order, hertz: audio.tones.map(({ frequency }) => frequency) });
    }
    expect(browser.complaints).toEqual([]);
  } finally {
    await browser.page.close();
  }
});

test.each([
  { rate: 44_100, percent: 50 },
  { rate: 48_000, percent: 100 },
] as const)("renders repeated joins, mixed pulses and Stop at $rate Hz and $percent%", async ({ rate, percent }) => {
  const browser = await openAudio();
  try {
    const riff = await exercise(browser);
    await riff.fourBars();
    await riff.edit([riff.fret(1, "0", 0), riff.fret(1, "1", 5), riff.fret(2, "0", 2), riff.fret(3, "0", 4)]);
    await riff.meter(2, 3, 4);
    await riff.meter(3, 6, 8);
    await riff.repeat(alternate);

    const scale = (rate * 50) / percent;
    const frames = (quarters: readonly number[]) => quarters.map((quarter) => quarter * scale);
    const scope = { startBar: 1, throughBar: null, percent } as const;
    const renderPhrase = async () =>
      render(browser, {
        preview: await riff.preview(rate, scope),
        scope,
        length: 18 * scale,
        notes: frames([0, 1, 4, 7, 8, 11]),
        joins: frames([1, 8]),
      });
    const picked = await renderPhrase();
    await riff.edit([{ do: "setTransition", from: riff.note(1, "0"), to: riff.note(1, "1"), kind: "hammerOn" }]);
    const linked = await renderPhrase();
    for (const audio of [picked, linked]) expectPitches(audio.tones, [64, 69, 66, 64, 69, 68]);
    for (const energy of picked.jointEnergy) expect(energy).toBeLessThan(0.65);
    for (const energy of linked.jointEnergy) expect(energy).toBeGreaterThan(0.65);
    const seen = linked.positions.map(({ bar, occurrence, beats, tempo }) => [bar, occurrence, beats, tempo]);
    expect(seen).toEqual([
      [1, 0, 4, String((120 * percent) / 100)],
      [2, 1, 3, String((120 * percent) / 100)],
      [1, 2, 4, String((120 * percent) / 100)],
      [3, 3, 6, String((120 * percent) / 100)],
      [4, 4, 4, String((120 * percent) / 100)],
    ]);
    const starts = frames([0, 4, 7, 11, 14]);
    const ends = frames([4, 7, 11, 14, 18]);
    for (const { occurrence, frame, progress } of linked.positions) {
      const start = Number(starts[occurrence]);
      expect(frame).toBeGreaterThanOrEqual(start);
      expect(frame - start).toBeLessThan(rate * 0.08);
      expect(progress).toBeCloseTo((frame - start) / (Number(ends[occurrence]) - start), 10);
    }

    const withClicks = { ...scope, click: "both" } as const;
    const preview = await riff.preview(rate, withClicks);
    expect(preview.practice?.beatCounts).toEqual([4, 3, 4, 2, 4]);
    const clicked = await render(browser, {
      preview,
      scope: withClicks,
      length: 22 * scale,
      countIn: 4 * scale,
      clicksOnly: true,
    });
    const expected = frames([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16.5, 18, 19, 20, 21]);
    expect(clicked.counts).toEqual([0, 1, 2, 3, 4]);
    expect(clicked.clicks).toHaveLength(expected.length);
    const accent = Number(clicked.clicks[0]?.energy);
    const downbeats = new Set([0, 4, 8, 11, 15, 17]);
    for (const [index, click] of clicked.clicks.entries()) {
      expect(Math.abs(click.frame - Number(expected[index]))).toBeLessThan(8);
      expect(click.energy).toBeGreaterThan(0.005);
      if (downbeats.has(index)) expect(click.energy / accent).toBeCloseTo(1, 2);
      else {
        expect(click.energy / accent).toBeGreaterThan(0.5);
        expect(click.energy / accent).toBeLessThan(0.65);
      }
    }

    const loop = { ...withClicks, throughBar: 2 };
    const loopPreview = await riff.preview(rate, loop);
    expect(loopPreview.bars).toEqual(preview.bars);
    expect(loopPreview.practice).toMatchObject({ first: 0, last: 1 });
    const loopAudio = await render(browser, {
      preview: loopPreview,
      scope: loop,
      length: 20 * scale,
      countIn: 4 * scale,
      notes: frames([0, 1, 4, 7, 8, 11]),
      stopAt: 14.3 * scale,
    });
    expectPitches(loopAudio.tones, [64, 69, 66, 64, 69, 66]);
    expect(loopAudio.positions.map(({ bar, occurrence }) => [bar, occurrence])).toEqual([
      [1, 0],
      [2, 1],
      [1, 0],
      [2, 1],
      [1, 0],
    ]);
    expect(loopAudio.counts).toEqual([0, 1, 2, 3, 4]);
    expect(loopAudio.silentAfterStop).toBe(true);
    expect(browser.complaints).toEqual([]);
    console.info("Offline mixed repeats", {
      rate,
      percent,
      seen,
      joins: [picked.jointEnergy, linked.jointEnergy],
      clicks: clicked.clicks.map(({ frame }) => frame),
      stop: loopAudio.stopFrame,
    });
  } finally {
    await browser.page.close();
  }
});

test("renders all three cross-bar Hammer-ons in a counted repeat", async () => {
  const browser = await openAudio();
  try {
    const rate = 48_000;
    const q = rate / 2;
    const riff = await exercise(browser);
    await riff.fourBars();
    await riff.edit([riff.fret(1, "3", 0), riff.fret(2, "0", 5)]);
    await riff.repeat({ kind: "counted", start: 1, end: 2, times: 3 });
    const from = riff.note(1, "3");
    const to = riff.note(2, "0");
    const phrases = {
      length: 32 * q,
      notes: [3, 4, 11, 12, 19, 20].map((beat) => beat * q),
      joins: [4, 12, 20].map((beat) => beat * q),
    };
    const separate = await riff.preview(rate);
    await riff.edit([{ do: "setTransition", from, to, kind: "hammerOn" }], 1, "3");
    const linked = await riff.preview(rate);
    expect(linked.holds.map((hold) => hold.transition?.to ?? null)).toEqual([1, null, 3, null, 5, null]);
    expect(separate.holds.map((hold) => hold.transition ?? null)).toEqual(Array(6).fill(null));
    const picked = await render(browser, { ...phrases, preview: separate });
    const joined = await render(browser, { ...phrases, preview: linked });
    expectPitches(picked.tones, [64, 69, 64, 69, 64, 69]);
    expectPitches(joined.tones, [64, 69, 64, 69, 64, 69]);
    for (const [visit, energy] of joined.jointEnergy.entries()) {
      expect(energy).toBeGreaterThan(0.65);
      expect(picked.jointEnergy[visit]).toBeLessThan(0.65);
    }
    for (const index of [0, 2, 4]) {
      const first = joined.tones[index];
      expect(first?.before).toBe(0);
      expect(first?.attack).toBeGreaterThanOrEqual(0);
      expect(first?.attack).toBeLessThan(rate * 0.003);
    }
    expect(joined.positions.map(({ bar }) => bar)).toEqual([1, 2, 1, 2, 1, 2, 3, 4]);
    expect(browser.complaints).toEqual([]);
    console.info("Offline counted cross-bar joins", { separate: picked.jointEnergy, joined: joined.jointEnergy });
  } finally {
    await browser.page.close();
  }
});
