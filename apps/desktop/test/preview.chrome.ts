import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const transportModule = "/src/playback/transport.ts";

test.each([
  { rate: 44_100, release: 22_050, end: 88_200 },
  { rate: 48_000, release: 24_000, end: 96_000 },
])("renders the one-quarter guitar control at $rate Hz", async ({ rate, release, end }) => {
  const window = await desk.open();
  try {
    for (const [key, expected] of [
      [64, 329.6276],
      [66, 369.9944],
    ] as const) {
      // The exact timeline is also checked with the original guitar XML in the Rust tests.
      const preview: Preview = {
        session: "s1",
        revision: "0",
        rate,
        endFrame: end,
        holds: [{ key, velocity: 80, start: 0, end: release }],
        bars: [{ number: 1, start: 0, end }],
      };
      const result = await window.page.evaluate(
        async ({ path, preview, release }) => {
          const { transportFor }: typeof import("../src/playback/transport.ts") = await import(path);
          const { rate, endFrame } = preview;
          const leadFrames = Math.ceil(0.03 * rate);
          const context = new OfflineAudioContext(1, leadFrames + endFrame, rate);
          const transport = transportFor(context, preview, 1, false);
          transport.update();
          const all = (await context.startRendering()).getChannelData(0);
          transport.dispose();
          const samples = all.subarray(leadFrames);
          const prefix = all.subarray(0, leadFrames);
          const crossings: number[] = [];
          for (let frame = Math.floor(rate * 0.05); frame < release - rate * 0.05; frame += 1) {
            if (Number(samples[frame - 1]) <= 0 && Number(samples[frame]) > 0) crossings.push(frame);
          }
          const frequency = ((crossings.length - 1) * rate) / (Number(crossings.at(-1)) - Number(crossings[0]));
          const peak = samples.subarray(0, release).reduce((max, value) => Math.max(max, Math.abs(value)), 0);
          return {
            finite: all.every(Number.isFinite),
            zeroBefore: prefix.every((value) => value === 0),
            zeroAfter: samples.subarray(release).every((value) => value === 0),
            frames: samples.length,
            frequency,
            peak,
          };
        },
        { path: transportModule, preview, release },
      );
      expect(result).toMatchObject({ finite: true, zeroBefore: true, zeroAfter: true, frames: end });
      expect(result.peak).toBeGreaterThan(0.035);
      expect(result.peak).toBeLessThan(0.085);
      expect(Math.abs(result.frequency - expected) / expected).toBeLessThan(0.02);
      console.info(`${rate} Hz, MIDI ${key}: ${result.frequency.toFixed(2)} Hz, peak ${result.peak.toFixed(5)}`);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("restarts one overlapping voice at each bar loop and releases it at the exact boundary", async () => {
  const window = await desk.open();
  try {
    const result = await window.page.evaluate(async (path) => {
      const rate = 48_000;
      const lead = 1440;
      const length = 4800;
      const context = new OfflineAudioContext(1, lead + length * 3, rate);
      const { transportFor }: typeof import("../src/playback/transport.ts") = await import(path);
      const transport = transportFor(
        context,
        {
          rate,
          session: "s1",
          revision: "0",
          endFrame: 14_400,
          holds: [
            { key: 64, velocity: 80, start: 2400, end: 12_000 },
            { key: 72, velocity: 80, start: 9600, end: 14_400 },
          ],
          bars: [
            { number: 1, start: 0, end: 4800 },
            { number: 2, start: 4800, end: 9600 },
            { number: 3, start: 9600, end: 14_400 },
          ],
        },
        2,
        true,
      );
      transport.update();
      const scheduled = [0.06, 0.16].map((time) =>
        context.suspend(time).then(() => {
          transport.update();
          return context.resume();
        }),
      );
      const [rendered] = await Promise.all([context.startRendering(), ...scheduled]);
      const samples = rendered.getChannelData(0);
      transport.dispose();
      const first = samples.subarray(lead, lead + length);
      const second = samples.subarray(lead + length, lead + length * 2);
      const third = samples.subarray(lead + length * 2);
      return {
        finite: samples.every(Number.isFinite),
        peak: first.reduce((max, value) => Math.max(max, Math.abs(value)), 0),
        edges: [lead, lead + length, lead + length * 2].map((frame) => Math.abs(Number(samples[frame]))),
        last: [first, second, third].map((pass) => Math.abs(Number(pass.at(-1)))),
        passDifference: first.reduce(
          (max, value, frame) =>
            Math.max(max, Math.abs(value - Number(second[frame])), Math.abs(value - Number(third[frame]))),
          0,
        ),
      };
    }, transportModule);
    expect(result.finite).toBe(true);
    expect(result.peak).toBeGreaterThan(0.025);
    expect(result.edges.every((edge) => edge < 1e-6)).toBe(true);
    expect(result.last.every((edge) => edge < 1e-4)).toBe(true);
    expect(result.passDifference).toBeLessThan(1e-4);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
