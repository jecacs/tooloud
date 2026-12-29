import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Locator, Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk | undefined;
let library: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
const duo = fileURLToPath(new URL("../../../tests/fixtures/import/tracks/duo.gp", import.meta.url));

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-tracks-"));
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

function open(width = 1440, height = 900, path = "") {
  if (!desk) throw new Error("Missing browser test window");
  return desk.open({ width, height, path });
}

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const region = (window: Window) => window.page.getByRole("region", { name: "Global view" });
const track = (panel: Locator, number: number) => panel.getByRole("button", { name: `Select track ${number}` });
const cell = (window: Window, track: number, bar: number) => button(window, `Go to track ${track} bar ${bar}`);
const barHeader = (window: Window, number: number) => button(window, `Select bar ${number} on all tracks`);
const focused = (locator: Locator) => locator.evaluate((element) => document.activeElement === element);

async function call<T>(window: Window, name: string, run: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const request = response.request().postDataJSON();
      return request?.call === name && (action === undefined || request.action === action);
    }),
    run(),
  ]);
  return reply<T>(response);
}

async function reply<T>(response: Response) {
  const result = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in result) throw new Error(result.error.message);
  return result.ok;
}

function contents(page: Page, track: number, bar: number) {
  const measure = page.score.measures.find(({ number }) => number === bar)?.measure;
  return page.score.parts[track - 1]?.staves[0]?.bars
    .find((bar) => bar.measure === measure)
    ?.voices.flatMap(({ cells }) => cells.filter(({ kind }) => kind !== "space"));
}

function notes(page: Page, track: number, bar: number) {
  return contents(page, track, bar)?.flatMap((cell) => (cell.kind === "notes" ? cell.notes : []));
}

async function checkRows(window: Window) {
  const { page } = window;
  const rows = region(window).locator("tbody tr");
  expect(await rows.count()).toBe(2);
  expect(await rows.locator(".overview-track-label").allTextContents()).toEqual(["Guitar 1", "Guitar 2"]);
  const map = await region(window).locator(".overview-map").boundingBox();
  const second = await rows.nth(1).boundingBox();
  if (!map || !second) throw new Error("Missing track rows");
  expect(second.y + second.height).toBeLessThanOrEqual(map.y + map.height);
  expect(
    await page
      .locator("select")
      .evaluateAll((choices) => choices.map((choice) => choice.getAttribute("aria-label")).sort()),
  ).toEqual(["Open a score", "Preview speed"]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
}

test("the duo switches by pointer and keyboard and edits only the linked notes of the selected guitar", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await checkRows(window);
  expect(await window.frets()).toHaveLength(1);
  const originalStaff = await cell(window, 1, 1).getAttribute("aria-current");
  expect(originalStaff).toBe("location");

  await cell(window, 1, 1).focus();
  await window.press("ArrowDown", "ArrowRight");
  expect(await focused(cell(window, 2, 2))).toBe(true);
  expect(await region(window).locator("button[data-map-bar][tabindex='0']").count()).toBe(1);
  await window.press("Enter");
  await expect.poll(() => cell(window, 2, 2).getAttribute("aria-current")).toBe("location");
  expect(await window.hasFocus()).toBe(true);

  await cell(window, 2, 1).click();
  await window.settle();
  await expect.poll(async () => (await window.frets()).map(({ text }) => text)).toEqual(["0", "0"]);
  await window.click((await window.frets())[1]);
  expect(await window.text()).toContain("beat 2");
  const inspector = page.getByRole("complementary", { name: "Inspector" });
  await track(inspector, 1).click();
  await window.settle();
  expect(await window.text()).toContain("beat 2");
  await track(region(window), 2).click();
  await window.settle();
  expect(await window.text()).toContain("beat 2");
  await window.click((await window.frets())[0]);
  expect(await window.boxes("selection")).toHaveLength(2);
  const edit = await window.change("2", "Enter");
  const first = notes(edit.page, 1, 1);
  const second = notes(edit.page, 2, 1);
  expect(first?.map(({ midi }) => midi)).toEqual([64]);
  expect(second?.map(({ midi }) => midi)).toEqual([66, 64]);
  expect(second?.[0]?.note).not.toBe(first?.[0]?.note);
  expect(second?.[0]?.written).toMatchObject({ step: "F", octave: 5, alteration: 1 });
  await window.click(await window.headOf("2"));
  expect(await window.text()).toContain("string 1 fret 2");
  expect(await window.boxes("selection")).toHaveLength(2);

  const undo = await window.change(shortcuts.undo);
  const redo = await window.change(shortcuts.redo);
  expect(undo.page.staff).toBe(edit.page.staff);
  expect(redo.page.staff).toBe(edit.page.staff);
  expect(notes(undo.page, 2, 1)?.[0]).toMatchObject({ note: second?.[0]?.note, midi: 64 });
  expect(notes(redo.page, 2, 1)).toEqual(second);
  expect(notes(redo.page, 1, 1)).toEqual(first);

  await cell(window, 2, 16).click();
  await window.settle();
  await window.press(shortcuts.nextBar);
  expect(await cell(window, 2, 17).getAttribute("aria-current")).toBe("location");
  expect(await region(window).locator(".overview-range").innerText()).toBe("5–20 of 20");
  await window.goTo(1);
  await window.press(shortcuts.zoomIn, shortcuts.zoomIn, shortcuts.zoomIn);
  expect(await window.size()).toBe("200 %");
  await track(inspector, 1).click();
  await window.settle();
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0"]);
  await track(inspector, 2).click();
  await window.settle();
  expect((await window.frets()).map(({ text }) => text)).toEqual(["2", "0"]);
  expect(await window.caretInSight()).toBe(true);

  await page.setViewportSize({ width: 720, height: 480 });
  await window.settle();
  expect(await region(window).count()).toBe(0);
  expect(await page.locator(".document-strip .track-buttons").count()).toBe(1);
  await track(page.locator(".document-strip"), 1).click();
  await window.settle();
  expect(await page.locator(".preview-source").innerText()).toBe("Guitar 1");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(window.complaints).toEqual([]);
});

test("a reviewed GP container edits across the shared bar grid and reopens with both tracks", async () => {
  const window = await open(1280, 800);
  const { page, shortcuts } = window;
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  await chooser.setFiles(duo);
  await button(window, "Open imported score").click();
  await window.settle();
  await checkRows(window);
  await cell(window, 2, 1).click();
  await window.settle();
  await window.click((await window.frets())[0]);
  const edit = await window.change("2", "Enter");

  // Keep the real Rust planner and use an offline context in the browser.
  await page.evaluate(() => {
    class OfflinePreview extends OfflineAudioContext {
      constructor() {
        super(1, 48_000, 48_000);
      }
      private phase: AudioContextState = "suspended";
      override get state() {
        return this.phase;
      }
      override async resume() {
        this.phase = "running";
      }
      async close() {
        this.phase = "closed";
      }
    }
    Object.defineProperty(globalThis, "AudioContext", { value: OfflinePreview });
  });
  const preview = await call<Preview>(window, "preview", () => button(window, "Play MIDI preview").click());
  expect(preview.revision).toBe(edit.page.score.revision);
  expect(preview.holds).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ key: 64, start: 0 }),
      expect.objectContaining({ key: 66, start: 0 }),
      expect.objectContaining({ key: 64, start: 24_000 }),
    ]),
  );
  await button(window, "Stop MIDI preview").click();

  await barHeader(window, 1).click();
  await window.settle();
  expect(await page.locator(".bar-status").innerText()).toContain("All tracks");
  await button(window, "Edit").click();
  const duplicate = page.getByRole("menuitem", { name: "Duplicate on all tracks" });
  expect(await duplicate.isVisible()).toBe(true);
  await page.keyboard.press("Escape");
  await page.getByRole("application", { name: "Score" }).focus();
  const copied = await window.change(shortcuts.duplicateBars);
  for (const track of [1, 2]) {
    expect(notes(copied.page, track, 2)?.map(({ midi }) => midi)).toEqual(
      notes(edit.page, track, 1)?.map(({ midi }) => midi),
    );
    expect(notes(copied.page, track, 2)?.[0]?.note).not.toBe(notes(edit.page, track, 1)?.[0]?.note);
  }

  await cell(window, 2, 2).click();
  await window.settle();
  await button(window, "Bar").click();
  await call(window, "submit", () => page.getByRole("menuitem", { name: "Insert bar after on all tracks" }).click());
  await window.settle();
  await cell(window, 2, 3).click();
  await window.settle();
  const occupied = await window.change("7");
  expect(notes(occupied.page, 1, 3)).toEqual([]);
  expect(notes(occupied.page, 2, 3)?.map(({ midi }) => midi)).toEqual([71]);
  await barHeader(window, 1).click();
  await window.settle();
  await window.change(shortcuts.copyBars);
  await cell(window, 1, 3).click();
  await window.settle();
  await window.press(shortcuts.pasteBars);
  const dialog = page.getByRole("dialog", { name: "Replace bar contents on all tracks?" });
  expect(await dialog.isVisible()).toBe(true);
  await page.keyboard.press("Escape");
  await dialog.waitFor({ state: "hidden" });
  expect(await cell(window, 1, 3).getAttribute("aria-current")).toBe("location");
  expect(await cell(window, 2, 3).getAttribute("aria-description")).toBe("1 pitched note");

  await window.press(shortcuts.pasteBars);
  await dialog.waitFor({ state: "visible" });
  const pasted = await call<{ page: Page }>(window, "submit", () =>
    dialog.getByRole("button", { name: "Replace contents" }).click(),
  );
  expect(notes(pasted.page, 1, 3)?.map(({ midi }) => midi)).toEqual([64]);
  expect(notes(pasted.page, 2, 3)?.map(({ midi }) => midi)).toEqual([66, 64]);

  await button(window, "Save project").click();
  await button(window, /^Project library, Project 1 · Saved$/).click();
  await button(window, "Close project…").click();
  await button(window, /^Project library, Unsaved score/).click();
  const opened = await call<ProjectResult>(window, "project", () => button(window, "Open Project 1").click(), "open");
  if (opened.kind !== "opened") throw new Error("Missing reopened two-track project");
  await window.settle();
  expect(opened.page.clipboard ?? null).toBeNull();
  expect(opened.page.canUndo).toBe(false);
  expect(opened.page.score.session).not.toBe(edit.page.score.session);
  for (const track of [1, 2]) {
    const saved = notes(pasted.page, track, 3);
    const reopened = notes(opened.page, track, 3);
    if (!saved || !reopened) throw new Error(`Missing notes on track ${track}`);
    expect(reopened).toHaveLength(saved.length);
    for (const [index, note] of saved.entries()) {
      const fresh = reopened[index];
      if (!fresh) throw new Error(`Missing reopened tone ${index} on track ${track}`);
      expect(fresh.note).not.toBe(note.note);
      const expected = { ...note, note: fresh.note };
      if (track === 2 && index === 0) {
        const savedTarget = saved[1];
        const freshTarget = reopened[1];
        if (!savedTarget || !freshTarget) throw new Error("Missing the next tone on track 2");
        expect(note.transitionCandidate).toEqual({ note: savedTarget.note, ascending: false });
        expected.transitionCandidate = { note: freshTarget.note, ascending: false };
      }
      expect(fresh).toEqual(expected);
    }
  }
  expect(await page.locator(".measure-selection").count()).toBe(0);
  expect(window.complaints).toEqual([]);
});

async function finishLayout(window: Window) {
  const { page } = window;
  await page.waitForFunction(() => globalThis.window.layouts.length > 0);
  await page.evaluate(() => {
    for (const complete of globalThis.window.layouts.splice(0).reverse()) complete();
  });
  await window.settle();
}

test("late layouts for a retired track cannot accept pointer, keyboard or context actions", async () => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page, shortcuts } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  const old = (await window.frets())[0];
  if (!old) throw new Error("Missing opening fret");
  let submissions = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submissions += 1;
  });
  const map = region(window);
  await track(map, 2).click();
  await window.settle();
  await expect.poll(() => track(map, 2).getAttribute("aria-pressed")).toBe("true");
  expect(await page.locator(".drawing").evaluate((drawing) => getComputedStyle(drawing).visibility)).toBe("hidden");
  await page.mouse.click(old.x, old.y, { button: "right" });
  await page.mouse.click(old.x, old.y);
  await page.getByRole("application", { name: "Score" }).focus();
  await window.press("2", "Enter", shortcuts.copyBars);
  expect(await page.getByRole("menu").count()).toBe(0);
  expect(await page.locator(".caret.typing").count()).toBe(0);
  expect(submissions).toBe(0);

  await track(map, 1).click();
  await window.settle();
  await expect.poll(() => track(map, 1).getAttribute("aria-pressed")).toBe("true");
  expect(await page.locator(".caret").count()).toBe(0);
  await finishLayout(window);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0"]);
  expect(await page.locator(".drawing").evaluate((drawing) => getComputedStyle(drawing).visibility)).toBe("visible");
  expect(window.complaints).toEqual([]);
});

test("returning to a track at a different bar keeps its former ink retired until the new paint", async () => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  const firstCaret = (await window.marks("caret"))[0];
  if (!firstCaret) throw new Error("Missing the opening caret");
  expect(await window.text()).toMatch(/^Bar 1,/);
  let submissions = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submissions += 1;
  });

  await cell(window, 2, 3).click();
  await window.settle();
  expect(await cell(window, 2, 3).getAttribute("aria-current")).toBe("location");
  await track(region(window), 1).click();
  await window.settle();
  expect(await cell(window, 1, 3).getAttribute("aria-current")).toBe("location");
  expect(await window.text()).toMatch(/^Bar 3, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  await page.waitForFunction(() => globalThis.window.layouts.length >= 2);
  await page.mouse.click(firstCaret.x, firstCaret.y, { button: "right" });
  await page.mouse.click(firstCaret.x, firstCaret.y);
  await window.press("r");
  await button(window, "Rest").click();
  await window.settle();
  expect(submissions).toBe(0);
  expect(await page.getByRole("menu").count()).toBe(0);
  expect(await page.locator(".caret").count()).toBe(0);
  expect(await window.text()).toMatch(/^Bar 3, beat 1,/);

  await finishLayout(window);
  await expect.poll(() => window.caretInSight()).toBe(true);
  expect((await window.marks("caret"))[0]).not.toEqual(firstCaret);
  const edited = await window.change("r");
  expect(contents(edited.page, 1, 3)).toMatchObject([{ kind: "rest" }]);
  expect(contents(edited.page, 2, 3)).toEqual([]);
  expect(submissions).toBe(1);
  expect(window.complaints).toEqual([]);
});

test("a delayed track read preserves newer focus and a refused activation stays on its button", async () => {
  const window = await open();
  const { page } = window;
  await window.choose("guitarDuo");
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  let delayed = false;
  await page.route("**/session", async (route) => {
    if (route.request().postDataJSON()?.call !== "read") {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    delayed = true;
    await wait;
    await route.fulfill({ response });
  });

  const map = region(window);
  const target = track(map, 2);
  try {
    await target.focus();
    await page.keyboard.down("Enter");
    await expect.poll(() => delayed).toBe(true);
    await page.keyboard.down("Enter");
    expect(await focused(target)).toBe(true);
    const volume = page.getByRole("slider", { name: "Shared preview volume" });
    await volume.focus();
    release();
    await expect.poll(() => target.getAttribute("aria-pressed")).toBe("true");
    await window.settle();
    expect(await focused(volume)).toBe(true);
  } finally {
    release();
    await page.keyboard.up("Enter");
    await page.unroute("**/session");
  }

  await page.route("**/session", async (route) => {
    if (route.request().postDataJSON()?.call === "read") {
      const response = await route.fetch();
      const result = (await response.json()) as { ok: Page };
      await route.fulfill({ response, json: { ok: { ...result.ok, staff: "invalid-track" } } });
    } else await route.continue();
  });
  const refused = cell(window, 1, 2);
  await refused.focus();
  await page.keyboard.press("Space");
  await window.settle();
  expect(await focused(refused)).toBe(true);
  expect(await target.getAttribute("aria-pressed")).toBe("true");
  expect(await cell(window, 2, 1).getAttribute("aria-current")).toBe("location");
  expect(await page.locator(".bar-status").innerText()).not.toBe("");
  expect(window.complaints).toEqual([]);
});

test.each(["keyboard", "palette"] as const)(
  "a window move blocks %s edits while its Read or rendering is held",
  async (input) => {
    const window = await open(1440, 900, "test/chrome/slow.html");
    const { page } = window;
    await finishLayout(window);
    await window.choose("guitarDuo");
    await finishLayout(window);
    const sheet = page.getByRole("application", { name: "Score" });
    const mapRange = region(window).locator(".overview-range");
    const submissions: string[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") submissions.push(body.intent.action.do);
    });

    let releaseRead = () => {};
    const hold = new Promise<void>((resolve) => {
      releaseRead = resolve;
    });
    let answering = false;
    await page.route("**/session", async (route) => {
      if (route.request().postDataJSON()?.call !== "read") {
        await route.continue();
        return;
      }
      const response = await route.fetch();
      answering = true;
      await hold;
      await route.fulfill({ response });
    });
    const edit = async () => {
      if (input === "keyboard") {
        await sheet.focus();
        await page.keyboard.press("2");
        await page.keyboard.press("Enter");
      } else {
        await button(window, "Rest").click();
      }
    };
    try {
      await button(window, "Next window").click();
      await expect.poll(() => answering).toBe(true);
      expect(await mapRange.innerText()).toBe("1–16 of 20");
      expect(await window.text()).toMatch(/^Bar 1,/);
      await edit();
      expect(submissions).toEqual([]);

      releaseRead();
      await window.settle();
      expect(await mapRange.innerText()).toBe("5–20 of 20");
      expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
      expect((await window.frets()).map(({ text }) => text)).toEqual(["0"]);
      await edit();
      await window.settle();
      expect(submissions).toEqual([]);
      expect(await page.locator(".caret.typing").count()).toBe(0);
    } finally {
      releaseRead();
      await page.unroute("**/session");
    }

    await finishLayout(window);
    expect(submissions).toEqual([]);
    const changed = await call<{ page: Page }>(window, "submit", edit);
    await window.settle();
    expect(submissions).toEqual(["edit"]);
    expect(contents(changed.page, 1, 17)).toMatchObject(
      input === "keyboard" ? [{ kind: "notes", notes: [{ midi: 66 }] }] : [{ kind: "rest" }],
    );
    expect(window.complaints).toEqual([]);
  },
);

test("a context selection queued behind Copy cannot open a menu for the old zoom", async () => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page, shortcuts } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  const old = (await window.frets())[0];
  if (!old) throw new Error("Missing opening fret");
  let releaseCopy = () => {};
  const hold = new Promise<void>((resolve) => {
    releaseCopy = resolve;
  });
  let copied = false;
  await page.route("**/session", async (route) => {
    if (route.request().postDataJSON()?.intent?.action?.command !== "copy") {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    copied = true;
    await hold;
    await route.fulfill({ response });
  });

  const measureMenu = page.getByRole("menu", { name: "Measure actions" });
  try {
    await page.keyboard.press(shortcuts.copyBars);
    await expect.poll(() => copied).toBe(true);
    await page.mouse.click(old.x, old.y, { button: "right" });
    // The toolbar zoom does not send a key to the sheet or finish the new layout.
    await button(window, "Larger").click();
    await page.waitForFunction(() => globalThis.window.layouts.length > 0);
    releaseCopy();
    await window.settle();
    expect(await page.locator(".bar-status").innerText()).toContain("Selected bar 1");
    expect(await measureMenu.count()).toBe(0);
  } finally {
    releaseCopy();
    await page.unroute("**/session");
  }

  await finishLayout(window);
  const updated = (await window.frets())[0];
  if (!updated) throw new Error("Missing resized opening fret");
  await page.mouse.click(updated.x, updated.y, { button: "right" });
  await measureMenu.waitFor({ state: "visible" });
  await window.press("Escape");
  expect(await window.hasFocus()).toBe(true);
  expect(window.complaints).toEqual([]);
});

test("an unanswered fingering blocks activation of the already active map cell", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await window.goTo(2);
  await window.press(shortcuts.staff, "d");
  const question = page.getByRole("listbox");
  expect(await question.isVisible()).toBe(true);
  const current = cell(window, 1, 2);
  await current.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => page.locator(".bar-status").innerText()).toContain("Answer or cancel");
  expect(await focused(current)).toBe(true);
  expect(await current.getAttribute("aria-current")).toBe("location");
  expect(await question.isVisible()).toBe(true);

  await page.getByRole("application", { name: "Score" }).focus();
  await window.press("Escape");
  await current.focus();
  await window.press("Enter");
  expect(await window.hasFocus()).toBe(true);
  expect(window.complaints).toEqual([]);
});

test("only the latest activation can restore focus and a superseded read cannot release its fence", async () => {
  const window = await open();
  const { page } = window;
  await window.choose("guitarDuo");
  const reads: (() => void)[] = [];
  await page.route("**/session", async (route) => {
    if (route.request().postDataJSON()?.call !== "read") {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    await new Promise<void>((resolve) => reads.push(resolve));
    await route.fulfill({ response });
  });
  const first = track(region(window), 2);
  const second = track(region(window), 1);
  let submissions = 0;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submissions += 1;
  });
  try {
    await first.focus();
    await page.keyboard.press("Enter");
    await expect.poll(() => reads.length).toBe(1);
    // Start the competing activation without changing focus independently of the UI guard.
    await second.evaluate((button: HTMLButtonElement) => button.click());
    reads[0]?.();
    await expect.poll(() => reads.length).toBe(2);
    expect(await first.getAttribute("aria-pressed")).toBe("true");
    expect(await focused(first)).toBe(true);
    await button(window, "Rest").click();
    expect(submissions).toBe(0);
    reads[1]?.();
    await window.settle();
    expect(await second.getAttribute("aria-pressed")).toBe("true");
    expect(await window.hasFocus()).toBe(true);
    expect(submissions).toBe(0);
  } finally {
    for (const release of reads) release();
    await page.unroute("**/session");
  }
  expect(window.complaints).toEqual([]);
});

async function holdFirstSubmit(window: Window) {
  const { page } = window;
  let release = () => {};
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const actions: string[] = [];
  let held = false;
  await page.route("**/session", async (route) => {
    const body = route.request().postDataJSON();
    if (body?.call !== "submit") {
      await route.continue();
      return;
    }
    actions.push(body.intent.action.do);
    if (actions.length !== 1) {
      await route.continue();
      return;
    }
    const response = await route.fetch();
    held = true;
    await wait;
    await route.fulfill({ response });
  });
  return {
    actions,
    held: () => held,
    release,
    close: async () => {
      release();
      await page.unroute("**/session");
    },
  };
}

test.each([1, 2])("a queued Rest after %d relative moves requires its original displayed window", async (moves) => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page, shortcuts } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  await window.goTo(15);
  expect(await window.text()).toMatch(/^Bar 15,/);
  const pending = await holdFirstSubmit(window);
  try {
    await page.keyboard.press("7");
    await expect.poll(pending.held).toBe(true);
    for (let move = 0; move < moves; move += 1) await page.keyboard.press(shortcuts.nextBar);
    await page.keyboard.press("r");
    pending.release();
    await window.settle();

    const expectedBar = 15 + moves;
    expect(await window.text()).toMatch(new RegExp(`^Bar ${expectedBar}, beat 1,`));
    const mapRange = region(window).locator(".overview-range");
    if (moves === 1) {
      expect(await mapRange.innerText()).toBe("1–16 of 20");
      expect(pending.actions).toEqual(["edit", "edit"]);
      expect(await window.text()).toContain("quarter rest");
      await finishLayout(window);
    } else {
      expect(await mapRange.innerText()).toBe("5–20 of 20");
      expect(pending.actions).toEqual(["edit"]);
      expect(await window.text()).toContain("empty");
      await finishLayout(window);
      expect(pending.actions).toEqual(["edit"]);
      const rest = await window.change("r");
      expect(contents(rest.page, 1, 17)).toMatchObject([{ kind: "rest" }]);
      expect(notes(rest.page, 1, 15)?.map(({ midi }) => midi)).toEqual([71]);
      expect(pending.actions).toEqual(["edit", "edit"]);
    }
  } finally {
    await pending.close();
  }
  expect(window.complaints).toEqual([]);
});

test("seven relative bar moves cross a held Read while note entry waits for the new drawing", async () => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page, shortcuts } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  await window.goTo(13);

  let releaseRead = () => {};
  const hold = new Promise<void>((resolve) => {
    releaseRead = resolve;
  });
  let reading = false;
  const actions: string[] = [];
  await page.route("**/session", async (route) => {
    const body = route.request().postDataJSON();
    if (body?.call === "submit") actions.push(body.intent.action.do);
    if (body?.call === "read") {
      reading = true;
      await hold;
    }
    await route.continue();
  });
  try {
    await window.press(shortcuts.nextBar, shortcuts.nextBar, shortcuts.nextBar);
    expect(await window.text()).toMatch(/^Bar 16,/);
    await page.keyboard.press(shortcuts.nextBar);
    await expect.poll(() => reading).toBe(true);
    for (let move = 0; move < 3; move += 1) await page.keyboard.press(shortcuts.nextBar);
    await page.keyboard.press("r");
    expect(await window.text()).toMatch(/^Bar 16,/);
    expect(actions).toEqual([]);

    releaseRead();
    await window.settle();
    expect(await window.text()).toMatch(/^Bar 20, beat 1,.*empty/);
    expect(await page.locator(".caret").count()).toBe(0);
    await window.press("r");
    expect(actions).toEqual([]);

    await finishLayout(window);
    expect(actions).toEqual([]);
    await expect.poll(() => window.caretInSight()).toBe(true);
    const rest = await window.change("r");
    expect(contents(rest.page, 1, 20)).toMatchObject([{ kind: "rest" }]);
    expect(actions).toEqual(["edit"]);
  } finally {
    releaseRead();
    await page.unroute("**/session");
  }
  expect(window.complaints).toEqual([]);
});

test("a palette Rest queued behind a held Undo cannot edit the track restored by Undo", async () => {
  const window = await open(1440, 900, "test/chrome/slow.html");
  const { page, shortcuts } = window;
  await finishLayout(window);
  await window.choose("guitarDuo");
  await finishLayout(window);
  await cell(window, 2, 1).click();
  await window.settle();
  await finishLayout(window);
  await window.click((await window.frets())[0]);
  const edited = await window.change("2", "Enter");
  expect(notes(edited.page, 2, 1)?.map(({ midi }) => midi)).toEqual([66, 64]);
  await finishLayout(window);
  await cell(window, 1, 1).click();
  await window.settle();
  await finishLayout(window);

  const pending = await holdFirstSubmit(window);
  try {
    await page.keyboard.press(shortcuts.undo);
    await expect.poll(pending.held).toBe(true);
    expect(await cell(window, 1, 1).getAttribute("aria-current")).toBe("location");
    await button(window, "Rest").click();
    pending.release();
    await window.settle();
    expect(pending.actions).toEqual(["undo"]);
    expect(await cell(window, 2, 1).getAttribute("aria-current")).toBe("location");
    expect(await page.locator(".drawing").evaluate((drawing) => getComputedStyle(drawing).visibility)).toBe("hidden");

    await finishLayout(window);
    expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "0"]);
    const rest = await call<{ page: Page }>(window, "submit", () => button(window, "Rest").click());
    await window.settle();
    expect(pending.actions).toEqual(["undo", "edit"]);
    expect(contents(rest.page, 2, 1)?.map(({ kind }) => kind)).toEqual(["rest", "notes"]);
    expect(notes(rest.page, 1, 1)?.map(({ midi }) => midi)).toEqual([64]);
  } finally {
    await pending.close();
  }
  expect(window.complaints).toEqual([]);
});

test("Undo queues during a held window Read, and Redo restores the same note", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await window.goTo(16);
  const edited = await window.change("7");
  const note = notes(edited.page, 1, 16)?.[0];
  if (!note) throw new Error("Missing the note to undo");
  expect(note.midi).toBe(71);
  const actions: string[] = [];
  let releaseRead = () => {};
  const hold = new Promise<void>((resolve) => {
    releaseRead = resolve;
  });
  let reading = false;
  await page.route("**/session", async (route) => {
    const body = route.request().postDataJSON();
    if (body?.call === "submit") actions.push(body.intent.action.do);
    if (body?.call === "read") {
      reading = true;
      await hold;
    }
    await route.continue();
  });
  try {
    await page.keyboard.press(shortcuts.nextBar);
    await expect.poll(() => reading).toBe(true);
    expect(await window.text()).toMatch(/^Bar 16,/);
    await page.keyboard.press("r");
    await page.keyboard.press(shortcuts.undo);
    expect(actions).toEqual([]);
    const undone = await call<{ page: Page }>(window, "submit", async () => releaseRead());
    await window.settle();
    expect(actions).toEqual(["undo"]);
    expect(contents(undone.page, 1, 16)).toEqual([]);
    expect(await window.text()).toMatch(/^Bar 16, beat 1,/);

    await expect.poll(() => window.caretInSight()).toBe(true);
    const redone = await window.change(shortcuts.redo);
    expect(notes(redone.page, 1, 16)).toEqual([note]);
    expect(actions).toEqual(["undo", "redo"]);
  } finally {
    releaseRead();
    await page.unroute("**/session");
  }
  expect(window.complaints).toEqual([]);
});

test("the palette removes only a note after deselection while dedicated bar controls clear both tracks", async () => {
  const window = await open();
  const { page, shortcuts } = window;
  await window.choose("guitarDuo");
  await window.click((await window.frets())[0]);
  const remove = button(window, "Delete note or rest");
  expect(await remove.isEnabled()).toBe(true);
  const actions: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname !== "/session") return;
    const body = request.postDataJSON();
    if (body?.call === "submit") {
      const action = body.intent.action;
      actions.push(action.command ?? action.edits?.[0]?.do ?? action.do);
    }
  });
  const selectBar = async () => {
    await barHeader(window, 1).click();
    await window.settle();
    expect(await page.locator(".measure-selection").count()).toBeGreaterThan(0);
    expect(await remove.isDisabled()).toBe(true);
  };

  await selectBar();
  await remove.evaluate((element: HTMLButtonElement) => element.click());
  await window.settle();
  expect(actions).toEqual([]);
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0"]);
  await button(window, "Edit").click();
  const cleared = await call<{ page: Page }>(window, "submit", () =>
    page.getByRole("menuitem", { name: "Clear contents on all tracks" }).click(),
  );
  await window.settle();
  expect(notes(cleared.page, 1, 1)).toEqual([]);
  expect(notes(cleared.page, 2, 1)).toEqual([]);
  await page.getByRole("application", { name: "Score" }).focus();
  await window.change(shortcuts.undo);

  await selectBar();
  const clearedByKey = await window.change("Delete");
  expect(notes(clearedByKey.page, 1, 1)).toEqual([]);
  expect(notes(clearedByKey.page, 2, 1)).toEqual([]);
  await window.change(shortcuts.undo);

  await selectBar();
  await window.press("Escape");
  expect(await remove.isEnabled()).toBe(true);
  const removed = await call<{ page: Page }>(window, "submit", () => remove.click());
  await window.settle();
  expect(actions).toEqual(["clear", "undo", "clear", "undo", "deleteNote"]);
  expect(notes(removed.page, 1, 1)).toEqual([]);
  expect(notes(removed.page, 2, 1)?.map(({ midi }) => midi)).toEqual([64, 64]);
  await cell(window, 2, 1).click();
  await window.settle();
  expect((await window.frets()).map(({ text }) => text)).toEqual(["0", "0"]);
  expect(window.complaints).toEqual([]);
});
