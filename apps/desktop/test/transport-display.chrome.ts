import { join } from "node:path";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test("the transport reads the meter and score length when navigating the guitar duo", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    let writes = 0;
    let previews = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const call = request.postDataJSON()?.call;
      if (call === "submit") writes += 1;
      if (call === "preview") previews += 1;
    });

    await window.choose("guitarDuo");
    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    const measured = () =>
      display
        .getByText(/^(4\/4|Bar \d+ · Beat \d+|of 20)$/)
        .allTextContents()
        .then((values) => values.sort());
    expect(await transport.locator(".preview-source").innerText()).toBe("Guitar 1");
    expect(await measured()).toEqual(["4/4", "Bar 1 · Beat 1", "of 20"]);

    const other = page
      .getByRole("region", { name: "Global view" })
      .getByRole("button", { name: "Select track 2", exact: true });
    await other.click();
    await window.settle();
    expect(await transport.locator(".preview-source").innerText()).toBe("Guitar 2");
    await window.goTo(20);
    expect(await measured()).toEqual(["4/4", "Bar 20 · Beat 1", "of 20"]);
    expect(await transport.getByRole("button", { name: "Next bar", exact: true }).isDisabled()).toBe(true);
    expect(await transport.getByRole("button", { name: "Stop MIDI preview", exact: true }).count()).toBe(0);
    expect(await page.getByRole("button", { name: "Undo", exact: true }).isDisabled()).toBe(true);
    expect(writes).toBe(0);
    expect(previews).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

declare global {
  interface Window {
    transportClock: {
      move: (frame: number) => number;
      reads: () => number;
      interrupt: () => void;
    };
  }
}

/** Drives the mounted Player through its own timer, clock and real Rust preview. */
async function silentClock(window: TestWindow, rate: number) {
  const { page } = window;
  await page.evaluate((sampleRate) => {
    let output: SilentOutput | undefined;
    let reads = 0;
    const noop = () => {};
    class SilentOutput {
      readonly sampleRate = sampleRate;
      readonly destination = {};
      frame = 0;
      state = "suspended";
      onstatechange: (() => void) | null = null;

      constructor() {
        output = this;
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

    globalThis.window.transportClock = {
      move: (frame) => {
        if (!output) throw new Error("Missing silent preview output.");
        output.frame = frame;
        return reads;
      },
      reads: () => reads,
      interrupt: () => {
        if (!output) throw new Error("Missing silent preview output.");
        output.state = "interrupted";
        output.onstatechange?.();
      },
    };
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  }, rate);
  return async (frame: number) => {
    const prior = await page.evaluate((next) => globalThis.window.transportClock.move(next), frame);
    await page.waitForFunction((previous) => globalThis.window.transportClock.reads() > previous, prior);
  };
}

test.each([
  { rate: 44_100, lead: 1323 },
  { rate: 48_000, lead: 1440 },
])("the mounted transport follows the $rate Hz clock across the lead and loop", async ({ rate, lead }) => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const tick = await silentClock(window, rate);
    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    const button = (name: string) => transport.getByRole("button", { name, exact: true });
    const time = (text: string) => display.getByText(text, { exact: true });
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const caret = await window.text();
    expect(await button("Follow playback").isDisabled()).toBe(true);
    await button("Loop bar").click();
    await sheet.focus();
    await window.press("Space");
    await expect.poll(() => display.locator(".playback-bar").innerText()).toBe("Bar 1");
    expect(await button("Loop bar").isDisabled()).toBe(true);
    expect(await button("Follow playback").getAttribute("aria-pressed")).toBe("true");
    await tick(lead - 1);
    expect(await display.locator(".preview-time").count()).toBe(0);
    await tick(lead);
    await time("00:00.0 / 00:40.0").waitFor({ state: "visible" });
    // The second guitar attacks at 500 ms. Give the existing scheduler its lookahead.
    await tick(lead + (rate * 45) / 100);
    await tick(lead + rate / 2);
    await time("00:00.5 / 00:40.0").waitFor({ state: "visible" });
    await tick(lead + (rate * 195) / 100);
    await time("00:01.9 / 00:40.0").waitFor({ state: "visible" });
    await tick(lead + 2 * rate);
    await time("00:00.0 / 00:40.0").waitFor({ state: "visible" });
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 1");
    expect(await window.text()).toBe(caret);

    await button("Follow playback").click();
    expect(await button("Follow playback").getAttribute("aria-pressed")).toBe("false");
    expect(await window.hasFocus()).toBe(true);
    await page.setViewportSize({ width: 720, height: 480 });
    await expectTransportFit(transport);
    expect(await button("Stop MIDI preview").isVisible()).toBe(true);
    expect(await button("Stop MIDI preview").isEnabled()).toBe(true);
    expect(await display.getByText("of 20", { exact: true }).isVisible()).toBe(true);
    expect(await page.getByLabel("Bar", { exact: true }).isVisible()).toBe(true);
    await window.press("Space");
    await button("Play MIDI preview").waitFor({ state: "visible" });
    expect(await display.locator(".preview-time").count()).toBe(0);
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 1 · Beat 1");
    expect(await button("Loop bar").isEnabled()).toBe(true);
    expect(await button("Follow playback").isDisabled()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("playback outside the edit window shows the performed meter with Follow off", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON()?.call);
    });
    const tick = await silentClock(window, 48_000);
    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    const follow = transport.getByRole("button", { name: "Follow playback", exact: true });
    await transport.getByRole("button", { name: "Play MIDI preview", exact: true }).click();
    await expect.poll(() => display.locator(".playback-bar").innerText()).toBe("Bar 1");
    await follow.click();
    expect(await follow.getAttribute("aria-pressed")).toBe("false");
    await tick(1440 + 21_600);
    // The duo plays only in bar 1, so the next clock step can land on bar 17.
    await tick(1440 + 32 * 48_000);
    await display.getByText("00:32.0 / 00:40.0", { exact: true }).waitFor({ state: "visible" });
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 17");
    expect(await display.locator(".preview-meter").getAttribute("title")).toBe("Meter 4/4");
    expect(await display.getByText("♩ = 120", { exact: true }).isVisible()).toBe(true);
    expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
    expect(calls.filter((call) => call === "preview" || call === "read" || call === "submit")).toEqual(["preview"]);

    const stop = transport.getByRole("button", { name: "Stop MIDI preview", exact: true });
    await expectTransportFit(transport);
    expect(await stop.isVisible()).toBe(true);
    expect(await clippedReadout(display)).toEqual([]);
    await capture(window, "duo-follow-off-wide.png");
    await page.setViewportSize({ width: 720, height: 480 });
    await reserveCompactToolbarSpace(window);
    await expectTransportFit(transport);
    expect(await stop.isVisible()).toBe(true);
    expect(await stop.isEnabled()).toBe(true);
    expect(await display.getByText("Bar 17", { exact: true }).isVisible()).toBe(true);
    expect(await display.getByText("4/4", { exact: true }).isVisible()).toBe(true);
    expect(await display.locator(".preview-time").isVisible()).toBe(false);
    expect(await display.getByText("♩ = 120", { exact: true }).isVisible()).toBe(true);
    expect(await clippedReadout(display)).toEqual([]);
    expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
    expect(calls.filter((call) => call === "preview" || call === "read" || call === "submit")).toEqual(["preview"]);
    await capture(window, "duo-follow-off-compact.png");
    await page.setViewportSize({ width: 1280, height: 800 });

    await follow.click();
    await page.locator(".playback-page .score-playhead").waitFor({ state: "visible" });
    expect(await page.getByText("Playback view · Read only", { exact: true }).isVisible()).toBe(true);
    expect(calls.filter((call) => call === "read")).toEqual(["read"]);
    expect(await display.getByText("4/4", { exact: true }).isVisible()).toBe(true);
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 17");
    await page.evaluate(() => globalThis.window.transportClock.interrupt());
    await expect.poll(() => page.getByRole("alert").allTextContents()).toContain("Audio output was interrupted.");
    expect(await display.locator(".preview-time").count()).toBe(0);
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 1 · Beat 1");
    expect(await display.getByText("4/4", { exact: true }).count()).toBe(1);
    expect(await follow.isDisabled()).toBe(true);
    expect(await page.getByRole("button", { name: "Undo", exact: true }).isDisabled()).toBe(true);
    expect(calls.filter((call) => call === "submit")).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the mounted transport uses simulated step context across follow, end and a late preview", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  let releasePreview = () => {};
  const latePreview = new Promise<void>((resolve) => {
    releasePreview = resolve;
  });
  let releaseRead = () => {};
  const lateRead = new Promise<void>((resolve) => {
    releaseRead = resolve;
  });
  try {
    await window.choose("guitarDuo");
    const caret = await window.text();
    const tick = await silentClock(window, 48_000);
    let previews = 0;
    let reads = 0;
    let writes = 0;
    let delivered = 0;
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON()?.call;
      if (call === "read") {
        reads += 1;
        const real = await route.fetch();
        await lateRead;
        await route.fulfill({ response: real });
        return;
      }
      if (call === "submit") writes += 1;
      if (call !== "preview") {
        await route.continue();
        return;
      }
      const request = ++previews;
      const real = await route.fetch();
      const { ok }: { ok: Preview } = await real.json();
      // Only the meter/rate projection is simulated. The editable page and sound plan are the duo's.
      const projection: Preview["context"] = ok.bars.map(({ start }, index) => {
        if (index === 0 && request === 1) {
          return {
            meter: { beats: 3, unit: 4 },
            cuts: [
              [start, "90"],
              [start + 12_000, "241/2"],
            ],
          };
        }
        return {
          meter: index === 1 ? null : { beats: 3, unit: 4 },
          cuts: [[start, request === 1 ? "241/2" : request === 2 ? "77" : "161/2"]],
        };
      });
      if (request === 2) await latePreview;
      await route.fulfill({ response: real, json: { ok: { ...ok, context: projection } } });
      delivered += 1;
    });

    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    const button = (name: string) => transport.getByRole("button", { name, exact: true });
    const play = button("Play MIDI preview");
    const stop = button("Stop MIDI preview");
    const follow = button("Follow playback");
    const position = display.locator(".playback-bar");
    const meter = display.locator(".preview-meter");
    const tempo = display.locator(".preview-tempo");
    const lead = 1440;
    const facts = async (label: string, rate: string, authored = false) => {
      await expect.poll(() => meter.getAttribute("title")).toBe(`Meter ${label}`);
      expect(await meter.getByText(label, { exact: true }).isVisible()).toBe(true);
      const tempoText = `${authored ? "Authored " : ""}♩ = ${rate}`;
      expect(await tempo.innerText()).toBe(tempoText);
      expect(await tempo.getAttribute("title")).toBe(tempoText);
    };

    await facts("4/4", "120");
    await play.click();
    await expect.poll(() => position.innerText()).toBe("Bar 1");
    await follow.click();
    await tick(lead - 1);
    await facts("4/4", "120", true);
    expect(await display.locator(".preview-time").count()).toBe(0);
    await tick(lead);
    await facts("3/4", "90");
    await tick(lead + 11_999);
    await facts("3/4", "90");
    await tick(lead + 12_000);
    await facts("3/4", "241/2");
    await capture(window, "simulated-step-context.png");
    await tick(lead + 21_600);
    await tick(lead + 96_000);
    await expect.poll(() => position.innerText()).toBe("Bar 2");
    await facts("Unmetered", "241/2");
    await capture(window, "simulated-unmetered.png");

    await tick(lead + 32 * 48_000);
    await expect.poll(() => position.innerText()).toBe("Bar 17");
    await facts("3/4", "241/2");
    expect(reads).toBe(0);
    await follow.click();
    await expect.poll(() => reads).toBe(1);
    await facts("3/4", "241/2");
    releaseRead();
    await page.locator(".playback-page .score-playhead").waitFor({ state: "visible" });
    await facts("3/4", "241/2");
    await tick(lead + 40 * 48_000);
    await play.waitFor({ state: "visible" });
    await facts("4/4", "120");
    expect(await window.text()).toBe(caret);

    await play.click();
    await expect.poll(() => previews).toBe(2);
    expect(await position.innerText()).toBe("Starting…");
    expect(await tempo.innerText()).toBe("Authored ♩ = 120");
    expect(await tempo.getAttribute("title")).toBe("Authored ♩ = 120");
    await stop.click();
    await facts("4/4", "120");
    await play.click();
    await expect.poll(() => position.innerText()).toBe("Bar 1");
    await tick(lead);
    await facts("3/4", "161/2");
    releasePreview();
    await expect.poll(() => delivered).toBe(3);
    await tick(lead + 1);
    await facts("3/4", "161/2");
    await page.evaluate(() => globalThis.window.transportClock.interrupt());
    await expect.poll(() => page.getByRole("alert").allTextContents()).toContain("Audio output was interrupted.");
    await facts("4/4", "120");
    expect(await window.text()).toBe(caret);
    expect(writes).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    releaseRead();
    releasePreview();
    await page.close();
  }
});

test("an ellipsized performed tempo exposes its exact label until Stop", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  const rate = "9000000000000000001/75000000000000000";
  const label = `♩ = ${rate}`;
  try {
    await window.choose("guitarDuo");
    const caret = await window.text();
    const tick = await silentClock(window, 48_000);
    const calls: string[] = [];
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON()?.call;
      if (call === "preview" || call === "submit") calls.push(call);
      if (call !== "preview") {
        await route.continue();
        return;
      }
      const response = await route.fetch();
      const { ok }: { ok: Preview } = await response.json();
      const context: Preview["context"] = ok.bars.map(({ start }) => ({
        meter: { beats: 4, unit: 4 },
        cuts: [[start, rate]],
      }));
      await route.fulfill({ response, json: { ok: { ...ok, context } } });
    });

    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const button = (name: string) => transport.getByRole("button", { name, exact: true });
    const tempo = transport.locator(".preview-tempo");
    const play = button("Play MIDI preview");
    await play.click();
    await expect.poll(() => transport.locator(".playback-bar").innerText()).toBe("Bar 1");
    await tick(1440);
    await expect.poll(() => tempo.innerText()).toBe(label);
    const { clientWidth, scrollWidth, overflow } = await tempo.evaluate((node) => ({
      clientWidth: node.clientWidth,
      scrollWidth: node.scrollWidth,
      overflow: getComputedStyle(node).textOverflow,
    }));
    expect(await tempo.isVisible()).toBe(true);
    expect(overflow).toBe("ellipsis");
    expect(clientWidth).toBeGreaterThan(0);
    expect(scrollWidth).toBeGreaterThan(clientWidth);
    expect(await tempo.getAttribute("title"), "The ellipsized tempo must expose its exact label").toBe(label);
    await capture(window, "simulated-long-tempo.png");

    await button("Stop MIDI preview").click();
    await play.waitFor({ state: "visible" });
    expect(await tempo.innerText()).toBe("♩ = 120");
    expect(await tempo.getAttribute("title")).toBe("♩ = 120");
    expect(await tempo.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    expect(await window.text()).toBe(caret);
    expect(calls).toEqual(["preview"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

async function capture(window: TestWindow, name: string) {
  const directory = process.env.TOO_LOUD_CLOCK_CAPTURES;
  if (directory) await window.page.screenshot({ path: join(directory, name) });
}

async function expectTransportFit(transport: Locator) {
  expect(
    await transport.evaluate((node) => {
      if (!node.parentElement) throw new Error("Missing toolbar.");
      const toolbar = node.parentElement.getBoundingClientRect();
      const display = node.querySelector(".playback-position");
      if (!display) throw new Error("Missing preview display.");
      const rect = (element: Element) => element.getBoundingClientRect();
      const bounds = rect(display);
      const peers = Array.from(
        node.querySelectorAll(".preview-navigation button, .preview-practice :is(button, select), .playback-position"),
        rect,
      );
      const practice = Array.from(display.querySelectorAll(".practice-tools > button"), rect);
      const overlaps = (rects: DOMRect[]) =>
        rects.some((rect, index) =>
          rects
            .slice(index + 1)
            .some(
              (other) =>
                rect.left < other.right &&
                other.left < rect.right &&
                rect.top < other.bottom &&
                other.top < rect.bottom,
            ),
        );
      return {
        clipped:
          peers.some((rect) => rect.left < toolbar.left || rect.right > toolbar.right + 1) ||
          practice.some(
            (rect) =>
              rect.left < bounds.left ||
              rect.right > bounds.right ||
              rect.top < bounds.top ||
              rect.bottom > bounds.bottom,
          ),
        overlap: overlaps(peers) || overlaps(practice),
        overflow: document.documentElement.scrollWidth - innerWidth,
      };
    }),
  ).toEqual({ clipped: false, overlap: false, overflow: 0 });
}

// When the sheet-layout control is present, exercise its actual width.
async function reserveCompactToolbarSpace(window: TestWindow) {
  const { page } = window;
  if (await page.getByRole("button", { name: "Fixed page width", exact: true }).count()) return;
  await page.getByRole("group", { name: "Size", exact: true }).evaluate((size) => {
    size.style.paddingInlineEnd = "28px";
  });
}

function clippedReadout(display: Locator) {
  return display.evaluate((lcd) => {
    const bounds = lcd.getBoundingClientRect();
    const readouts = lcd.querySelectorAll(
      ".preview-source, .preview-scope, .playback-bar, .preview-beat, .preview-length, .preview-loop-short, .preview-meter",
    );
    return Array.from(readouts)
      .filter((node) => {
        const rect = node.getBoundingClientRect();
        return (
          node.scrollWidth > node.clientWidth ||
          rect.left < bounds.left - 0.5 ||
          rect.right > bounds.right + 0.5 ||
          rect.top < bounds.top - 0.5 ||
          rect.bottom > bounds.bottom + 0.5
        );
      })
      .map((node) => node.className);
  });
}

test("the 720 pixel readout fits both guitar names and position beside the sheet control", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await page.getByRole("button", { name: "Larger", exact: true }).click();
    await window.settle();
    await reserveCompactToolbarSpace(window);
    const transport = page.getByRole("region", { name: "MIDI preview, all tracks", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    expect(await display.locator(".preview-source").innerText()).toBe("Guitar 1");
    expect(await clippedReadout(display)).toEqual([]);
    const track2 = page.getByRole("button", { name: "Select track 2", exact: true });
    await track2.click();
    await window.settle();
    expect(await display.locator(".preview-source").innerText()).toBe("Guitar 2");
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 1 · Beat 1");
    const scope = display.locator(".preview-scope");
    expect(await scope.getByText("All tracks", { exact: true }).isVisible()).toBe(true);
    await scope.hover();
    expect(await scope.getAttribute("title")).toBe("MIDI · All tracks");
    expect(await clippedReadout(display)).toEqual([]);

    await silentClock(window, 48_000);
    await transport.getByRole("button", { name: "Loop bar", exact: true }).click();
    await transport.getByRole("button", { name: "Play MIDI preview", exact: true }).click();
    await expect.poll(() => display.locator(".playback-bar").innerText()).toBe("Bar 1");
    const stop = transport.getByRole("button", { name: "Stop MIDI preview", exact: true });
    await stop.hover();
    expect(await stop.evaluate((node) => node.matches(":hover"))).toBe(true);
    expect(await scope.getAttribute("title")).toBe("Loop 1 · All tracks");
    expect(await display.ariaSnapshot()).toContain("Loop 1 · All tracks");
    expect(await display.locator(".preview-loop-short").innerText()).toBe("1");
    expect(await clippedReadout(display)).toEqual([]);
    expect(await page.locator("header.bar").evaluate((node) => node.getBoundingClientRect().height)).toBe(48);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(720);
    await stop.click();
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a late bar in the solo score keeps the bar label, idle beat and count readable", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await reserveCompactToolbarSpace(window);
    await window.goTo(256);
    const transport = page.getByRole("region", { name: "MIDI preview", exact: true });
    const display = transport.getByRole("group", { name: "Preview display", exact: true });
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 256");
    expect(await display.getByText("Beat 1", { exact: true }).isVisible()).toBe(true);
    expect(await display.getByText("of 256", { exact: true }).isVisible()).toBe(true);
    expect(await clippedReadout(display)).toEqual([]);

    await silentClock(window, 44_100);
    await transport.getByRole("button", { name: "Loop bar", exact: true }).click();
    await transport.getByRole("button", { name: "Play MIDI preview", exact: true }).click();
    const stop = transport.getByRole("button", { name: "Stop MIDI preview", exact: true });
    await expect.poll(() => display.locator(".playback-bar").innerText()).toBe("Bar 256");
    expect(await display.getByText("Beat 1", { exact: true }).count()).toBe(0);
    expect(await display.locator(".preview-loop-short").innerText()).toBe("256");
    expect(await display.ariaSnapshot()).toContain("Loop 256 · All tracks");
    expect(await clippedReadout(display)).toEqual([]);
    await stop.click();
    expect(await display.getByText("Beat 1", { exact: true }).isVisible()).toBe(true);
    expect(await display.locator(".playback-bar").innerText()).toBe("Bar 256");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
