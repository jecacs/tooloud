import { afterAll, beforeAll, expect, test } from "vitest";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

declare global {
  interface Window {
    loopOutput: { deferResume: boolean; finishResume: () => void };
  }
}

test("the mounted transport shows the selected loop and retains it until Stop", async () => {
  const window = await desk.open();
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await page.evaluate(() => {
      const control = { deferResume: false, finishResume: () => {} };
      globalThis.window.loopOutput = control;
      const noop = () => {};
      class SilentOutput {
        sampleRate = 48_000;
        currentTime = 0;
        state = "suspended";
        destination = {};
        async resume() {
          if (control.deferResume) {
            await new Promise<void>((resolve) => {
              control.finishResume = resolve;
            });
          }
          this.state = "running";
        }
        async close() {
          this.state = "closed";
        }
        createChannelMerger() {
          return { connect() {}, disconnect() {} };
        }

        createGain() {
          return {
            connect: noop,
            disconnect: noop,
            gain: {
              value: 0,
              cancelScheduledValues: noop,
              setValueAtTime: noop,
              linearRampToValueAtTime: noop,
              exponentialRampToValueAtTime: noop,
            },
          };
        }
        createOscillator() {
          return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
        }
      }
      Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
    });

    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const bar = (number: number) => button(`Select bar ${number}`);
    const visibleTarget = (text: string) => page.getByText(text, { exact: true }).waitFor({ state: "visible" });
    const progress = page.locator(".playback-bar");
    const caret = await window.text();
    expect(caret).toMatch(/^Bar 1, beat 1,/);

    await bar(2).click();
    await window.settle();
    expect(await button("Loop bar").getAttribute("title")).toBe("Loop bar (repeat selected bar 2 across all tracks)");
    await button("Loop bar").click();
    await visibleTarget("Loop 2 · All tracks");
    await button("Play MIDI preview").click();
    await expect.poll(() => progress.innerText()).toBe("Bar 2");
    expect(await window.text()).toBe(caret);
    await button("Stop MIDI preview").click();

    // Reverse selection still loops from the lower bar. Delay the mocked
    // output startup so a new selection can be made before preparation.
    await bar(3).click();
    await bar(2).click({ modifiers: ["Shift"] });
    await window.settle();
    expect(await button("Loop bars").getAttribute("title")).toBe(
      "Loop bars (repeat selected bars 2–3 across all tracks)",
    );
    await page.evaluate(() => {
      globalThis.window.loopOutput.deferResume = true;
    });
    await button("Play MIDI preview").click();
    await expect.poll(() => progress.innerText()).toBe("Starting…");
    await bar(1).click();
    await visibleTarget("Loop 2–3 · All tracks");
    expect(await button("Loop bars").isDisabled()).toBe(true);
    await page.evaluate(() => globalThis.window.loopOutput.finishResume());
    await expect.poll(() => progress.innerText()).toBe("Bar 2");

    await bar(4).click();
    await visibleTarget("Loop 2–3 · All tracks");
    expect(await window.text()).toBe(caret);
    await button("Stop MIDI preview").click();
    await visibleTarget("Loop 4 · All tracks");
    expect(await button("Loop bar").getAttribute("aria-pressed")).toBe("true");
    expect(await page.locator('[role="alert"]').count()).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("offline audio carries a hold across the internal barline and releases at each range boundary", async () => {
  const { page, complaints } = await desk.open();
  try {
    await page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
    const result = await page.evaluate(async () => {
      const rate = 48_000;
      const lead = 1440;
      const width = 4800;
      const length = width * 2;
      const context = new OfflineAudioContext(1, lead + length * 3, rate);
      const transport = globalThis.window.offlineTransportFor(
        context,
        {
          rate,
          session: "s1",
          revision: "0",
          endFrame: 19_200,
          holds: [{ part: "guitar", key: 64, velocity: 80, start: 2400, end: 16_800 }],
          bars: [
            { number: 1, start: 0, end: 4800 },
            { number: 2, start: 4800, end: 9600 },
            { number: 3, start: 9600, end: 14_400 },
            { number: 4, start: 14_400, end: 19_200 },
          ],
        },
        2,
        { throughBar: 3 },
      );
      transport.update();
      const scheduled = [0.16, 0.36].map((time) =>
        context.suspend(time).then(() => {
          transport.update();
          return context.resume();
        }),
      );
      const [rendered] = await Promise.all([context.startRendering(), ...scheduled]);
      const samples = rendered.getChannelData(0);
      transport.dispose();
      const starts = [lead, lead + length, lead + length * 2];
      const first = samples.subarray(lead, lead + length);
      const peak = (values: Float32Array) => values.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
      return {
        finite: samples.every(Number.isFinite),
        peak: peak(first),
        internal: peak(first.subarray(width - 128, width + 128)),
        edges: starts.map((start) => Math.abs(Number(samples[start]))),
        last: starts.map((start) => Math.abs(Number(samples[start + length - 1]))),
        passDifference: first.reduce(
          (max, value, frame) =>
            Math.max(
              max,
              Math.abs(value - Number(samples[lead + length + frame])),
              Math.abs(value - Number(samples[lead + length * 2 + frame])),
            ),
          0,
        ),
      };
    });
    expect(result.finite).toBe(true);
    expect(result.peak).toBeGreaterThan(0.025);
    expect(result.internal).toBeGreaterThan(0.02);
    expect(result.edges.every((edge) => edge < 1e-6)).toBe(true);
    expect(result.last.every((edge) => edge < 1e-4)).toBe(true);
    expect(result.passDifference).toBeLessThan(1e-4);
    expect(complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
