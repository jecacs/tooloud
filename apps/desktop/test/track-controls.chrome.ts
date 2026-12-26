import type { PartView } from "@too-loud/notation-adapter";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk, type Window as TestWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const globalView = (window: TestWindow) => window.page.getByRole("region", { name: "Global view", exact: true });
const barMap = (window: TestWindow) => globalView(window).getByRole("navigation", { name: "Score bar map" });
const master = (window: TestWindow) => globalView(window).getByRole("group", { name: "Master", exact: true });

function controls(window: TestWindow, index: number, label: string, single = false) {
  const row = barMap(window).getByRole("rowheader", { name: single ? `1 ${label}` : label, exact: true });
  const name = `track ${index} (${label})`;
  const button = (label: string) => row.getByRole("button", { name: label, exact: true });
  return {
    mute: button(`Mute ${name}`),
    solo: button(`Solo ${name}`),
    volume: row.getByRole("slider", { name: `Preview volume for ${name}`, exact: true }),
    pan: row.getByRole("slider", { name: `Preview pan for ${name}`, exact: true }),
    resetVolume: button(`Reset preview volume for ${name}`),
    resetPan: button(`Reset preview pan for ${name}`),
  };
}

declare global {
  interface Window {
    advanceAuditionClock: (time: number) => void;
  }
}

/** Keeps the real preview player and session on a deterministic, silent clock. */
async function silentClock(window: TestWindow) {
  await window.page.evaluate(() => {
    const noop = () => {};
    let output: SilentOutput | undefined;
    class SilentOutput {
      readonly sampleRate = 48_000;
      readonly destination = {};
      currentTime = 0;
      state = "suspended";
      onstatechange: (() => void) | null = null;

      constructor() {
        output = this;
      }

      async resume() {
        this.state = "running";
      }

      async close() {
        this.state = "closed";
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

      createChannelMerger() {
        return { connect: noop, disconnect: noop };
      }

      createOscillator() {
        return { frequency: { value: 0 }, connect: noop, disconnect: noop, start: noop, stop: noop };
      }
    }

    globalThis.window.advanceAuditionClock = (time) => {
      if (!output) throw new Error("Missing silent preview output.");
      output.currentTime = time;
    };
    Object.defineProperty(globalThis, "AudioContext", { value: SilentOutput });
  });
  return (time: number) => window.page.evaluate((time) => globalThis.window.advanceAuditionClock(time), time);
}

test("the duo exposes independent preview controls in each row at 125%", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    const [opened] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "open",
      ),
      window.choose("guitarDuo"),
    ]);
    const { ok: initial } = (await opened.json()) as { ok: Page };
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    const first = controls(window, 1, "Guitar 1");
    const second = controls(window, 2, "Guitar 2");
    expect(await second.solo.count(), "a separate Solo action for Guitar 2 in the score map").toBe(1);
    const tick = await silentClock(window);
    const requests: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") requests.push(request.postDataJSON().call);
    });
    const position = await window.text();
    expect(await second.solo.getAttribute("aria-pressed")).toBe("false");
    await second.solo.click();
    await second.pan.press("End");
    expect(await second.solo.getAttribute("aria-pressed")).toBe("true");
    expect(await second.pan.inputValue()).toBe("100");
    expect(await second.pan.getAttribute("aria-valuetext")).toBe("100% right");
    expect(await first.pan.inputValue()).toBe("0");
    expect(requests).toEqual([]);

    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const [prepared] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "preview",
      ),
      button("Play MIDI preview").click(),
    ]);
    const { ok: preview } = (await prepared.json()) as {
      ok: { session: string; revision: string; holds: readonly { part: string }[] };
    };
    expect(preview).toMatchObject({ session: initial.score.session, revision: initial.score.revision });
    expect(new Set(preview.holds.map((hold) => hold.part))).toEqual(
      new Set(initial.score.parts.map((part) => part.part)),
    );
    await globalView(window).getByText("Playing 1", { exact: true }).waitFor({ state: "visible" });
    await tick(0.48);
    await page.getByText("00:00.4 / 00:40.0", { exact: true }).waitFor({ state: "visible" });
    // Guitar 2 is already scheduled at beat two and still holding here.
    await tick(0.6);
    await page.getByText("00:00.5 / 00:40.0", { exact: true }).waitFor({ state: "visible" });
    await second.mute.press("Space");
    expect(await second.mute.getAttribute("aria-pressed")).toBe("true");
    await second.volume.press("ArrowLeft");
    await second.mute.click();
    expect(await second.mute.getAttribute("aria-pressed")).toBe("false");
    expect(await second.volume.inputValue()).toBe("99");
    const masterMute = master(window).getByRole("button", { name: "Mute preview", exact: true });
    const masterGain = master(window).getByRole("slider", { name: "Shared preview volume", exact: true });
    await masterMute.click();
    expect(await masterMute.getAttribute("aria-pressed")).toBe("true");
    await masterGain.press("ArrowLeft");
    await masterMute.click();
    expect(await masterMute.getAttribute("aria-pressed")).toBe("false");
    expect(await masterGain.inputValue()).toBe("99");
    expect(await first.volume.inputValue()).toBe("100");
    expect(await window.text()).toBe(position);
    expect(await button("Undo").isDisabled()).toBe(true);
    expect(requests.filter((call) => call === "preview" || call === "submit")).toEqual(["preview"]);

    await button("Stop MIDI preview").click();
    await barMap(window).getByRole("button", { name: "Select track 2", exact: true }).click();
    await window.settle();
    await button("Play MIDI preview").click();
    await globalView(window).getByText("Playing 1", { exact: true }).waitFor({ state: "visible" });
    expect(await second.solo.getAttribute("aria-pressed")).toBe("true");
    expect(await second.pan.inputValue()).toBe("100");
    expect(await second.volume.inputValue()).toBe("99");
    await button("Stop MIDI preview").click();
    await window.choose("guitar");
    const fresh = controls(window, 1, "Guitar", true);
    expect(await fresh.solo.getAttribute("aria-pressed")).toBe("false");
    expect(await fresh.mute.getAttribute("aria-pressed")).toBe("false");
    expect(await fresh.volume.inputValue()).toBe("100");
    expect(await fresh.pan.inputValue()).toBe("0");
    expect(await master(window).getByRole("slider", { name: "Preview volume", exact: true }).inputValue()).toBe("99");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("at compact width the faders keep a pending fret, the fixed-page pan and the bar scope", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.press(window.shortcuts.zoomIn);
    await window.togglePane("Global view");
    await silentClock(window);
    await page.getByRole("button", { name: "Fixed page width", exact: true }).click();
    const sheet = page.getByRole("application", { name: "Score", exact: true });
    const undo = page.getByRole("button", { name: "Undo", exact: true });
    expect(await undo.isDisabled()).toBe(true);
    await sheet.focus();
    await window.press("2");
    const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
    const originalScope = await scope.innerText();
    const position = await window.text();
    const caret = page.locator(".caret");
    expect(await caret.innerText()).toBe("2");
    expect(await undo.isEnabled()).toBe(true);
    const originalPan = await sheet.evaluate((score) => {
      score.scrollLeft = 64;
      return score.scrollLeft;
    });
    expect(originalPan).toBeGreaterThan(0);
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
    });
    const second = controls(window, 2, "Guitar 2");
    expect(await second.volume.getAttribute("min")).toBe("0");
    expect(await second.volume.getAttribute("max")).toBe("100");
    expect(await second.pan.getAttribute("min")).toBe("-100");
    expect(await second.pan.getAttribute("max")).toBe("100");
    await second.solo.press("Enter");
    await second.volume.press("Home");
    await window.press("ArrowRight", "Space", "7");
    expect(await second.volume.inputValue()).toBe("1");
    expect(await second.volume.getAttribute("aria-valuetext")).toBe("1%");
    await second.pan.press("Home");
    expect(await second.pan.getAttribute("aria-valuetext")).toBe("100% left");
    expect(await sheet.evaluate((score) => score.scrollLeft)).toBe(originalPan);
    expect(await caret.innerText()).toBe("2");
    expect(await window.text()).toBe(position);
    expect(await scope.innerText()).toBe(originalScope);
    expect(await undo.isEnabled()).toBe(true);
    await window.settle();
    expect(calls).toEqual([]);

    await window.togglePane("Global view");
    const toggle = window.paneToggle("Global view");
    expect(await toggle.evaluate((button) => button === document.activeElement)).toBe(true);
    expect(calls).toEqual([]);
    await window.togglePane("Global view");
    expect(calls).toEqual(["overview"]);
    expect(await second.solo.getAttribute("aria-pressed")).toBe("true");
    expect(await second.volume.inputValue()).toBe("1");
    expect(await second.pan.inputValue()).toBe("-100");
    await second.resetPan.press("Enter");
    await second.resetVolume.click();
    expect(await second.pan.getAttribute("aria-valuetext")).toBe("Center");
    expect(await second.volume.inputValue()).toBe("100");
    expect(await caret.innerText()).toBe("2");
    expect(await scope.innerText()).toBe(originalScope);
    expect(await undo.isEnabled()).toBe(true);
    // Undo dismisses this pending digit without submitting a history action.
    await undo.click();
    await window.settle();
    expect(await caret.innerText()).toBe("");
    expect(await undo.isDisabled()).toBe(true);
    expect(await window.text()).toBe(position);
    expect(await scope.innerText()).toBe(originalScope);
    expect(calls).toEqual(["overview"]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a part without a score staff has its own mixer row and keyboard navigation skips its blank cells", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON();
      if (call?.call !== "open" || call.score !== "guitarDuo") {
        await route.continue();
        return;
      }
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok?: Page };
      const [first, second] = ok?.score.parts ?? [];
      if (!ok || !first || !second) throw new Error("Missing projected guitar duo.");
      // Keep the fixture within the projected page to exercise the detailed map.
      const silent: PartView = { part: "silent-aux", instrument: { kind: "percussion" }, staves: [] };
      const score = { ...ok.score, measureCount: ok.score.measures.length, parts: [first, silent, second] };
      await route.fulfill({ response, json: { ok: { ...ok, score } } });
    });
    await window.choose("guitarDuo");
    await silentClock(window);
    const calls: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
    });
    const position = await window.text();
    const map = barMap(window);
    expect(await map.locator(".overview-track-name").allTextContents()).toEqual([
      "Guitar 1",
      "Percussion 2",
      "Guitar 3",
    ]);
    expect(await map.getByRole("button", { name: "Select track 1", exact: true }).getAttribute("aria-pressed")).toBe(
      "true",
    );
    expect(await map.getByRole("button", { name: "Select track 3", exact: true }).isEnabled()).toBe(true);
    expect(await map.getByRole("button", { name: "Select track 2", exact: true }).count()).toBe(0);
    const silentRow = map
      .getByRole("row")
      .filter({ has: page.getByRole("rowheader", { name: "Percussion 2", exact: true }) });
    const blanks = silentRow.getByRole("cell");
    expect(await blanks.allTextContents()).toEqual(Array.from({ length: 16 }, () => ""));
    expect(await blanks.getByRole("button").count()).toBe(0);
    await blanks.first().click();
    const grid = await map.getByRole("row").evaluateAll((rows) =>
      rows.map((row) => ({
        height: row.getBoundingClientRect().height,
        columns: Array.from(row.children, (cell) => {
          const { left, right } = cell.getBoundingClientRect();
          return [left, right];
        }),
      })),
    );
    expect(grid).toHaveLength(4);
    expect(grid[0]?.columns).toHaveLength(17);
    for (const row of grid.slice(1)) expect(row.columns).toEqual(grid[0]?.columns);
    expect(grid[2]?.height).toBe(grid[1]?.height);

    const firstBar = map.getByRole("button", { name: "Go to track 1 bar 1", exact: true });
    const thirdBar = map.getByRole("button", { name: "Go to track 3 bar 1", exact: true });
    await firstBar.press("ArrowDown");
    expect(await thirdBar.evaluate((button) => button === document.activeElement)).toBe(true);
    expect(await thirdBar.getAttribute("tabindex")).toBe("0");
    await thirdBar.press("ArrowUp");
    expect(await firstBar.evaluate((button) => button === document.activeElement)).toBe(true);

    const mixer = controls(window, 2, "Percussion 2");
    expect(await mixer.mute.getAttribute("aria-pressed")).toBe("false");
    expect(await mixer.solo.getAttribute("aria-pressed")).toBe("false");
    expect(await mixer.volume.inputValue()).toBe("100");
    expect(await mixer.pan.inputValue()).toBe("0");
    await mixer.mute.click();
    await mixer.solo.press("Space");
    await mixer.volume.press("Home");
    await mixer.pan.press("End");
    expect(await mixer.mute.getAttribute("aria-pressed")).toBe("true");
    expect(await mixer.solo.getAttribute("aria-pressed")).toBe("true");
    expect(await mixer.volume.inputValue()).toBe("0");
    expect(await mixer.pan.inputValue()).toBe("100");
    for (const other of [controls(window, 1, "Guitar 1"), controls(window, 3, "Guitar 3")]) {
      expect(await other.mute.getAttribute("aria-pressed")).toBe("false");
      expect(await other.solo.getAttribute("aria-pressed")).toBe("false");
      expect(await other.volume.inputValue()).toBe("100");
      expect(await other.pan.inputValue()).toBe("0");
    }
    await window.settle();
    expect(await page.getByRole("button", { name: "Undo", exact: true }).isDisabled()).toBe(true);
    expect(await window.text()).toBe(position);
    expect(await firstBar.getAttribute("aria-current")).toBe("location");
    expect(calls).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

async function checkFaderValue(button: Locator, expected: string) {
  expect(await button.textContent()).toBe(expected);
  expect(
    await button.evaluate((value) => {
      const slider = value.parentElement?.querySelector("input");
      const row = value.closest("th");
      if (!slider || !row) throw new Error("Missing fader or track header.");
      const bounds = value.getBoundingClientRect();
      const sliderBounds = slider.getBoundingClientRect();
      const rowBounds = row.getBoundingClientRect();
      const text = document.createRange();
      text.selectNodeContents(value);
      const fragments = Array.from(text.getClientRects());
      return {
        lines: fragments.length,
        insideFocusOutline: fragments.every(
          ({ left, top, right, bottom }) =>
            left >= bounds.left + 2 &&
            top >= bounds.top + 2 &&
            right <= bounds.right - 2 &&
            bottom <= bounds.bottom - 2,
        ),
        insideTrack: bounds.left >= rowBounds.left && bounds.right <= rowBounds.right,
        clearOfSlider: bounds.left - sliderBounds.right >= 2 && sliderBounds.width >= 26,
      };
    }),
  ).toEqual({ lines: 1, insideFocusOutline: true, insideTrack: true, clearOfSlider: true });
}

test.each([
  { width: 720, height: 480 },
  { width: 1668, height: 1014 },
])("the entire track and fader labels fit at $width × $height", async ({ width, height }) => {
  const window = await desk.open({ width, height });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    if (!(await globalView(window).isVisible())) await window.togglePane("Global view");
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    const labels = await barMap(window)
      .locator(".overview-track-name")
      .evaluateAll((labels) =>
        labels.map((label) => {
          const box = label.getBoundingClientRect();
          const text = document.createRange();
          text.selectNodeContents(label);
          const ink = text.getBoundingClientRect();
          return {
            name: label.textContent,
            fits: ink.left >= box.left && ink.right <= box.right,
          };
        }),
      );
    expect(labels).toEqual([
      { name: "Guitar 1", fits: true },
      { name: "Guitar 2", fits: true },
    ]);

    const first = controls(window, 1, "Guitar 1");
    const second = controls(window, 2, "Guitar 2");
    await first.volume.click({ position: { x: 3, y: 10 } });
    expect(Number(await first.volume.inputValue())).toBeLessThan(100);
    await first.volume.press("End");
    await first.pan.press("Home");
    await second.pan.press("End");
    const values = [
      [first.resetVolume, "100%"],
      [first.resetPan, "L100"],
      [second.resetVolume, "100%"],
      [second.resetPan, "R100"],
    ] as const;
    for (const [button, expected] of values) await checkFaderValue(button, expected);

    // Exercise wider fallback glyphs as well as the window's normal system font.
    await page.addStyleTag({
      content: ".global-view .track-mix-value { font-family: ui-monospace, monospace; letter-spacing: 0.095em; }",
    });
    await second.pan.press("Tab");
    expect(
      await second.resetPan.evaluate((button) => {
        const style = getComputedStyle(button);
        return button.matches(":focus-visible") && style.outlineStyle === "solid" && style.outlineWidth === "2px";
      }),
    ).toBe(true);
    for (const [button, expected] of values) await checkFaderValue(button, expected);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
