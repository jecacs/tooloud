import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Intent, Page, ProjectResult, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-section-ink-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});
afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const mark = (window: Window, bar: number) => button(window, `Edit section at bar ${bar}`);
const sheet = (window: Window) => window.page.getByRole("application", { name: "Score", exact: true });
const drawing = (window: Window) => sheet(window).locator(".editable-score .drawing");
const inkAt = (window: Window, index: number) => drawing(window).locator(`svg g.tl-section-${index} text`);
const dialog = (window: Window) => window.page.getByRole("dialog", { name: "Section", exact: true });
const input = (window: Window) => dialog(window).getByRole("textbox", { name: "Name", exact: true });
const action = (window: Window, name: string) => dialog(window).getByRole("button", { name, exact: true });
const focused = (target: Locator) => target.evaluate((element) => element === document.activeElement);

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  await window.settle();
  return result.ok;
}

function traffic(window: Window) {
  const writes: Intent[] = [];
  const reads: unknown[] = [];
  const previews: unknown[] = [];
  window.page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const message = request.postDataJSON();
    if (message?.call === "submit") writes.push(message.intent);
    if (message?.call === "read") reads.push(message);
    if (message?.call === "preview") previews.push(message);
  });
  return { writes, reads, previews };
}

async function labelCaret(window: Window, label: string) {
  const marker = button(window, "Section marker");
  if (!(await marker.isVisible())) await window.togglePane("Editing palette");
  await marker.click();
  await input(window).fill(label);
  return (await call<Submitted>(window, "submit", () => action(window, "OK").click())).page;
}

function head(page: Page, bar: number) {
  const head = page.score.measures.find(({ number }) => number === bar);
  if (!head) throw new Error(`Missing bar ${bar} in the accepted score`);
  return head;
}

async function bounds(locator: Locator) {
  expect(await locator.count()).toBe(1);
  const box = await locator.boundingBox();
  if (!box || box.width <= 0 || box.height <= 0) throw new Error(`Missing visible geometry for ${locator}`);
  return box;
}

async function checkHit(window: Window, ink: Locator, number: number, label: string) {
  const control = mark(window, number);
  const [text, hit] = await Promise.all([bounds(ink), bounds(control)]);
  expect(await control.evaluate((element) => element instanceof HTMLButtonElement)).toBe(true);
  expect(await control.getAttribute("aria-description")).toBe(label);
  expect(await control.getAttribute("aria-haspopup")).toBe("dialog");
  expect(hit.x).toBeLessThanOrEqual(text.x + 1);
  expect(hit.y).toBeLessThanOrEqual(text.y + 1);
  expect(hit.x + hit.width).toBeGreaterThanOrEqual(text.x + text.width - 1);
  expect(hit.y + hit.height).toBeGreaterThanOrEqual(text.y + text.height - 1);
  expect(hit.width).toBeLessThanOrEqual(text.width + 12);
  expect(hit.height).toBeLessThanOrEqual(text.height + 12);
  return { x: text.x + text.width / 2, y: text.y + text.height / 2 };
}

async function checkDraft(window: Window, bar: number, label: string) {
  expect(await window.page.getByRole("dialog").count()).toBe(1);
  expect(await dialog(window).getByText(`Bar ${bar}`, { exact: true }).isVisible()).toBe(true);
  expect(await input(window).inputValue()).toBe(label);
  expect(await focused(input(window))).toBe(true);
}

async function checkBlue(control: Locator) {
  const { color, radius } = await control.evaluate((element) => {
    const paint = getComputedStyle(element, "::before");
    return { color: paint.backgroundColor, radius: Number.parseFloat(paint.borderTopLeftRadius) };
  });
  const [, red, green, blue, alpha] = /^rgba\((\d+), (\d+), (\d+), ([\d.]+)\)$/.exec(color) ?? [];
  expect(Number(blue)).toBeGreaterThan(Number(green));
  expect(Number(green)).toBeGreaterThan(Number(red));
  expect(Number(alpha)).toBeGreaterThan(0);
  expect(Number(alpha)).toBeLessThan(1);
  expect(radius).toBeGreaterThan(0);
}

function expectSection(intent: Intent | undefined, source: Page, number: number, label: string) {
  expect(intent).toMatchObject({
    session: source.score.session,
    expected: source.score.revision,
  });
  expect(intent?.action).toEqual({
    do: "edit",
    edits: [{ do: "setSection", at: { measure: head(source, number).measure, number }, label }],
  });
}

/** Musical content by part and written bar, omitting names issued only for a single session. */
const notes = (page: Page) =>
  page.score.parts.map(({ staves }) =>
    staves.map(({ bars }) =>
      bars.flatMap(({ voices }, index) =>
        voices.flatMap(({ voice, cells }) =>
          cells.flatMap((cell) =>
            cell.kind === "notes"
              ? [
                  {
                    bar: page.score.measures[index]?.number,
                    voice,
                    onset: cell.onset,
                    value: cell.value,
                    pitches: cell.notes.map(({ written, sounding, stop }) => ({ written, sounding, stop })),
                  },
                ]
              : [],
          ),
        ),
      ),
    ),
  );

test("printed Verse edits its own bar and leaves the linked note selected through a save", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await button(window, "Larger").click();
    expect(await window.size()).toBe("125 %");
    await button(window, "Go to track 1 bar 2").click();
    await window.settle();
    await labelCaret(window, "Verse");
    const original = await call<Page>(window, "read", () => button(window, "Go to track 2 bar 1").click());
    expect(original.staff).toBe(original.score.parts[1]?.staves[0]?.staff);
    const caret = await window.text();
    expect(caret).toBe("Bar 1, beat 1, string 1: E5, sounds E4, string 1 fret 0, quarter");
    const selected = await window.marks("selection");
    expect(selected).toHaveLength(2);
    expect(await window.hasFocus()).toBe(true);
    const { writes, reads, previews } = traffic(window);
    const intact = async () => {
      expect(await window.text()).toBe(caret);
      expect(await window.marks("selection")).toHaveLength(2);
      expect(await button(window, "TAB input").getAttribute("aria-pressed")).toBe("true");
      expect(await button(window, "Go to track 2 bar 1").getAttribute("aria-current")).toBe("location");
      expect(await page.getByRole("menu").count()).toBe(0);
      expect(previews).toEqual([]);
    };

    const ink = drawing(window)
      .locator("svg text")
      .filter({ hasText: /^Verse$/ });
    const control = mark(window, 2);
    const { x, y } = await checkHit(window, ink, 2, "Verse");
    await page.mouse.move(x, y);
    await window.settle();
    await checkBlue(control);
    await intact();
    expect(await window.marks("selection")).toEqual(selected);
    expect(await window.hasFocus()).toBe(true);
    expect(await page.getByRole("dialog").count()).toBe(0);

    await page.mouse.down();
    expect(await page.getByRole("dialog").count()).toBe(0);
    expect(await window.hasFocus()).toBe(true);
    await page.mouse.up();
    await window.settle();
    await checkDraft(window, 2, "Verse");
    expect(await dialog(window).getByRole("button").allTextContents()).toEqual(["Remove", "Cancel", "OK"]);
    await intact();
    expect(await window.marks("selection")).toEqual(selected);
    await input(window).fill("Discard this");
    await action(window, "Cancel").click();
    await window.settle();
    expect(await focused(control)).toBe(true);

    await page.mouse.move(0, 0);
    await sheet(window).focus();
    await window.press("Tab");
    expect(await focused(control)).toBe(true);
    await checkBlue(control);
    expect(
      await control.evaluate((element) => {
        const { outlineStyle, outlineWidth } = getComputedStyle(element);
        return element.matches(":focus-visible") && outlineStyle !== "none" && Number.parseFloat(outlineWidth) > 0;
      }),
    ).toBe(true);

    for (const key of ["Enter", "Space"]) {
      await window.press(key);
      await checkDraft(window, 2, "Verse");
      await window.press("Escape");
      expect(await page.getByRole("dialog").count()).toBe(0);
      expect(await focused(control)).toBe(true);
      await intact();
      expect(await window.marks("selection")).toEqual(selected);
    }
    expect(writes).toEqual([]);
    expect(reads).toEqual([]);

    const refrain = "霧 & Sky";
    await window.press("Space");
    await checkDraft(window, 2, "Verse");
    await input(window).fill(refrain);
    const renamed = await call<Submitted>(window, "submit", () => action(window, "OK").click());
    expectSection(writes[0], original, 2, refrain);
    expect(writes).toHaveLength(1);
    expect(renamed.reply).toMatchObject({ result: "done", change: { kind: "edited", notes: [], events: [] } });
    expect(renamed.page.score.parts).toEqual(original.score.parts);
    expect(renamed.page.staff).toBe(original.staff);
    expect(renamed.page.voice).toBe(original.voice);
    expect(renamed.page.stops[renamed.page.caret]).toEqual(original.stops[original.caret]);
    await intact();
    expect(
      await drawing(window)
        .locator("svg text")
        .filter({ hasText: /^霧 & Sky$/ })
        .count(),
    ).toBe(1);
    for (const track of [1, 2]) {
      expect(await button(window, `Go to track ${track} bar 2`).getAttribute("aria-description")).toBe(
        `Section ${refrain} · Empty`,
      );
    }
    await button(window, "Whole-score activity").focus();
    await window.press("Home", "ArrowRight");
    expect(await page.getByRole("status", { name: "Whole-score location" }).innerText()).toContain(
      `Bar 2 · Section ${refrain}`,
    );

    const nextInk = drawing(window)
      .locator("svg text")
      .filter({ hasText: /^霧 & Sky$/ });
    await window.click(await checkHit(window, nextInk, 2, refrain));
    await checkDraft(window, 2, refrain);
    const removed = await call<Submitted>(window, "submit", () => action(window, "Remove").click());
    expectSection(writes[1], renamed.page, 2, "");
    expect(writes).toHaveLength(2);
    expect(await mark(window, 2).count()).toBe(0);
    expect(head(removed.page, 2).section).toBeUndefined();
    expect(await button(window, "Go to track 2 bar 2").getAttribute("aria-description")).toBe("Empty");
    expect(removed.page.score.parts).toEqual(original.score.parts);
    expect(await window.hasFocus()).toBe(true);
    await intact();
    expect(head((await window.change(shortcuts.undo)).page, 2).section).toBe(refrain);
    expect(head((await window.change(shortcuts.redo)).page, 2).section).toBeUndefined();
    expect(head((await window.change(shortcuts.undo)).page, 2).section).toBe(refrain);
    expect(writes.map(({ action }) => action.do)).toEqual(["edit", "edit", "undo", "redo", "undo"]);

    const saved = await call<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
    if (saved.kind !== "saved") throw new Error("Missing saved project");
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await call<ProjectResult>(window, "project", () => button(window, "Close project…").click(), "closeProject");
    await button(window, /^Project library, Unsaved score/).click();
    const opened = await call<ProjectResult>(
      window,
      "project",
      () => button(window, `Open Project ${saved.project.id}`).click(),
      "open",
    );
    if (opened.kind !== "opened") throw new Error("Missing reopened project");
    expect(opened.page.score.session).not.toBe(original.score.session);
    expect(opened.page).toMatchObject({ canUndo: false, project: { id: saved.project.id, dirty: false } });
    expect(head(opened.page, 2).section).toBe(refrain);
    expect(notes(opened.page)).toEqual(notes(original));
    await window.click(await checkHit(window, nextInk, 2, refrain));
    await checkDraft(window, 2, refrain);
    await window.press("Escape");
    expect(writes).toHaveLength(5);
    expect(previews).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("identical ink addresses each written bar across tracks, systems and projections", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    expect(await window.size()).toBe("100 %");
    await button(window, "Go to track 1 bar 2").click();
    await window.settle();
    await labelCaret(window, "Verse");
    await window.goTo(3);
    await labelCaret(window, "Verse");
    await button(window, "Go to track 2 bar 1").click();
    await window.settle();
    const initial = await window.text();
    const { writes, previews } = traffic(window);
    expect(
      await drawing(window)
        .locator("svg text")
        .filter({ hasText: /^Verse$/ })
        .count(),
    ).toBe(2);
    for (const number of [2, 3]) {
      const ink = inkAt(window, number - 1);
      expect(await ink.textContent()).toBe("Verse");
      await ink.scrollIntoViewIfNeeded();
      await window.click(await checkHit(window, ink, number, "Verse"));
      await checkDraft(window, number, "Verse");
      await window.press("Escape");
      expect(await window.text()).toBe(initial);
    }
    expect(writes).toEqual([]);

    const prefix = `<&> 霧 ${"W".repeat(18)}`;
    const first = `${prefix} 🎸A`;
    const second = `${prefix} 🎸B`;
    const late = await call<Page>(window, "read", () => window.goTo(17));
    expect(late.score.measures.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, i) => i + 5));
    expect(await mark(window, 2).count()).toBe(0);
    expect(await mark(window, 3).count()).toBe(0);
    await labelCaret(window, first);
    await window.goTo(18);
    await labelCaret(window, second);
    const original = await call<Page>(window, "read", () => button(window, "Go to track 1 bar 5").click());
    expect(original.staff).toBe(original.score.parts[0]?.staves[0]?.staff);
    expect(head(original, 17).section).toBe(first);
    expect(head(original, 18).section).toBe(second);

    const caret = await window.text();
    const firstIndex = original.score.measures.findIndex(({ number }) => number === 17);
    const firstInk = inkAt(window, firstIndex);
    const secondInk = inkAt(window, firstIndex + 1);
    const clipped = await firstInk.textContent();
    expect(clipped).toMatch(/^<&> 霧 .*…$/);
    expect(await secondInk.textContent()).toBe(clipped);
    const firstSystem = await bounds(drawing(window).locator("svg").first());
    expect((await bounds(secondInk)).y).toBeGreaterThan(firstSystem.y + firstSystem.height);

    for (const [ink, number, label] of [
      [firstInk, 17, first],
      [secondInk, 18, second],
    ] as const) {
      await ink.scrollIntoViewIfNeeded();
      await window.click(await checkHit(window, ink, number, label));
      await checkDraft(window, number, label);
      expect(await window.text()).toBe(caret);
      if (number === 17) await window.press("Escape");
    }
    expect(writes).toHaveLength(2);
    await input(window).fill("Coda");
    const changed = await call<Submitted>(window, "submit", () => action(window, "OK").click());
    expectSection(writes[2], original, 18, "Coda");
    expect(writes).toHaveLength(3);
    expect(head(changed.page, 17).section).toBe(first);
    expect(head(changed.page, 18).section).toBe("Coda");
    expect(changed.page.stops[changed.page.caret]).toEqual(original.stops[original.caret]);
    expect(changed.page.staff).toBe(original.staff);
    expect(changed.page.voice).toBe(original.voice);
    expect(changed.page.score.parts).toEqual(original.score.parts);
    expect(await window.text()).toBe(caret);
    expect(previews).toEqual([]);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("pending input and a held pointer cannot edit retired ink on a compact panned page", async () => {
  const window = await desk.open({ width: 1668, height: 1014 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await window.goTo(2);
    await labelCaret(window, "Verse");
    await window.goTo(1);
    const ink = drawing(window)
      .locator("svg text")
      .filter({ hasText: /^Verse$/ });
    const control = mark(window, 2);
    const { writes, previews } = traffic(window);
    const caret = await window.text();

    const { x, y } = await checkHit(window, ink, 2, "Verse");
    await sheet(window).focus();
    await window.press("1");
    expect(await page.locator(".caret.typing").innerText()).toBe("1");
    const pending = await window.text();
    expect(await control.isDisabled()).toBe(true);
    await page.mouse.click(x, y);
    await window.settle();
    expect(await page.getByRole("dialog").count()).toBe(0);
    expect(await window.text()).toBe(pending);
    expect(await page.locator(".caret.typing").innerText()).toBe("1");
    expect(writes).toEqual([]);
    await sheet(window).focus();
    await window.press("Escape");
    expect(await window.text()).toBe(caret);

    await page.mouse.move(x, y);
    await page.mouse.down();
    try {
      await window.press(shortcuts.zoomIn);
      expect(await window.size()).toBe("125 %");
      const replacement = await checkHit(window, ink, 2, "Verse");
      expect(replacement).not.toEqual({ x, y });
      await page.mouse.move(replacement.x, replacement.y);
    } finally {
      await page.mouse.up();
    }
    await window.settle();
    expect(await page.getByRole("dialog").count()).toBe(0);
    expect(await window.text()).toBe(caret);
    expect(writes).toEqual([]);
    await window.click(await checkHit(window, ink, 2, "Verse"));
    await checkDraft(window, 2, "Verse");
    await window.press("Escape");

    await page.setViewportSize({ width: 720, height: 480 });
    await window.settle();
    await sheet(window).focus();
    await window.press(shortcuts.zoomIn, shortcuts.zoomIn);
    expect(await window.size()).toBe("200 %");
    await button(window, "Fixed page width").click();
    await window.settle();
    const scroll = () => sheet(window).evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop] as const);
    // Bring both axes to a known corner before measuring the graphic.
    await sheet(window).evaluate((element) => element.scrollTo(0, 0));
    const unpanned = await bounds(ink);
    const client = await window.sheetClient();
    const left = Math.round(unpanned.x + unpanned.width / 2 - client.x - client.width / 2);
    expect(left).toBeGreaterThan(0);
    await sheet(window).evaluate((element, left) => element.scrollTo(left, 24), left);
    const panned = await bounds(ink);
    expect(await scroll()).toEqual([left, 24]);
    expect(panned.x).toBeCloseTo(unpanned.x - left, 1);
    expect(panned.y).toBeCloseTo(unpanned.y - 24, 1);
    await window.click(await checkHit(window, ink, 2, "Verse"));
    await checkDraft(window, 2, "Verse");
    expect(await scroll()).toEqual([left, 24]);
    await window.press("Escape");
    expect(await scroll()).toEqual([left, 24]);
    expect(await window.text()).toBe(caret);
    expect(await page.getByRole("menu").count()).toBe(0);
    expect(writes).toEqual([]);
    expect(previews).toEqual([]);

    await sheet(window).evaluate((element) => element.scrollTo(0, 0));
    await drawing(window).locator("svg text").filter({ hasText: /^0$/ }).scrollIntoViewIfNeeded();
    const fret = (await window.frets()).find(({ text }) => text === "0");
    await window.click(fret);
    expect(await window.hasFocus()).toBe(true);
    expect(await page.getByRole("dialog").count()).toBe(0);
    const written = await window.change("7");
    expect(writes).toHaveLength(1);
    expect(writes[0]?.action).toMatchObject({
      do: "edit",
      edits: [{ do: "changeFret", stop: { string: 1, fret: 7 } }],
    });
    expect(written.reply).toMatchObject({ result: "done", change: { kind: "edited" } });
    expect(head(written.page, 2).section).toBe("Verse");
    expect(await window.text()).toContain("string 1 fret 7");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
