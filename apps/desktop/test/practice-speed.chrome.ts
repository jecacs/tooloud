import { join } from "node:path";
import type { Locator, Page } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

interface Probe {
  readonly attacks: { frame: number; frequency: number }[];
  readonly releases: number[];
  readonly routes: number[];
  readonly merges: number;
  readonly closed: boolean;
}

declare global {
  interface Window {
    practiceOutput: {
      move(frame: number): number;
      reads(): number;
      runs(): readonly Probe[];
    };
  }
}

/** Instrument the actual Player's clock and graph without opening an output device. */
async function silentClock(window: TestWindow, sampleRate: number) {
  const { page } = window;
  await page.evaluate((rate) => {
    let output: SilentOutput | undefined;
    let reads = 0;
    const runs: SilentOutput[] = [];
    const noop = () => {};
    const node = () => ({ connect: noop, disconnect: noop });
    class SilentOutput {
      readonly sampleRate = rate;
      readonly destination = {};
      readonly attacks: { frame: number; frequency: number }[] = [];
      readonly releases: number[] = [];
      readonly routes: number[] = [];
      readonly merger = node();
      merges = 0;
      frame = 0;
      state = "suspended";
      onstatechange: (() => void) | null = null;

      constructor() {
        output = this;
        runs.push(this);
      }

      get currentTime() {
        reads += 1;
        return this.frame / this.sampleRate;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
      }

      createChannelMerger() {
        this.merges += 1;
        return this.merger;
      }

      createGain() {
        return {
          connect: (destination: unknown, _out: number, input: number) => {
            if (destination === this.merger) this.routes.push(input);
          },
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
        const frequency = { value: 0 };
        return {
          ...node(),
          frequency,
          start: (seconds: number) =>
            this.attacks.push({ frame: Math.round(seconds * rate), frequency: frequency.value }),
          stop: (seconds?: number) => {
            if (seconds !== undefined) this.releases.push(Math.round(seconds * rate));
          },
        };
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { configurable: true, value: SilentOutput });
    globalThis.window.practiceOutput = {
      move(frame) {
        if (!output) throw new Error("No practice output.");
        output.frame = frame;
        return reads;
      },
      reads: () => reads,
      runs: () =>
        runs.map(({ attacks, releases, routes, merges, state }) => ({
          attacks,
          releases,
          routes,
          merges,
          closed: state === "closed",
        })),
    };
  }, sampleRate);
  return {
    async tick(frame: number) {
      const reads = await page.evaluate((value) => globalThis.window.practiceOutput.move(value), frame);
      await page.waitForFunction((previous) => globalThis.window.practiceOutput.reads() > previous, reads);
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    },
    runs: () => page.evaluate(() => globalThis.window.practiceOutput.runs()),
  };
}

const starts = [
  { rate: 44_100, quarter: 44_100, period: 176_400, width: 720, height: 480, scale: 1 },
  { rate: 48_000, quarter: 48_000, period: 192_000, width: 1668, height: 1014, scale: 2 },
] as const;

test.each(starts)(
  "loops both guitars at 50% on the real host at $rate Hz and $width px",
  async ({ rate, quarter, period, ...viewport }) => {
    const window = await desk.open(viewport);
    const { page } = window;
    try {
      await window.choose("guitarDuo");
      const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
      const display = transport.getByRole("group", { name: "Preview display" });
      const speed = transport.getByRole("combobox", { name: "Preview speed" });
      const follow = transport.getByRole("button", { name: "Follow playback" });
      const stop = transport.getByRole("button", { name: "Stop MIDI preview", exact: true });
      const authored = await window.text();
      const undo = page.getByRole("button", { name: "Undo", exact: true });
      const redo = page.getByRole("button", { name: "Redo", exact: true });
      const writes: string[] = [];
      let called = 0;
      page.on("request", (request) => {
        if (new URL(request.url()).pathname !== "/session") return;
        const call: string = request.postDataJSON()?.call;
        if (call === "preview") called += 1;
        if (call === "submit" || call === "project") writes.push(call);
      });
      expect(await speed.inputValue()).toBe("100");
      expect(await speed.locator("option").allTextContents()).toEqual([
        "25%",
        "50%",
        "60%",
        "70%",
        "80%",
        "90%",
        "100%",
      ]);
      await speed.focus();
      await speed.press("Home");
      expect(await speed.inputValue()).toBe("25");
      await speed.press("ArrowDown");
      expect(await speed.inputValue()).toBe("50");
      expect(await speed.evaluate((node) => node === document.activeElement)).toBe(true);
      expect(await window.text()).toBe(authored);
      expect(await undo.isDisabled()).toBe(true);
      expect(await redo.isDisabled()).toBe(true);
      expect(writes).toEqual([]);
      expect(called).toBe(0);

      const clock = await silentClock(window, rate);
      await transport.getByRole("button", { name: "Loop bar", exact: true }).click();
      await page.getByRole("application", { name: "Score", exact: true }).focus();
      const [response] = await Promise.all([
        page.waitForResponse(
          (response) =>
            new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
        ),
        window.press("Space"),
      ]);
      const result = await response.body();
      expect(result.length).toBeLessThan(8 * 1024 * 1024);
      const { ok }: { ok: Preview } = JSON.parse(result.toString());
      const request = response.request().postDataJSON();
      expect(request.rate).toBe(rate);
      expect(request.practice).toEqual({ percent: 50, startBar: 1, throughBar: 1 });
      expect(ok.practice).toEqual({ ...request.practice, mode: "integral", first: 0, last: 0, peak: 2 });
      expect(ok.bars[0]).toEqual({ number: 1, start: 0, end: period });
      expect(ok.endFrame).toBe(period * 20);
      expect(new Set(ok.holds.map((note) => note.part)).size).toBe(2);
      expect(ok.holds.map(({ key, start }) => [key, start])).toEqual([
        [64, 0],
        [64, 0],
        [64, quarter],
      ]);

      await expect.poll(() => display.locator(".playback-bar").innerText()).toBe("Bar 1");
      expect(await speed.isDisabled()).toBe(true);
      expect(await speed.inputValue()).toBe("50");
      expect(await follow.getAttribute("aria-pressed")).toBe("true");
      const lead = Math.ceil(rate * 0.03);
      expect((await clock.runs())[0]).toMatchObject({
        closed: false,
        merges: 1,
        routes: [0, 1, 0, 1],
        attacks: [{ frame: lead }, { frame: lead }],
      });
      await clock.tick(lead - 1);
      expect(await page.locator(".score-playhead").count()).toBe(0);
      await clock.tick(lead);
      await page.locator(".score-playhead").waitFor();
      await follow.click();
      expect(await follow.getAttribute("aria-pressed")).toBe("false");
      expect(await display.locator(".preview-tempo").innerText()).toBe("♩ = 60");
      expect(await display.getByText("4/4", { exact: true }).isVisible()).toBe(true);
      await clock.tick(lead + quarter - Math.floor(rate / 20));
      await clock.tick(lead + quarter);
      await clock.tick(lead + period - 1);
      const progress = display.getByRole("progressbar");
      expect(Number(await progress.getAttribute("value"))).toBeCloseTo((period - 1) / period);
      await clock.tick(lead + period);
      expect(await progress.getAttribute("value")).toBe("0");
      const played = (await clock.runs())[0]?.attacks ?? [];
      expect(played.map(({ frame }) => frame)).toEqual([lead, lead, lead + quarter, lead + period, lead + period]);
      expect(played.every(({ frequency }) => Math.abs(frequency - 329.6276) < 0.0001)).toBe(true);

      const pictures = process.env.TOO_LOUD_CLOCK_CAPTURES;
      if (pictures)
        await page.screenshot({ path: join(pictures, `practice-50-${viewport.width}-${viewport.scale}x.png`) });
      for (const width of [1152, 960, 851, 850, 781, 720]) {
        await page.setViewportSize({ width, height: viewport.height });
        await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
        for (const control of [stop, speed, follow]) {
          const box = await control.boundingBox();
          expect(box?.x ?? -1).toBeGreaterThanOrEqual(0);
          expect(box ? box.x + box.width : Infinity).toBeLessThanOrEqual(width);
          expect(box?.height ?? 0).toBeGreaterThanOrEqual(24);
        }
        if (pictures && rate === 48_000 && [960, 781].includes(width)) {
          await page.screenshot({ path: join(pictures, `practice-50-${width}-${viewport.scale}x.png`) });
        }
      }
      await stop.click();
      expect(await speed.isDisabled()).toBe(false);
      expect(await speed.inputValue()).toBe("50");
      expect((await clock.runs())[0]?.closed).toBe(true);
      expect(await display.locator(".preview-tempo").getAttribute("title")).toBe("♩ = 120");
      expect(await window.text()).toBe(authored);
      expect(called).toBe(1);
      expect(writes).toEqual([]);
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

test("speed stays local to each open document", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const speed = page.getByRole("combobox", { name: "Preview speed", exact: true });
    const duo = page.getByRole("tab", { name: /Guitar duo/ });
    const score = page.getByRole("application", { name: "Score", exact: true });
    const draft = page.locator(".caret.typing");
    let submits = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submits += 1;
    });
    await score.focus();
    await page.keyboard.press("2");
    await expect.poll(() => draft.innerText()).toBe("2");
    const caret = await window.text();
    await speed.focus();
    await speed.press("ArrowUp");
    expect(await speed.inputValue()).toBe("90");
    expect(await draft.innerText()).toBe("2");
    expect(await window.text()).toBe(caret);
    expect(submits).toBe(0);
    await score.focus();
    await page.keyboard.press("Escape");
    await expect.poll(() => draft.count()).toBe(0);
    await speed.selectOption("70");
    await window.choose("longGuitar");
    expect(await speed.inputValue()).toBe("100");
    const riff = page.getByRole("tab", { name: /Guitar riff/ });
    await speed.selectOption("90");
    await duo.click();
    expect(await speed.inputValue()).toBe("70");
    await riff.click();
    expect(await speed.inputValue()).toBe("90");
    await window.choose("piano");
    expect(await speed.inputValue()).toBe("100");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("Stop retires a delayed preview before another speed at the same revision", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  try {
    await window.choose("guitarDuo");
    const clock = await silentClock(window, 48_000);
    const speed = page.getByRole("combobox", { name: "Preview speed" });
    const play = page.getByRole("button", { name: "Play MIDI preview" });
    const stop = page.getByRole("button", { name: "Stop MIDI preview" });
    const controls = page.getByRole("group", { name: "Preview display" });
    const requests: {
      session: string;
      revision: string;
      practice: { percent: number; startBar: number; throughBar: number | null };
    }[] = [];
    let fetched = false;
    let delivered = false;
    let writes = 0;
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON();
      if (call.call === "submit") writes += 1;
      if (call.call !== "preview") return route.continue();
      requests.push(call);
      const real = await route.fetch();
      if (call.practice?.percent !== 70) return route.fulfill({ response: real });
      fetched = true;
      await wait;
      await route.fulfill({ response: real });
      delivered = true;
    });

    await speed.selectOption("70");
    await play.click();
    await expect.poll(() => fetched).toBe(true);
    expect(await speed.inputValue()).toBe("70");
    expect(await speed.isDisabled()).toBe(true);
    expect(await stop.isVisible()).toBe(true);
    expect(await controls.locator(".playback-bar").innerText()).toBe("Starting…");
    expect((await clock.runs())[0]).toMatchObject({ attacks: [], merges: 0, closed: false });
    await stop.click();
    expect((await clock.runs())[0]).toMatchObject({ attacks: [], merges: 0, closed: true });

    await speed.selectOption("80");
    await play.click();
    await expect.poll(() => controls.locator(".playback-bar").innerText()).toBe("Bar 1");
    await clock.tick(1440);
    expect(await controls.locator(".preview-tempo").getAttribute("title")).toBe("♩ = 96");
    release();
    await expect.poll(() => delivered).toBe(true);
    await clock.tick(1441);
    expect(requests).toHaveLength(2);
    expect(requests[0]?.session).toBe(requests[1]?.session);
    expect(requests[0]?.revision).toBe(requests[1]?.revision);
    expect(requests.map(({ practice }) => practice)).toEqual([
      { percent: 70, startBar: 1, throughBar: null },
      { percent: 80, startBar: 1, throughBar: null },
    ]);
    expect(await controls.locator(".preview-tempo").getAttribute("title")).toBe("♩ = 96");
    expect(await speed.inputValue()).toBe("80");
    expect((await clock.runs())[0]).toMatchObject({ attacks: [], merges: 0, closed: true });
    expect((await clock.runs())[1]).toMatchObject({ merges: 1, closed: false });
    expect(await page.getByRole("alert").count()).toBe(0);
    expect(writes).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    release();
    await page.close();
  }
});

test.each(["scope dropped", "envelope scope", "envelope phase", "plan phase", "wrong speed"] as const)(
  "a real host response with %s reaches neither graph nor display",
  async (fault) => {
    const window = await desk.open({ width: 960, height: 600 });
    const { page } = window;
    try {
      await window.choose("guitarDuo");
      const clock = await silentClock(window, 48_000);
      const speed = page.getByRole("combobox", { name: "Preview speed" });
      await page.route("**/session", async (route) => {
        if (route.request().postDataJSON()?.call !== "preview") return route.continue();
        const response = await route.fetch();
        const { ok }: { ok: Preview } = await response.json();
        if (!ok.practice) throw new Error("Missing practice receipt from the real session.");
        const { practice, ...plain } = ok;
        const json = {
          "scope dropped": { ok: plain },
          "envelope scope": { ok, practice },
          "envelope phase": { ok, phase: null },
          "plan phase": { ok: { ...ok, phase: null } },
          "wrong speed": { ok: { ...ok, practice: { ...practice, percent: 70 } } },
        };
        await route.fulfill({ response, json: json[fault] });
      });
      await speed.selectOption("50");
      await page.getByRole("button", { name: "Play MIDI preview" }).click();
      await expect
        .poll(() => page.getByRole("alert").innerText())
        .toMatch(/invalid practice timing|invalid performance timeline/);
      expect(await speed.isDisabled()).toBe(false);
      expect(await speed.inputValue()).toBe("50");
      expect(await page.locator(".playback-page").isVisible()).toBe(false);
      expect(await page.locator(".score-playhead").count()).toBe(0);
      expect(await clock.runs()).toEqual([{ attacks: [], releases: [], routes: [], merges: 0, closed: true }]);
      expect(window.complaints).toEqual([]);
    } finally {
      await page.close();
    }
  },
);

/** Measure the painted value in the text region of the actual native control. */
async function speedInk(page: Page, speed: Locator) {
  const shot = await speed.screenshot({ scale: "device" });
  return page.evaluate(
    async (data) => {
      const source = new Image();
      source.src = data;
      await source.decode();
      const canvas = document.createElement("canvas");
      const { naturalWidth: width, naturalHeight: height } = source;
      canvas.width = width;
      canvas.height = height;
      const context = canvas.getContext("2d");
      if (!context) throw new Error("Missing screenshot pixel reader.");
      context.drawImage(source, 0, 0);
      const pixels = context.getImageData(0, 0, width, height).data;
      const scale = devicePixelRatio;
      let first = width;
      let last = 0;
      let ink = 0;
      let indicatorInk = 0;
      // Separate the selected value and the arrow, omitting the control border.
      for (let x = 2 * scale; x < width - 2 * scale; x += 1) {
        for (let y = Math.floor(height / 4); y < Math.ceil((3 * height) / 4); y += 1) {
          const at = (y * width + x) * 4;
          if ((pixels[at] ?? 0) < 150 || (pixels[at + 1] ?? 0) < 150 || (pixels[at + 2] ?? 0) < 150) continue;
          if (x >= width - 11 * scale) indicatorInk += 1;
          else {
            ink += 1;
            first = Math.min(first, x);
            last = Math.max(last, x);
          }
        }
      }
      return { span: last - first + 1, ink, indicatorInk };
    },
    `data:image/png;base64,${shot.toString("base64")}`,
  );
}

test.each([1, 2])("paints the full enabled and locked speed values across widths at %s×", async (scale) => {
  const window = await desk.open({ width: 1668, height: 900, scale });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await silentClock(window, 48_000);
    const speed = page.getByRole("combobox", { name: "Preview speed", exact: true });
    const play = page.getByRole("button", { name: "Play MIDI preview" });
    const stop = page.getByRole("button", { name: "Stop MIDI preview" });
    const pictures = process.env.TOO_LOUD_CLOCK_CAPTURES;
    for (const value of ["100", "50"]) {
      await speed.selectOption(value);
      for (const locked of [false, true]) {
        await page.setViewportSize({ width: 1668, height: 900 });
        if (locked) {
          await play.click();
          await expect.poll(() => page.locator(".playback-bar").innerText()).toBe("Bar 1");
        }
        const reference = await speedInk(page, speed);
        expect(reference.span).toBeGreaterThan(18 * scale);
        for (const width of [1280, 1024, 960, 851, 850, 781, 780, 720]) {
          await page.setViewportSize({ width, height: 900 });
          await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
          expect(await speed.inputValue()).toBe(value);
          expect(await speed.isDisabled()).toBe(locked);
          expect(await (locked ? stop : play).isVisible()).toBe(true);
          const actual = await speedInk(page, speed);
          const state = locked ? "locked" : "enabled";
          if (pictures && width === 781) {
            await page.screenshot({ path: join(pictures, `speed-${value}-${state}-${width}-${scale}x.png`) });
          }
          const description = `${value}% ${state} at ${width} px (${scale}×) compared with its wide value`;
          expect(actual.span, description).toBeGreaterThanOrEqual(reference.span - 2 * scale);
          expect(actual.ink, description).toBeGreaterThanOrEqual(reference.ink * 0.85);
        }
      }
      await stop.click();
    }
  } finally {
    await page.close();
  }
});

test("keeps the speed arrow and value painted on hover", async () => {
  const window = await desk.open({ width: 781, height: 480, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await silentClock(window, 48_000);
    const speed = page.getByRole("combobox", { name: "Preview speed", exact: true });
    const loop = page.getByRole("button", { name: "Loop bar", exact: true });
    const play = page.getByRole("button", { name: "Play MIDI preview" });
    const stop = page.getByRole("button", { name: "Stop MIDI preview" });
    const style = () =>
      speed.evaluate((picker) => {
        const { backgroundColor, backgroundImage } = getComputedStyle(picker);
        return { color: backgroundColor, image: backgroundImage, hovered: picker.matches(":hover") };
      });

    await speed.selectOption("50");
    for (const width of [720, 781, 1280]) {
      await page.setViewportSize({ width, height: 480 });
      await loop.hover();
      const hoverColor = await loop.evaluate((button) => getComputedStyle(button).backgroundColor);
      const before = await style();
      const idle = await speedInk(page, speed);
      expect(before.hovered).toBe(false);
      expect(before.image).not.toBe("none");
      expect(idle.indicatorInk).toBeGreaterThan(0);

      await speed.hover();
      const hovered = await style();
      const painted = await speedInk(page, speed);
      const context = `enabled at ${width} px`;
      expect(hovered.hovered, context).toBe(true);
      expect(hovered.color, context).toBe(hoverColor);
      expect(hovered.color, context).not.toBe(before.color);
      expect(painted.indicatorInk, context).toBeGreaterThanOrEqual(idle.indicatorInk * 0.75);
      expect(hovered.image, context).toBe(before.image);
      expect(painted.span, context).toBeGreaterThanOrEqual(idle.span - 2);
      expect(painted.ink, context).toBeGreaterThanOrEqual(idle.ink * 0.85);
      expect(await speed.inputValue()).toBe("50");
    }

    await page.setViewportSize({ width: 781, height: 480 });
    await play.click();
    await expect.poll(() => page.locator(".playback-bar").innerText()).toBe("Bar 1");
    expect(await speed.isDisabled()).toBe(true);
    const locked = await style();
    expect(locked.hovered).toBe(false);
    await speed.hover();
    expect(await style()).toEqual({ ...locked, hovered: true });
    const painted = await speedInk(page, speed);
    expect(painted.indicatorInk).toBeGreaterThan(0);
    expect(painted.span).toBeGreaterThan(18 * 2);
    expect(await speed.inputValue()).toBe("50");
    await stop.click();
    expect(await speed.isDisabled()).toBe(false);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
