import type { PartView } from "@too-loud/notation-adapter";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Overview } from "../src/session/overview.ts";
import type { Page } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(async () => desk?.end());

const globalView = (window: Window) => window.page.getByRole("region", { name: "Global view", exact: true });
const timeline = (window: Window) => globalView(window).getByRole("button", { name: "Whole-score activity" });
const detailed = (window: Window) => globalView(window).getByRole("navigation", { name: "Score bar map" });
const windowRange = (window: Window) => globalView(window).getByRole("navigation", { name: "Bar window" });

async function bounds(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`Missing bounds for ${locator}`);
  return box;
}

async function cell(window: Window, bar: number, bars: number, track = 1, tracks = 1) {
  const { x, y, width, height } = await bounds(timeline(window));
  return { x: x + ((bar - 0.5) * width) / bars, y: y + ((track - 0.5) * height) / tracks };
}

async function read(window: Window, action: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "read",
      { timeout: 5000 },
    ),
    action(),
  ]);
  const { ok } = (await response.json()) as { ok?: Page };
  if (!ok) throw new Error("Missing checked score projection");
  await window.settle();
  return ok;
}

function checkPage(page: Page, caret: number, first: number) {
  expect(page.stops[page.caret]?.number).toBe(caret);
  expect(page.score.measures.map(({ number }) => number)).toEqual(
    Array.from({ length: 16 }, (_, index) => first + index),
  );
  expect(page.canUndo).toBe(false);
  expect(page.canRedo).toBe(false);
}

test("one click reaches bars 17 and 256 of the real riff and a key returns to 1", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await timeline(window).waitFor();
    expect(await windowRange(window).innerText()).toContain("1–16 of 256");
    const writes: unknown[] = [];
    const summaries: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") writes.push(body);
      if (body?.call === "overview") summaries.push(body);
    });

    const jump = async (bar: number) => {
      const { x, y } = await cell(window, bar, 256);
      return read(window, () => page.mouse.click(x, y));
    };
    const middle = await jump(17);
    checkPage(middle, 17, 9);
    expect(await windowRange(window).innerText()).toContain("9–24 of 256");
    const last = await jump(256);
    checkPage(last, 256, 241);
    expect(await windowRange(window).innerText()).toContain("241–256 of 256");

    const before = await window.text();
    await timeline(window).focus();
    await page.keyboard.press("Home");
    expect(await window.text()).toBe(before);
    const first = await read(window, () => page.keyboard.press("Enter"));
    checkPage(first, 1, 1);
    expect(first.score.revision).toBe(middle.score.revision);
    expect(last.score.revision).toBe(middle.score.revision);
    expect(await detailed(window).locator(".overview-bar").count()).toBe(16);
    expect(await page.locator(".sheet .drawing").count()).toBe(1);
    expect(writes).toEqual([]);
    expect(summaries).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

const readout = (window: Window) => window.page.getByRole("status", { name: "Whole-score location" });

async function actAt(window: Window, bar: number, bars: number, track = 1, tracks = 1) {
  const { x, y } = await cell(window, bar, bars, track, tracks);
  return read(window, () => window.page.mouse.click(x, y));
}

function waitCall(window: Window, call: string, match = (_: Record<string, unknown>) => true) {
  return window.page.waitForResponse(
    (response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === call && match(request);
    },
    { timeout: 5000 },
  );
}

test.each(["Enter", "Space"])("%s activates the displayed hover target without a pointer click", async (key) => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const map = timeline(window);
    await map.focus();
    const at = await cell(window, 17, 20, 2, 2);
    const before = await window.text();
    expect(await readout(window).textContent()).toBe("Guitar 1 · Bar 1 · 1 pitched note");
    await page.mouse.move(at.x, at.y);
    expect(await readout(window).textContent()).toBe("Guitar 2 · Bar 17 · Empty");
    expect(await window.text()).toBe(before);
    await page.mouse.move(at.x, at.y - 30);
    expect(await readout(window).textContent()).toBe("Guitar 1 · Bar 1 · 1 pitched note");
    await page.mouse.move(at.x, at.y);
    expect(await readout(window).textContent()).toBe("Guitar 2 · Bar 17 · Empty");
    expect(await map.evaluate((element) => document.activeElement === element)).toBe(true);
    expect(await window.text()).toBe(before);

    const switched = await read(window, () => page.keyboard.press(key));
    expect(switched.staff).toBe(switched.score.parts[1]?.staves[0]?.staff);
    checkPage(switched, 17, 5);
    expect(await window.hasFocus()).toBe(true);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the compact duo inspects and activates the second guitar outside the editing window", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    if (!(await globalView(window).isVisible())) {
      await page.getByRole("button", { name: "Global view", exact: true }).click();
    }
    await window.settle();
    const last = windowRange(window).getByRole("button", { name: "Last bar in the score", exact: true });
    await last.focus();
    await page.keyboard.press("Tab");
    expect(await timeline(window).evaluate((element) => document.activeElement === element)).toBe(true);
    expect(await readout(window).textContent()).toBe("Guitar 1 · Bar 1 · 1 pitched note");
    const before = await window.text();

    const second = await cell(window, 17, 20, 2, 2);
    await page.mouse.move(second.x, second.y);
    expect(await readout(window).textContent()).toBe("Guitar 2 · Bar 17 · Empty");
    expect(await window.text()).toBe(before);
    expect(await windowRange(window).innerText()).toContain("1–16 of 20");
    const switched = await read(window, () => page.mouse.click(second.x, second.y));
    expect(switched.staff).toBe(switched.score.parts[1]?.staves[0]?.staff);
    checkPage(switched, 17, 5);

    const select = (bar: number) => detailed(window).getByRole("button", { name: `Select bar ${bar} on all tracks` });
    await select(17).click();
    await select(19).click({ modifiers: ["Shift"] });
    await window.settle();
    const scope = page.getByRole("status", { name: "Bar action scope" });
    expect(await scope.innerText()).toBe("Bar actions · Selected bars 17–19 · All tracks");
    const caret = await window.text();
    await timeline(window).focus();
    await page.keyboard.press("Home");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowRight");
    expect(await readout(window).textContent()).toBe("Guitar 1 · Bar 2 · Empty");
    expect(await window.text()).toBe(caret);
    expect(await scope.innerText()).toBe("Bar actions · Selected bars 17–19 · All tracks");
    expect(await timeline(window).evaluate((element) => document.activeElement === element)).toBe(true);
    const returned = await read(window, () => page.keyboard.press("Space"));
    expect(returned.staff).toBe(returned.score.parts[0]?.staves[0]?.staff);
    checkPage(returned, 2, 1);

    const map = await bounds(timeline(window));
    const panel = await bounds(globalView(window));
    const detail = await bounds(detailed(window));
    expect(map.width).toBeGreaterThan(300);
    expect(map.x + map.width).toBeLessThanOrEqual(panel.x + panel.width);
    expect(map.y + map.height).toBeLessThanOrEqual(detail.y);
    expect(await scope.isVisible()).toBe(true);
    expect(
      await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.scrollHeight]),
    ).toEqual([720, 480]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("a stationary pointer follows a resized timeline and activates the announced cell", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    const map = timeline(window);
    const original = await bounds(map);
    const x = Math.floor(original.x + original.width * 0.55);
    const y = Math.floor(original.y + original.height * 0.75);
    await page.mouse.move(x, y);
    expect(await readout(window).textContent()).toBe("Guitar 2 · Bar 11 · Empty");
    const caret = await window.text();
    await page.mouse.down();

    // Stress the mounted layout with the full playback label, independently of the playback clock.
    await globalView(window)
      .locator(".overview-heading")
      .evaluate((heading) => {
        const label = document.createElement("span");
        label.className = "overview-playing-label";
        label.textContent = "Playing 17 · outside the score map page";
        heading.append(label);
      });
    const resized = await bounds(map);
    expect(resized.width).toBeLessThan(original.width);
    const target = 1 + Math.floor(((x - resized.x) * 20) / resized.width);
    expect(target).toBeGreaterThan(11);
    expect(target).toBeLessThanOrEqual(20);
    await expect.poll(() => readout(window).textContent()).toBe(`Guitar 2 · Bar ${target} · Empty`);
    const highlighted = await bounds(map.locator(".whole-score-cursor"));
    expect(x).toBeGreaterThan(highlighted.x);
    expect(x).toBeLessThan(highlighted.x + highlighted.width);
    expect(y).toBeGreaterThan(highlighted.y);
    expect(y).toBeLessThan(highlighted.y + highlighted.height);
    await page.mouse.up();
    await window.settle();
    expect(await window.text()).toBe(caret);

    const switched = await read(window, async () => {
      await page.mouse.down();
      await page.mouse.up();
    });
    expect(switched.staff).toBe(switched.score.parts[1]?.staves[0]?.staff);
    expect(switched.stops[switched.caret]?.number).toBe(target);
    expect(switched.canUndo).toBe(false);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("scrolling a lane under a stationary mouse inspects the part now beneath it", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    // Add two drawing-only lanes for scroll geometry. Rust keeps the real two-guitar score.
    const extra: readonly PartView[] = [
      { part: "drawing-part-3", instrument: { kind: "pitched" }, staves: [{ staff: "drawing-staff-3", bars: [] }] },
      { part: "drawing-part-4", instrument: { kind: "percussion" }, staves: [{ staff: "drawing-staff-4", bars: [] }] },
    ];
    await page.route("**/session", async (route) => {
      const call = route.request().postDataJSON();
      if (call?.call === "open" && call.score === "guitarDuo") {
        const response = await route.fetch();
        const { ok } = (await response.json()) as { ok: Page };
        await route.fulfill({
          response,
          json: { ok: { ...ok, score: { ...ok.score, parts: [...ok.score.parts, ...extra] } } },
        });
        return;
      }
      if (call?.call === "overview") {
        const response = await route.fetch();
        const { ok } = (await response.json()) as { ok: Overview };
        const bars = ok.measures.map(() => ({ pitches: 0, percussion: 0, rests: 0 }));
        const parts = [...ok.parts, ...extra.map(({ part }) => ({ part, bars }))];
        await route.fulfill({ response, json: { ok: { ...ok, parts } } });
        return;
      }
      await route.continue();
    });
    await window.choose("guitarDuo");
    const caret = await window.text();
    const at = await cell(window, 17, 20, 1, 4);
    await page.mouse.move(at.x, at.y);
    expect(await readout(window).textContent()).toBe("Guitar 1 · Bar 17 · Empty");
    await page.mouse.wheel(0, 20);
    await expect.poll(() => readout(window).textContent()).toBe("Pitched instrument 3 · Bar 17 · Empty");
    expect(await window.text()).toBe(caret);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("deleting and undoing the reached last bar refreshes the map and its chunk bounds", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    const last = await actAt(window, 256, 256);
    const lastMeasure = last.score.measures.at(-1)?.measure;
    const selectLast = () => detailed(window).getByRole("button", { name: "Select bar 256", exact: true }).click();
    await selectLast();
    await window.press(window.shortcuts.deleteBars);
    const dialog = page.getByRole("dialog", { name: "Delete selected bars?" });
    const deleted = waitCall(window, "submit");
    await dialog.getByRole("button", { name: "Delete bars" }).click();
    expect((await (await deleted).json()).ok.page.score.measureCount).toBe(255);
    await window.settle();
    expect(await windowRange(window).innerText()).toContain("240–255 of 255");
    expect(await globalView(window).locator(".whole-score-range").textContent()).toBe("1–255");

    const restored = await window.change(window.shortcuts.undo);
    expect(restored.page.score.measureCount).toBe(256);
    expect(restored.page.score.measures.at(-1)?.measure).toBe(lastMeasure);
    expect(await globalView(window).locator(".whole-score-range").textContent()).toBe("1–256");
    await detailed(window).getByRole("button", { name: "Select bar 255", exact: true }).click();
    const at = await cell(window, 200, 256);
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    const extended = await window.change(window.shortcuts.duplicateBars);
    expect(extended.page.score.measureCount).toBe(257);
    const afterEdit = await window.text();
    expect(afterEdit).toMatch(/^Bar 256, /);
    expect(await readout(window).textContent()).toMatch(/^Guitar · Bar 256 · /);
    expect(
      await timeline(window).evaluate((element, { x, y }) => element.contains(document.elementFromPoint(x, y)), at),
    ).toBe(true);
    await page.mouse.up();
    await window.settle();
    expect(await window.text()).toBe(afterEdit);

    const pages = globalView(window).getByRole("navigation", { name: "Whole-score pages" });
    const previousChunk = pages.getByRole("button", { name: "Previous overview chunk" });
    const nextChunk = pages.getByRole("button", { name: "Next overview chunk" });
    const lastChunk = pages.getByRole("button", { name: "Last overview chunk" });
    const firstChunk = pages.getByRole("button", { name: "First overview chunk" });
    const caret = await window.text();
    for (const [control, range] of [
      [firstChunk, "1–256"],
      [nextChunk, "257"],
      [previousChunk, "1–256"],
      [lastChunk, "257"],
      [firstChunk, "1–256"],
    ] as const) {
      if (await control.isEnabled()) await control.click();
      await window.settle();
      expect(await globalView(window).locator(".whole-score-range").textContent()).toBe(range);
      expect(await timeline(window).getAttribute("aria-disabled")).toBe("false");
      expect(await window.text()).toBe(caret);
    }

    // Exercise the real 256-column chunk and pager with the widest playback label at these sizes.
    // Inserting the label alone keeps this geometry control independent of the playback clock.
    for (const width of [720, 761, 900, 1024, 1080]) {
      await page.setViewportSize({ width, height: 750 });
      await window.settle();
      if (!(await globalView(window).isVisible())) {
        await page.getByRole("button", { name: "Global view", exact: true }).click();
        await window.settle();
      }
      const heading = globalView(window).locator(".overview-heading");
      await heading.evaluate((element) => {
        const label = document.createElement("span");
        label.className = "overview-playing-label";
        label.textContent = "Playing 257 · outside the score map page";
        element.append(label);
      });
      expect((await bounds(timeline(window))).width).toBeGreaterThanOrEqual(256);
      const label = heading.locator(".overview-playing-label");
      const labelBox = await bounds(label);
      expect(labelBox.x + labelBox.width).toBeLessThanOrEqual(width);
      expect(await globalView(window).getByRole("group", { name: "Master", exact: true }).isVisible()).toBe(true);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);
      await label.evaluate((element) => element.remove());
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((ready) => {
    resolve = ready;
  });
  return { promise, resolve };
}

test("a delayed old overview cannot grant a jump while a fresh rest remains distinct from empty", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  const held = deferred<void>();
  const arrived = deferred<string>();
  const refused = deferred<string>();
  const reads: unknown[] = [];
  try {
    // Let Chrome deliver the held response even after the client replaces its request.
    await page.evaluate(() => {
      const original = globalThis.fetch;
      globalThis.fetch = (input, init) =>
        original(
          input,
          typeof init?.body === "string" && JSON.parse(init.body).call === "overview"
            ? { ...init, signal: null }
            : init,
        );
    });
    let overviewCalls = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "read") {
        reads.push(request.postDataJSON());
      }
    });
    await page.route("**/session", async (route) => {
      const request = route.request().postDataJSON();
      if (request?.call === "overview") {
        overviewCalls += 1;
        if (overviewCalls === 1) {
          const response = await route.fetch();
          arrived.resolve(request.revision);
          await held.promise;
          await route.fulfill({ response });
          return;
        }
        if (overviewCalls === 2) {
          await route.fulfill({ json: { error: { reason: "overviewLimit", message: "Temporarily unavailable" } } });
          refused.resolve(request.revision);
          return;
        }
      }
      await route.continue();
    });

    await page.getByRole("combobox", { name: "Open a score", exact: true }).selectOption("guitarDuo");
    const oldRevision = await arrived.promise;
    await globalView(window).getByText("Loading whole-score activity…", { exact: true }).waitFor();
    const { x, y } = await cell(window, 17, 20, 2, 2);
    await page.mouse.click(x, y);
    expect(reads).toEqual([]);
    expect(await window.text()).toMatch(/^Bar 1, /);

    const projected = waitCall(window, "read");
    await detailed(window).getByRole("button", { name: "Go to track 2 bar 2", exact: true }).click();
    await projected;
    await expect.poll(() => window.hasFocus()).toBe(true);
    const written = waitCall(window, "submit");
    await page.keyboard.press("r");
    const newRevision = (await (await written).json()).ok.page.score.revision;
    expect(newRevision).not.toBe(oldRevision);
    // The old request holds the channel until its deadline. Observe the new
    // request's actual refusal before checking for its Retry button.
    expect(await refused.promise).toBe(newRevision);

    const retry = globalView(window).getByRole("button", { name: "Retry overview" });
    await retry.waitFor();
    expect(await readout(window).textContent()).toContain("Whole-score activity unavailable");
    expect(await timeline(window).getAttribute("aria-disabled")).toBe("true");
    await timeline(window).focus();
    await page.keyboard.press("End");
    await page.keyboard.press("Enter");
    expect(reads).toHaveLength(1);
    expect(await window.text()).toMatch(/^Bar 2, /);

    const ready = waitCall(window, "overview", (request) => request.revision !== oldRevision);
    await retry.focus();
    await page.keyboard.press("Enter");
    await ready;
    expect(await timeline(window).evaluate((element) => document.activeElement === element)).toBe(true);
    await expect.poll(() => timeline(window).getAttribute("aria-disabled")).toBe("false");
    const inspect = async (bar: number) => {
      const at = await cell(window, bar, 20, 2, 2);
      await page.mouse.move(at.x, at.y);
      return readout(window).textContent();
    };
    expect(await inspect(2)).toBe("Guitar 2 · Bar 2 · 1 rest");
    expect(await inspect(3)).toBe("Guitar 2 · Bar 3 · Empty");

    const trackCell = (bar: number) =>
      detailed(window).getByRole("button", { name: `Go to track 2 bar ${bar}`, exact: true });
    const occupied = trackCell(1);
    const filled = await bounds(occupied.locator(".overview-notes"));
    const outer = await bounds(occupied);
    expect(filled.width / outer.width).toBeGreaterThan(0.8);
    expect(filled.height / outer.height).toBeGreaterThan(0.7);
    expect(
      await occupied.locator(".overview-notes").evaluate((element) => getComputedStyle(element).backgroundColor),
    ).toBe("rgb(219, 178, 95)");
    expect(await occupied.getAttribute("aria-description")).toBe("2 pitched notes");
    expect(await trackCell(2).locator(".overview-rest").isVisible()).toBe(true);
    expect(await trackCell(2).locator(".overview-notes").count()).toBe(0);
    expect(await trackCell(3).locator(".overview-notes, .overview-rest").count()).toBe(0);

    const old = waitCall(window, "overview", (request) => request.revision === oldRevision);
    held.resolve();
    await old;
    await window.settle();
    expect(await inspect(2)).toBe("Guitar 2 · Bar 2 · 1 rest");
    expect(await window.text()).toMatch(/^Bar 2, /);
    expect(reads).toHaveLength(1);
    expect(overviewCalls).toBe(3);
    expect(window.complaints).toEqual([]);
  } finally {
    held.resolve();
    await page.close();
  }
});
