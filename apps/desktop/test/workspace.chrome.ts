import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Box } from "@too-loud/notation-adapter";
import type { Locator, Request } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page, PageRequest, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow, type Pane, panes } from "./chrome.ts";

let desk: Desk;
let library: string | undefined;
const previousLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-workspace-chrome-"));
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

const button = (window: EditorWindow, name: string) => window.page.getByRole("button", { name, exact: true });
const bar = (window: EditorWindow, number: number) => button(window, `Go to bar ${number}`);
const view = (window: EditorWindow) => window.page.getByRole("navigation", { name: "Score bar map" });
const score = (window: EditorWindow) => window.page.getByRole("application", { name: "Score", exact: true });
const track = (window: EditorWindow) => window.page.getByRole("tabpanel", { name: "Track" });

async function use(window: EditorWindow, control: Locator): Promise<void> {
  await control.click();
  await window.settle();
}

async function box(window: EditorWindow, selector: string): Promise<Box> {
  const match = window.page.locator(selector);
  expect(await match.count(), selector).toBe(1);
  const measured = await match.boundingBox();
  if (!measured) throw new Error(`${selector} has no visible box`);
  expect(measured.width, selector).toBeGreaterThan(0);
  expect(measured.height, selector).toBeGreaterThan(0);
  return measured;
}

function earlier(before: Box, after: Box, axis: "x" | "y"): void {
  expect(before[axis] + (axis === "x" ? before.width : before.height)).toBeLessThanOrEqual(after[axis] + 1);
}

/** Use the paper's client area, which clips any engraving wider than the score. */
async function sideBySide(window: EditorWindow, pane: "Editing palette" | "Inspector", originalWidth: number) {
  const panel = await box(window, panes[pane]);
  const main = await box(window, "main");
  const client = await window.sheetClient();
  expect(panel.width).toBe(pane === "Editing palette" ? 160 : 224);
  expect(main.width).toBeGreaterThanOrEqual(496);
  expect(main.width + panel.width).toBe(originalWidth);
  expect(client.x).toBeGreaterThanOrEqual(main.x);
  expect(client.x + client.width).toBeLessThanOrEqual(main.x + main.width);
  if (pane === "Editing palette") {
    earlier(panel, main, "x");
    earlier(panel, client, "x");
  } else {
    earlier(main, panel, "x");
    earlier(client, panel, "x");
  }
}

/** Containment alone misses a caret that an overlapping pane paints over. */
async function visibleCaret(window: EditorWindow): Promise<void> {
  expect(await window.caretInSight()).toBe(true);
  expect(
    await window.page.locator(".caret").evaluate((caret) => {
      const { x, y, width, height } = caret.getBoundingClientRect();
      const sheet = caret.closest(".sheet");
      const hit = document.elementFromPoint(x + width / 2, y + height / 2);
      return sheet !== null && hit?.closest(".sheet") === sheet;
    }),
  ).toBe(true);
}

async function noDocumentOverflow(window: EditorWindow): Promise<void> {
  const dimensions = await window.page.evaluate(() => {
    const { documentElement: root, scrollingElement } = document;
    if (!scrollingElement) throw new Error("the page has no scrolling element");
    return [scrollingElement.scrollWidth - root.clientWidth, scrollingElement.scrollHeight - root.clientHeight];
  });
  expect(dimensions).toEqual([0, 0]);
}

async function paneShown(window: EditorWindow, pane: Pane, shown: boolean): Promise<void> {
  const toggle = window.paneToggle(pane);
  expect(await toggle.getAttribute("aria-pressed")).toBe(String(shown));
  expect(await window.page.locator(panes[pane]).count(), pane).toBe(shown ? 1 : 0);
  if (shown) expect(await window.page.locator(panes[pane]).isVisible(), pane).toBe(true);
}

const topLevel = (window: EditorWindow) =>
  window.page.locator(".window").evaluate((root) =>
    [...root.children].flatMap((element) => {
      const expected = [
        "header.bar",
        ".document-strip",
        ".editing-palette",
        "main",
        ".inspector",
        ".global-view",
        "footer.bar",
      ];
      return expected.filter((name) => element.matches(name));
    }),
  );

const noteOf = (submission: Submitted) => {
  const cell = submission.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || cell.notes.length !== 1 || !cell.notes[0]) {
    throw new Error("one note should own the staff and TAB signs");
  }
  return cell.notes[0];
};

const sessionCall = (request: Request) =>
  new URL(request.url()).pathname === "/session" ? (request.postDataJSON()?.call as string) : undefined;

/** A read of the same view verifies the authoritative projection without changing the app's selection. */
async function readScore(window: EditorWindow, submission: Submitted, request: Request) {
  const client = request.headers()["x-client"];
  const { page } = request.postDataJSON() as { page: PageRequest };
  if (!client) throw new Error("the browser did not name its session client");
  const response = await window.page.request.post(new URL("/session", window.page.url()).href, {
    headers: { "x-client": client },
    data: { call: "read", session: submission.page.score.session, page },
  });
  const reply = (await response.json()) as { ok?: Page };
  if (!reply.ok) throw new Error("Rust could not return the projection");
  return reply.ok.score;
}

test.concurrent("the desktop frame has six usable zones, and its score stays linked at 200 percent", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const header = await box(window, "header.bar");
  const documents = await box(window, ".document-strip");
  const palette = await box(window, ".editing-palette");
  const main = await box(window, "main");
  const inspector = await box(window, ".inspector");
  const overview = await box(window, ".global-view");
  const footer = await box(window, "footer.bar");
  expect(await topLevel(window)).toEqual([
    "header.bar",
    ".document-strip",
    ".editing-palette",
    "main",
    ".inspector",
    ".global-view",
    "footer.bar",
  ]);
  expect(header.height).toBeGreaterThanOrEqual(44);
  expect(header.height).toBeLessThan(62);
  expect(documents.height).toBeGreaterThanOrEqual(26);
  expect(documents.height).toBeLessThanOrEqual(30);
  expect(palette.width).toBeGreaterThanOrEqual(154);
  expect(palette.width).toBeLessThanOrEqual(168);
  expect(inspector.width).toBeGreaterThanOrEqual(216);
  expect(inspector.width).toBeLessThanOrEqual(236);
  expect(overview.height).toBeGreaterThanOrEqual(88);
  expect(overview.height).toBeLessThanOrEqual(112);
  expect(footer.height).toBeGreaterThanOrEqual(20);
  expect(footer.height).toBeLessThanOrEqual(28);
  earlier(header, documents, "y");
  for (const centre of [palette, main, inspector]) {
    earlier(documents, centre, "y");
    earlier(centre, overview, "y");
  }
  earlier(palette, main, "x");
  earlier(main, inspector, "x");
  earlier(overview, footer, "y");
  expect(await window.drawingRoom()).toBeGreaterThan(560);
  expect(await window.drawingWidth()).toBeLessThanOrEqual(await window.drawingRoom());
  expect(await window.page.locator("select").count()).toBe(1);
  const documentsCurrent = window.page.locator(".document-strip [aria-current=page]");
  expect(await documentsCurrent.count()).toBe(1);
  expect(await documentsCurrent.innerText()).toContain("Guitar");
  for (const pane of ["Editing palette", "Inspector", "Global view"] as const) {
    await paneShown(window, pane, true);
  }
  expect(await window.hasFocus()).toBe(true);
  expect(await window.caretInSight()).toBe(true);
  await noDocumentOverflow(window);

  const first = await window.change("0");
  expect(noteOf(first)).toMatchObject({ midi: 64, stop: { string: 1, fret: 0 } });
  expect(await track(window).innerText()).toContain("String 1, fret 0");
  const edited = await window.change("2", "Enter");
  expect(noteOf(edited)).toMatchObject({ note: noteOf(first).note, midi: 66, stop: { string: 1, fret: 2 } });
  const moved = await window.change("Alt+ArrowDown");
  const note = noteOf(moved);
  expect(note).toMatchObject({ note: noteOf(first).note, midi: 66, stop: { string: 2, fret: 7 } });
  expect(noteOf(await window.change(window.shortcuts.undo))).toEqual(noteOf(edited));
  expect(noteOf(await window.change(window.shortcuts.redo))).toEqual(note);

  const details = await track(window).innerText();
  for (const fact of ["Guitar", "Highest fret", "22", "F♯5", "F♯4", "String 2, fret 7"]) {
    expect(details).toContain(fact);
  }
  expect(await track(window).locator(".inspector-string").count()).toBe(6);
  expect(await view(window).getByRole("rowheader").allTextContents()).toEqual([expect.stringMatching(/1\s+Guitar/)]);
  expect(await bar(window, 1).getAttribute("aria-description")).toBe("1 pitched note");
  expect(await bar(window, 2).getAttribute("aria-description")).toBe("Empty");

  const { zoomIn } = window.shortcuts;
  await window.press(zoomIn, zoomIn, zoomIn);
  expect(await window.size()).toBe("200 %");
  for (const target of [() => window.headOf("7"), async () => (await window.frets())[0]]) {
    await window.click(await target());
    expect(await window.text()).toContain("F♯5, sounds F♯4, string 2 fret 7, quarter");
    const ink = await target();
    const [caret] = await window.marks("caret");
    expect(await window.caretInSight()).toBe(true);
    expect(await window.marks("selection")).toHaveLength(2);
    expect(Math.hypot((ink?.x ?? NaN) - (caret?.x ?? NaN), (ink?.y ?? NaN) - (caret?.y ?? NaN))).toBeLessThan(4);
  }
  for (const pane of ["Editing palette", "Inspector", "Global view"] as const) {
    await paneShown(window, pane, true);
  }
  await noDocumentOverflow(window);
  expect(window.complaints).toEqual([]);
});

test.concurrent.each([
  { width: 1280, height: 800, defaults: true },
  { width: 720, height: 480, defaults: false },
])("pane toggles preserve music, pending input and focus at $width × $height", async ({ width, height, defaults }) => {
  const window = await desk.open({ width, height });
  const original = await score(window).elementHandle();
  const drawing = await window.page.locator(".drawing").elementHandle();
  const placed = await window.change("0");
  const [submitted, request] = await Promise.all([
    window.change("2", "Enter"),
    window.page.waitForRequest((request) => sessionCall(request) === "submit"),
  ]);
  expect(noteOf(submitted).note).toBe(noteOf(placed).note);

  const calls: string[] = [];
  window.page.on("request", (request) => {
    const call = sessionCall(request);
    if (call) calls.push(call);
  });
  const before = await window.text();
  expect(before).toContain("string 1 fret 2, quarter");
  await window.press("1");
  const checkSelection = async () => {
    expect(await score(window).evaluate((sheet, previous) => sheet === previous, original)).toBe(true);
    expect(await window.page.locator(".drawing").evaluate((host, previous) => host === previous, drawing)).toBe(true);
    expect(await window.text()).toBe(before);
    expect(await window.page.locator(".caret").innerText()).toBe("1");
    expect(await window.marks("selection")).toHaveLength(2);
    await visibleCaret(window);
    expect(await window.size()).toBe("100 %");
    await noDocumentOverflow(window);
  };
  await checkSelection();
  if (!defaults) {
    expect(await topLevel(window)).toEqual(["header.bar", ".document-strip", "main", "footer.bar"]);
    expect((await box(window, "main")).height).toBeGreaterThan(300);
    expect((await window.sheetClient()).height).toBeGreaterThan(300);
  }

  for (const [pane, control] of [
    ["Editing palette", button(window, "Quarter")],
    ["Inspector", window.page.getByRole("tab", { name: "Track" })],
    ["Global view", window.page.getByRole("slider", { name: "Preview volume" })],
  ] as const) {
    await paneShown(window, pane, defaults);
    const oldRoom = await window.drawingRoom();
    const oldMain = await box(window, "main");
    await window.togglePane(pane);
    await paneShown(window, pane, !defaults);
    await checkSelection();
    expect(await window.hasFocus()).toBe(true);
    if (defaults) await window.togglePane(pane);
    await paneShown(window, pane, true);
    expect(await control.isVisible()).toBe(true);
    if (!defaults && pane !== "Global view") {
      await sideBySide(window, pane, oldMain.width);
      expect(await window.drawingRoom()).toBeLessThan(oldRoom);
    } else {
      expect(await window.drawingRoom(), pane).toBe(oldRoom);
    }

    if (!defaults) {
      // Escape from a temporary side pane closes it even with a digit pending.
      await control.focus();
      expect(await control.evaluate((element) => document.activeElement === element)).toBe(true);
      if (pane === "Global view") await window.togglePane(pane);
      else await window.press("Escape");
      await paneShown(window, pane, false);
      expect(await window.paneToggle(pane).evaluate((element) => document.activeElement === element)).toBe(true);
      await score(window).focus();
      expect(await box(window, "main")).toEqual(oldMain);
      expect(await window.drawingRoom(), pane).toBe(oldRoom);
      if (pane === "Global view") expect((await window.sheetClient()).height).toBeGreaterThan(300);
    }
    await checkSelection();
  }
  expect(calls).toEqual([]);
  expect(await readScore(window, submitted, request)).toEqual(submitted.page.score);

  if (!defaults) {
    await window.togglePane("Editing palette");
    await checkSelection();
    expect(await window.hasFocus()).toBe(true);
    expect(calls).toEqual([]);
    const completed = await window.change("2");
    expect(completed.page.score.revision).toBe("3");
    expect(noteOf(completed)).toMatchObject({ note: noteOf(submitted).note, midi: 76, stop: { string: 1, fret: 12 } });
    expect(calls).toEqual(["submit"]);
    await visibleCaret(window);
    await window.togglePane("Editing palette");
    expect(await window.text()).toContain("string 1 fret 12, quarter");
    expect(await window.hasFocus()).toBe(true);

    const field = window.page.getByLabel("Bar", { exact: true });
    await field.fill("001");
    const saved = window.page.waitForResponse(
      (response) =>
        sessionCall(response.request()) === "project" && response.request().postDataJSON().action === "save",
    );
    await use(window, button(window, "Save project"));
    expect(await (await saved).json()).toMatchObject({ ok: { kind: "saved" } });
    expect(await field.inputValue()).toBe("001");
    expect(await field.evaluate((element) => document.activeElement === element)).toBe(true);
    await field.press("Enter");
    await window.settle();
    expect(await window.hasFocus()).toBe(true);
  } else {
    await window.press("Escape");
    expect(await window.page.locator(".caret").innerText()).toBe("");
    expect(await window.hasFocus()).toBe(true);
  }
  expect(window.complaints).toEqual([]);
});

test.concurrent("a requested inspector leaves the palette and paper in separate columns at medium width", async () => {
  const window = await desk.open({ width: 1024, height: 800 });
  await paneShown(window, "Editing palette", true);
  await paneShown(window, "Inspector", false);
  const palette = await box(window, ".editing-palette");
  const main = await box(window, "main");
  await window.togglePane("Inspector");
  await paneShown(window, "Inspector", true);
  await sideBySide(window, "Inspector", main.width);
  earlier(palette, await box(window, "main"), "x");
  expect(await box(window, ".editing-palette")).toEqual(palette);
  expect(await window.hasFocus()).toBe(true);
  await visibleCaret(window);
  await window.page.getByRole("tab", { name: "Track" }).focus();
  await window.press("Escape");
  await paneShown(window, "Inspector", false);
  expect(await box(window, "main")).toEqual(main);
  await paneShown(window, "Editing palette", true);
  await noDocumentOverflow(window);
  expect(window.complaints).toEqual([]);
});

test.concurrent("palette commands change rhythm, while a piano never offers TAB", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  await window.press("0");
  await use(window, button(window, "Eighth"));
  expect(await window.text()).toContain("string 1 fret 0, eighth");
  await use(window, button(window, "Dotted"));
  expect(await window.text()).toContain("dotted eighth");
  expect(await button(window, "Dotted").getAttribute("aria-pressed")).toBe("true");
  await use(window, button(window, "Rest"));
  expect(await window.text()).toContain("dotted eighth rest");
  expect(await bar(window, 1).getAttribute("aria-description")).toBe("1 rest");
  expect(await window.heads()).toEqual([]);
  expect(await window.hasFocus()).toBe(true);

  await window.choose("piano");
  expect(await button(window, "TAB input").isDisabled()).toBe(true);
  expect(await button(window, "Staff input").getAttribute("aria-pressed")).toBe("true");
  expect(await window.tabClefs()).toEqual([]);
  expect(await window.frets()).toEqual([]);
  expect(await window.bassClefs()).not.toEqual([]);
  expect(await track(window).innerText()).toContain("Piano");
  expect(await track(window).getByRole("list", { name: "Open string pitches" }).count()).toBe(0);
  expect(await view(window).getByRole("rowheader").allTextContents()).toEqual([expect.stringMatching(/1\s+Piano/)]);
  expect(await bar(window, 1).getAttribute("aria-description")).toBe("5 pitched notes");
  expect(window.complaints).toEqual([]);
});

test.concurrent("the bar map roves by keyboard, follows the active window and writes only on explicit input", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  await window.choose("longGuitar");
  const overview = window.page.locator(".global-view");
  const map = view(window);
  const names = map.getByRole("button", { name: /^Go to bar \d+$/ });
  const current = () => map.locator('[aria-current="location"]').getAttribute("aria-label");
  expect(await names.count()).toBe(16);
  expect(await current()).toBe("Go to bar 1");
  for (const [number, label] of [
    [1, "6 pitched notes, 1 rest"],
    [2, "5 pitched notes"],
    [3, "6 pitched notes"],
    [4, "4 pitched notes"],
  ] as const) {
    expect(await bar(window, number).getAttribute("aria-description")).toBe(label);
  }
  expect(await map.locator('button[tabindex="0"]').count()).toBe(1);
  const mutations: string[] = [];
  window.page.on("request", (request) => {
    const call = sessionCall(request);
    if (call === "submit" || call === "open" || call === "project") mutations.push(call);
  });

  await bar(window, 1).focus();
  await window.press("ArrowRight");
  expect(await bar(window, 2).evaluate((element) => document.activeElement === element)).toBe(true);
  await window.press("End");
  expect(await bar(window, 16).evaluate((element) => document.activeElement === element)).toBe(true);
  expect(await current()).toBe("Go to bar 1");
  expect(await window.text()).toMatch(/^Bar 1, beat 1,/);
  expect(await map.locator('button[tabindex="0"]').count()).toBe(1);
  await window.press("Enter");
  expect(await current()).toBe("Go to bar 16");
  expect(await window.hasFocus()).toBe(true);

  await use(window, overview.getByRole("button", { name: "Next window" }));
  expect(await overview.locator(".overview-range").innerText()).toBe("9–24 of 256");
  expect(await current()).toBe("Go to bar 17");
  expect(await names.count()).toBe(16);
  expect(await bar(window, 1).count()).toBe(0);
  expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  await use(window, overview.getByRole("button", { name: "Last bar in the score" }));
  expect(await overview.locator(".overview-range").innerText()).toBe("241–256 of 256");
  expect(await current()).toBe("Go to bar 256");
  expect(await window.hasFocus()).toBe(true);
  expect(await window.caretInSight()).toBe(true);
  expect(mutations).toEqual([]);

  const song = window.page.getByRole("tab", { name: "Song" });
  await use(window, song);
  const facts = window.page.getByRole("tabpanel", { name: "Song" });
  expect(await facts.innerText()).toMatch(/Length\s+256 bars\s+Revision\s+1\b/);
  expect(await facts.innerText()).toMatch(/Active bar\s+256\s+Beat\s+1/);
  expect(await facts.innerText()).toMatch(/\bPlayback tempo\s+♩ = 120\b/);
  await score(window).focus();
  await window.press("1");
  expect(await window.page.locator(".caret").innerText()).toBe("1");
  expect(mutations).toEqual([]);
  // An explicit pointer navigation commits the pending digit before moving.
  await use(window, bar(window, 255));
  expect(mutations).toEqual(["submit"]);
  expect(await facts.innerText()).toMatch(/Revision\s+2\b/);
  expect(await window.text()).toMatch(/^Bar 255, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  await use(window, bar(window, 256));
  expect(await window.text()).toContain("string 1 fret 1");
  expect(mutations).toEqual(["submit"]);
  expect(window.complaints).toEqual([]);
});

test.concurrent("the long score scrolls within the sheet with the window frame in place", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  await window.choose("longGuitar");
  const sheet = score(window);
  expect(await sheet.getAttribute("aria-describedby")).toBe("caret-text");
  expect(await sheet.evaluate(({ clientHeight, scrollHeight }) => scrollHeight > clientHeight)).toBe(true);
  await noDocumentOverflow(window);

  await window.goTo(16);
  expect(await window.text()).toMatch(/^Bar 16, beat 1, string 1:/);
  await visibleCaret(window);
  expect(await sheet.evaluate(({ scrollTop }) => scrollTop)).toBeGreaterThan(0);
  expect(await window.hasFocus()).toBe(true);
  await noDocumentOverflow(window);
  expect(window.complaints).toEqual([]);
});

test.concurrent("the short window keeps the selected beat at 200 percent with either temporary side pane", async () => {
  const window = await desk.open({ width: 720, height: 480 });
  await window.choose("longGuitar");
  const { zoomIn } = window.shortcuts;
  await window.press(zoomIn, zoomIn, zoomIn);
  await window.goTo(16);
  await window.press("ArrowDown", "ArrowDown", "ArrowDown");
  const state = "Bar 16, beat 1, string 4: D4, sounds D3, string 4 fret 0, quarter";
  const checkSelectedBeat = async () => {
    expect(await window.text()).toBe(state);
    expect(await window.size()).toBe("200 %");
    expect(await window.marks("selection")).toHaveLength(2);
    await visibleCaret(window);
  };
  await checkSelectedBeat();
  const main = await box(window, "main");
  const room = await window.drawingRoom();
  const sheet = window.page.locator(".sheet");
  const scroll = () => sheet.evaluate(({ scrollLeft, scrollTop }) => [scrollLeft, scrollTop] as const);
  expect((await scroll())[1]).toBeGreaterThan(0);

  await window.paneToggle("Editing palette").focus();
  await window.press("Enter");
  await paneShown(window, "Editing palette", true);
  await sideBySide(window, "Editing palette", main.width);
  await checkSelectedBeat();
  await window.paneToggle("Inspector").focus();
  await window.press("Enter");
  await paneShown(window, "Editing palette", false);
  await paneShown(window, "Inspector", true);
  await sideBySide(window, "Inspector", main.width);
  await checkSelectedBeat();
  await window.press("Escape");
  await paneShown(window, "Inspector", false);
  expect(await window.paneToggle("Inspector").evaluate((element) => element === document.activeElement)).toBe(true);
  expect(await box(window, "main")).toEqual(main);
  expect(await window.drawingRoom()).toBe(room);
  expect((await window.sheetClient()).height).toBeGreaterThan(300);
  await checkSelectedBeat();

  await score(window).evaluate((sheet) => sheet.focus({ preventScroll: true }));
  const before = await scroll();
  await window.togglePane("Global view");
  await checkSelectedBeat();
  const shorter = await box(window, "main");
  const overview = await box(window, ".global-view");
  earlier(shorter, overview, "y");
  earlier(overview, await box(window, "footer.bar"), "y");
  const after = await scroll();
  expect(after[0]).toBe(before[0]);
  // The available height shrank, so only a local vertical correction can be necessary.
  expect(Math.abs(after[1] - before[1])).toBeLessThanOrEqual(main.height - shorter.height + 1);
  const group = window.page.getByRole("navigation", { name: "Bar window" });
  await use(window, group.getByRole("button", { name: "Next window" }));
  expect(await window.text()).toMatch(/^Bar 17, beat 1,/);
  await use(window, group.getByRole("button", { name: "Last bar in the score" }));
  expect(await window.text()).toMatch(/^Bar 256, beat 1,/);
  expect(await window.hasFocus()).toBe(true);
  await window.togglePane("Global view");
  expect((await window.sheetClient()).height).toBeGreaterThan(300);
  expect(await window.caretInSight()).toBe(true);
  expect(await button(window, "Undo").isDisabled()).toBe(true);
  await noDocumentOverflow(window);
  expect(window.complaints).toEqual([]);
});

declare global {
  interface Window {
    workspaceAudio: { time: number; contexts: number; notes: number; initial: number; target: number };
  }
}

/** Install a silent graph before playback can construct an AudioContext. */
function silentPreview(): void {
  const audio = { time: 0, contexts: 0, notes: 0, initial: 0, target: 0 };
  globalThis.window.workspaceAudio = audio;
  const noop = () => {};
  class SilentContext {
    sampleRate = 48000;
    state = "suspended";
    destination = {};
    get currentTime() {
      return audio.time;
    }
    constructor() {
      audio.contexts += 1;
    }
    async resume() {
      this.state = "running";
    }
    async close() {
      this.state = "closed";
      audio.contexts -= 1;
    }
    createGain() {
      let bus = false;
      const gain = {
        value: 0,
        cancelScheduledValues: noop,
        setValueAtTime: noop,
        linearRampToValueAtTime: (value: number) => {
          if (bus) audio.target = value;
        },
        exponentialRampToValueAtTime: noop,
      };
      return {
        gain,
        connect: (destination: object) => {
          bus = destination === this.destination;
          if (bus) audio.initial = gain.value;
        },
        disconnect: noop,
      };
    }
    createOscillator() {
      return {
        frequency: { value: 0 },
        connect: noop,
        disconnect: noop,
        start: () => (audio.notes += 1),
        stop: noop,
      };
    }
  }
  Object.defineProperty(globalThis, "AudioContext", { value: SilentContext });
}

test.concurrent("preview level works during playback without remounting or editing the score", async () => {
  const window = await desk.open({ width: 1280, height: 800 });
  const { page } = window;
  await page.evaluate(silentPreview);
  const placed = await window.change("0");
  const level = page.getByRole("slider", { name: "Preview volume" });
  const mute = button(window, "Mute preview");
  expect(await level.inputValue()).toBe("100");
  expect(await mute.getAttribute("aria-pressed")).toBe("false");
  // Use native range navigation and verify the value survives reopening the pane.
  await level.focus();
  await window.press("End", ...Array(25).fill("ArrowLeft"));
  expect(await level.inputValue()).toBe("75");
  await window.togglePane("Global view");
  await window.togglePane("Global view");
  expect(await level.inputValue()).toBe("75");

  const calls: string[] = [];
  page.on("request", (request) => {
    const call = sessionCall(request);
    if (call) calls.push(call);
  });
  const before = await window.text();
  const drawn = await page.locator(".drawing > div").elementHandle();
  const marks = await window.marks("selection");
  const [preview] = await Promise.all([
    page.waitForRequest((request) => sessionCall(request) === "preview"),
    use(window, button(window, "Play MIDI preview")),
  ]);
  expect(preview.postDataJSON()).toMatchObject({
    session: placed.page.score.session,
    revision: placed.page.score.revision,
  });
  await page.getByText("Playing 1", { exact: true }).waitFor();
  expect(await page.evaluate(() => globalThis.window.workspaceAudio)).toMatchObject({ contexts: 1, notes: 1 });
  const initial = await page.evaluate(() => globalThis.window.workspaceAudio.initial);
  expect(initial).toBeGreaterThan(0);

  await use(window, mute);
  expect(await mute.getAttribute("aria-pressed")).toBe("true");
  expect(await page.evaluate(() => globalThis.window.workspaceAudio.target)).toBe(0);
  await level.focus();
  await window.press(...Array(25).fill("ArrowLeft"));
  expect(await level.inputValue()).toBe("50");
  expect(await page.evaluate(() => globalThis.window.workspaceAudio.target)).toBe(0);
  await use(window, mute);
  expect(await mute.getAttribute("aria-pressed")).toBe("false");
  expect(await page.evaluate(() => globalThis.window.workspaceAudio.target)).toBeCloseTo((initial / 75) * 50, 6);
  expect(await page.evaluate(() => globalThis.window.workspaceAudio.contexts)).toBe(1);

  await page.evaluate(() => {
    globalThis.window.workspaceAudio.time = 2.25;
  });
  await page.getByText("Playing 2", { exact: true }).waitFor();
  expect(await page.locator(".playback-bar").innerText()).toBe("Bar 2");
  expect(
    await page.getByRole("progressbar", { name: "Preview bar progress" }).evaluate((element) => {
      if (!(element instanceof HTMLProgressElement)) throw new Error("no preview progress");
      return element.value;
    }),
  ).toBeGreaterThan(0);
  expect(await bar(window, 1).getAttribute("aria-current")).toBe("location");
  expect(await bar(window, 2).locator(".overview-playhead").count()).toBe(1);
  expect(await window.text()).toBe(before);
  expect(await window.marks("selection")).toEqual(marks);
  expect(await page.locator(".drawing > div").evaluate((ink, previous) => ink === previous, drawn)).toBe(true);
  await use(window, button(window, "Stop MIDI preview"));
  expect(await page.evaluate(() => globalThis.window.workspaceAudio.contexts)).toBe(0);
  expect(calls).toEqual(["preview"]);
  expect(window.complaints).toEqual([]);
});
