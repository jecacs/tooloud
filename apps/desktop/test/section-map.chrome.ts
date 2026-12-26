import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Overview } from "../src/session/overview.ts";
import type { Page, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const globalView = (window: Window) => window.page.getByRole("region", { name: "Global view", exact: true });
const timeline = (window: Window) => globalView(window).getByRole("button", { name: "Whole-score activity" });
const readout = (window: Window) => globalView(window).getByRole("status", { name: "Whole-score location" });
const drawing = (window: Window) => window.page.locator(".editable-score .drawing");

async function bounds(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`Missing geometry for ${locator}`);
  return box;
}

async function cell(window: Window, bar: number, bars: number, track = 1, tracks = 1) {
  const { x, y, width, height } = await bounds(timeline(window));
  return { x: x + ((bar - 0.5) * width) / bars, y: y + ((track - 0.5) * height) / tracks };
}

async function waitForMap(window: Window) {
  await expect.poll(() => timeline(window).getAttribute("aria-disabled")).toBe("false");
}

async function call<T>(window: Window, name: string, act: () => Promise<unknown>) {
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (reply) => new URL(reply.url()).pathname === "/session" && reply.request().postDataJSON()?.call === name,
    ),
    act(),
  ]);
  const { ok } = (await response.json()) as { ok?: T };
  if (!ok) throw new Error(`Missing checked ${name} result`);
  await window.settle();
  return { value: ok, request: response.request().postDataJSON() };
}

function writesIn(window: Window): unknown[] {
  const writes: unknown[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") {
      writes.push(request.postDataJSON().intent.action);
    }
  });
  return writes;
}

async function labelBar(window: Window, number: number, label: string) {
  const { page } = window;
  const marker = page.getByRole("button", { name: "Section marker", exact: true });
  if (!(await marker.isVisible())) await window.paneToggle("Editing palette").click();
  await marker.click();
  const dialog = page.getByRole("dialog", { name: "Section", exact: true });
  await dialog.getByRole("textbox", { name: "Name", exact: true }).fill(label);
  const { value, request } = await call<Submitted>(window, "submit", () =>
    dialog.getByRole("button", { name: "OK", exact: true }).click(),
  );
  const head = value.page.score.measures.find((head) => head.number === number);
  if (!head) throw new Error(`Bar ${number} was outside the edited projection`);
  expect(head.section).toBe(label);
  expect(request.intent.action).toEqual({
    do: "edit",
    edits: [{ do: "setSection", at: { measure: head.measure, number }, label }],
  });
  await waitForMap(window);
  return head;
}

async function jump(window: Window, bar: number, action: () => Promise<unknown>) {
  const response = await call<Page>(window, "read", action);
  expect(response.value.stops[response.value.caret]?.number).toBe(bar);
  expect(response.value.score.measures).toHaveLength(16);
  await waitForMap(window);
  return response.value;
}

test("marked bars retain their checked 1, 17 and 256 destinations across real jumps", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("longGuitar");
    await waitForMap(window);
    const writes = writesIn(window);
    const pointerJump = async (bar: number) => {
      const { x, y } = await cell(window, bar, 256);
      return jump(window, bar, () => page.mouse.click(x, y));
    };

    const intro = await labelBar(window, 1, "Intro");
    await pointerJump(17);
    const verse = await labelBar(window, 17, "Verse");
    await pointerJump(256);
    const end = await labelBar(window, 256, "Ending");
    expect(await timeline(window).locator(".whole-score-sections").getAttribute("d")).toBe(
      "M0.5 0v5M16.5 0v5M255.5 0v5",
    );
    expect(await readout(window).textContent()).toContain("Bar 256 · Section Ending");
    expect(await drawing(window).getByText("Ending", { exact: true }).count()).toBe(1);

    await page.mouse.move(0, 0);
    await timeline(window).focus();
    await page.keyboard.press("Home");
    expect(await readout(window).textContent()).toContain("Bar 1 · Section Intro");
    const first = await jump(window, 1, () => page.keyboard.press("Enter"));
    expect(first.score.measures[0]).toEqual(intro);
    const atVerse = await cell(window, 17, 256);
    await page.mouse.move(atVerse.x, atVerse.y);
    expect(await readout(window).textContent()).toContain("Bar 17 · Section Verse");
    const middle = await pointerJump(17);
    expect(middle.score.measures.find(({ number }) => number === 17)).toEqual(verse);
    expect(await drawing(window).getByText("Verse", { exact: true }).count()).toBe(1);
    const last = await pointerJump(256);
    expect(last.score.measures.at(-1)).toEqual(end);
    expect(first.score.revision).toBe(last.score.revision);
    expect(writes).toHaveLength(3);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("both tracks show the exact marks and the numbered range still sends checked pairs", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await waitForMap(window);
    const firstLabel = "ArrivalWWW".repeat(3);
    const secondLabel = "Bridge界".repeat(4);
    const writes = writesIn(window);
    const first = await labelBar(window, 1, firstLabel);
    await window.goTo(2);
    const second = await labelBar(window, 2, secondLabel);
    await page.mouse.move(0, 0);
    const numbered = (bar: number) =>
      globalView(window).getByRole("button", { name: `Select bar ${bar} on all tracks`, exact: true });
    const row = (track: number, bar: number) =>
      globalView(window).getByRole("button", { name: `Go to track ${track} bar ${bar}`, exact: true });
    expect(await numbered(2).innerText()).toBe("2");
    expect(await numbered(2).getAttribute("data-section")).toBe("true");
    expect(await numbered(2).getAttribute("aria-description")).toBe(`Section ${secondLabel}`);
    expect(await numbered(3).getAttribute("aria-description")).toBeNull();
    expect(await numbered(3).getAttribute("title")).toBe("Select bar 3 on all tracks");
    for (const track of [1, 2]) {
      expect(await row(track, 2).getAttribute("aria-description")).toBe(`Section ${secondLabel} · Empty`);
      expect(await row(track, 3).getAttribute("aria-description")).toBe("Empty");
    }

    const marked = (prefix: string) =>
      drawing(window)
        .locator("svg text")
        .filter({ hasText: new RegExp(`^${prefix}.*…$`) });
    const checkInk = async () => {
      const paper = await bounds(drawing(window).locator(":scope > div"));
      const heading = await bounds(page.locator(".editable-score .score-heading"));
      const credit = await window.credit();
      if (!credit) throw new Error("Missing renderer attribution");
      const a = await bounds(marked("Arrival"));
      const b = await bounds(marked("Bridge"));
      for (const ink of [a, b]) {
        expect(ink.width).toBeGreaterThan(0);
        expect(ink.height).toBeGreaterThan(0);
        expect(ink.x).toBeGreaterThanOrEqual(paper.x);
        expect(ink.x + ink.width).toBeLessThanOrEqual(paper.x + paper.width);
        expect(ink.y).toBeGreaterThanOrEqual(heading.y + heading.height);
        expect(
          ink.x + ink.width <= credit.x ||
            credit.x + credit.width <= ink.x ||
            ink.y + ink.height <= credit.y ||
            credit.y + credit.height <= ink.y,
        ).toBe(true);
      }
      expect(a.x + a.width <= b.x || a.y + a.height <= b.y || b.y + b.height <= a.y).toBe(true);
      expect((await window.heads()).length).toBeGreaterThan(0);
      expect((await window.frets()).length).toBeGreaterThan(0);
    };

    await checkInk();
    await row(2, 1).click();
    await window.settle();
    await window.press(shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    await checkInk();
    await window.click((await window.heads())[0]);
    const linked = await window.marks("selection");
    expect(linked).toHaveLength(2);
    await window.click((await window.frets())[0]);
    expect(await window.marks("selection")).toEqual(linked);

    const compact = { width: 720, height: 480 };
    await page.setViewportSize(compact);
    await window.settle();
    if (!(await globalView(window).isVisible())) await window.paneToggle("Global view").click();
    await page.getByRole("application", { name: "Score", exact: true }).focus();
    await window.press(shortcuts.zoomIn, shortcuts.zoomIn);
    expect(await window.size()).toBe("200 %");
    const fixed = page.getByRole("button", { name: "Fixed page width", exact: true });
    await fixed.click();
    await window.settle();
    await checkInk();
    await fixed.click();
    await window.settle();
    await checkInk();

    const map = await bounds(timeline(window));
    const numbers = await bounds(globalView(window).getByRole("navigation", { name: "Score bar map" }));
    expect(map.width).toBeGreaterThan(300);
    expect(map.y + map.height).toBeLessThanOrEqual(numbers.y);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(compact.width);

    await numbered(1).click();
    await numbered(2).click({ modifiers: ["Shift"] });
    await window.settle();
    expect(await numbered(1).getAttribute("aria-pressed")).toBe("true");
    expect(await numbered(2).getAttribute("aria-pressed")).toBe("true");
    const duplicate = await window.change(shortcuts.duplicateBars);
    expect(writes.at(-1)).toEqual({
      do: "bars",
      command: "duplicate",
      from: { measure: first.measure, number: 1 },
      to: { measure: second.measure, number: 2 },
    });
    expect(duplicate.page.score.measures.slice(0, 4).map(({ section }) => section)).toEqual([
      firstLabel,
      secondLabel,
      undefined,
      undefined,
    ]);
    expect(writes).toHaveLength(3);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("invalid and disagreeing overview marks disable navigation until a checked reply arrives", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  try {
    let fault: "invalid" | "disagree" | null = "invalid";
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON()?.call !== "overview" || fault === null) return route.continue();
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok: Overview };
      const measures = ok.measures.map((point) => {
        if (fault === "invalid" && point.number === 17) return { ...point, section: "bad\u202e" };
        if (fault === "disagree" && point.number === 1) return { ...point, section: "Invented" };
        return point;
      });
      return route.fulfill({ response, json: { ok: { ...ok, measures } } });
    });
    await window.choose("guitarDuo");
    const writes = writesIn(window);
    const reads: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "read") {
        reads.push(request.postDataJSON());
      }
    });
    const retry = globalView(window).getByRole("button", { name: "Retry overview" });
    const before = await window.text();
    for (const next of ["disagree", null] as const) {
      await retry.waitFor();
      expect(await timeline(window).getAttribute("aria-disabled")).toBe("true");
      expect(await timeline(window).locator(".whole-score-sections").count()).toBe(0);
      const at = await cell(window, 17, 20, 2, 2);
      await page.mouse.click(at.x, at.y);
      await timeline(window).focus();
      await page.keyboard.press("Enter");
      expect(await window.text()).toBe(before);
      expect(reads).toEqual([]);
      expect(writes).toEqual([]);
      fault = next;
      await retry.click();
      await window.settle();
    }
    await waitForMap(window);
    expect(await readout(window).textContent()).not.toContain("Section");
    await timeline(window).focus();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("End");
    const checked = await jump(window, 20, () => page.keyboard.press("Space"));
    expect(checked.staff).toBe(checked.score.parts[1]?.staves[0]?.staff);
    expect(reads).toHaveLength(1);
    expect(writes).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
