import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { PartView } from "@too-loud/notation-adapter";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const previousLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-overview-layout-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});
afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (previousLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = previousLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

const overview = (window: Window) => window.page.getByRole("region", { name: "Global view", exact: true });
const barMap = (window: Window) => overview(window).getByRole("navigation", { name: "Score bar map" });
const masterRow = (window: Window) => overview(window).getByRole("group", { name: "Master", exact: true });

async function bounds(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`Missing bounds for ${locator}`);
  return box;
}

function aligned(actual: number, expected: number) {
  expect(Math.abs(actual - expected)).toBeLessThanOrEqual(1);
}

async function checkGrid(map: Locator, trackCount: number) {
  const edges = await map.getByRole("row").evaluateAll((rows) =>
    rows.map((row) =>
      Array.from(row.children)
        .slice(1)
        .map((cell) => {
          const { left, right } = cell.getBoundingClientRect();
          return [left, right];
        }),
    ),
  );
  expect(edges).toHaveLength(trackCount + 1);
  expect(edges[0]).toHaveLength(16);
  for (const row of edges.slice(1)) expect(row).toEqual(edges[0]);
}

async function checkRowsInView(map: Locator) {
  const overflows = await map.evaluate((element) => {
    const area = element.getBoundingClientRect();
    return Array.from(element.querySelectorAll("tr"), (row) => {
      const { top, bottom } = row.getBoundingClientRect();
      return top < area.top || bottom > area.top + element.clientHeight;
    });
  });
  expect(overflows).toEqual([false, false, false]);
}

async function projectedPage(window: Window, call: "open" | "read", action: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (response) => new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === call,
    ),
    action(),
  ]);
  const result = (await response.json()) as { ok?: Page };
  if (!result.ok) throw new Error(`Missing score page from ${call}`);
  return result.ok;
}

test("the duo keeps shared preview level in a separate Master row", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const initial = await projectedPage(window, "open", () => window.choose("guitarDuo"));
  await window.press(window.shortcuts.zoomIn);
  expect(await window.size()).toBe("125 %");

  const map = barMap(window);
  expect(await map.locator(".overview-track-label").allTextContents()).toEqual(["Guitar 1", "Guitar 2"]);
  expect(await map.getByRole("row").count()).toBe(3);
  const master = masterRow(window);
  expect(await master.count(), "an accessible Master row outside the track table").toBe(1);
  expect(await master.getByText("Master", { exact: true }).isVisible()).toBe(true);
  expect(await map.getByRole("group", { name: "Master", exact: true }).count()).toBe(0);
  const [mapBounds, masterBounds, panelBounds, masterLabel, trackHeader] = await Promise.all([
    bounds(map),
    bounds(master),
    bounds(overview(window)),
    bounds(master.getByText("Master", { exact: true })),
    bounds(map.getByRole("columnheader", { name: "Track", exact: true })),
  ]);
  aligned(masterBounds.y, mapBounds.y + mapBounds.height);
  aligned(masterLabel.x + masterLabel.width, trackHeader.x + trackHeader.width);
  aligned(panelBounds.y, 872);
  aligned(panelBounds.height, 118);
  await checkGrid(map, 2);
  expect(
    await map.getByRole("button", { name: "Go to track 1 bar 1", exact: true }).getAttribute("aria-description"),
  ).toBe("1 pitched note");
  expect(
    await map.getByRole("button", { name: "Go to track 1 bar 2", exact: true }).getAttribute("aria-description"),
  ).toBe("Empty");

  const calls: string[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session") calls.push(request.postDataJSON().call);
  });
  const second = map.getByRole("button", { name: "Select track 2" });
  const switched = await projectedPage(window, "read", () => second.click());
  await window.settle();
  expect(await second.getAttribute("aria-pressed")).toBe("true");
  expect(switched.staff).not.toBe(initial.staff);
  expect(switched.score).toEqual(initial.score);
  expect(switched.canUndo).toBe(false);
  expect(calls).toEqual(["read"]);

  const level = master.getByRole("group", { name: "Preview level", exact: true });
  const mute = level.getByRole("button", { name: "Mute preview" });
  const gain = level.getByRole("slider", { name: "Shared preview volume" });
  expect(await gain.inputValue()).toBe("100");
  await mute.click();
  expect(await mute.getAttribute("aria-pressed")).toBe("true");
  await gain.press("ArrowLeft");
  expect(await gain.inputValue()).toBe("99");
  expect(await level.getByText("99%", { exact: true }).isVisible()).toBe(true);
  await mute.click();
  expect(await mute.getAttribute("aria-pressed")).toBe("false");
  expect(await gain.inputValue()).toBe("99");
  await window.settle();
  expect(calls).toEqual(["read"]);

  await window.goTo(16);
  expect(await map.getByRole("button", { name: "Go to track 2 bar 16" }).getAttribute("aria-current")).toBe("location");
  const edges = overview(window).getByRole("navigation", { name: "Bar window" });
  const next = await projectedPage(window, "read", () => edges.getByRole("button", { name: "Next window" }).click());
  await window.settle();
  expect(await edges.innerText()).toContain("5–20 of 20");
  expect(next.score.measures.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, index) => index + 5));
  expect(next.score.revision).toBe(initial.score.revision);
  expect(next.canUndo).toBe(false);
  expect(await map.getByRole("button", { name: "Go to track 2 bar 1", exact: true }).count()).toBe(0);
  expect(await map.getByRole("button", { name: "Go to track 2 bar 17" }).getAttribute("aria-current")).toBe("location");
  const first = map.getByRole("button", { name: "Select track 1" });
  const returned = await projectedPage(window, "read", () => first.click());
  await window.settle();
  expect(returned.score).toEqual(next.score);
  expect(await first.getAttribute("aria-pressed")).toBe("true");
  expect(await map.getByRole("button", { name: "Go to track 1 bar 17" }).getAttribute("aria-current")).toBe("location");
  expect(await gain.inputValue()).toBe("99");
  expect(calls).toEqual(["read", "read", "read"]);
  await checkGrid(map, 2);
  expect(window.complaints).toEqual([]);
});

test("the solo labels and the compact duo controls remain reachable", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  expect(await barMap(window).locator(".overview-track-label").allTextContents()).toEqual(["1 Guitar"]);
  expect(await barMap(window).getByRole("button", { name: "Select track 1" }).count()).toBe(0);
  expect(await masterRow(window).getByRole("slider", { name: "Preview volume", exact: true }).isVisible()).toBe(true);

  await window.choose("guitarDuo");
  await window.press(window.shortcuts.zoomIn);
  aligned((await bounds(overview(window))).height, 134);
  await checkRowsInView(barMap(window));
  expect(await masterRow(window).isVisible()).toBe(true);
  await page.setViewportSize({ width: 720, height: 480 });
  await window.settle();
  expect(await overview(window).count()).toBe(0);
  await page.getByRole("button", { name: "Global view", exact: true }).click();
  await window.settle();
  for (const control of [
    masterRow(window).getByRole("button", { name: "Mute preview" }),
    masterRow(window).getByRole("slider", { name: "Shared preview volume" }),
    page.getByRole("textbox", { name: "Bar", exact: true }),
    ...[1, 2].flatMap((index) => {
      const name = `track ${index} (Guitar ${index})`;
      const row = barMap(window).getByRole("rowheader", { name: `Guitar ${index}`, exact: true });
      return [
        row.getByRole("button", { name: `Select track ${index}`, exact: true }),
        row.getByRole("button", { name: `Mute ${name}`, exact: true }),
        row.getByRole("button", { name: `Solo ${name}`, exact: true }),
        row.getByRole("slider", { name: `Preview volume for ${name}`, exact: true }),
        row.getByRole("slider", { name: `Preview pan for ${name}`, exact: true }),
        row.getByRole("button", { name: `Reset preview volume for ${name}`, exact: true }),
        row.getByRole("button", { name: `Reset preview pan for ${name}`, exact: true }),
      ];
    }),
  ]) {
    expect(
      await control.evaluate((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
      }),
    ).toBe(true);
  }
  await checkGrid(barMap(window), 2);
  await checkRowsInView(barMap(window));
  expect(await page.getByRole("status", { name: "Bar action scope" }).innerText()).toContain("All tracks");
  expect(
    await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.scrollHeight]),
  ).toEqual([720, 480]);
  expect(window.complaints).toEqual([]);
});

test("a four-part drawing fixture scrolls the map while keeping its headers and Master pinned", async () => {
  const window = await desk.open({ width: 560, height: 650 });
  const { page } = window;
  // Extend this one drawing response with two empty parts and a longer total. Leave the projected 16 bars
  // and active guitar unchanged. No interaction with the synthetic parts is sent back to Rust.
  await page.route("**/session", async (route) => {
    const request = route.request().postDataJSON();
    if (request?.call !== "open" || request.score !== "guitarDuo") {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    const { ok } = (await response.json()) as { ok?: Page };
    if (!ok) {
      await route.fulfill({ response });
      return;
    }
    const drawingParts: readonly PartView[] = [
      { part: "drawing-pitched", instrument: { kind: "pitched" }, staves: [{ staff: "drawing-staff-3", bars: [] }] },
      { part: "drawing-drums", instrument: { kind: "percussion" }, staves: [{ staff: "drawing-staff-4", bars: [] }] },
    ];
    await route.fulfill({
      response,
      json: { ok: { ...ok, score: { ...ok.score, measureCount: 33, parts: [...ok.score.parts, ...drawingParts] } } },
    });
  });
  await window.choose("guitarDuo");
  const map = barMap(window);
  expect(await overview(window).getByRole("navigation", { name: "Bar window" }).innerText()).toContain("1–16 of 33");
  expect(await map.locator(".overview-track-label").allTextContents()).toEqual([
    "Guitar 1",
    "Guitar 2",
    "Pitched instrument 3",
    "Percussion 4",
  ]);
  await checkGrid(map, 4);
  const master = masterRow(window);
  const before = await bounds(master);
  const trackHeader = map.getByRole("columnheader", { name: "Track", exact: true });
  const farHeader = map.getByRole("button", { name: "Select bar 16 on all tracks", exact: true });
  const farCell = map.getByRole("button", { name: "Go to track 4 bar 16", exact: true });
  const scrollport = await bounds(map);
  expect((await bounds(farHeader)).x).toBeGreaterThan(scrollport.x + scrollport.width);
  expect((await bounds(farCell)).y).toBeGreaterThan(scrollport.y + scrollport.height - 24);
  const scroll = await map.evaluate((element) => {
    element.scrollLeft = element.scrollWidth;
    element.scrollTop = element.scrollHeight;
    return [element.scrollLeft, element.scrollTop];
  });
  for (const offset of scroll) expect(offset).toBeGreaterThan(0);
  const pinned = await bounds(trackHeader);
  aligned(pinned.x, scrollport.x);
  aligned(pinned.y, scrollport.y);
  aligned((await bounds(map.getByRole("rowheader").last())).x, pinned.x);
  expect(
    await farCell.evaluate((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(x + width / 2, y + height / 2));
    }),
  ).toBe(true);
  expect(await bounds(master)).toEqual(before);
  await checkGrid(map, 4);
  expect(
    await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.scrollHeight]),
  ).toEqual([560, 650]);
  expect(window.complaints).toEqual([]);
});
