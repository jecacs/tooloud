import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewHold } from "../src/playback/player.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test.each([44_100, 48_000])("measures fretted transition pitch, joint energy and attacks at %i Hz", async (rate) => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    const results = await page.evaluate(async (rate) => {
      const lead = Math.ceil(0.03 * rate);
      const cases = ["plain", "shiftSlide", "legatoSlide", "hammerOn", "pullOff"] as const;
      const duration = rate / 2;
      const endFrame = 2 * duration + Math.floor(0.05 * rate);
      const hz64 = 329.6275569;
      const hz67 = 391.995436;

      return Promise.all(
        cases.map(async (kind) => {
          const down = kind === "pullOff";
          const sourceHz = down ? hz67 : hz64;
          const destinationHz = down ? hz64 : hz67;
          const slide = kind === "shiftSlide" || kind === "legatoSlide";
          const joined = kind !== "plain" && kind !== "shiftSlide";
          const common = { part: "guitar", velocity: 100 };
          const holds: PreviewHold[] = [
            {
              ...common,
              key: down ? 67 : 64,
              start: 0,
              end: duration,
              ...(kind !== "plain" && { transition: { kind, to: 1 } }),
            },
            { ...common, key: down ? 64 : 67, start: duration, end: 2 * duration },
          ];
          const preview: Preview = {
            session: "s",
            revision: "0",
            rate,
            endFrame,
            bars: [{ number: 1, start: 0, end: endFrame }],
            holds,
          };
          const context = new OfflineAudioContext(1, lead + endFrame, rate);
          const transport = window.offlineTransportFor(context, preview, 1, false);
          let samples: Float32Array;
          try {
            transport.update();
            // The later picked attacks are beyond the initial lookahead.
            const updates = Array.from({ length: 14 }, (_, index) =>
              context.suspend(0.07 * (index + 1)).then(() => {
                transport.update();
                return context.resume();
              }),
            );
            const [audio] = await Promise.all([context.startRendering(), ...updates]);
            samples = audio.getChannelData(0);
          } finally {
            transport.dispose();
          }

          const crossings: number[] = [];
          for (let frame = lead + 1; frame < lead + 2 * duration; frame += 1) {
            const left = Number(samples[frame - 1]);
            const right = Number(samples[frame]);
            if (left <= 0 && right > 0) crossings.push((frame - 1 - left / (right - left) - lead) / rate);
          }
          function pitchError(from: number, to: number) {
            let maxError = 0;
            let cycles = 0;
            for (const [index, time] of crossings.entries()) {
              const previous = crossings[index - 1];
              if (previous === undefined || previous < from || time > to) continue;
              const center = (previous + time) / 2;
              const expected =
                center >= 0.5 ? destinationHz : sourceHz * 2 ** (slide ? Math.max(0, (center - 0.38) / 0.12) / 4 : 0);
              maxError = Math.max(maxError, Math.abs(1200 * Math.log2(1 / ((time - previous) * expected))));
              cycles += 1;
            }
            return { cycles, maxError };
          }
          function rms(from: number, to: number) {
            const slice = samples.subarray(lead + Math.round(from * rate), lead + Math.round(to * rate));
            return Math.sqrt(slice.reduce((energy, sample) => energy + sample * sample, 0) / slice.length);
          }
          const prior = crossings.findLast((time) => time < 0.5);
          const next = crossings.find((time) => time >= 0.5);
          if (prior === undefined || next === undefined) throw new Error("Missing samples at the joint.");
          // Integrate the known instantaneous frequency between the two crossings.
          const k = Math.log(2) / (4 * 0.12);
          const firstFraction = slide ? (destinationHz * -Math.expm1(k * (prior - 0.5))) / k : (0.5 - prior) * sourceHz;
          return {
            kind,
            joined,
            pitch: [
              pitchError(0.34, 0.38),
              pitchError(0.4, 0.419),
              pitchError(0.43, 0.45),
              pitchError(0.48, 0.4999),
              pitchError(0.5, 0.523),
            ],
            phaseError: Math.abs(1 - (firstFraction + (next - 0.5) * destinationHz)),
            joinEnergy: rms(0.498, 0.501) / rms(0.466, 0.481),
            attackEnergy: rms(0.504, 0.516) / rms(0.55, 0.57),
            quiet: samples.subarray(0, lead).every((sample) => sample === 0),
            tailQuiet: samples.subarray(lead + 2 * duration + 2).every((sample) => sample === 0),
            audible: rms(0.15, 0.18) > 0.01,
          };
        }),
      );
    }, rate);
    for (const result of results) {
      expect(result, result.kind).toMatchObject({ quiet: true, tailQuiet: true, audible: true });
      for (const probe of result.pitch) {
        expect(probe.cycles, result.kind).toBeGreaterThan(3);
        expect(probe.maxError, result.kind).toBeLessThan(3);
      }
      if (result.joined) {
        expect(result.phaseError, result.kind).toBeLessThan(0.04);
        expect(result.joinEnergy, result.kind).toBeGreaterThan(0.7);
        expect(result.attackEnergy, result.kind).toBeLessThan(1.2);
      } else {
        expect(result.joinEnergy, result.kind).toBeLessThan(0.5);
        expect(result.attackEnergy, result.kind).toBeGreaterThan(1.6);
      }
    }
    expect(complaints).toEqual([]);
    console.info(`OfflineAudioContext ${rate} Hz ${JSON.stringify(results)}`);
  } finally {
    await page.close();
  }
});

test("short clipped slides stay connected in the samples of successive fractional passes", async () => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    const result = await page.evaluate(async () => {
      const rate = 48_000;
      const lead = 1440;
      const scope = { startBar: 2, throughBar: 2, percent: 70 } as const;
      const preview: Preview = {
        session: "s",
        revision: "0",
        rate,
        endFrame: 8000,
        bars: [
          { number: 1, start: 0, end: 1000 },
          { number: 2, start: 1000, end: 3640 },
          { number: 3, start: 3640, end: 8000 },
        ],
        holds: [
          { part: "guitar", key: 64, velocity: 100, start: 600, end: 2920, transition: { kind: "legatoSlide", to: 1 } },
          { part: "guitar", key: 67, velocity: 80, start: 2920, end: 6000 },
        ],
        practice: {
          ...scope,
          first: 1,
          last: 1,
          peak: 1,
          mode: "fractional",
          phase: {
            whole: 2640,
            increment: 1,
            denominator: 3,
            bars: [1, 2],
            holds: [
              [2, 0],
              [0, 0],
            ],
          },
        },
      };
      const starts = [0, 2640, 5281, 7921, 10_561, 13_202];
      const joints = [1920, 4560, 7200, 9841, 12_481];
      const context = new OfflineAudioContext(1, lead + 13_202, rate);
      const transport = window.offlineTransportFor(context, preview, 2, true, 1, undefined, scope);
      try {
        transport.update();
        const updates = [0.06, 0.12, 0.18, 0.24].map((at) =>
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
        const passes = joints.map((join, index) => {
          const start = starts[index];
          const end = starts[index + 1];
          const prior = crossings.findLast((frame) => frame < join);
          const next = crossings.find((frame) => frame >= join);
          if (start === undefined || end === undefined || prior === undefined || next === undefined) {
            throw new Error("Missing rendered pass.");
          }
          const glideStart = (start + join) / 2;
          const destinationHz = 391.995436;
          const k = Math.log(2) / (4 * ((join - glideStart) / rate));
          const incoming = (destinationHz * -Math.expm1((k * (prior - join)) / rate)) / k;
          const phase = incoming + ((next - join) * destinationHz) / rate;
          let maxError = 0;
          let glideCycles = 0;
          for (const [index, frame] of crossings.entries()) {
            const previous = crossings[index - 1];
            if (previous === undefined || previous < glideStart || frame >= join) continue;
            const glide = ((frame + previous) / 2 - glideStart) / (join - glideStart);
            const expected = 329.6275569 * 2 ** (glide / 4);
            maxError = Math.max(maxError, Math.abs(1200 * Math.log2(rate / ((frame - previous) * expected))));
            glideCycles += 1;
          }
          const peak = (from: number, to: number) =>
            samples.subarray(lead + from, lead + to).reduce((max, value) => Math.max(max, Math.abs(value)), 0);
          const sourceSustain = peak(join - 320, join - 160);
          return {
            glideCycles,
            maxError,
            phaseError: Math.abs(1 - phase),
            destinationSustain: peak(join + 200, join + 430) / sourceSustain,
            wrapEnergy: peak(end - 8, end + 8) / sourceSustain,
          };
        });
        return { quiet: samples.subarray(0, lead).every((sample) => sample === 0), passes };
      } finally {
        transport.dispose();
      }
    });
    expect(result.quiet).toBe(true);
    for (const pass of result.passes) {
      expect(pass.glideCycles).toBeGreaterThan(5);
      expect(pass.maxError).toBeLessThan(2);
      expect(pass.phaseError).toBeLessThan(0.01);
      expect(pass.destinationSustain).toBeGreaterThan(0.76);
      expect(pass.destinationSustain).toBeLessThan(0.84);
      expect(pass.wrapEnergy).toBeLessThan(0.3);
    }
    expect(complaints).toEqual([]);
    console.info(`OfflineAudioContext fractional at 48 kHz ${JSON.stringify(result)}`);
  } finally {
    await page.close();
  }
});
