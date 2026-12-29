import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewHold } from "../src/playback/player.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test.each([44_100, 48_000])("measures a pre-bend, both release timings and adjacent unisons at %i Hz", async (rate) => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    const result = await page.evaluate(async (rate) => {
      const lead = Math.ceil(0.03 * rate);
      const duration = rate / 2;
      const endFrame = (11 * rate) / 10;
      const base = 391.995436;
      const notes = ([0, duration] as const).map(
        (start): PreviewHold => ({
          part: "guitar",
          key: 67,
          velocity: 100,
          start,
          end: start + duration,
        }),
      );
      const bends = notes.map(
        (hold, index): PreviewHold => ({
          ...hold,
          bend: [
            [0, 4],
            [index === 0 ? 25 : 75, 4],
            [100, 0],
          ],
        }),
      );
      const chord = notes.flatMap((note, index) => {
        const bent = bends[index];
        if (!bent) throw new Error("Missing unison.");
        return [note, bent];
      });
      async function render(holds: readonly PreviewHold[], muted = false): Promise<Float32Array> {
        const plan: Preview = {
          session: "s",
          revision: "0",
          rate,
          endFrame,
          bars: [{ number: 1, start: 0, end: endFrame }],
          holds,
        };
        const mix = muted ? new Map([["guitar", { muted: true, solo: false, volume: 100, pan: 0 }]]) : undefined;
        const context = new OfflineAudioContext(1, lead + endFrame, rate);
        const transport = window.offlineTransportFor(context, plan, 1, false, 1, mix);
        try {
          transport.update();
          const updates = Array.from({ length: 10 }, (_, index) =>
            context.suspend(0.07 * (index + 1)).then(() => {
              transport.update();
              return context.resume();
            }),
          );
          const [audio] = await Promise.all([context.startRendering(), ...updates]);
          return audio.getChannelData(0);
        } finally {
          transport.dispose();
        }
      }
      const [bent, plain, combined, muted] = await Promise.all([
        render(bends),
        render(notes),
        render(chord),
        render(chord, true),
      ]);

      function crossings(samples: Float32Array): number[] {
        const result: number[] = [];
        for (let frame = lead + 1; frame < lead + 2 * duration; frame += 1) {
          const left = Number(samples[frame - 1]);
          const right = Number(samples[frame]);
          if (left <= 0 && right > 0) result.push((frame - 1 - left / (right - left) - lead) / rate);
        }
        return result;
      }

      function centsIn(samples: readonly number[], from: number, to: number, expected: (time: number) => number) {
        let maxError = 0;
        let sum = 0;
        let cycles = 0;
        for (const [index, time] of samples.entries()) {
          const prior = samples[index - 1];
          if (prior === undefined || prior < from || time > to) continue;
          const cents = 1200 * Math.log2(1 / ((time - prior) * base));
          maxError = Math.max(maxError, Math.abs(cents - expected((time + prior) / 2)));
          sum += cents;
          cycles += 1;
        }
        return { cycles, maxError, mean: sum / cycles };
      }

      const bentCycles = crossings(bent);
      const plainCycles = crossings(plain);
      const early = (time: number) => Math.min(200, (200 * (0.5 - time)) / 0.375);
      const late = (time: number) => Math.min(200, (200 * (1 - time)) / 0.125);
      let mixError = 0;
      for (let frame = 0; frame < combined.length; frame += 1) {
        const expected = (Number(bent[frame]) + Number(plain[frame])) / Math.sqrt(2);
        mixError = Math.max(mixError, Math.abs(Number(combined[frame]) - expected));
      }
      const peak = (from: number, to: number) =>
        bent
          .subarray(lead + Math.round(from * rate), lead + Math.round(to * rate))
          .reduce((max, value) => Math.max(max, Math.abs(value)), 0);
      return {
        probes: [
          centsIn(bentCycles, 0.008, 0.035, early),
          centsIn(bentCycles, 0.24, 0.27, early),
          centsIn(bentCycles, 0.455, 0.475, early),
          centsIn(bentCycles, 0.508, 0.535, late),
          centsIn(bentCycles, 0.74, 0.77, late),
          centsIn(bentCycles, 0.955, 0.975, late),
          centsIn(plainCycles, 0.24, 0.27, () => 0),
          centsIn(plainCycles, 0.74, 0.77, () => 0),
        ],
        mixError,
        quietLead: combined.subarray(0, lead).every((sample) => sample === 0),
        quietTail: combined.subarray(lead + 2 * duration + 2).every((sample) => sample === 0),
        muted: muted.every((sample) => sample === 0),
        wrapRatio: peak(0.4997, 0.5003) / peak(0.475, 0.48),
        secondAttack: peak(0.503, 0.508) / peak(0.64, 0.65),
      };
    }, rate);
    for (const probe of result.probes) {
      expect(probe.cycles).toBeGreaterThan(5);
      expect(probe.maxError).toBeLessThan(3);
    }
    expect(result.probes[0]?.mean).toBeGreaterThan(198);
    expect(result.probes[1]?.mean).toBeLessThan(145);
    expect(result.probes[4]?.mean).toBeGreaterThan(198);
    expect(result.mixError).toBeLessThan(0.000001);
    expect(result.wrapRatio).toBeLessThan(0.18);
    expect(result.secondAttack).toBeGreaterThan(2);
    expect(result).toMatchObject({ quietLead: true, quietTail: true, muted: true });
    expect(complaints).toEqual([]);
    console.info(`Bend OfflineAudioContext ${rate} Hz ${JSON.stringify(result)}`);
  } finally {
    await page.close();
  }
});

test("samples a two-sided fractional loop through three distinct residues", async () => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    const result = await page.evaluate(async () => {
      const rate = 48_000;
      const lead = 1440;
      const scope = { startBar: 2, throughBar: 2, percent: 70 } as const;
      const plan: Preview = {
        session: "s",
        revision: "0",
        rate,
        endFrame: 8000,
        bars: [
          { number: 1, start: 0, end: 1000 },
          { number: 2, start: 1000, end: 4600 },
          { number: 3, start: 4600, end: 8000 },
        ],
        holds: [
          {
            part: "guitar",
            key: 67,
            velocity: 100,
            start: 400,
            end: 5000,
            bend: [
              [0, 4],
              [10, 8],
              [45, 10],
              [100, 0],
            ],
          },
        ],
        practice: {
          ...scope,
          first: 1,
          last: 1,
          peak: 1,
          mode: "fractional",
          phase: { whole: 3600, increment: 1, denominator: 3, bars: [1, 2], holds: [[2, 0]] },
        },
      };
      const context = new OfflineAudioContext(1, lead + 10_801, rate);
      const transport = window.offlineTransportFor(context, plan, 2, true, 1, undefined, scope);
      try {
        transport.update();
        const updates = [0.065, 0.13, 0.195].map((at) =>
          context.suspend(at).then(() => {
            transport.update();
            return context.resume();
          }),
        );
        const [audio] = await Promise.all([context.startRendering(), ...updates]);
        const samples = audio.getChannelData(0);
        const crossings: number[] = [];
        for (let frame = lead + 1; frame < samples.length; frame += 1) {
          const left = Number(samples[frame - 1]);
          const right = Number(samples[frame]);
          if (left <= 0 && right > 0) crossings.push(frame - 1 - left / (right - left) - lead);
        }
        const passes = [
          { from: 0, to: 3600, age: 600, duration: 4600 },
          { from: 3600, to: 7201, age: 599, duration: 4599 },
          { from: 7201, to: 10_801, age: 600, duration: 4599 },
        ];
        return passes.map(({ from, to, age, duration }) => {
          let rising = 0;
          let dropping = 0;
          let maxError = 0;
          for (const [index, frame] of crossings.entries()) {
            const previous = crossings[index - 1];
            if (previous === undefined || previous < from + 100 || frame >= to - 100) continue;
            const phase = ((frame + previous) / 2 - from + age) / duration;
            const cents = phase < 0.45 ? 400 + ((phase - 0.1) / 0.35) * 100 : (500 * (1 - phase)) / 0.55;
            if (Math.abs(phase - 0.45) < 0.03) continue;
            const measured = 1200 * Math.log2(rate / ((frame - previous) * 391.995436));
            maxError = Math.max(maxError, Math.abs(measured - cents));
            if (phase < 0.45) rising += 1;
            else dropping += 1;
          }
          return { rising, dropping, maxError };
        });
      } finally {
        transport.dispose();
      }
    });
    for (const pass of result) {
      expect(pass.rising).toBeGreaterThan(7);
      expect(pass.dropping).toBeGreaterThan(15);
      expect(pass.maxError).toBeLessThan(4);
    }
    expect(complaints).toEqual([]);
    console.info(`Bend fractional OfflineAudioContext 48000 Hz ${JSON.stringify(result)}`);
  } finally {
    await page.close();
  }
});
