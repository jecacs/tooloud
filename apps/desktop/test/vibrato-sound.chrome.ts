import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewHold } from "../src/playback/player.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const offlineTransport = { url: "/test/chrome/offline-transport.ts", type: "module" };

test.each([44_100, 48_000])("measures vibrato, shared bar motion and independent unisons at %i Hz", async (rate) => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag(offlineTransport);
    const result = await page.evaluate(async (rate) => {
      const lead = Math.ceil(0.03 * rate);
      const start = Math.round(0.013 * rate);
      const end = start + Math.round(1.33 * rate);
      const endFrame = end + Math.round(0.02 * rate);
      const reference: PreviewHold = { part: "guitar", key: 76, velocity: 80, start, end };
      const cases = [
        { name: "plain", hold: { ...reference, part: "other" }, note: 0, bar: 0 },
        { name: "slight note", hold: { ...reference, vibrato: "slight" }, note: 15, bar: 0 },
        { name: "wide note", hold: { ...reference, vibrato: "wide" }, note: 35, bar: 0 },
        { name: "slight bar", hold: { ...reference, tremoloBarVibrato: "slight" }, note: 0, bar: 25 },
        { name: "wide bar", hold: { ...reference, tremoloBarVibrato: "wide" }, note: 0, bar: 55 },
        {
          name: "combined",
          hold: { ...reference, vibrato: "wide", tremoloBarVibrato: "slight" },
          note: 35,
          bar: 25,
        },
      ] as const;

      async function render(holds: readonly PreviewHold[], level = 1) {
        const preview: Preview = {
          session: "s1",
          revision: "0",
          rate,
          endFrame,
          holds,
          bars: [{ number: 1, start: 0, end: endFrame }],
        };
        const context = new OfflineAudioContext(1, lead + endFrame, rate);
        const transport = window.offlineTransportFor(context, preview, 1, false, level);
        try {
          transport.update();
          return (await context.startRendering()).getChannelData(0);
        } finally {
          transport.dispose();
        }
      }

      function measure(samples: Float32Array, note: number, bar: number) {
        const attacks = lead + start;
        const measurements: { time: number; cents: number }[] = [];
        let previous: number | undefined;
        for (let frame = attacks + Math.ceil(0.1 * rate); frame < attacks + Math.floor(1.29 * rate); frame += 1) {
          const left = Number(samples[frame - 1]);
          const right = Number(samples[frame]);
          if (left > 0 || right <= 0) continue;
          const crossing = frame - 1 - left / (right - left);
          if (previous !== undefined) {
            const time = ((crossing + previous) / 2 - attacks) / rate;
            const hz = rate / (crossing - previous);
            // Equal-tempered E5, independent of the oscillator setup.
            measurements.push({ time, cents: 1200 * Math.log2(hz / 659.2551138) });
          }
          previous = crossing;
        }
        let maxError = 0;
        let positive = Number.NEGATIVE_INFINITY;
        let negative = Number.POSITIVE_INFINITY;
        let last: (typeof measurements)[number] | undefined;
        const rising: number[] = [];
        for (const point of measurements) {
          const expected = note * Math.sin(10 * Math.PI * point.time) + bar * Math.sin(8 * Math.PI * point.time);
          maxError = Math.max(maxError, Math.abs(point.cents - expected));
          positive = Math.max(positive, point.cents);
          negative = Math.min(negative, point.cents);
          if (last && last.cents <= 0 && point.cents > 0) {
            rising.push(last.time + ((point.time - last.time) * -last.cents) / (point.cents - last.cents));
          }
          last = point;
        }
        const firstCrossing = rising[0];
        const lastCrossing = rising.at(-1);
        return {
          points: measurements.length,
          maxError,
          positive,
          negative,
          modulationHz:
            firstCrossing !== undefined && lastCrossing !== undefined && rising.length >= 2
              ? (rising.length - 1) / (lastCrossing - firstCrossing)
              : null,
        };
      }

      const individual = [];
      for (const { name, hold, note, bar } of cases) {
        const samples = await render([hold]);
        individual.push({
          name,
          ...measure(samples, note, bar),
          finite: samples.every(Number.isFinite),
          quiet:
            samples.subarray(0, lead + start).every((sample) => sample === 0) &&
            samples.subarray(lead + end).every((sample) => sample === 0),
        });
      }

      const mixedHolds = [cases[0].hold, cases[3].hold, cases[5].hold];
      const mixed = await render(mixedHolds);
      const isolated = await Promise.all(mixedHolds.map((hold) => render([hold], 1 / Math.sqrt(mixedHolds.length))));
      let blendError = 0;
      let blendPeak = 0;
      for (const [frame, sample] of mixed.entries()) {
        const sum = isolated.reduce((total, samples) => total + Number(samples[frame]), 0);
        blendError = Math.max(blendError, Math.abs(sample - sum));
        blendPeak = Math.max(blendPeak, Math.abs(sample));
      }
      return { individual, blendError, blendPeak };
    }, rate);
    const targets = [
      { peak: 0, hz: 0 },
      { peak: 15, hz: 5 },
      { peak: 35, hz: 5 },
      { peak: 25, hz: 4 },
      { peak: 55, hz: 4 },
      { peak: 0, hz: 0 },
    ];
    expect(result.individual).toHaveLength(targets.length);
    for (const [index, measured] of result.individual.entries()) {
      const target = targets[index];
      if (!target) throw new Error("Missing pitch target.");
      expect(measured, measured.name).toMatchObject({ finite: true, quiet: true });
      expect(measured.points, measured.name).toBeGreaterThan(700);
      expect(measured.maxError, measured.name).toBeLessThan(0.7);
      if (target.hz !== 0) {
        expect(Math.abs(Number(measured.modulationHz) - target.hz), measured.name).toBeLessThan(0.02);
        expect(Math.abs(measured.positive - target.peak), measured.name).toBeLessThan(0.6);
        expect(Math.abs(measured.negative + target.peak), measured.name).toBeLessThan(0.6);
      }
    }
    expect(result.blendPeak).toBeGreaterThan(0.04);
    expect(result.blendError).toBeLessThan(2e-6);
    expect(complaints).toEqual([]);
    console.info(`OfflineAudioContext ${rate} Hz ${JSON.stringify(result)}`);
  } finally {
    await page.close();
  }
});

interface MountedSignal {
  readonly kind: "triangle" | "pitch motion" | "stroke";
  readonly at: number;
  readonly offset: number;
  readonly cents: number;
}

declare global {
  interface Window {
    vibratoSignals: MountedSignal[];
    vibratoContextClosed: boolean;
    vibratoRetiredControls: number;
  }
}

test("mounted Play and Stop schedule both marked unisons and keep a Dead sibling unpitched", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const inspector = page.getByRole("complementary", { name: "Inspector" });
    const previewPitch = inspector
      .locator("dt", { hasText: /^Preview pitch$/ })
      .locator("xpath=following-sibling::dd[1]");
    await inspector.getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    await window.change("ArrowDown", "5", "Enter");
    await button("Wide vibrato").click();
    await window.settle();
    await window.change("ArrowDown", "9", "Enter");
    await button("Dead note").click();
    await window.settle();
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await button("Slight vibrato").click();
    await window.settle();
    await button("Wide tremolo-bar vibrato").click();
    await window.settle();
    expect(await previewPitch.innerText()).toBe("Note and tremolo-bar vibrato");
    await window.press("ArrowDown", "ArrowDown");
    expect(await previewPitch.innerText()).toBe("Unpitched");

    await page.evaluate(() => {
      const noop = () => {};
      const node = () => ({ connect: noop, disconnect: noop });
      globalThis.window.vibratoSignals = [];
      globalThis.window.vibratoContextClosed = false;
      globalThis.window.vibratoRetiredControls = 0;
      class RecordingOutput {
        readonly sampleRate = 48_000;
        readonly currentTime = 0;
        readonly destination = {};
        state = "suspended";
        onstatechange: (() => void) | null = null;
        async resume() {
          this.state = "running";
        }
        async close() {
          this.state = "closed";
          globalThis.window.vibratoContextClosed = true;
        }
        createGain() {
          return {
            ...node(),
            gain: {
              value: 0,
              cancelScheduledValues: noop,
              setValueAtTime: noop,
              linearRampToValueAtTime: noop,
              exponentialRampToValueAtTime: noop,
            },
          };
        }
        createChannelMerger() {
          return node();
        }
        createOscillator() {
          return {
            ...node(),
            frequency: { value: 0 },
            detune: { value: 0 },
            start(at: number) {
              globalThis.window.vibratoSignals.push({ kind: "triangle", at, offset: 0, cents: 0 });
            },
            stop: noop,
          };
        }
        createBuffer(channels: number, length: number, sampleRate: number) {
          return new AudioBuffer({ numberOfChannels: channels, length, sampleRate });
        }
        createBufferSource() {
          return {
            ...node(),
            buffer: null as AudioBuffer | null,
            loop: false,
            start(at: number, offset = 0) {
              globalThis.window.vibratoSignals.push({
                kind: this.loop ? "pitch motion" : "stroke",
                at,
                offset,
                cents: this.loop ? Number(this.buffer?.getChannelData(0)[2400]) : 0,
              });
            },
            stop(when?: number) {
              if (this.loop && when === undefined) globalThis.window.vibratoRetiredControls += 1;
            },
          };
        }
      }
      Object.defineProperty(globalThis, "AudioContext", { configurable: true, value: RecordingOutput });
    });

    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
      ),
      button("Play MIDI preview").click(),
    ]);
    const { ok }: { ok: Preview } = await response.json();
    const opening = ok.holds.filter(({ start }) => start === 0);
    expect(opening).toHaveLength(4);
    expect(opening).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ key: 64, vibrato: "slight", tremoloBarVibrato: "wide" }),
        expect.objectContaining({ key: 64, vibrato: "wide", tremoloBarVibrato: "wide" }),
        expect.objectContaining({ dead: true }),
      ]),
    );
    expect(opening.find(({ dead }) => dead)).not.toHaveProperty("tremoloBarVibrato");
    await expect.poll(() => button("Stop MIDI preview").isEnabled()).toBe(true);
    await expect.poll(() => page.evaluate(() => globalThis.window.vibratoSignals.length)).toBe(6);
    const signals = await page.evaluate(() => globalThis.window.vibratoSignals);
    expect(signals.every(({ at, offset }) => at === 0.03 && offset === 0)).toBe(true);
    expect(signals.filter(({ kind }) => kind === "triangle")).toHaveLength(3);
    expect(signals.filter(({ kind }) => kind === "stroke")).toHaveLength(1);
    expect(
      signals
        .filter(({ kind }) => kind === "pitch motion")
        .map(({ cents }) => Number(cents.toFixed(3)))
        .sort(),
    ).toEqual([67.308, 87.308]);

    await button("Stop MIDI preview").click();
    expect(await button("Play MIDI preview").isEnabled()).toBe(true);
    expect(
      await page.evaluate(() => [globalThis.window.vibratoContextClosed, globalThis.window.vibratoRetiredControls]),
    ).toEqual([true, 2]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the clipped onset renders at the original phase, while the next attack starts its own wave", async () => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag(offlineTransport);
    const measured = await page.evaluate(async () => {
      const rate = 48_000;
      const lead = 1440;
      const context = new OfflineAudioContext(1, lead + 14_400, rate);
      const note = { part: "guitar", key: 76, velocity: 80, vibrato: "wide" } as const;
      const preview: Preview = {
        session: "s1",
        revision: "0",
        rate,
        endFrame: 74_400,
        bars: [
          { number: 1, start: 0, end: 60_000 },
          { number: 2, start: 60_000, end: 74_400 },
        ],
        holds: [
          { ...note, start: 52_800, end: 67_200 },
          { ...note, start: 67_200, end: 74_400 },
        ],
      };
      const transport = window.offlineTransportFor(context, preview, 2, false);
      try {
        transport.update();
        const scheduled = context.suspend(0.1).then(() => {
          transport.update();
          return context.resume();
        });
        const [audio] = await Promise.all([context.startRendering(), scheduled]);
        const samples = audio.getChannelData(0);
        const estimate = (attack: number) => {
          const crossings: number[] = [];
          for (let frame = attack + 288; frame < attack + 672; frame += 1) {
            const left = Number(samples[frame - 1]);
            const right = Number(samples[frame]);
            if (left <= 0 && right > 0) crossings.push(frame - 1 - left / (right - left));
          }
          const hz = ((crossings.length - 1) * rate) / (Number(crossings.at(-1)) - Number(crossings[0]));
          return 1200 * Math.log2(hz / 659.2551138);
        };
        return [estimate(lead), estimate(lead + 7200)];
      } finally {
        transport.dispose();
      }
    });
    expect(measured[0]).toBeGreaterThan(-35);
    expect(measured[0]).toBeLessThan(-31);
    expect(measured[1]).toBeGreaterThan(8);
    expect(measured[1]).toBeLessThan(14);
    expect(complaints).toEqual([]);
    console.info(`OfflineAudioContext clipped and fresh E5 at 48 kHz: ${JSON.stringify(measured)} cents`);
  } finally {
    await page.close();
  }
});

test("cold-starts all eight shapes at the highest supported output rate", async () => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag(offlineTransport);
    const result = await page.evaluate(async () => {
      const rate = 192_000;
      const lead = 5760;
      const endFrame = 9600;
      const context = new OfflineAudioContext(1, lead + endFrame, rate);
      const widths = [undefined, "slight", "wide"] as const;
      const holds = widths.flatMap((vibrato) =>
        widths.map((tremoloBarVibrato) => ({
          part: "guitar",
          key: 76,
          velocity: 80,
          start: 0,
          end: endFrame,
          ...(vibrato && { vibrato }),
          ...(tremoloBarVibrato && { tremoloBarVibrato }),
        })),
      );
      const before = performance.now();
      const transport = window.offlineTransportFor(
        context,
        {
          session: "s1",
          revision: "0",
          rate,
          endFrame,
          holds,
          bars: [{ number: 1, start: 0, end: endFrame }],
        },
        1,
        false,
      );
      const preparedMs = performance.now() - before;
      try {
        transport.update();
        const samples = (await context.startRendering()).getChannelData(0);
        return {
          preparedMs,
          quiet: samples.subarray(0, lead).every((sample) => sample === 0),
          sounds: samples.subarray(lead, lead + 1920).some((sample) => Math.abs(sample) > 0.01),
        };
      } finally {
        transport.dispose();
      }
    });
    expect(result).toMatchObject({ quiet: true, sounds: true });
    expect(result.preparedMs).toBeLessThan(5000);
    expect(complaints).toEqual([]);
    console.info(`OfflineAudioContext 192 kHz, all eight shape buffers prepared in ${result.preparedMs.toFixed(2)} ms`);
  } finally {
    await page.close();
  }
});
