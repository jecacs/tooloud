import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import { Desk } from "./chrome.ts";

type Attack = { frame: number; now: number };
type Timing = { attacks: Attack[]; tasks: number[]; ticks: number[]; started: number; manualFrame: number | null };
declare global {
  interface Window {
    silentFollowTiming: Timing;
  }
}

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => desk?.end());

async function installTiming(page: Awaited<ReturnType<Desk["open"]>>["page"], manual: boolean) {
  await page.evaluate((manual) => {
    const timing: Timing = { attacks: [], tasks: [], ticks: [], started: 0, manualFrame: manual ? 0 : null };
    globalThis.window.silentFollowTiming = timing;
    const observer = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) if (entry.startTime >= timing.started) timing.tasks.push(entry.duration);
    });
    observer.observe({ type: "longtask" });
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      state = "suspended";
      onstatechange: (() => void) | null = null;
      get currentTime() {
        const time =
          timing.manualFrame === null
            ? performance.now() - timing.started
            : (timing.manualFrame * 1000) / this.sampleRate;
        timing.ticks.push(time);
        return time / 1000;
      }
      async resume() {
        timing.started = performance.now();
        this.state = "running";
      }
      async close() {
        this.state = "closed";
        observer.disconnect();
      }
      createChannelMerger() {
        return { connect() {}, disconnect() {} };
      }
      createGain() {
        return {
          ...this.createChannelMerger(),
          gain: {
            value: 0,
            setValueAtTime() {},
            linearRampToValueAtTime() {},
            exponentialRampToValueAtTime() {},
            cancelScheduledValues() {},
          },
        };
      }
      createOscillator() {
        return {
          ...this.createChannelMerger(),
          frequency: { value: 0 },
          start: (seconds: number) =>
            timing.attacks.push({
              frame: Math.round(seconds * this.sampleRate),
              now: Math.round(this.currentTime * this.sampleRate),
            }),
          stop() {},
        };
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  }, manual);
}

test.each([
  { width: 1360, follow: true },
  { width: 1360, follow: false },
  { width: 1000, follow: true },
  { width: 1000, follow: false },
])("measures silent preview deadlines at $width px with Follow=$follow", async ({ width, follow }) => {
  const window = await desk.open({ width, height: 800 });
  const { page } = window;
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  try {
    await window.choose("longGuitar");
    await window.goTo(16);
    await installTiming(page, false);

    await window.settle();
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
      ),
      button("Play MIDI preview").click(),
    ]);
    const { ok: plan } = (await response.json()) as { ok: Preview };
    const show = button("Follow playback");
    // Choose the inactive control at the start of Bar 16, before the next page is needed.
    await expect.poll(() => show.getAttribute("aria-pressed")).toBe("true");
    if (!follow) await show.click();
    await expect.poll(() => show.getAttribute("aria-pressed")).toBe(String(follow));
    await expect.poll(() => page.locator(".playback-bar").innerText(), { timeout: 12_000 }).toBe("Bar 18");
    expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
    if (follow) await page.locator('.playback-page .playing-measure[data-bar="18"]').waitFor();
    else expect(await page.locator(".playback-page").isVisible()).toBe(false);
    const timing = await page.evaluate(() => globalThis.window.silentFollowTiming);
    const start = plan.bars.find(({ number }) => number === 16);
    const next = plan.bars.find(({ number }) => number === 18);
    if (!start || !next) throw new Error("Missing measured page turn");
    const expected = plan.holds
      .filter(({ end, start: from }) => end > start.start && from <= next.start)
      .map(({ start: from }) => Math.max(from, start.start) - start.start);
    const [opening] = expected;
    const first = timing.attacks[0]?.frame;
    if (first === undefined || opening === undefined) throw new Error("The measured passage has no opening attack");
    const origin = first - opening;
    const throughTurn = timing.attacks.filter(({ frame }) => frame <= origin + next.start - start.start);
    expect(throughTurn.map(({ frame }) => frame - origin)).toEqual(expected);
    const headroom = throughTurn.map(({ frame, now }) => frame - now);
    expect(Math.min(...headroom)).toBeGreaterThanOrEqual(0);
    let last = timing.ticks[0] ?? 0;
    let maxReadGap = 0;
    for (const tick of timing.ticks) {
      maxReadGap = Math.max(maxReadGap, tick - last);
      last = tick;
    }
    console.log(
      JSON.stringify({
        width,
        follow,
        attacks: throughTurn.length,
        minimumLeadFrames: Math.min(...headroom),
        maxObservedClockReadGapMs: maxReadGap,
        observedTasksMs: timing.tasks,
      }),
    );
    await button("Stop MIDI preview").click();
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.each(["asynchronous", "before deadline", "missed deadline"] as const)(
  "holds the same real Follow page until %s",
  async (delay) => {
    const window = await desk.open({ width: 1360, height: 800, path: "test/chrome/slow.html" });
    const { page } = window;
    const finish = async () => {
      await page.waitForFunction(() => globalThis.window.layouts.length > 0);
      await page.evaluate(() => {
        for (const layout of globalThis.window.layouts.splice(0)) layout();
      });
    };
    const advance = async (frame: number) => {
      const observed = await page.evaluate((frame) => {
        const timing = globalThis.window.silentFollowTiming;
        timing.manualFrame = frame;
        return timing.ticks.length;
      }, frame);
      await page.waitForFunction((observed) => globalThis.window.silentFollowTiming.ticks.length > observed, observed);
    };
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    try {
      await finish();
      await window.choose("longGuitar");
      await finish();
      await window.goTo(16);
      await window.settle();
      await installTiming(page, true);
      await button("Play MIDI preview").click();
      await page.locator('.playing-measure[data-bar="16"]').waitFor();
      for (let frame = 3600; frame < 97_440; frame += 3600) await advance(frame);
      await advance(97_440);
      await page.waitForFunction(() => globalThis.window.layouts.length > 0);
      const deadline = 109_440; // Bar 17's second eighth, 12,000 frames after crossing its opening.
      expect(await page.evaluate(() => globalThis.window.silentFollowTiming.attacks.at(-1)?.frame)).toBe(97_440);
      if (delay === "asynchronous") {
        for (const frame of [101_040, 104_640, 108_240, 111_840]) await advance(frame);
        expect(
          await page.evaluate(() =>
            globalThis.window.silentFollowTiming.attacks.map(({ frame }) => frame).filter((frame) => frame > 97_440),
          ),
        ).toEqual([deadline, 121_440]);
        await finish();
      } else {
        await page.evaluate(
          (frame) => {
            globalThis.window.silentFollowTiming.manualFrame = frame;
            for (const layout of globalThis.window.layouts.splice(0)) layout();
          },
          deadline + (delay === "missed deadline" ? 1 : -1),
        );
      }
      if (delay === "missed deadline") {
        await page.getByText("MIDI preview could not schedule audio in time.", { exact: true }).waitFor();
        expect(await button("Play MIDI preview").isEnabled()).toBe(true);
        expect(await page.evaluate(() => globalThis.window.silentFollowTiming.attacks.at(-1)?.frame)).toBe(97_440);
      } else {
        await page.locator('.playback-page .playing-measure[data-bar="17"]').waitFor();
        expect(
          await page.evaluate(() =>
            globalThis.window.silentFollowTiming.attacks.some(({ frame }) => frame === 109_440),
          ),
        ).toBe(true);
        await button("Stop MIDI preview").click();
      }
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);
